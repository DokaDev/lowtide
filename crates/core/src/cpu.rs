//! CPU use: the share of all cores busy since the last reading, the same for each tier of cores
//! (performance, efficiency), and the load.

use std::io;

use crate::mac;

/// The most tiers of cores a Mac has: super, performance and efficiency.
pub const TIERS: usize = 3;

/// One CPU reading. Percentages are of all cores together, so 100 is every core busy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cpu {
    pub busy: u8,
    /// User time, nice included.
    pub user: u8,
    pub system: u8,
    /// Fastest first, and all `None` where the cores are of one kind or their kinds are not known.
    pub tiers: [Option<Tier>; TIERS],
    /// Load averages over 1, 5 and 15 minutes.
    pub load: [f64; 3],
    pub cores: u32,
}

/// The cores of one kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tier {
    /// `S`, `P` or `E`, for what macOS calls them: super, performance, efficiency.
    pub label: char,
    /// Percent of all cores of this kind together.
    pub busy: u8,
}

/// The ticks (user, system, idle, nice) of one core between two readings. The counters are 32-bit
/// and wrap, so differences wrap too; one that went back a little counts as no time.
fn passed(before: [u32; 4], after: [u32; 4]) -> [u64; 4] {
    std::array::from_fn(|i| u64::try_from(after[i].wrapping_sub(before[i]).cast_signed()).unwrap_or(0))
}

/// The busy, user and system percentages of the ticks of some cores. `None` when no time passed.
fn shares(cores: impl Iterator<Item = [u64; 4]>) -> Option<(u8, u8, u8)> {
    let sum = cores.fold([0; 4], |sum: [u64; 4], core| std::array::from_fn(|i| sum[i] + core[i]));
    let (user, system, idle) = (sum[0] + sum[3], sum[1], sum[2]);
    let total = user + system + idle;
    if total == 0 {
        return None;
    }
    let pct = |n: u64| ((n * 100 + total / 2) / total).min(100) as u8;
    Some((pct(user + system), pct(user), pct(system)))
}

/// Which tier each core is of, and what the tiers are called.
#[derive(Debug, PartialEq, Eq)]
struct Tiers {
    labels: Vec<char>,
    /// By the number of the core, an index into `labels`.
    of: Vec<usize>,
}

impl Tiers {
    /// Puts together what two places say, `None` unless they agree on every core. `cores` are the
    /// number and the cluster type of each core, from the device tree. `levels` are the name and
    /// the number of cores of each performance level, fastest first, from sysctl.
    fn new(cores: &[(usize, String)], levels: &[(String, usize)]) -> Option<Self> {
        if !(2..=TIERS).contains(&levels.len()) {
            return None;
        }
        // The fastest cluster is a P whatever its cores are called; on a chip with super cores the
        // performance ones are an M.
        let mut types: Vec<&str> = ["P", "M", "E"].into();
        types.retain(|t| cores.iter().any(|(_, of)| of == t));
        if types.len() != levels.len() {
            return None;
        }
        let mut tiers = Self { labels: Vec::new(), of: vec![usize::MAX; cores.len()] };
        for (tier, (cluster, (name, count))) in types.iter().zip(levels).enumerate() {
            let label = match (name.as_str(), *cluster) {
                ("Super", "P") => 'S',
                ("Performance", "P" | "M") => 'P',
                ("Efficiency", "E") => 'E',
                _ => return None,
            };
            if tiers.labels.contains(&label) {
                return None;
            }
            tiers.labels.push(label);
            let mut own = 0;
            for (core, _) in cores.iter().filter(|(_, of)| of == cluster) {
                *tiers.of.get_mut(*core)? = tier;
                own += 1;
            }
            if own != *count {
                return None;
            }
        }
        // A type of cluster not known here, or a number given twice, leaves a core without a tier.
        (!tiers.of.contains(&usize::MAX)).then_some(tiers)
    }

    fn of_this_mac() -> Option<Self> {
        let levels = usize::try_from(mac::sysctl_i32(c"hw.nperflevels").ok()?).ok()?;
        let names = [
            (c"hw.perflevel0.name", c"hw.perflevel0.logicalcpu"),
            (c"hw.perflevel1.name", c"hw.perflevel1.logicalcpu"),
            (c"hw.perflevel2.name", c"hw.perflevel2.logicalcpu"),
        ];
        let level =
            |(name, count)| Some((mac::sysctl_string(name).ok()?, usize::try_from(mac::sysctl_i32(count).ok()?).ok()?));
        let levels: Vec<_> = names.get(..levels)?.iter().copied().map(level).collect::<Option<_>>()?;
        Self::new(&mac::core_types(), &levels)
    }
}

/// Reads [`Cpu`] from the kernel. The first reading has nothing to compare with, so it is
/// `None`.
#[derive(Debug)]
pub struct CpuProbe {
    /// The ticks of each core at the last reading, empty before the first, and at this one.
    before: Vec<[u32; 4]>,
    after: Vec<[u32; 4]>,
    tiers: Option<Tiers>,
    cores: u32,
}

impl CpuProbe {
    pub fn new() -> Self {
        let cores = mac::sysctl_i32(c"hw.logicalcpu").map_or(0, |n| n.max(0) as u32);
        Self { before: Vec::new(), after: Vec::new(), tiers: Tiers::of_this_mac(), cores }
    }

