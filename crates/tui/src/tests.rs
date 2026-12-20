//! The screen at the pane sizes lowtide is made for.

use std::time::Duration;

use lowtide_core::{AppUsage, Cpu, Level, Memory, Pressure, Reading, Sample};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::{Action, App};
use crate::theme::{Depth, Theme};
use crate::ui;

const GIB: u64 = 1 << 30;

fn app() -> App {
    let mut app = App::new(Duration::from_secs(1), 3);
    let levels = [(10, Level::Normal), (40, Level::Normal), (62, Level::Warning)];
    for (i, level) in levels.into_iter().cycle().take(30).enumerate() {
        let cpu = Cpu { busy: (i * 3) as u8, user: 20, system: 14, load: [4.12, 3.8, 3.5], cores: 12 };
        app.record(
            Ok(Reading {
                pressure: Pressure { percent: level.0, level: level.1 },
                memory: Memory {
                    total: 18 * GIB,
                    app: 5 * GIB,
                    wired: 4 * GIB,
                    compressed: 6 * GIB,
                    cached: 2 * GIB,
                    swap_used: 7 * GIB + GIB / 2,
                    swap_total: 8 * GIB,
                },
            }),
            Ok(Some(cpu)),
        );
    }
    app.apps = vec![
        AppUsage { name: "Google Chrome".into(), bytes: 4 * GIB, cpu: 0, processes: 30 },
        AppUsage { name: "Slack".into(), bytes: 3 * GIB / 2, cpu: 0, processes: 6 },
        AppUsage { name: "a very long application name".into(), bytes: 900 << 20, cpu: 0, processes: 1 },
    ];
    app.cpu_apps = vec![
        AppUsage { name: "rustc".into(), bytes: 0, cpu: 250, processes: 4 },
        AppUsage { name: "WindowServer".into(), bytes: 0, cpu: 18, processes: 1 },
    ];
    app
}

fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    let theme = Theme::new(Depth::TrueColor);
    terminal.draw(|f| ui::render(f, app, &theme)).unwrap();
    let buf = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| (0..width).map(|x| buf[(x, y)].symbol().to_owned()).collect::<String>().trim_end().to_owned())
        .collect()
}

#[test]
fn three_rows_show_both_sides() {
    let rows = screen(&app(), 140, 3);
    // Left: busiest apps, then CPU figures.
    assert!(rows[0].starts_with(" 250% rustc"), "{rows:#?}");
    assert!(rows[1].starts_with("  18% WindowServer"), "{rows:#?}");
    assert!(rows[0].contains("cpu  87%"), "{rows:#?}");
    assert!(rows[1].contains("usr  20 sys  14"), "{rows:#?}");
    assert!(rows[2].contains("load   4.1"), "{rows:#?}");
    // Right: memory figures, then the apps holding the most.
    assert!(rows[0].contains(" 62% warning"), "{rows:#?}");
    assert!(rows[1].contains("used  15.0G/18.0G"), "{rows:#?}");
    assert!(rows[2].contains("comp   6.0G swap   7.5G"), "{rows:#?}");
    assert!(rows[0].ends_with(" 4.0G Google Chrome"), "{rows:#?}");
    assert!(rows[2].ends_with(" 900M a very long app…"), "{rows:#?}");
    // The graph between them is braille.
    assert!(rows.iter().any(|r| r.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))), "{rows:#?}");
}

#[test]
fn one_row_fits_a_status_line() {
    let rows = screen(&app(), 140, 1);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains(" 62% warning  swap   7.5G"), "{rows:#?}");
    assert!(rows[0].contains("cpu  87%"), "{rows:#?}");
    assert!(rows[0].ends_with(" 4.0G Google Chrome"), "{rows:#?}");
}

