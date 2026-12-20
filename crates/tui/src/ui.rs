//! The screen: the pressure graph on the left, the figures beside it, the apps on the right.
//! Built for a pane 1 to 7 rows high; every row added shows more. When the pane narrows the
//! apps go first, then the graph; the pressure figure stays to the last.

use lowtide_core::AppUsage;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, RenderDirection, Sparkline, SparklineBar};
use unicode_width::UnicodeWidthChar;

use crate::app::App;
use crate::format;
use crate::theme::Theme;

/// The graph is not worth drawing narrower than this.
const GRAPH_MIN: u16 = 10;
/// Between the graph, the figures and the apps.
const SEPARATOR: &str = " │ ";
const SEPARATOR_WIDTH: u16 = 3;
/// App names longer than this are cut with an ellipsis.
const APP_NAME_MAX: usize = 16;

pub fn render(frame: &mut Frame, app: &App, theme: &Theme) {
    let area = frame.area();
    if area.is_empty() {
        return;
    }
    let stats = stats_lines(app, theme, area.height);
    let apps = app_lines(&app.apps[..app.apps.len().min(app.app_count).min(usize::from(area.height))], theme);
    let stats_w = width_of(&stats);
    let apps_w = if apps.is_empty() { 0 } else { APPS_WIDTH };

    let with_graph = GRAPH_MIN + SEPARATOR_WIDTH + stats_w;
    if area.width < with_graph {
        frame.render_widget(Paragraph::new(stats), area);
        return;
    }
    let with_apps = !apps.is_empty() && area.width >= with_graph + SEPARATOR_WIDTH + apps_w;

    let mut constraints =
        vec![Constraint::Min(GRAPH_MIN), Constraint::Length(SEPARATOR_WIDTH), Constraint::Length(stats_w)];
    if with_apps {
        constraints.extend([Constraint::Length(SEPARATOR_WIDTH), Constraint::Length(apps_w)]);
    }
    let cells = Layout::horizontal(constraints).split(area);
    frame.render_widget(graph(app, theme, cells[0]), cells[0]);
    frame.render_widget(separator(theme, area.height), cells[1]);
    frame.render_widget(Paragraph::new(stats), cells[2]);
    if with_apps {
        frame.render_widget(separator(theme, area.height), cells[3]);
        frame.render_widget(Paragraph::new(apps), cells[4]);
    }
}

