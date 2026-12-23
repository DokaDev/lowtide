//! Colours: Dracula, as in anemo, in true colour where the terminal says it has it and the
//! nearest xterm-256 colour elsewhere. Nothing paints a background, so the pane keeps the
//! terminal's own.

use lowtide_core::{Level, Small};
use ratatui::style::{Color, Modifier, Style};

type Rgb = (u8, u8, u8);

const FOREGROUND: Rgb = (248, 248, 242);
const COMMENT: Rgb = (98, 114, 164);
const CYAN: Rgb = (139, 233, 253);
const PURPLE: Rgb = (189, 147, 249);
const PINK: Rgb = (255, 121, 198);
/// Not of Dracula, whose cyan is taken by the labels.
const SKY: Rgb = (80, 170, 255);
const GREEN: Rgb = (80, 250, 123);
const YELLOW: Rgb = (241, 250, 140);
const RED: Rgb = (255, 85, 85);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    TrueColor,
    Ansi256,
}

impl Depth {
    /// True colour when `COLORTERM` says `truecolor` or `24bit`.
    pub fn from_env(colorterm: Option<&str>) -> Self {
        match colorterm {
            Some(v) if v.eq_ignore_ascii_case("truecolor") || v.eq_ignore_ascii_case("24bit") => Self::TrueColor,
            _ => Self::Ansi256,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    depth: Depth,
}

impl Theme {
    pub fn new(depth: Depth) -> Self {
        Self { depth }
    }

    fn color(&self, rgb: Rgb) -> Color {
        match self.depth {
            Depth::TrueColor => Color::Rgb(rgb.0, rgb.1, rgb.2),
            Depth::Ansi256 => Color::Indexed(to_xterm256(rgb)),
        }
    }

    /// The colour of a pressure level: green, yellow, red, and grey for a level lowtide does not know.
    pub fn level(&self, level: Level) -> Color {
        self.color(match level {
            Level::Normal => GREEN,
            Level::Warning => YELLOW,
            Level::Critical => RED,
            Level::Unknown => COMMENT,
        })
    }

    /// The CPU line and its figures.
    pub fn cpu(&self) -> Color {
        self.color(PURPLE)
    }

    /// The GPU line and its figure.
    pub fn gpu(&self) -> Color {
        self.color(PINK)
    }

    /// The line of the Neural Engine and its figure.
    pub fn ane(&self) -> Color {
        self.color(SKY)
    }

    /// Its figure is grey at rest.
    pub fn ane_figure(&self, tenths: Small) -> Style {
        if tenths.get() == 0 { self.dim() } else { Style::new().fg(self.ane()) }
    }

    pub fn text(&self) -> Style {
        Style::new().fg(self.color(FOREGROUND))
    }

    pub fn dim(&self) -> Style {
        Style::new().fg(self.color(COMMENT))
    }

    pub fn label(&self) -> Style {
        Style::new().fg(self.color(CYAN))
    }

    pub fn strong(&self, level: Level) -> Style {
        Style::new().fg(self.level(level)).add_modifier(Modifier::BOLD)
    }

    pub fn error(&self) -> Style {
        Style::new().fg(self.color(RED))
    }
}

/// The nearest of xterm's 256 colours: the 6×6×6 cube or the grey ramp, whichever is closer.
pub fn to_xterm256((r, g, b): Rgb) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |v: u8| -> usize {
        match v {
            0..48 => 0,
            48..115 => 1,
            _ => usize::from((v - 35) / 40),
        }
    };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = (LEVELS[ri], LEVELS[gi], LEVELS[bi]);
    let avg = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let grey_i = (avg.saturating_sub(3) / 10).min(23) as u8;
    let grey_v = 8 + 10 * grey_i;
    let dist = |(x, y, z): Rgb| {
        let d = |p: u8, q: u8| (i32::from(p) - i32::from(q)).pow(2);
        d(x, r) + d(y, g) + d(z, b)
    };
    if dist((grey_v, grey_v, grey_v)) < dist(cube) {
        232 + grey_i
    } else {
        16 + 36 * ri as u8 + 6 * gi as u8 + bi as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_reads_colorterm() {
        assert_eq!(Depth::from_env(Some("truecolor")), Depth::TrueColor);
        assert_eq!(Depth::from_env(Some("24BIT")), Depth::TrueColor);
        assert_eq!(Depth::from_env(Some("")), Depth::Ansi256);
        assert_eq!(Depth::from_env(None), Depth::Ansi256);
    }

    #[test]
    fn the_colours_of_the_lines_differ_at_every_depth() {
        for depth in [Depth::TrueColor, Depth::Ansi256] {
            let t = Theme::new(depth);
            let levels = [Level::Normal, Level::Warning, Level::Critical, Level::Unknown].map(|l| t.level(l));
            let all: Vec<_> = [t.cpu(), t.gpu(), t.ane(), t.color(CYAN)].into_iter().chain(levels).collect();
            assert!(all.iter().enumerate().all(|(i, c)| !all[..i].contains(c)), "{all:?}");
        }
    }

    #[test]
    fn xterm256_maps_pure_colours_and_greys() {
        assert_eq!(to_xterm256((255, 0, 0)), 196);
        assert_eq!(to_xterm256((0, 0, 0)), 16);
        assert_eq!(to_xterm256((128, 128, 128)), 244);
    }
}
