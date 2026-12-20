//! The history as two lines drawn over each other in braille: memory pressure in the colour of
//! its level, CPU in purple. A braille cell holds 2×4 dots, so a pane of 3 rows still has 12
//! steps of height, and each column shows two readings.

use lowtide_core::Sample;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

use crate::app::App;
use crate::theme::Theme;

/// Braille dot bits by (column, row) within a cell, rows top to bottom.
const DOT: [[u8; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];

pub struct LineGraph<'a> {
    pub app: &'a App,
    pub theme: &'a Theme,
}

#[derive(Clone, Copy, Default)]
struct Cell {
    bits: u8,
    memory: Option<Color>,
    cpu: bool,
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
    fn set(&mut self, x: usize, y: usize, memory: Option<Color>) {
        let (cx, cy) = (x / 2, y / 4);
        if cx >= self.width || cy >= self.height {
            return;
        }
        let cell = &mut self.cells[cy * self.width + cx];
        cell.bits |= DOT[x % 2][y % 4];
        match memory {
            Some(colour) => {
                cell.memory.get_or_insert(colour);
            }
            None => cell.cpu = true,
        }
    }

    /// A percentage as a dot row: 0 on the bottom row, 100 on the top one.
    fn row_of(&self, percent: u8) -> usize {
        let top = self.dots_high() - 1;
        top - (usize::from(percent.min(100)) * top + 50) / 100
    }

    /// Draws one line through `points` (x, percent, colour), newest first, joining neighbours
    /// with a vertical run so the line has no holes; a missing value breaks it.
    fn line(&mut self, points: impl Iterator<Item = (usize, Option<u8>, Option<Color>)>) {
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
                        self.set(x, yy, colour);
                    }
                }
                _ => self.set(x, y, colour),
            }
            newer = Some(y);
        }
    }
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

        // CPU first: where the lines share a cell, the memory colour wins.
        canvas.line(samples.iter().enumerate().map(|(i, s)| (x_of(i), s.and_then(|s| s.cpu), None)));
        canvas.line(samples.iter().enumerate().map(|(i, s)| {
            let p = s.and_then(|s| s.pressure);
            (x_of(i), p.map(|p| p.percent), Some(self.theme.level(p.map(|p| p.level).unwrap_or_default())))
        }));

        let cpu_colour = self.theme.cpu();
        for (i, cell) in canvas.cells.iter().enumerate() {
            if cell.bits == 0 {
                continue;
            }
            let (x, y) = (area.x + (i % canvas.width) as u16, area.y + (i / canvas.width) as u16);
            let symbol = char::from_u32(0x2800 + u32::from(cell.bits)).unwrap_or(' ');
            let colour = cell.memory.unwrap_or(cpu_colour);
            if let Some(c) = buf.cell_mut((x, y)) {
                c.set_char(symbol).set_fg(colour);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        c.line([(1, Some(100), None), (0, Some(0), None)].into_iter());
        // x=1: row 0. x=0: rows 1..=3.
        assert_eq!(c.cells[0].bits, DOT[1][0] | DOT[0][1] | DOT[0][2] | DOT[0][3]);
        assert!(c.cells[0].cpu);
    }

    #[test]
    fn gaps_break_the_line() {
        let mut c = Canvas::new(2, 1);
        c.line([(3, Some(0), None), (2, None, None), (1, Some(100), None)].into_iter());
        assert_eq!(c.cells[1].bits, DOT[1][3]);
        assert_eq!(c.cells[0].bits, DOT[1][0]);
    }
}
