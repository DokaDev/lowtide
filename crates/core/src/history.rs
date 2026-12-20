//! The pressure readings of the last hours, for the graph.

use std::collections::VecDeque;

use crate::memory::{Level, Pressure};

/// A fixed number of the latest readings; a missed reading is kept as a gap.
#[derive(Clone, Debug)]
pub struct History {
    cap: usize,
    data: VecDeque<Option<Pressure>>,
}

impl History {
    /// Allocates all `cap` slots up front, so pushing never allocates.
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        Self { cap, data: VecDeque::with_capacity(cap) }
    }

    pub fn push(&mut self, reading: Option<Pressure>) {
        if self.data.len() == self.cap {
            self.data.pop_front();
        }
        self.data.push_back(reading);
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn last(&self) -> Option<Pressure> {
        self.data.back().copied().flatten()
    }

    /// Graph columns, newest first: each column folds `per_column` readings into the highest
    /// percent and the worst level among them, so a short spike survives zooming out. A column
    /// with no reading at all is `None`. At most `columns` are given.
    pub fn columns(&self, per_column: usize, columns: usize) -> impl Iterator<Item = Option<Pressure>> + '_ {
        let per_column = per_column.max(1);
        let mut newest_first = self.data.iter().rev();
        (0..columns).map_while(move |_| {
            let mut any = false;
            let mut folded: Option<Pressure> = None;
            for reading in newest_first.by_ref().take(per_column) {
                any = true;
                if let Some(p) = reading {
                    folded = Some(match folded {
                        None => *p,
                        Some(f) => Pressure { percent: f.percent.max(p.percent), level: f.level.max(p.level) },
                    });
                }
            }
            any.then_some(folded)
        })
    }

    /// The worst level in the last `n` readings.
    pub fn worst(&self, n: usize) -> Level {
        self.data.iter().rev().take(n).flatten().map(|p| p.level).max().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(percent: u8, level: Level) -> Option<Pressure> {
        Some(Pressure { percent, level })
    }

    #[test]
    fn keeps_only_the_latest() {
        let mut h = History::new(3);
        for i in 0..5 {
            h.push(p(i, Level::Normal));
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.last().map(|p| p.percent), Some(4));
        let cols: Vec<_> = h.columns(1, 10).map(|c| c.map(|p| p.percent)).collect();
        assert_eq!(cols, [Some(4), Some(3), Some(2)]);
    }

    #[test]
    fn columns_fold_to_the_peak_and_worst_level() {
        let mut h = History::new(10);
        h.push(p(10, Level::Normal));
        h.push(p(80, Level::Warning));
        h.push(p(30, Level::Normal));
        h.push(p(20, Level::Normal));
        // Newest first: [20, 30] then [80, 10].
        let cols: Vec<_> = h.columns(2, 5).collect();
        assert_eq!(cols, [p(30, Level::Normal), p(80, Level::Warning)]);
    }

    #[test]
    fn gaps_stay_gaps_unless_a_reading_shares_the_column() {
        let mut h = History::new(10);
        h.push(p(50, Level::Critical));
        h.push(None);
        h.push(None);
        assert_eq!(h.columns(1, 5).collect::<Vec<_>>(), [None, None, p(50, Level::Critical)]);
        assert_eq!(h.columns(2, 5).collect::<Vec<_>>(), [None, p(50, Level::Critical)]);
        assert_eq!(h.last(), None);
    }

    #[test]
    fn columns_stop_at_the_requested_count() {
        let mut h = History::new(100);
        for _ in 0..100 {
            h.push(p(1, Level::Normal));
        }
        assert_eq!(h.columns(3, 7).count(), 7);
        assert_eq!(h.columns(30, 7).count(), 4);
    }

    #[test]
    fn worst_looks_back_n_readings() {
        let mut h = History::new(10);
        h.push(p(90, Level::Critical));
        h.push(p(10, Level::Normal));
        assert_eq!(h.worst(1), Level::Normal);
        assert_eq!(h.worst(2), Level::Critical);
        assert_eq!(History::new(4).worst(3), Level::Unknown);
    }
}
