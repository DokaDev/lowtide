//! System-wide CPU use: the share of all cores busy since the last reading, and the load.

use std::io;

use crate::mac;

/// One CPU reading. Percentages are of all cores together, so 100 is every core busy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cpu {
    pub busy: u8,
    /// User time, nice included.
    pub user: u8,
    pub system: u8,
    /// Load averages over 1, 5 and 15 minutes.
    pub load: [f64; 3],
    pub cores: u32,
}

/// The busy, user and system percentages between two tick readings (user, system, idle, nice).
/// The counters are 32-bit and wrap, so differences wrap too. `None` when no time passed.
pub fn shares(before: [u32; 4], after: [u32; 4]) -> Option<(u8, u8, u8)> {
    let d = |i: usize| u64::from(after[i].wrapping_sub(before[i]));
    let (user, system, idle) = (d(0) + d(3), d(1), d(2));
    let total = user + system + idle;
    if total == 0 {
        return None;
    }
    let pct = |n: u64| ((n * 100 + total / 2) / total).min(100) as u8;
    Some((pct(user + system), pct(user), pct(system)))
}

/// Reads [`Cpu`] from the kernel. The first reading has nothing to compare with, so it is
/// `None`.
#[derive(Debug)]
pub struct CpuProbe {
    before: Option<[u32; 4]>,
    cores: u32,
}

impl CpuProbe {
    pub fn new() -> Self {
        let cores = mac::sysctl_i32(c"hw.logicalcpu").map_or(0, |n| n.max(0) as u32);
        Self { before: None, cores }
    }

    /// `None` the first time, and when no tick passed since the reading before (a short
    /// interval on an idle Mac); the next reading then covers both intervals.
    pub fn read(&mut self) -> io::Result<Option<Cpu>> {
        let after = mac::cpu_ticks()?;
        let Some(before) = self.before else {
            self.before = Some(after);
            return Ok(None);
        };
        let Some((busy, user, system)) = shares(before, after) else { return Ok(None) };
        self.before = Some(after);
        Ok(Some(Cpu { busy, user, system, load: mac::load_average().unwrap_or_default(), cores: self.cores }))
    }
}

impl Default for CpuProbe {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_of_the_ticks_between_readings() {
        // user 30, system 10, idle 50, nice 10 → busy 50 %, user 40 %, system 10 %.
        assert_eq!(shares([100, 100, 100, 100], [130, 110, 150, 110]), Some((50, 40, 10)));
        assert_eq!(shares([1, 2, 3, 4], [1, 2, 3, 4]), None);
    }

    #[test]
    fn wrapped_counters_still_give_the_difference() {
        assert_eq!(shares([u32::MAX - 9, 0, 0, 0], [10, 0, 20, 0]), Some((50, 50, 0)));
    }

    #[test]
    fn reads_this_mac() {
        let mut p = CpuProbe::new();
        assert_eq!(p.read().unwrap(), None);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let cpu = p.read().unwrap().expect("second reading");
        assert!(cpu.busy <= 100 && cpu.cores > 0);
    }
}
