//! The screen, from left to right: the busiest apps, the figures of the CPU, the GPU and the
//! Neural Engine, the graph, the memory figures, the apps holding the most memory. Built for a pane 1 to 7 rows
//! high; every row added shows more. When the pane narrows the busiest apps go first, then the
//! memory apps, the CPU figures and the graph; the memory figures stay to the last.

use lowtide_core::{AppUsage, Chip, Cpu, Small, Tier};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthChar;

use crate::app::{App, Second};
use crate::format;
use crate::graph::LineGraph;
use crate::theme::Theme;

/// The graph is not worth drawing narrower than this.
const GRAPH_MIN: u16 = 10;
/// Between the columns.
const SEPARATOR: &str = " │ ";
const SEPARATOR_WIDTH: u16 = 3;
/// App names longer than this are cut with an ellipsis.
const APP_NAME_MAX: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    CpuApps,
    CpuStats,
    Graph,
    MemStats,
    MemApps,
}

/// Gives back where the graph is, empty when it is not shown.
pub fn render(frame: &mut Frame, app: &App, theme: &Theme) -> Rect {
    let area = frame.area();
    let mut graph = Rect::default();
    if area.is_empty() {
        return graph;
    }
    let rows = usize::from(area.height);
    let shown = app.app_count.min(rows);
    let mem_stats = stats_lines(app, theme, area.height);
    let cpu_stats = cpu_lines(app, theme, area.height);
    let mem_apps = app_lines(&app.apps[..app.apps.len().min(shown)], theme, AppFigure::Memory);
    let cpu_apps = app_lines(&app.cpu_apps[..app.cpu_apps.len().min(shown)], theme, AppFigure::Cpu);

    let width = |part: Part| match part {
        Part::CpuApps | Part::MemApps => APPS_WIDTH,
        Part::CpuStats => width_of(&cpu_stats),
        Part::Graph => GRAPH_MIN,
        Part::MemStats => width_of(&mem_stats),
    };
    // Apps columns hold their place while the first sweep is still to come, so the graph does
    // not jump when they arrive.
    let mut parts = vec![Part::CpuApps, Part::CpuStats, Part::Graph, Part::MemStats, Part::MemApps];
    if app.app_count == 0 {
        parts.retain(|p| !matches!(p, Part::CpuApps | Part::MemApps));
    }
    let needed = |parts: &[Part]| -> u16 {
        parts.iter().map(|&p| width(p)).sum::<u16>() + SEPARATOR_WIDTH * (parts.len() as u16).saturating_sub(1)
    };
    for drop in [Part::CpuApps, Part::MemApps, Part::CpuStats, Part::Graph] {
        if needed(&parts) <= area.width {
            break;
        }
        parts.retain(|&p| p != drop);
    }

    let mut constraints = Vec::new();
    for (i, &part) in parts.iter().enumerate() {
        if i > 0 {
            constraints.push(Constraint::Length(SEPARATOR_WIDTH));
        }
        constraints.push(if part == Part::Graph {
            Constraint::Min(GRAPH_MIN)
        } else {
            Constraint::Length(width(part))
        });
    }
    let cells = Layout::horizontal(constraints).split(area);
    for (i, &part) in parts.iter().enumerate() {
        let cell = cells[i * 2];
        if i > 0 {
            frame.render_widget(separator(theme, area.height), cells[i * 2 - 1]);
        }
        match part {
            Part::CpuApps => frame.render_widget(Paragraph::new(cpu_apps.clone()), cell),
            Part::CpuStats => frame.render_widget(Paragraph::new(cpu_stats.clone()), cell),
            Part::Graph => {
                graph = cell;
                frame.render_widget(LineGraph { app, theme }, cell);
            }
            Part::MemStats => frame.render_widget(Paragraph::new(mem_stats.clone()), cell),
            Part::MemApps => frame.render_widget(Paragraph::new(mem_apps.clone()), cell),
        }
    }
    graph
}

