//! What the graph shows under the pointer: a vertical line, and beside it, on one row, the figures
//! of the readings in that column and how long ago they were.
//!
//! The line stays in its column of the screen while the graph moves on beneath it, as the pointer
//! does: what it says is always of what is drawn there.

use lowtide_core::Sample;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::app::App;
use crate::theme::Theme;
use crate::ui;

/// The readings `back` character columns from the right end of the graph, and how many readings
/// before the latest they are. `None` where there are none, or nothing could be read.
fn at(app: &App, back: usize) -> Option<(Sample, usize)> {
    let per_dot = app.per_column();
    let found = |per: usize, i: usize| {
        let sample = app.history.columns(per, i + 1).nth(i).flatten()?;
        (sample != Sample::default()).then_some((sample, i * per))
    };
    if per_dot > 1 {
        return found(per_dot * 2, back);
    }
    // A column holds two readings, and the newer is shown as it was, not folded with the other.
    found(1, back * 2).or_else(|| found(1, back * 2 + 1))
}

/// The figures of `sample` in at most `width` columns. Where they do not all fit, the kinds of
/// core go first, then the Neural Engine, the GPU and the time, then the words before the memory and
/// the CPU, which have the colours of their lines, and last the CPU.
fn figures<'a>(app: &App, theme: &Theme, sample: Sample, ago: usize, width: usize) -> Option<Line<'a>> {
    let coloured = |text: String, colour| Span::styled(text, Style::new().fg(colour));
    let secs = app.interval.as_secs_f64() * ago as f64;
    let age = if ago == 0 { "now".to_owned() } else { format!("{} ago", ui::per_column(secs)) };
    let labels = app.cpu.map(|c| c.tiers.map(|t| t.map(|t| t.label))).unwrap_or_default();
    let tiers: Vec<_> =
        labels.iter().zip(sample.tiers).filter_map(|(l, n)| Some(format!("{} {}", (*l)?, n?.get()))).collect();
    let tiers = (!tiers.is_empty()).then(|| coloured(tiers.join(" "), theme.cpu()));
    let gpu = sample.gpu.map(|n| coloured(format!("gpu {}%", n.get()), theme.gpu()));
    let ane = sample.ane.map(|n| Span::styled(format!("ane {}", ui::watts(n)), theme.ane_figure(n)));
    // Zoomed out, a column has the highest of many readings.
    let max = (app.per_column() > 1).then(|| Span::styled("max", theme.dim()));

    let left_out = |steps: usize| {
        let word = |word: &'static str| if steps < 5 { word } else { "" };
        let memory = sample.pressure.map(|p| coloured(format!("{}{}%", word("mem "), p.percent), theme.level(p.level)));
        let cpu = sample.cpu.map(|n| coloured(format!("{}{}%", word("cpu "), n.get()), theme.cpu()));
        let shown = [
            Some(Span::styled(age.clone(), theme.text())).filter(|_| steps < 4),
            max.clone(),
            memory,
            cpu.filter(|_| steps < 6),
            tiers.clone().filter(|_| steps < 1),
            gpu.clone().filter(|_| steps < 3),
            ane.clone().filter(|_| steps < 2),
        ];
        ui::join(shown.into_iter().flatten().map(|figure| vec![figure]))
    };
    (0..=6).map(left_out).find(|line| line.width() <= width).filter(|line| line.width() > 0)
}