    /// `None` the first time, and when no tick passed since the reading before (a short
    /// interval on an idle Mac); the next reading then covers both intervals.
    pub fn read(&mut self) -> io::Result<Option<Cpu>> {
        mac::core_ticks(&mut self.after)?;
        if self.before.len() != self.after.len() {
            std::mem::swap(&mut self.before, &mut self.after);
            return Ok(None);
        }
        let cores = || self.before.iter().zip(&self.after).map(|(&before, &after)| passed(before, after));
        let Some((busy, user, system)) = shares(cores()) else { return Ok(None) };
        let mut tiers = [None; TIERS];
        if let Some(known) = self.tiers.as_ref().filter(|t| t.of.len() == self.after.len()) {
            for (i, (tier, &label)) in tiers.iter_mut().zip(&known.labels).enumerate() {
                let own = cores().zip(&known.of).filter(|&(_, &of)| of == i).map(|(ticks, _)| ticks);
                *tier = shares(own).map(|(busy, ..)| Tier { label, busy });
            }
        }
        std::mem::swap(&mut self.before, &mut self.after);
        Ok(Some(Cpu { busy, user, system, tiers, load: mac::load_average().unwrap_or_default(), cores: self.cores }))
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

    fn between(before: [u32; 4], after: [u32; 4]) -> Option<(u8, u8, u8)> {
        shares([passed(before, after)].into_iter())
    }

    #[test]
    fn shares_of_the_ticks_between_readings() {
        // user 30, system 10, idle 50, nice 10 → busy 50 %, user 40 %, system 10 %.
        assert_eq!(between([100, 100, 100, 100], [130, 110, 150, 110]), Some((50, 40, 10)));
        assert_eq!(between([1, 2, 3, 4], [1, 2, 3, 4]), None);
        // One core busy, three at rest.
        let cores = [[100, 0, 0, 0], [0, 0, 100, 0], [0, 0, 100, 0], [0, 0, 100, 0]];
        assert_eq!(shares(cores.into_iter()), Some((25, 25, 0)));
    }

    #[test]
    fn wrapped_counters_still_give_the_difference() {
        assert_eq!(between([u32::MAX - 9, 0, 0, 0], [10, 0, 20, 0]), Some((50, 50, 0)));
        assert_eq!(between([10, 0, 50, 0], [20, 0, 49, 0]), Some((100, 100, 0)));
    }

    /// Cores in the order of `types`, one letter each.
    fn cores(types: &str) -> Vec<(usize, String)> {
        types.chars().map(String::from).enumerate().collect()
    }

    fn tiers(types: &str, levels: &[(&str, usize)]) -> Option<(String, Vec<usize>)> {
        let levels: Vec<_> = levels.iter().map(|&(name, count)| (name.to_owned(), count)).collect();
        Tiers::new(&cores(types), &levels).map(|t| (t.labels.iter().collect(), t.of))
    }

    #[test]
    fn cores_go_with_their_tier() {
        let two = tiers("EEEEPPPP", &[("Performance", 4), ("Efficiency", 4)]);
        assert_eq!(two, Some(("PE".into(), vec![1, 1, 1, 1, 0, 0, 0, 0])));
        assert_eq!(tiers("EEEPP", &[("Super", 2), ("Efficiency", 3)]).unwrap().0, "SE");
        assert_eq!(tiers("MMMPP", &[("Super", 2), ("Performance", 3)]), Some(("SP".into(), vec![1, 1, 1, 0, 0])));
        let three = tiers("EEEPPMM", &[("Super", 2), ("Performance", 2), ("Efficiency", 3)]);
        assert_eq!(three, Some(("SPE".into(), vec![2, 2, 2, 0, 0, 1, 1])));
    }

    #[test]
    fn no_tiers_where_the_two_do_not_agree() {
        let pe: &[_] = &[("Performance", 2), ("Efficiency", 2)];
        assert!(tiers("EEPP", pe).is_some());
        // Other counts, a type or a name not known, another number of tiers, and none at all.
        for types in ["EPPP", "EEPPP", "EEPX", "EEPPX", "EEEE", "EEMP", ""] {
            assert_eq!(tiers(types, pe), None, "{types}");
        }
        assert_eq!(tiers("EEPP", &[("Performance", 2), ("Standard", 2)]), None);
        assert_eq!(tiers("EEPP", &[("Efficiency", 2), ("Performance", 2)]), None);
        assert_eq!(tiers("PPPP", &[("Standard", 4)]), None);
        assert_eq!(tiers("EEPP", &[]), None);
        // The same number twice, and one out of range.
        let levels = [("Performance".to_owned(), 1), ("Efficiency".to_owned(), 1)];
        for core in [0, 2] {
            assert_eq!(Tiers::new(&[(0, "P".into()), (core, "E".into())], &levels), None);
        }
    }

    #[test]
    fn reads_this_mac() {
        let mut p = CpuProbe::new();
        assert_eq!(p.read().unwrap(), None);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let cpu = p.read().unwrap().expect("second reading");
        assert!(cpu.busy <= 100 && cpu.cores > 0);
        assert!(cpu.tiers.iter().flatten().all(|t| t.busy <= 100), "{cpu:?}");
    }
}
