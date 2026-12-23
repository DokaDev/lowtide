//! The readings of the last hours, for the graph.

use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroU8;

use crate::cpu::TIERS;
use crate::memory::{Level, Pressure};

/// A figure from 0 to 254. One that may be missing (`Option<Small>`) still takes a single byte,
/// and a missing one is less than any other.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Small(NonZeroU8);

impl Small {
    /// Anything above 254 becomes 254.
    pub fn new(n: u8) -> Self {
        Self(NonZeroU8::MIN.saturating_add(n))
    }

    pub fn get(self) -> u8 {
        self.0.get() - 1
    }
}

impl fmt::Debug for Small {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

/// One reading of everything that has a history; any part may be missing, which is not the same as
/// 0. lowtide keeps many of them, so they are small.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub pressure: Option<Pressure>,
    /// Share of all cores busy, 0 to 100.
    pub cpu: Option<Small>,
    /// The same for each tier of cores, in the order of [`crate::Cpu::tiers`].
    pub tiers: [Option<Small>; TIERS],
    /// Percent of the time the GPU was busy.
    pub gpu: Option<Small>,
    /// Power of the Neural Engine in tenths of a watt.
    pub ane: Option<Small>,
}

const _: () = assert!(size_of::<Sample>() == 8);

impl Sample {
    /// Folds `other` in: the higher of each value and the worse level, so a short spike
    /// survives zooming out.
    fn fold(self, other: Sample) -> Sample {
        let pressure = match (self.pressure, other.pressure) {
            (Some(a), Some(b)) => Some(Pressure { percent: a.percent.max(b.percent), level: a.level.max(b.level) }),
            (a, b) => a.or(b),
        };
        Sample {
            pressure,
            cpu: self.cpu.max(other.cpu),
            tiers: std::array::from_fn(|i| self.tiers[i].max(other.tiers[i])),
            gpu: self.gpu.max(other.gpu),
            ane: self.ane.max(other.ane),
        }
    }
}

/// A fixed number of the latest readings; a missed reading is kept as a gap.
#[derive(Clone, Debug)]
pub struct History {
    cap: usize,
    data: VecDeque<Sample>,
}

impl History {
    /// Allocates all `cap` slots up front, so pushing never allocates.
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        Self { cap, data: VecDeque::with_capacity(cap) }
    }

    pub fn push(&mut self, reading: Sample) {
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

    pub fn last(&self) -> Option<Sample> {
        self.data.back().copied()
    }

    /// Graph columns, newest first: each column folds `per_column` readings into the highest
    /// values and the worst level among them. A column with no reading at all is `None`; one
    /// whose readings all failed is an empty [`Sample`]. At most `columns` are given.
    pub fn columns(&self, per_column: usize, columns: usize) -> impl Iterator<Item = Option<Sample>> + '_ {
        let per_column = per_column.max(1);
        let mut newest_first = self.data.iter().rev();
        (0..columns).map_while(move |_| newest_first.by_ref().take(per_column).copied().reduce(Sample::fold).map(Some))
    }

    /// The worst level in the last `n` readings.
    pub fn worst(&self, n: usize) -> Level {
        self.data.iter().rev().take(n).filter_map(|s| s.pressure).map(|p| p.level).max().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(percent: u8, level: Level) -> Sample {
        Sample { pressure: Some(Pressure { percent, level }), ..Sample::default() }
    }

    fn pct(c: Option<Sample>) -> Option<u8> {
        c.and_then(|s| s.pressure).map(|p| p.percent)
    }

    #[test]
    fn keeps_only_the_latest() {
        let mut h = History::new(3);
        for i in 0..5 {
            h.push(p(i, Level::Normal));
        }
        assert_eq!(h.len(), 3);
        assert_eq!(pct(h.last()), Some(4));
        let cols: Vec<_> = h.columns(1, 10).map(pct).collect();
        assert_eq!(cols, [Some(4), Some(3), Some(2)]);
    }

    #[test]
    fn columns_fold_to_the_peak_and_worst_level() {
        let mut h = History::new(10);
        h.push(Sample { cpu: Some(Small::new(90)), ..p(10, Level::Normal) });
        h.push(p(80, Level::Warning));
        h.push(Sample { cpu: Some(Small::new(5)), ..p(30, Level::Normal) });
        h.push(Sample { cpu: Some(Small::new(20)), ..p(20, Level::Normal) });
        let cols: Vec<_> = h.columns(2, 5).collect();
        assert_eq!(
            cols,
            [
                Some(Sample { cpu: Some(Small::new(20)), ..p(30, Level::Normal) }),
                Some(Sample { cpu: Some(Small::new(90)), ..p(80, Level::Warning) })
            ]
        );
    }

    #[test]
    fn a_missing_figure_is_not_a_zero() {
        assert_eq!([0, 1, 100, 254, 255].map(|n| Small::new(n).get()), [0, 1, 100, 254, 254]);
        assert_ne!(Some(Small::new(0)), None);
        let of = |n| Some(Small::new(n));
        let mut h = History::new(10);
        h.push(Sample { tiers: [of(9), of(70), None], gpu: of(40), ane: of(0), ..Sample::default() });
        h.push(Sample { tiers: [of(30), None, None], gpu: None, ane: of(13), ..Sample::default() });
        h.push(Sample { ane: of(0), ..Sample::default() });
        h.push(Sample::default());
        let cols: Vec<_> = h.columns(2, 5).flatten().collect();
        // Nothing but a rest and a gap: a rest. The peak of each figure on its own.
        assert_eq!(cols[0], Sample { ane: of(0), ..Sample::default() });
        assert_eq!(cols[1], Sample { tiers: [of(30), of(70), None], gpu: of(40), ane: of(13), ..Sample::default() });
    }

    #[test]
    fn failed_readings_stay_empty_unless_a_reading_shares_the_column() {
        let mut h = History::new(10);
        h.push(p(50, Level::Critical));
        h.push(Sample::default());
        h.push(Sample::default());
        assert_eq!(h.columns(1, 5).map(pct).collect::<Vec<_>>(), [None, None, Some(50)]);
        assert_eq!(h.columns(2, 5).map(pct).collect::<Vec<_>>(), [None, Some(50)]);
        assert_eq!(h.last(), Some(Sample::default()));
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