fn width_of(lines: &[Line<'_>]) -> u16 {
    lines.iter().map(Line::width).max().unwrap_or(0).try_into().unwrap_or(u16::MAX)
}

/// The pressure history, newest at the right, one bar per column on a fixed 0–100 % scale,
/// each bar in the colour of its level. Bars are scaled here rather than by the sparkline,
/// whose rounding down would blank a low but nonzero bar.
fn graph<'a>(app: &App, theme: &Theme, area: Rect) -> Sparkline<'a> {
    let max = u64::from(area.height) * 8;
    let bars: Vec<SparklineBar> = app
        .history
        .columns(app.per_column(), usize::from(area.width))
        .map(|column| match column {
            Some(p) => SparklineBar::from((u64::from(p.percent) * max).div_ceil(100).max(1))
                .style(Style::new().fg(theme.level(p.level))),
            None => SparklineBar::from(None::<u64>),
        })
        .collect();
    Sparkline::default().max(max).direction(RenderDirection::RightToLeft).absent_value_symbol(" ").data(bars)
}

fn separator<'a>(theme: &Theme, height: u16) -> Paragraph<'a> {
    Paragraph::new(vec![Line::styled(SEPARATOR, theme.dim()); usize::from(height)])
}

/// The figures, as many as the height allows, most telling first: pressure, then swap and
/// compressed memory (what pressure is made of), then used, cached and wired.
pub fn stats_lines<'a>(app: &App, theme: &Theme, height: u16) -> Vec<Line<'a>> {
    let Some(reading) = app.reading else {
        let text = match &app.error {
            Some(e) => Line::styled(format!("lowtide: {e}"), theme.error()),
            None => Line::styled("reading…", theme.dim()),
        };
        return vec![text];
    };
    let level = reading.pressure.level;
    let (word, word_style) = match app.error {
        // The last figures stay on screen; the word says they are not fresh.
        Some(_) => ("stale", theme.error()),
        None => (level.word(), Style::new().fg(theme.level(level))),
    };
    // Every field is padded to its widest, so the columns keep their place as values change.
    let pressure = vec![
        Span::styled(format!("{:>3}%", reading.pressure.percent), theme.strong(level)),
        Span::raw(" "),
        Span::styled(format!("{word:<8}"), word_style),
    ];
    let m = reading.memory;
    let b = |n: u64| format!("{:>5}", format::bytes(n));
    let of = |n: u64, total: u64| format!("{}/{:<5}", b(n), format::bytes(total));
    let pair = |label: &'static str, value: String| {
        [Span::styled(format!("{label:<5} "), theme.label()), Span::styled(value, theme.text())]
    };
    let line = |spans: Vec<Span<'a>>| Line::from(spans);
    let join = |a: [Span<'a>; 2], b: [Span<'a>; 2]| line(a.into_iter().chain([Span::raw(" ")]).chain(b).collect());
    let swap_full = if m.swap_total == 0 { b(m.swap_used) } else { of(m.swap_used, m.swap_total) };

    match height {
        0 | 1 => {
            let mut spans = pressure;
            spans.push(Span::raw(" "));
            spans.extend(pair("swap", b(m.swap_used)));
            vec![line(spans)]
        }
        2 => vec![line(pressure), join(pair("comp", b(m.compressed)), pair("swap", b(m.swap_used)))],
        3 => vec![
            line(pressure),
            line(pair("used", of(m.used(), m.total)).into()),
            join(pair("comp", b(m.compressed)), pair("swap", b(m.swap_used))),
        ],
        h => {
            let mut lines = vec![
                line(pressure),
                line(pair("swap", swap_full).into()),
                line(pair("comp", b(m.compressed)).into()),
                line(pair("used", of(m.used(), m.total)).into()),
                line(pair("cache", b(m.cached)).into()),
                line(pair("wired", b(m.wired)).into()),
            ];
            // From 5 rows the last says how much time a graph column stands for, and how to
            // change it.
            let rows = usize::from(h);
            if rows >= 5 {
                lines.truncate(rows - 1);
                lines.push(span_line(app, theme));
            } else {
                lines.truncate(rows);
            }
            lines
        }
    }
}

fn span_line<'a>(app: &App, theme: &Theme) -> Line<'a> {
    let secs = app.interval.as_secs_f64() * app.per_column() as f64;
    Line::from(vec![Span::styled(format!("{}/col", per_column(secs)), theme.dim()), Span::styled("  z", theme.label())])
}

/// `0.25s`, `2.5s`, `5s`, `10m`.
pub fn per_column(secs: f64) -> String {
    if secs < 10.0 {
        let text = format!("{secs:.2}");
        format!("{}s", text.trim_end_matches('0').trim_end_matches('.'))
    } else {
        format::span(secs.round() as u64)
    }
}

/// The apps column: always this wide when shown, so a new name at the top does not move the
/// graph.
const APPS_WIDTH: u16 = 5 + 1 + APP_NAME_MAX as u16;

/// One line per app: its memory right-aligned, then its name.
pub fn app_lines<'a>(apps: &[AppUsage], theme: &Theme) -> Vec<Line<'a>> {
    apps.iter()
        .map(|a| {
            Line::from(vec![
                Span::styled(format!("{:>5} ", format::bytes(a.bytes)), theme.label()),
                Span::styled(truncate(&a.name, APP_NAME_MAX), theme.text()),
            ])
        })
        .collect()
}

fn text_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

/// `s` cut to `max` columns, the last one an ellipsis when anything was cut.
pub fn truncate(s: &str, max: usize) -> String {
    if text_width(s) <= max {
        return s.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > max.saturating_sub(1) {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}
