//! What the screen shows, and what keys do to it.

use std::time::Duration;

use lowtide_core::{AppUsage, Chip, Cpu, History, Ranking, Reading, Sample, Small};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Readings folded into one braille dot column of the graph, per zoom step; a character
/// column holds two.
pub const ZOOMS: [usize; 4] = [1, 10, 60, 300];

/// Enough readings for a graph 240 characters (480 dots) wide at the farthest zoom, allocated
/// once.
const HISTORY_DOTS: usize = 480;

/// What the second line of the graph is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Second {
    Cpu,
    Gpu,
}

pub struct App {
    pub interval: Duration,
    pub history: History,
    pub reading: Option<Reading>,
    pub error: Option<String>,
    pub cpu: Option<Cpu>,
    pub chip: Chip,
    /// Apps by memory, and by CPU.
    pub apps: Vec<AppUsage>,
    pub cpu_apps: Vec<AppUsage>,
    pub app_count: usize,
    pub zoom: usize,
    pub second: Second,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Redraw,
    Quit,
}

impl App {
    pub fn new(interval: Duration, app_count: usize) -> Self {
        Self {
            interval,
            history: History::new(HISTORY_DOTS * ZOOMS[ZOOMS.len() - 1]),
            reading: None,
            error: None,
            cpu: None,
            chip: Chip::default(),
            apps: Vec::new(),
            cpu_apps: Vec::new(),
            app_count,
            zoom: 0,
            second: Second::Cpu,
        }
    }

    /// Takes a reading, or keeps the last one on screen and shows why it failed. A CPU reading
    /// that is not there yet (the first) or failed leaves a gap in its line only, and so does a part
    /// of the chip that cannot be read.
    pub fn record(&mut self, reading: std::io::Result<Reading>, cpu: std::io::Result<Option<Cpu>>, chip: Chip) {
        // No tick since the last reading: the figure stands, and the line carries on from it. A
        // failed reading clears both.
        match cpu {
            Ok(Some(c)) => self.cpu = Some(c),
            Ok(None) => {}
            Err(_) => self.cpu = None,
        }
        self.chip = chip;
        self.history.push(Sample {
            pressure: reading.as_ref().ok().map(|r| r.pressure),
            cpu: self.cpu.map(|c| Small::new(c.busy)),
            tiers: self.cpu.map(|c| c.tiers.map(|t| t.map(|t| Small::new(t.busy)))).unwrap_or_default(),
            gpu: chip.gpu,
            ane: chip.ane,
        });
        match reading {
            Ok(r) => {
                self.reading = Some(r);
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub fn rank(&mut self, ranking: Ranking) {
        self.apps = ranking.memory;
        self.cpu_apps = ranking.cpu;
    }

    /// Readings that were due while the Mac slept or the process was stopped, kept as gaps so
    /// the graph's time stays true.
    pub fn record_missed(&mut self, missed: usize) {
        for _ in 0..missed.min(self.history.capacity()) {
            self.history.push(Sample::default());
        }
    }

    pub fn per_column(&self) -> usize {
        ZOOMS[self.zoom]
    }

    pub fn key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => Action::Quit,
            KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => Action::Quit,
            KeyCode::Char('z') => {
                self.zoom = (self.zoom + 1) % ZOOMS.len();
                Action::Redraw
            }
            KeyCode::Char('Z') => {
                self.zoom = (self.zoom + ZOOMS.len() - 1) % ZOOMS.len();
                Action::Redraw
            }
            KeyCode::Char('g') => {
                self.second = match self.second {
                    // There would be no line to show.
                    Second::Cpu if self.chip.gpu.is_none() => return Action::None,
                    Second::Cpu => Second::Gpu,
                    Second::Gpu => Second::Cpu,
                };
                Action::Redraw
            }
            _ => Action::None,
        }
    }
}
