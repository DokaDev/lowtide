//! The screen at the pane sizes lowtide is made for.

use std::time::Duration;

use lowtide_core::{AppUsage, Level, Memory, Pressure, Reading};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::app::{Action, App};
use crate::theme::{Depth, Theme};
use crate::ui;

const GIB: u64 = 1 << 30;

fn app() -> App {
    let mut app = App::new(Duration::from_secs(1), 3);
    for level in [(10, Level::Normal), (40, Level::Normal), (62, Level::Warning)].into_iter().cycle().take(30) {
        app.record(Ok(Reading {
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
        }));
    }
    app.apps = vec![
        AppUsage { name: "Google Chrome".into(), bytes: 4 * GIB, processes: 30 },
        AppUsage { name: "Slack".into(), bytes: 3 * GIB / 2, processes: 6 },
        AppUsage { name: "a very long application name".into(), bytes: 900 << 20, processes: 1 },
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
fn three_rows_show_graph_figures_and_three_apps() {
    let rows = screen(&app(), 100, 3);
    assert!(rows[0].contains(" 62% warning"), "{rows:#?}");
    assert!(rows[1].contains("used  15.0G/18.0G"), "{rows:#?}");
    assert!(rows[2].contains("comp   6.0G swap   7.5G"), "{rows:#?}");
    assert!(rows[0].ends_with(" 4.0G Google Chrome"), "{rows:#?}");
    assert!(rows[1].ends_with(" 1.5G Slack"), "{rows:#?}");
    assert!(rows[2].ends_with(" 900M a very long app…"), "{rows:#?}");
    // The newest bar is at the right edge of the graph, in the bottom row at least.
    assert!(rows[2].starts_with(|c: char| c != ' ') || rows[2].contains('█'), "{rows:#?}");
}

#[test]
fn one_row_fits_a_status_line() {
    let rows = screen(&app(), 80, 1);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains(" 62% warning  swap   7.5G"), "{rows:#?}");
    assert!(rows[0].ends_with(" 4.0G Google Chrome"), "{rows:#?}");
}

#[test]
fn narrow_panes_drop_the_apps_then_the_graph() {
    let rows = screen(&app(), 50, 3);
    assert!(!rows.iter().any(|r| r.contains("Chrome")), "{rows:#?}");
    assert!(rows[0].contains("62% warning"), "{rows:#?}");
    let rows = screen(&app(), 20, 3);
    assert!(rows[0].starts_with(" 62% warning"), "{rows:#?}");
    assert!(!rows.iter().any(|r| r.contains('│')), "{rows:#?}");
}

#[test]
fn five_rows_say_the_time_per_column() {
    let rows = screen(&app(), 100, 5);
    assert!(rows[4].contains("1s/col  z"), "{rows:#?}");
    assert!(rows[1].contains("swap   7.5G/8.0G"), "{rows:#?}");
}

#[test]
fn graph_bars_follow_pressure_and_level_colours() {
    let app = app();
    let mut terminal = Terminal::new(TestBackend::new(60, 3)).unwrap();
    let theme = Theme::new(Depth::TrueColor);
    terminal.draw(|f| ui::render(f, &app, &theme)).unwrap();
    let buf = terminal.backend().buffer();
    // The graph is the leftmost cells; its rightmost column is the newest reading (62 %, warning).
    let graph_right = (0..60).find(|&x| buf[(x, 0)].symbol() == "│").unwrap() - 2;
    let bottom = &buf[(graph_right, 2)];
    assert_eq!(bottom.symbol(), "█");
    assert_eq!(bottom.fg, theme.level(Level::Warning));
    // 62 % of 24 ticks is 15 ticks: two full rows of 8 is 16, so the top row is blank.
    assert_eq!(buf[(graph_right, 0)].symbol(), " ");
    assert_eq!(buf[(graph_right, 1)].symbol(), "▇");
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
    app.record(Err(std::io::Error::other("boom")));
    let rows = screen(&app, 100, 3);
    assert!(rows[0].contains("62% stale"), "{rows:#?}");
    assert_eq!(app.history.last(), None);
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
    let before = screen(&a, 120, 3);
    a.apps[0].name = "x".into();
    a.apps[0].bytes = 12 * GIB;
    let mut r = a.reading.unwrap();
    r.pressure = Pressure { percent: 5, level: Level::Normal };
    r.memory.compressed = 11 * GIB;
    a.record(Ok(r));
    let after = screen(&a, 120, 3);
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