#[test]
fn narrow_panes_drop_cpu_apps_then_memory_apps_then_cpu_then_the_graph() {
    let has = |rows: &[String], s: &str| rows.iter().any(|r| r.contains(s));
    let rows = screen(&app(), 100, 3);
    assert!(!has(&rows, "rustc") && has(&rows, "Chrome") && has(&rows, "cpu"), "{rows:#?}");
    let rows = screen(&app(), 70, 3);
    assert!(!has(&rows, "Chrome") && has(&rows, "cpu"), "{rows:#?}");
    let rows = screen(&app(), 40, 3);
    assert!(!has(&rows, "cpu") && has(&rows, "62% warning"), "{rows:#?}");
    let rows = screen(&app(), 20, 3);
    assert!(rows[0].starts_with(" 62% warning"), "{rows:#?}");
    assert!(!has(&rows, "│"), "{rows:#?}");
}

#[test]
fn five_rows_say_the_time_per_column() {
    let rows = screen(&app(), 140, 5);
    assert!(rows[4].contains("2s/col  z"), "{rows:#?}");
    assert!(rows[1].contains("swap   7.5G/8.0G"), "{rows:#?}");
    assert!(rows[2].contains("load   4.1   3.8   3.5"), "{rows:#?}");
    assert!(rows[3].contains("cores   12"), "{rows:#?}");
}

#[test]
fn the_lines_take_their_colours() {
    let mut app = App::new(Duration::from_secs(1), 0);
    let theme = Theme::new(Depth::TrueColor);
    // Memory high and warning, CPU low: they never share a cell in 3 rows.
    for _ in 0..40 {
        app.history.push(Sample { pressure: Some(Pressure { percent: 90, level: Level::Warning }), cpu: Some(5) });
    }
    let mut terminal = Terminal::new(TestBackend::new(40, 3)).unwrap();
    terminal.draw(|f| f.render_widget(crate::graph::LineGraph { app: &app, theme: &theme }, f.area())).unwrap();
    let buf = terminal.backend().buffer();
    assert_eq!(buf[(39, 0)].fg, theme.level(Level::Warning), "{buf:?}");
    assert_eq!(buf[(39, 2)].fg, theme.cpu(), "{buf:?}");
    assert_eq!(buf[(39, 1)].symbol(), " ");
}

#[test]
fn before_the_first_reading_it_says_so() {
    let app = App::new(Duration::from_secs(1), 3);
    let rows = screen(&app, 60, 3);
    assert!(rows[0].contains("reading…"), "{rows:#?}");
}

#[test]
fn a_failed_read_keeps_the_last_figures_marked_stale() {
    let mut app = app();
    app.record(Err(std::io::Error::other("boom")), Ok(None));
    let rows = screen(&app, 100, 3);
    assert!(rows[0].contains("62% stale"), "{rows:#?}");
    assert_eq!(app.history.last().and_then(|s| s.pressure), None);
}

#[test]
fn keys_quit_and_zoom() {
    let mut app = app();
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
    assert_eq!(app.key(key('z')), Action::Redraw);
    assert_eq!(app.per_column(), 10);
    assert_eq!(app.key(key('Z')), Action::Redraw);
    assert_eq!(app.per_column(), 1);
    assert_eq!(app.key(key('Z')), Action::Redraw);
    assert_eq!(app.per_column(), 300);
    assert_eq!(app.key(key('x')), Action::None);
    assert_eq!(app.key(key('q')), Action::Quit);
    assert_eq!(app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)), Action::Quit);
}

#[test]
fn names_are_cut_by_display_width() {
    assert_eq!(ui::truncate("카카오톡 메신저", 8), "카카오…");
    assert_eq!(ui::truncate("Slack", 8), "Slack");
}

#[test]
fn missed_ticks_become_gaps() {
    let mut app = App::new(Duration::from_secs(1), 3);
    app.record_missed(5);
    assert_eq!(app.history.len(), 5);
    app.record_missed(usize::MAX);
    assert_eq!(app.history.len(), app.history.capacity());
}

