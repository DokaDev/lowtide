//! lowtide: the memory pressure of your Mac, in a terminal pane a few rows high.
//!
//! One thread and no async runtime: the loop reads memory every interval, the apps every few
//! seconds, draws only when something changed, and sleeps in `poll` in between. lowtide is for
//! Macs short of memory, so it keeps to a few MB and a fraction of a percent of one core.

#[cfg(not(target_os = "macos"))]
compile_error!("lowtide runs on macOS only");

mod app;
mod cli;
#[cfg(feature = "demo")]
mod demo;
mod format;
mod graph;
mod once;
mod theme;
mod ui;

#[cfg(test)]
mod tests;

use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(not(feature = "demo"))]
use lowtide_core::{AppSampler, ChipProbe, CpuProbe, SystemProbe, awake_or_asleep_secs};
use lowtide_core::{Input, alarm_on, end_if_spinning, resized, take_resizes_from, wait_for_input};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};

use crate::app::{Action, App};
use crate::cli::{OnceFormat, Options, Parsed};
#[cfg(feature = "demo")]
use crate::demo::{AppSampler, ChipProbe, CpuProbe, SystemProbe, awake_or_asleep_secs};
use crate::theme::{Depth, Theme};

/// The apps take a few ms to sweep, so they are read less often than the pressure.
const APPS_EVERY_MIN: Duration = Duration::from_secs(2);
/// The longest `poll` sleeps, so a SIGTERM is seen soon even at a long interval.
const POLL_MAX: Duration = Duration::from_millis(500);
/// Seconds from a stop signal to the forced end of a lowtide stuck in crossterm, whose read of the
/// keys does not return in the middle of an escape sequence (Alt-[).
const STOP_WITHIN: u32 = 5;
const DEFAULT_APPS: usize = 3;
/// How long `--once` measures CPU use over, and the most it waits for a tick to pass.
const ONCE_CPU_WINDOW: Duration = Duration::from_millis(500);
const ONCE_CPU_MAX: Duration = Duration::from_millis(1500);

fn main() -> ExitCode {
    let opts = match cli::parse(std::env::args().skip(1)) {
        Parsed::Run(opts) => opts,
        Parsed::Exit(text) => {
            let _ = writeln!(io::stdout(), "{text}");
            return ExitCode::SUCCESS;
        }
        Parsed::Fail(why) => {
            say(format!("{why}\n\n{}", cli::USAGE));
            return ExitCode::from(2);
        }
    };
    #[cfg(feature = "demo")]
    if opts.once.is_some() {
        say("the demo only opens the screen: its figures are simulated".into());
        return ExitCode::from(2);
    }
    let probe = match SystemProbe::new() {
        Ok(p) => p,
        Err(e) => {
            say(format!("cannot read this Mac's memory: {e}"));
            return ExitCode::FAILURE;
        }
    };
    if let Some(format) = opts.once {
        return once(&probe, format, opts.apps.unwrap_or(0));
    }
    if !io::stdout().is_terminal() {
        say("the screen needs a terminal; for a line of text use --once".into());
        return ExitCode::from(2);
    }
    let stop = Arc::new(AtomicBool::new(false));
    // Ctrl-C is a key in raw mode; these come from outside (kill, a closed pane).
    let signals = [SIGTERM, SIGHUP, SIGINT, SIGQUIT];
    if let Err(e) = alarm_on(&signals, STOP_WITHIN) {
        say(format!("cannot set an alarm on signals: {e}"));
        return ExitCode::FAILURE;
    }
    for signal in signals {
        if let Err(e) = signal_hook::flag::register(signal, Arc::clone(&stop)) {
            say(format!("cannot watch for signal {signal}: {e}"));
            return ExitCode::FAILURE;
        }
    }
    let theme = Theme::new(Depth::from_env(std::env::var("COLORTERM").ok().as_deref()));
    // Raw mode, the alternate screen, and a panic hook that puts the terminal back first.
    let mut terminal = match ratatui::try_init() {
        Ok(t) => t,
        Err(e) => {
            // Raw mode may already be on.
            let _ = ratatui::try_restore();
            say(format!("cannot open the terminal: {e}"));
            return ExitCode::FAILURE;
        }
    };
    show_cursor_on_panic();
    let result = run(&mut terminal, &probe, &opts, &theme, &stop);
    if ratatui::try_restore().is_err() {
        // The terminal is gone. Dropping `terminal` would panic, with nowhere to print its error.
        std::process::exit(0);
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            say(format!("{e}"));
            ExitCode::FAILURE
        }
    }
}

/// ratatui's panic hook leaves the alternate screen and raw mode but not the hidden cursor,
/// which only `Terminal`'s drop shows again, and with `panic = "abort"` nothing is dropped.
fn show_cursor_on_panic() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = ratatui::crossterm::execute!(io::stdout(), ratatui::crossterm::cursor::Show);
        previous(info);
    }));
}

