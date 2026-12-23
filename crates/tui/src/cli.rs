//! Command-line options. Few enough to parse by hand, which keeps the binary small.

use std::time::Duration;

pub const USAGE: &str = "\
lowtide: memory pressure and CPU of your Mac, in a terminal pane a few rows high

Usage: lowtide [options]

Options:
  -i, --interval <secs>  how often to read memory, 0.25 to 10 (default 1)
  -n, --apps <count>     apps to rank by memory and by CPU, 0 to 20
                         (default 3 a side; none with --once)
      --once             print one line and exit, for scripts and status bars
      --tmux             like --once, with tmux colour codes, for `status-right`
      --no-mouse         leave the mouse to the terminal: no figures under the
                         pointer (`m` switches it while lowtide runs)
  -h, --help             print this help
  -V, --version          print the version

Keys: q quit · z zoom the graph out and back · g graph the GPU or the CPU
      m figures under the mouse pointer on and off";

/// What `--version` adds in a demo build, so that nobody takes it for the real one.
const DEMO: &str = if cfg!(feature = "demo") { " (demo: simulated Mac)" } else { "" };

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub interval: Duration,
    /// Apps to rank; unset, 3 on screen and none for `--once`.
    pub apps: Option<usize>,
    pub once: Option<OnceFormat>,
    /// Follow the pointer over the graph.
    pub mouse: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnceFormat {
    Plain,
    Tmux,
}

impl Default for Options {
    fn default() -> Self {
        Self { interval: Duration::from_secs(1), apps: None, once: None, mouse: true }
    }
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Run(Options),
    /// Print this and exit successfully (help, version).
    Exit(String),
    Fail(String),
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Parsed {
    let mut opts = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        let mut value = |name: &str| inline.clone().or_else(|| args.next()).ok_or(format!("{name} needs a value"));
        if inline.is_some() && matches!(flag.as_str(), "--help" | "--version" | "--once" | "--tmux" | "--no-mouse") {
            return Parsed::Fail(format!("{flag} takes no value"));
        }
        match flag.as_str() {
            "-h" | "--help" => return Parsed::Exit(USAGE.to_owned()),
            "-V" | "--version" => return Parsed::Exit(format!("lowtide {}{DEMO}", env!("CARGO_PKG_VERSION"))),
            "-i" | "--interval" => {
                let v = match value("--interval") {
                    Ok(v) => v,
                    Err(e) => return Parsed::Fail(e),
                };
                match v.parse::<f64>() {
                    Ok(s) if (0.25..=10.0).contains(&s) => opts.interval = Duration::from_secs_f64(s),
                    _ => return Parsed::Fail(format!("--interval takes seconds from 0.25 to 10, not {v:?}")),
                }
            }
            "-n" | "--apps" => {
                let v = match value("--apps") {
                    Ok(v) => v,
                    Err(e) => return Parsed::Fail(e),
                };
                match v.parse::<usize>() {
                    Ok(n) if n <= 20 => opts.apps = Some(n),
                    _ => return Parsed::Fail(format!("--apps takes a count from 0 to 20, not {v:?}")),
                }
            }
            "--once" => opts.once = Some(OnceFormat::Plain),
            "--no-mouse" => opts.mouse = false,
            "--tmux" => opts.once = Some(OnceFormat::Tmux),
            _ => return Parsed::Fail(format!("unknown option {arg:?}")),
        }
    }
    Parsed::Run(opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Parsed {
        parse(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn defaults() {
        assert_eq!(p(&[]), Parsed::Run(Options::default()));
        assert_eq!(p(&["--no-mouse"]), Parsed::Run(Options { mouse: false, ..Options::default() }));
    }

    #[test]
    fn values_separate_or_inline() {
        let Parsed::Run(o) = p(&["-i", "0.5", "--apps=5", "--tmux"]) else { panic!() };
        assert_eq!(o.interval, Duration::from_millis(500));
        assert_eq!(o.apps, Some(5));
        assert_eq!(o.once, Some(OnceFormat::Tmux));
    }

    #[test]
    fn out_of_range_and_unknown_fail() {
        assert!(matches!(p(&["-i", "0.1"]), Parsed::Fail(_)));
        assert!(matches!(p(&["--interval"]), Parsed::Fail(_)));
        assert!(matches!(p(&["-n", "21"]), Parsed::Fail(_)));
        assert!(matches!(p(&["--nope"]), Parsed::Fail(_)));
        assert!(matches!(p(&["-h"]), Parsed::Exit(_)));
        assert!(matches!(p(&["--no-mouse=1"]), Parsed::Fail(_)));
        assert!(matches!(p(&["--once=tmux"]), Parsed::Fail(_)));
        assert!(matches!(p(&["--interval="]), Parsed::Fail(_)));
        assert!(matches!(p(&["-i", "NaN"]), Parsed::Fail(_)));
        assert!(matches!(p(&["-i", "inf"]), Parsed::Fail(_)));
    }
}