/// Draws over the graph in `area`, where a cell without a dot is still a space.
pub fn render(app: &App, theme: &Theme, area: Rect, buf: &mut Buffer) {
    let Some(x) = app.pointed().filter(|x| (area.left()..area.right()).contains(x)) else { return };
    let Some((sample, ago)) = at(app, usize::from(area.right() - 1 - x)) else { return };

    // Beside the line with a space between, on the right unless only the left has room for more.
    let (left, right) = (x - area.left(), area.right() - 1 - x);
    let fit = |room: u16| figures(app, theme, sample, ago, usize::from(room.saturating_sub(1)));
    let text = match (fit(right), fit(left)) {
        (Some(r), Some(l)) if l.width() > r.width() => Some((x - 1 - l.width() as u16, l)),
        (Some(r), _) => Some((x + 2, r)),
        (None, l) => l.map(|l| (x - 1 - l.width() as u16, l)),
    };
    // On the row where it covers the least of the lines.
    let place = text.map(|(start, line)| {
        let dots = |y: &u16| (start..start + line.width() as u16).filter(|&x| buf[(x, *y)].symbol() != " ").count();
        let y = (area.top()..area.bottom()).min_by_key(dots).unwrap_or(area.top());
        (start, y, line)
    });

    for y in area.top()..area.bottom() {
        let cell = &mut buf[(x, y)];
        if cell.symbol() == " " {
            cell.set_symbol("│").set_style(theme.text());
        } else {
            // The dots stay to be seen, and the line is still whole.
            cell.set_style(Style::new().add_modifier(Modifier::REVERSED));
        }
    }
    if let Some((start, y, line)) = place {
        let width = line.width() as u16;
        // A space at both ends keeps the dots off the text.
        for x in (start - 1).max(area.left())..(start + width + 1).min(area.right()) {
            if x != app.pointed().unwrap_or(x + 1) {
                buf[(x, y)].reset();
            }
        }
        buf.set_line(start, y, &line, width);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lowtide_core::{Cpu, Level, Pressure, Small, Tier};
    use ratatui::crossterm::event::{KeyModifiers, MouseEvent, MouseEventKind};
    use ratatui::widgets::Widget;

    use super::*;
    use crate::graph::LineGraph;
    use crate::theme::Depth;

    fn theme() -> Theme {
        Theme::new(Depth::TrueColor)
    }

    fn sample(percent: u8) -> Sample {
        let of = |n| Some(Small::new(n));
        Sample {
            pressure: Some(Pressure { percent, level: Level::Normal }),
            cpu: of(percent / 2),
            tiers: [of(71), of(47), None],
            gpu: of(12),
            ane: of(13),
        }
    }

    /// Readings of 1, 2, 3… percent, the latest the highest.
    fn app(readings: u8) -> App {
        let mut app = App::new(Duration::from_secs(1), 0);
        let tier = |label| Some(Tier { label, busy: 0 });
        app.cpu = Some(Cpu { tiers: [tier('P'), tier('E'), None], ..Cpu::default() });
        (1..=readings).for_each(|n| app.history.push(sample(n)));
        app
    }

    fn point(app: &mut App, graph: Rect, x: u16) {
        app.graph = graph;
        let moved = MouseEvent { kind: MouseEventKind::Moved, column: x, row: graph.y, modifiers: KeyModifiers::NONE };
        app.mouse(moved, Instant::now());
    }

    /// The graph at the left end of a wider pane, with the pointer in column `x`.
    fn screen(app: &mut App, width: u16, height: u16, x: u16) -> Vec<String> {
        let area = Rect::new(2, 0, width, height);
        point(app, area, x + 2);
        let mut buf = Buffer::empty(Rect::new(0, 0, width + 4, height));
        LineGraph { app, theme: &theme() }.render(area, &mut buf);
        let rows: Vec<String> = (0..height).map(|y| (0..width + 4).map(|x| buf[(x, y)].symbol()).collect()).collect();
        assert!(rows.iter().all(|r| r.starts_with("  ") && r.ends_with("  ")), "out of the graph: {rows:#?}");
        rows
    }

    fn line(app: &App, back: usize, width: usize) -> Option<String> {
        let (sample, ago) = at(app, back)?;
        figures(app, &theme(), sample, ago, width).map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
    }

    #[test]
    fn a_column_gives_its_newer_reading_and_its_age() {
        let mut a = app(20);
        assert_eq!(line(&a, 0, 99).unwrap(), "now mem 20% cpu 10% P 71 E 47 gpu 12% ane 1.3W");
        assert_eq!(line(&a, 3, 23).unwrap(), "6s ago mem 14% cpu 7%");
        // The last column with a reading, and the first without.
        assert_eq!(line(&a, 9, 23).unwrap(), "18s ago mem 2% cpu 1%");
        assert_eq!(line(&a, 10, 99), None);
        a.interval = Duration::from_millis(250);
        assert_eq!(line(&a, 1, 24).unwrap(), "0.5s ago mem 18% cpu 9%");
    }

    #[test]
    fn zoomed_out_a_column_gives_the_highest_and_says_so() {
        let mut a = app(100);
        a.zoom = 1;
        // Two dots of ten readings each.
        assert_eq!(line(&a, 0, 27).unwrap(), "now max mem 100% cpu 50%");
        assert_eq!(line(&a, 1, 27).unwrap(), "20s ago max mem 80% cpu 40%");
        assert_eq!(line(&a, 4, 27).unwrap(), "80s ago max mem 20% cpu 10%");
        assert_eq!(line(&a, 5, 99), None);
    }

    #[test]
    fn what_was_not_read_is_not_said() {
        let mut a = app(0);
        let part = Sample { pressure: None, tiers: [None; 3], gpu: None, ..sample(30) };
        for s in [Sample::default(), Sample::default(), sample(40), Sample::default(), part] {
            a.history.push(s);
        }
        assert_eq!(line(&a, 0, 99).unwrap(), "now cpu 15% ane 1.3W");
        // The newer of the two is a gap, then both are.
        assert_eq!(line(&a, 1, 99).unwrap().split(" mem").next(), Some("2s ago"));
        assert_eq!(line(&a, 2, 99), None);
        a.zoom = 1;
        assert!(line(&a, 0, 99).unwrap().starts_with("now max mem 40% cpu 20%"));
    }

    #[test]
    fn figures_go_one_by_one_as_the_room_does() {
        let a = app(20);
        let lines: Vec<_> = [46, 45, 34, 25, 18, 14, 6, 2].map(|width| line(&a, 0, width)).into();
        let expect = [
            Some("now mem 20% cpu 10% P 71 E 47 gpu 12% ane 1.3W"),
            Some("now mem 20% cpu 10% gpu 12% ane 1.3W"),
            Some("now mem 20% cpu 10% gpu 12%"),
            Some("now mem 20% cpu 10%"),
            Some("mem 20% cpu 10%"),
            Some("20% 10%"),
            Some("20%"),
            None,
        ];
        assert_eq!(lines, expect.map(|l| l.map(str::to_owned)));
    }

    #[test]
    fn it_stays_in_the_graph_at_every_size_and_column() {
        for zoom in 0..4 {
            let mut a = app(200);
            a.zoom = zoom;
            for (width, height) in [(1, 1), (2, 3), (10, 1), (17, 3), (40, 5), (100, 7)] {
                for x in 0..width {
                    screen(&mut a, width, height, x);
                }
            }
        }
    }

    #[test]
    fn the_figures_are_beside_the_line_and_off_the_dots() {
        let mut a = app(0);
        // Memory along the top.
        (0..200).for_each(|_| a.history.push(Sample { ane: None, ..sample(100) }));
        let rows = screen(&mut a, 60, 5, 5);
        let has = |rows: &[String], text: &str| rows.iter().position(|r| r.contains(text));
        assert_eq!(has(&rows, "│ 108s ago mem 100% cpu 50% P 71 E 47 gpu 12% "), Some(1), "{rows:#?}");
        let rows = screen(&mut a, 60, 5, 59);
        assert_eq!(has(&rows, "now mem 100% cpu 50% P 71 E 47 gpu 12% │"), Some(1), "{rows:#?}");
    }

    #[test]
    fn no_line_where_there_is_nothing_or_no_pointer() {
        let lined = |rows: Vec<String>| rows.iter().any(|r| r.contains('│'));
        let mut a = app(20);
        assert!(lined(screen(&mut a, 40, 3, 35)));
        assert!(!lined(screen(&mut a, 40, 3, 20)));
        assert!(!lined(screen(&mut a, 40, 3, 40)), "right of the graph");
    }
}
