//! The history as lines drawn over each other in braille: memory pressure in the colour of its
//! level, CPU in purple or the GPU in pink, and the power of the Neural Engine in sky blue while it
//! draws any. A braille cell holds 2×4 dots, so a pane of 3 rows still has 12
//! steps of height, and each column shows two readings.

use lowtide_core::{Sample, Small};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

use crate::app::{App, Second};
use crate::hover;
use crate::theme::Theme;

/// Braille dot bits by (column, row) within a cell, rows top to bottom.
const DOT: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];

/// The power at the top of the graph, in tenths of a watt.
const ANE_TOP: u16 = 80;

pub struct LineGraph<'a> {
    pub app: &'a App,
    pub theme: &'a Theme,
}

/// The lines, lowest first: a cell has one colour, and where lines share it the highest gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Layer {
    Second,
    Memory,
    Ane,
}

#[derive(Clone, Copy, Default)]
struct Cell {
    bits: u8,
    ink: Option<(Layer, Color)>,
}

struct Canvas {
    width: usize,
    height: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self { width, height, cells: vec![Cell::default(); width * height] }
    }

    fn dots_high(&self) -> usize {
        self.height * 4
    }

    /// Sets the dot at (`x`, `y`), y counted from the top, for one of the lines.
    fn set(&mut self, x: usize, y: usize, layer: Layer, colour: Color) {
        let (cx, cy) = (x / 2, y / 4);
        if cx >= self.width || cy >= self.height {
            return;
        }
        let cell = &mut self.cells[cy * self.width + cx];
        cell.bits |= DOT[x % 2][y % 4];
        // Within a line the newer reading, drawn first, keeps its colour.
        if cell.ink.is_none_or(|(there, _)| there < layer) {
            cell.ink = Some((layer, colour));
        }
    }

    /// A percentage as a dot row: 0 on the bottom row, 100 on the top one.
    fn row_of(&self, percent: u8) -> usize {
        let top = self.dots_high() - 1;
        top - (usize::from(percent.min(100)) * top + 50) / 100
    }

    /// Draws one line through `points` (x, percent, colour), newest first, joining neighbours
    /// with a vertical run so the line has no holes; a missing value breaks it.
    fn line(&mut self, layer: Layer, points: impl Iterator<Item = (usize, Option<u8>, Color)>) {
        let mut newer: Option<usize> = None;
        for (x, value, colour) in points {
            let Some(value) = value else {
                newer = None;
                continue;
            };
            let y = self.row_of(value);
            match newer {
                // Run from this point up or down to just short of the newer one's row.
                Some(ny) if ny != y => {
                    let (from, to) = if ny > y { (y, ny - 1) } else { (ny + 1, y) };
                    for yy in from..=to {
                        self.set(x, yy, layer, colour);
                    }
                }
                _ => self.set(x, y, layer, colour),
            }
            newer = Some(y);
        }
    }
}

/// The height of the Neural Engine's line in percent. At rest there is none, so that a Mac that
/// does not use it shows two lines.
fn ane_height(tenths: Small) -> Option<u8> {
    let tenths = u16::from(tenths.get());
    (tenths > 0).then(|| (tenths.min(ANE_TOP) * 100 / ANE_TOP) as u8)
}

impl Widget for LineGraph<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let mut canvas = Canvas::new(usize::from(area.width), usize::from(area.height));
        let dots_wide = canvas.width * 2;
        let samples: Vec<Option<Sample>> = self.app.history.columns(self.app.per_column(), dots_wide).collect();
        let x_of = |i: usize| dots_wide - 1 - i;

        let second = |s: Sample| match self.app.second {
            Second::Cpu => s.cpu,
            Second::Gpu => s.gpu,
        };
        let second_colour = match self.app.second {
            Second::Cpu => self.theme.cpu(),
            Second::Gpu => self.theme.gpu(),
        };
        let points = || samples.iter().enumerate().map(|(i, s)| (x_of(i), s.unwrap_or_default()));
        canvas.line(Layer::Second, points().map(|(x, s)| (x, second(s).map(Small::get), second_colour)));
        canvas.line(
            Layer::Memory,
            points().map(|(x, s)| {
                let level = s.pressure.map(|p| p.level).unwrap_or_default();
                (x, s.pressure.map(|p| p.percent), self.theme.level(level))
            }),
        );
        canvas.line(Layer::Ane, points().map(|(x, s)| (x, s.ane.and_then(ane_height), self.theme.ane())));

        for (i, cell) in canvas.cells.iter().enumerate() {
            let Some((_, colour)) = cell.ink else { continue };
            let (x, y) = (area.x + (i % canvas.width) as u16, area.y + (i / canvas.width) as u16);
            let symbol = char::from_u32(0x2800 + u32::from(cell.bits)).unwrap_or(' ');
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(symbol).set_fg(colour);
            }
        }
        hover::render(self.app, self.theme, area, buf);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INK: Color = Color::Red;

    #[test]
    fn the_highest_line_gives_a_shared_cell_its_colour() {
        for order in [[Layer::Ane, Layer::Second, Layer::Memory], [Layer::Memory, Layer::Ane, Layer::Second]] {
            let mut c = Canvas::new(1, 1);
            for layer in order {
                c.line(layer, [(0, Some(50), if layer == Layer::Ane { INK } else { Color::Blue })].into_iter());
            }
            assert_eq!(c.cells[0].ink, Some((Layer::Ane, INK)));
        }
        let mut c = Canvas::new(1, 1);
        c.line(Layer::Memory, [(1, Some(50), INK), (0, Some(50), Color::Blue)].into_iter());
        assert_eq!(c.cells[0].ink, Some((Layer::Memory, INK)));
    }

    #[test]
    fn the_neural_engine_is_drawn_up_to_eight_watts_and_not_at_rest() {
        let height = |tenths| ane_height(Small::new(tenths));
        assert_eq!([0, 1, 40, 80, 81, 254].map(height), [None, Some(1), Some(50), Some(100), Some(100), Some(100)]);
    }

    #[test]
    fn rows_span_the_height() {
        let c = Canvas::new(4, 3);
        assert_eq!(c.row_of(0), 11);
        assert_eq!(c.row_of(100), 0);
        assert_eq!(c.row_of(50), 5);
        assert_eq!(c.row_of(255), 0);
    }

    #[test]
    fn a_step_is_joined_without_doubling_the_newer_dot() {
        let mut c = Canvas::new(1, 1);
        // Newest at x=1 is 100 % (row 0); the older at x=0 is 0 % (row 3).
        c.line(Layer::Memory, [(1, Some(100), INK), (0, Some(0), INK)].into_iter());
        // x=1: row 0. x=0: rows 1..=3.
        assert_eq!(c.cells[0].bits, DOT[1][0] | DOT[0][1] | DOT[0][2] | DOT[0][3]);
        assert_eq!(c.cells[0].ink, Some((Layer::Memory, INK)));
    }

    #[test]
    fn gaps_break_the_line() {
        let mut c = Canvas::new(2, 1);
        c.line(Layer::Second, [(3, Some(0), INK), (2, None, INK), (1, Some(100), INK)].into_iter());
        assert_eq!(c.cells[1].bits, DOT[1][3]);
        assert_eq!(c.cells[0].bits, DOT[1][0]);
    }
}