fn once(probe: &SystemProbe, format: OnceFormat, apps: usize) -> ExitCode {
    let reading = match probe.read() {
        Ok(r) => r,
        Err(e) => {
            say(format!("cannot read this Mac's memory: {e}"));
            return ExitCode::FAILURE;
        }
    };
    // CPU use is a difference of two readings, so this waits a moment for the second.
    let mut probe_cpu = CpuProbe::new();
    let _ = probe_cpu.read();
    let mut waited = Duration::ZERO;
    let cpu = loop {
        std::thread::sleep(ONCE_CPU_WINDOW);
        waited += ONCE_CPU_WINDOW;
        match probe_cpu.read() {
            Ok(Some(c)) => break Some(c),
            Ok(None) if waited < ONCE_CPU_MAX => continue,
            _ => break None,
        }
    };
    let top = if apps > 0 { AppSampler::default().sample(apps).memory } else { Vec::new() };
    let line = match format {
        OnceFormat::Plain => once::plain(&reading, cpu.as_ref(), &top),
        OnceFormat::Tmux => once::tmux(&reading, cpu.as_ref(), &top),
    };
    let _ = writeln!(io::stdout(), "{line}");
    ExitCode::SUCCESS
}

fn run(
    terminal: &mut DefaultTerminal,
    probe: &SystemProbe,
    opts: &Options,
    theme: &Theme,
    stop: &AtomicBool,
) -> io::Result<()> {
    let app_count = opts.apps.unwrap_or(DEFAULT_APPS);
    let mut app = App::new(opts.interval, app_count);
    let mut sampler = AppSampler::default();
    let mut cpu = CpuProbe::new();
    let mut chip = ChipProbe::new();
    // A graph full from the start, by whole stories: the first frame is where one begins.
    #[cfg(feature = "demo")]
    for _ in 0..app.history.capacity().next_multiple_of(demo::STORY) {
        app.record(probe.read(), cpu.read(), chip.read());
    }
    let apps_every = opts.interval.max(APPS_EVERY_MIN);
    let now = Instant::now();
    let (mut next_read, mut next_apps) = (now, now);
    let mut dirty = true;
    let mut last_read: Option<f64> = None;
    // Where crossterm reads the keys: stdin, or the terminal itself when stdin is something else.
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let tty = if stdin.is_terminal() { stdin.as_fd() } else { stdout.as_fd() };
    // crossterm starts listening at the first poll, and SIGWINCH is taken from it there: when a
    // resize and a key come together it gives the resize and forgets that there is a key to read.
    if wait_for_input(tty, Duration::ZERO) == Input::HungUp {
        return Ok(());
    }
    // Whether crossterm may hold events already: it reads many keys at once and gives them singly.
    let mut held = false;
    take_resizes_from(|| {
        held = ask()?;
        Ok(())
    })?;

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now >= next_read {
            let clock = awake_or_asleep_secs();
            if let Some(last) = last_read {
                app.record_missed(missed(clock - last, opts.interval));
            }
            last_read = Some(clock);
            app.record(probe.read(), cpu.read(), chip.read());
            next_read = advance(next_read, now, opts.interval);
            dirty = true;
        }
        if app_count > 0 && now >= next_apps {
            app.rank(sampler.sample(app_count));
            next_apps = advance(next_apps, now, apps_every);
            dirty = true;
        }
        dirty |= resized();
        if dirty {
            terminal.draw(|frame| {
                ui::render(frame, &app, theme);
                #[cfg(feature = "demo")]
                demo::stamp(frame.buffer_mut(), theme.dim().add_modifier(ratatui::style::Modifier::REVERSED));
            })?;
            dirty = false;
        }
        let due = if app_count > 0 { next_read.min(next_apps) } else { next_read };
        let timeout = if held { Duration::ZERO } else { due.saturating_duration_since(Instant::now()).min(POLL_MAX) };
        // The waiting is done here, because crossterm never returns from a terminal that is gone. It
        // is asked only when there is something to get: a poll of no time counts as a wakeup too.
        match wait_for_input(tty, timeout) {
            Input::HungUp => return Ok(()),
            Input::None if !held => continue,
            Input::Ready | Input::None => held = ask()?,
        }
        if !held {
            // Input that crossterm does not see would end every wait at once: never spin on it.
            std::thread::sleep(timeout);
        } else {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => match app.key(key) {
                    Action::Quit => return Ok(()),
                    Action::Redraw => dirty = true,
                    Action::None => {}
                },
                Event::Resize(..) => dirty = true,
                _ => {}
            }
        }
    }
    Ok(())
}

/// Whether crossterm has an event now. It spins for good if the terminal goes just before this.
fn ask() -> io::Result<bool> {
    end_if_spinning(|| event::poll(Duration::ZERO))
}

/// Readings that fell due in `elapsed` seconds since the last one, beyond the one being taken
/// now: a sleep of the Mac, or a stopped process. `elapsed` counts time asleep, which
/// `Instant` on macOS does not.
fn missed(elapsed: f64, every: Duration) -> usize {
    let due = (elapsed / every.as_secs_f64()).round();
    if due.is_finite() && due > 1.0 { (due - 1.0).min(usize::MAX as f64) as usize } else { 0 }
}

/// The next time after `now` on the grid of `due + k·every`, so ticks keep their pace without
/// drifting, and a long stall does not set off a burst of catch-up ticks.
fn advance(due: Instant, now: Instant, every: Duration) -> Instant {
    let next = due + every;
    if next > now { next } else { now + every }
}

#[cfg(test)]
#[test]
fn missed_counts_whole_intervals_beyond_one() {
    let s = Duration::from_secs(1);
    assert_eq!(missed(1.02, s), 0);
    assert_eq!(missed(1.6, s), 1);
    assert_eq!(missed(3600.0, s), 3599);
    assert_eq!(missed(-5.0, s), 0);
    assert_eq!(missed(f64::NAN, s), 0);
}

fn say(text: String) {
    let _ = writeln!(io::stderr(), "lowtide: {text}");
}
