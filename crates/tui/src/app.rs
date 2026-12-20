//! What the screen shows, and what keys do to it.

use std::time::Duration;

use lowtide_core::{AppUsage, History, Reading};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Readings folded into one graph column, per zoom step.
pub const ZOOMS: [usize; 4] = [1, 10, 60, 300];

/// Enough readings for the widest pane at the farthest zoom without growing.
const HISTORY_COLUMNS: usize = 240;

pub struct App {
    pub interval: Duration,
    pub history: History,
    pub reading: Option<Reading>,
    pub error: Option<String>,
    pub apps: Vec<AppUsage>,
    pub app_count: usize,
    pub zoom: usize,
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
            history: History::new(HISTORY_COLUMNS * ZOOMS[ZOOMS.len() - 1]),
            reading: None,
            error: None,
            apps: Vec::new(),
            app_count,
            zoom: 0,
        }
    }

    /// Takes a reading, or keeps the last one on screen and shows why it failed.
    pub fn record(&mut self, reading: std::io::Result<Reading>) {
        match reading {
            Ok(r) => {
                self.history.push(Some(r.pressure));
                self.reading = Some(r);
                self.error = None;
            }
            Err(e) => {
                self.history.push(None);
                self.error = Some(e.to_string());
            }
        }
    }

    /// Readings that were due while the Mac slept or the process was stopped, kept as gaps so
    /// the graph's time stays true.
    pub fn record_missed(&mut self, missed: usize) {
        for _ in 0..missed.min(self.history.capacity()) {
            self.history.push(None);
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
            _ => Action::None,
        }
    }
}
