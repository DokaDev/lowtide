//! System-wide memory: the pressure the kernel reports, and the figures of Activity Monitor's
//! Memory tab (used, compressed, cached, swap).

use std::io;

use crate::mac;

/// The kernel's memory pressure level (`kern.memorystatus_vm_pressure_level`), the colour of
/// Activity Monitor's pressure graph. Ordered from calm to worst.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// A value lowtide does not know: drawn neutral rather than guessed.
    #[default]
    Unknown,
    Normal,
    Warning,
    Critical,
}

impl Level {
    /// Maps the kernel's code: 1 normal, 2 warning, 4 critical.
    pub fn from_code(code: i32) -> Self {
        match code {
            1 => Self::Normal,
            2 => Self::Warning,
            4 => Self::Critical,
            _ => Self::Unknown,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Normal => "normal",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }
}

/// One pressure reading: how full memory is, and the level the kernel judges it at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pressure {
    /// `100 - kern.memorystatus_level`, the kernel's own "free %" turned around: 0 is idle, 100
    /// is out of memory. The graph plots it.
    pub percent: u8,
    pub level: Level,
}

impl Pressure {
    /// From the raw sysctls: `memorystatus_level` (percent free) and the level code.
    pub fn from_raw(free_percent: i32, level_code: i32) -> Self {
        let free = free_percent.clamp(0, 100);
        Self { percent: (100 - free) as u8, level: Level::from_code(level_code) }
    }
}

/// Page counts from the kernel's VM statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pages {
    /// Anonymous memory (`internal_page_count`).
    pub internal: u64,
    pub purgeable: u64,
    pub wired: u64,
    /// Pages the compressor occupies (not the larger amount it stores).
    pub compressor: u64,
    /// File-backed memory (`external_page_count`).
    pub external: u64,
}

/// The figures of Activity Monitor's Memory tab, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Physical memory (`hw.memsize`).
    pub total: u64,
    /// App Memory: anonymous memory less what may be purged.
    pub app: u64,
    pub wired: u64,
    pub compressed: u64,
    /// Cached Files: file-backed and purgeable memory, which the system takes back first.
    pub cached: u64,
    pub swap_used: u64,
    /// The swap files allocated now; it grows and shrinks, so it is no fixed capacity.
    pub swap_total: u64,
}

impl Memory {
    /// From page counts, using the formulas of Activity Monitor (and Stats, iStat, btop). The
    /// counters are not read atomically, so differences saturate rather than wrap.
    pub fn from_pages(pages: Pages, page_size: u64, total: u64, swap_used: u64, swap_total: u64) -> Self {
        Self {
            total,
            app: pages.internal.saturating_sub(pages.purgeable).saturating_mul(page_size),
            wired: pages.wired.saturating_mul(page_size),
            compressed: pages.compressor.saturating_mul(page_size),
            cached: pages.external.saturating_add(pages.purgeable).saturating_mul(page_size),
            swap_used,
            swap_total,
        }
    }

    /// Memory Used: app + wired + compressed.
    pub fn used(&self) -> u64 {
        self.app.saturating_add(self.wired).saturating_add(self.compressed)
    }
}

/// Everything system-wide that one tick reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub pressure: Pressure,
    pub memory: Memory,
}

/// Reads [`Reading`]s from the kernel. About 4 µs a read, and nothing allocated.
#[derive(Debug)]
pub struct SystemProbe {
    page_size: u64,
    total: u64,
}

impl SystemProbe {
    pub fn new() -> io::Result<Self> {
        // The kernel's page size, which the VM counts are in. `hw.pagesize` would give 4 KiB to an
        // x86_64 build under Rosetta while the counts stay in 16 KiB pages; `vm.pagesize` does not.
        let page_size = mac::sysctl_uint(c"vm.pagesize")?.max(1);
        let total = mac::sysctl_u64(c"hw.memsize")?;
        Ok(Self { page_size, total })
    }

    pub fn read(&self) -> io::Result<Reading> {
        let free = mac::sysctl_i32(c"kern.memorystatus_level")?;
        let code = mac::sysctl_i32(c"kern.memorystatus_vm_pressure_level")?;
        let raw = mac::vm_pages()?;
        let (swap_used, swap_total) = mac::swap_usage()?;
        let pages = Pages {
            internal: raw.internal.into(),
            purgeable: raw.purgeable.into(),
            wired: raw.wired.into(),
            compressor: raw.compressor.into(),
            external: raw.external.into(),
        };
        Ok(Reading {
            pressure: Pressure::from_raw(free, code),
            memory: Memory::from_pages(pages, self.page_size, self.total, swap_used, swap_total),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_map_the_kernel_codes_and_order_by_severity() {
        assert_eq!(Level::from_code(1), Level::Normal);
        assert_eq!(Level::from_code(2), Level::Warning);
        assert_eq!(Level::from_code(4), Level::Critical);
        assert_eq!(Level::from_code(8), Level::Unknown);
        assert_eq!(Level::from_code(0), Level::Unknown);
        assert!(Level::Unknown < Level::Normal && Level::Normal < Level::Warning && Level::Warning < Level::Critical);
    }

    #[test]
    fn pressure_turns_free_percent_around_and_clamps() {
        assert_eq!(Pressure::from_raw(38, 2), Pressure { percent: 62, level: Level::Warning });
        assert_eq!(Pressure::from_raw(100, 1).percent, 0);
        assert_eq!(Pressure::from_raw(-5, 4).percent, 100);
        assert_eq!(Pressure::from_raw(250, 1).percent, 0);
    }

    #[test]
    fn memory_follows_activity_monitor_formulas() {
        let pages = Pages { internal: 300, purgeable: 20, wired: 100, compressor: 50, external: 80 };
        let m = Memory::from_pages(pages, 16384, 18 << 30, 7, 8);
        assert_eq!(m.app, 280 * 16384);
        assert_eq!(m.wired, 100 * 16384);
        assert_eq!(m.compressed, 50 * 16384);
        assert_eq!(m.cached, 100 * 16384);
        assert_eq!(m.used(), 430 * 16384);
        assert_eq!((m.swap_used, m.swap_total, m.total), (7, 8, 18 << 30));
    }

    #[test]
    fn purgeable_above_internal_saturates_instead_of_wrapping() {
        let pages = Pages { internal: 5, purgeable: 9, ..Pages::default() };
        assert_eq!(Memory::from_pages(pages, 16384, 0, 0, 0).app, 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_this_mac() {
        let probe = SystemProbe::new().expect("probe");
        let r = probe.read().expect("read");
        assert!(r.memory.total > 0);
        assert!(r.pressure.percent <= 100);
        assert!(r.memory.used() > 0);
        assert_ne!(r.pressure.level, Level::Unknown);
    }
}