fn width_of(lines: &[Line<'_>]) -> u16 {
    lines.iter().map(Line::width).max().unwrap_or(0).try_into().unwrap_or(u16::MAX)
}

/// The figures of the CPU, the GPU and the Neural Engine, padded like the memory ones so the
/// columns stay put.
pub fn cpu_lines<'a>(app: &App, theme: &Theme, height: u16) -> Vec<Line<'a>> {
    let Some(cpu) = app.cpu else {
        // As wide as the lines to come, so the graph does not move when they arrive. The power of
        // the Neural Engine comes with them, so nothing says yet whether there is one.
        let tier = |label| Some(Tier { label, busy: 0 });
        let cpu = Cpu { tiers: [tier('P'), tier('E'), None], ..Cpu::default() };
        let chip = Chip { gpu: app.chip.gpu, ane: Some(Small::new(0)) };
        let width = usize::from(width_of(&cpu_figure_lines(&cpu, chip, app.second, theme, height)));
        let waiting = Line::from(vec![
            Span::styled("cpu ", Style::new().fg(theme.cpu())),
            Span::styled(format!("{:<w$}", "   …", w = width.saturating_sub(4)), theme.dim()),
        ]);
        return vec![waiting];
    };
    cpu_figure_lines(&cpu, app.chip, app.second, theme, height)
}

/// As many as the height allows, most telling first. What this Mac does not say has no line, and
/// the next one moves up.
fn cpu_figure_lines<'a>(cpu: &Cpu, chip: Chip, second: Second, theme: &Theme, height: u16) -> Vec<Line<'a>> {
    let label = Style::new().fg(theme.cpu());
    // The figure of the line in the graph is bold.
    let drawn = |style: Style, of: Second| if second == of { style.add_modifier(Modifier::BOLD) } else { style };
    let busy = Line::from(vec![
        Span::styled("cpu ", label),
        Span::styled(format!("{:>3}%", cpu.busy), drawn(label, Second::Cpu)),
    ]);
    let tiers = join(cpu.tiers.iter().flatten().map(|t| {
        vec![Span::styled(format!("{} ", t.label), label), Span::styled(format!("{:>3}", t.busy), theme.text())]
    }));
    let gpu = chip.gpu.map(|percent| {
        let label = Style::new().fg(theme.gpu());
        vec![Span::styled("gpu ", label), Span::styled(format!("{:>3}%", percent.get()), drawn(label, Second::Gpu))]
    });
    let ane = chip.ane.map(|n| vec![Span::styled(format!("ane {:>5}", watts(n)), theme.ane_figure(n))]);
    let load1 =
        Line::from(vec![Span::styled("load ", label), Span::styled(format!("{:>5.1}", cpu.load[0]), theme.text())]);
    let load = Line::from(vec![
        Span::styled("load ", label),
        Span::styled(format!("{:>5.1} {:>5.1} {:>5.1}", cpu.load[0], cpu.load[1], cpu.load[2]), theme.text()),
    ]);
    let split = Line::from(vec![
        Span::styled("usr ", label),
        Span::styled(format!("{:>3}", cpu.user), theme.text()),
        Span::styled(" sys ", label),
        Span::styled(format!("{:>3}", cpu.system), theme.text()),
    ]);
    let cores =
        Line::from(vec![Span::styled("cores ", label), Span::styled(format!("{:>4}", cpu.cores), theme.text())]);

    // One or two rows have no room for the GPU, but its figure goes with its line.
    let gpu_drawn = second == Second::Gpu && gpu.is_some();
    let mut lines = match height {
        0 | 1 if gpu_drawn => vec![join(gpu)],
        2 if gpu_drawn => vec![busy, join(gpu.into_iter().chain(ane))],
        h => vec![busy, tiers, join(gpu.into_iter().chain(ane)), if h <= 3 { load1 } else { load }, split, cores],
    };
    lines.retain(|line| line.width() > 0);
    lines.truncate(usize::from(height.max(1)));
    lines
}

/// Tenths of a watt as `1.3W`, and `0W` at rest.
pub fn watts(tenths: Small) -> String {
    match tenths.get() {
        0 => "0W".to_owned(),
        n => format!("{}.{}W", n / 10, n % 10),
    }
}

/// The figures of one line, a space between them.
pub fn join<'a>(figures: impl IntoIterator<Item = Vec<Span<'a>>>) -> Line<'a> {
    let mut spans = Vec::new();
    for figure in figures {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.extend(figure);
    }
    Line::from(spans)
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
    // Each column of the graph holds two readings side by side (braille is two dots wide).
    let secs = app.interval.as_secs_f64() * app.per_column() as f64 * 2.0;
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AppFigure {
    Memory,
    Cpu,
}

/// One line per app: its figure right-aligned, then its name.
pub fn app_lines<'a>(apps: &[AppUsage], theme: &Theme, figure: AppFigure) -> Vec<Line<'a>> {
    let style = match figure {
        AppFigure::Memory => theme.label(),
        AppFigure::Cpu => Style::new().fg(theme.cpu()),
    };
    apps.iter()
        .map(|a| {
            let value = match figure {
                AppFigure::Memory => format!("{:>5} ", format::bytes(a.bytes)),
                AppFigure::Cpu => format!("{:>4}% ", a.cpu.min(9999)),
            };
            Line::from(vec![Span::styled(value, style), Span::styled(truncate(&a.name, APP_NAME_MAX), theme.text())])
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
