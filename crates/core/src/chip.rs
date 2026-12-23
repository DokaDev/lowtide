//! What the parts of the chip other than its cores do: how busy the GPU is, and the power the
//! Neural Engine (ANE) draws. macOS has no figure for how busy the Neural Engine is.

use crate::history::Small;
use crate::mac;

/// One reading. A part that cannot be read is `None`, which is not the same as one at rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chip {
    /// Percent of the time the GPU was busy.
    pub gpu: Option<Small>,
    /// Tenths of a watt, 25.4 W at most.
    pub ane: Option<Small>,
}

/// Tenths of a watt that `nanojoules` over `nanoseconds` are.
fn tenths_of_watt(nanojoules: u64, nanoseconds: u64) -> Small {
    // The cast stops at 255.
    Small::new((nanojoules as f64 / nanoseconds as f64 * 10.0).round() as u8)
}

/// Reads [`Chip`]. Power is a difference of two readings, so the first has none.
#[derive(Debug)]
pub struct ChipProbe {
    gpus: mac::Gpus,
    ane: Option<mac::AneEnergy>,
    /// The time, not counting sleep, and the energy at the last reading.
    before: Option<(u64, u64)>,
}

impl ChipProbe {
    pub fn new() -> Self {
        Self { gpus: mac::Gpus::open(), ane: mac::AneEnergy::open(), before: None }
    }

    pub fn read(&mut self) -> Chip {
        let after = self.ane.as_ref().and_then(mac::AneEnergy::nanojoules).map(|energy| (mac::awake_ns(), energy));
        let ane = self.before.zip(after).and_then(|((t0, e0), (t1, e1))| {
            let passed = t1.checked_sub(t0).filter(|&t| t > 0)?;
            Some(tenths_of_watt(e1.checked_sub(e0)?, passed))
        });
        self.before = after;
        Chip { gpu: self.gpus.busy().map(Small::new), ane }
    }
}

impl Default for ChipProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_over_time_is_power() {
        let tenths = |nj, ns| tenths_of_watt(nj, ns).get();
        assert_eq!(tenths(1_300_000_000, 1_000_000_000), 13);
        assert_eq!(tenths(325_000_000, 250_000_000), 13);
        assert_eq!(tenths(0, 1_000_000_000), 0);
        assert_eq!(tenths(40_000_000, 1_000_000_000), 0);
        assert_eq!(tenths(90_000_000_000, 1_000_000_000), 254);
    }

    #[test]
    fn reads_this_mac_with_or_without_the_parts() {
        let mut p = ChipProbe::new();
        assert_eq!(p.read().ane, None);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(p.read().gpu.is_none_or(|g| g.get() <= 100));
    }
}