#[test]
fn columns_stay_put_when_values_change() {
    let mut a = app();
    let before = screen(&a, 140, 3);
    a.apps[0].name = "x".into();
    a.apps[0].bytes = 12 * GIB;
    let mut r = a.reading.unwrap();
    r.pressure = Pressure { percent: 5, level: Level::Normal };
    r.memory.compressed = 11 * GIB;
    a.record(Ok(r), Ok(Some(Cpu { busy: 100, user: 100, system: 0, load: [12.0; 3], cores: 12 })));
    a.cpu_apps[0].cpu = 1200;
    let after = screen(&a, 140, 3);
    let seps = |rows: &[String]| rows[0].char_indices().filter(|(_, c)| *c == '│').map(|(i, _)| i).collect::<Vec<_>>();
    assert_eq!(seps(&before), seps(&after), "{before:#?}\n{after:#?}");
}

#[test]
fn time_per_column_reads_exactly() {
    assert_eq!(ui::per_column(0.25), "0.25s");
    assert_eq!(ui::per_column(2.5), "2.5s");
    assert_eq!(ui::per_column(1.0), "1s");
    assert_eq!(ui::per_column(7.5), "7.5s");
    assert_eq!(ui::per_column(60.0), "60s");
    assert_eq!(ui::per_column(600.0), "10m");
}

fn separators(rows: &[String]) -> Vec<usize> {
    rows[0].chars().enumerate().filter(|(_, c)| *c == '│').map(|(i, _)| i).collect()
}

#[test]
fn two_and_four_rows() {
    let rows = screen(&app(), 140, 2);
    assert!(rows[1].contains("usr  20 sys  14") && !rows.iter().any(|r| r.contains("load")), "{rows:#?}");
    assert!(rows[1].contains("comp   6.0G swap   7.5G"), "{rows:#?}");
    let rows = screen(&app(), 160, 4);
    assert!(rows[2].contains("load   4.1   3.8   3.5") && rows[3].contains("cores   12"), "{rows:#?}");
    assert!(rows[3].contains("used  15.0G/18.0G") && !rows.iter().any(|r| r.contains("/col")), "{rows:#?}");
}

#[test]
fn no_apps_means_no_app_columns() {
    let mut a = app();
    a.app_count = 0;
    let rows = screen(&a, 140, 3);
    assert_eq!(separators(&rows).len(), 2, "{rows:#?}");
    assert!(!rows.iter().any(|r| r.contains("Chrome") || r.contains("cargo")), "{rows:#?}");
}

#[test]
fn nothing_moves_when_the_first_cpu_reading_and_sweep_arrive() {
    let mut empty = app();
    empty.cpu = None;
    empty.apps.clear();
    empty.cpu_apps.clear();
    for height in [1, 3, 5] {
        let before = screen(&empty, 140, height);
        let after = screen(&app(), 140, height);
        assert_eq!(separators(&before), separators(&after), "{before:#?}\n{after:#?}");
    }
}

#[test]
fn memory_colour_wins_where_the_lines_meet() {
    let mut app = App::new(Duration::from_secs(1), 0);
    let theme = Theme::new(Depth::TrueColor);
    for _ in 0..10 {
        app.history.push(Sample { pressure: Some(Pressure { percent: 50, level: Level::Critical }), cpu: Some(50) });
    }
    let mut terminal = Terminal::new(TestBackend::new(10, 3)).unwrap();
    terminal.draw(|f| f.render_widget(crate::graph::LineGraph { app: &app, theme: &theme }, f.area())).unwrap();
    let buf = terminal.backend().buffer();
    let drawn: Vec<_> = (0..3).map(|y| &buf[(9, y)]).filter(|c| c.symbol() != " ").collect();
    assert!(!drawn.is_empty());
    assert!(drawn.iter().all(|c| c.fg == theme.level(Level::Critical)));
}

#[test]
fn a_cpu_reading_without_ticks_carries_the_line_and_a_failed_one_clears_it() {
    let mut a = app();
    let r = a.reading.unwrap();
    a.record(Ok(r), Ok(None));
    assert_eq!(a.history.last().and_then(|s| s.cpu), Some(87));
    assert!(a.cpu.is_some());
    a.record(Ok(r), Err(std::io::Error::other("no")));
    assert_eq!(a.history.last().and_then(|s| s.cpu), None);
    assert!(a.cpu.is_none());
}
