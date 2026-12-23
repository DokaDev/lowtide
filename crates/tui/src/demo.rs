//! lowtide on a simulated Mac (feature `demo`): the same screen, loop and keys as the real one,
//! over figures made up here. It is for recordings and is never shipped. The types below stand in
//! for the ones of `lowtide_core` that read the kernel, so a demo build has nothing left that
//! reads this Mac.
//!
//! The figures tell one story of [`STORY`] readings, over and over: a calm Mac, a build that
//! fills its memory and swaps, and calm again, when Photos has the Neural Engine look through new
//! pictures for a moment. They depend on nothing but the number of the
//! reading, so every recording is the same.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};

use lowtide_core::{AppUsage, Chip, Cpu, Level, Memory, Pressure, Ranking, Reading, Small, Tier};
use ratatui::buffer::Buffer;
use ratatui::style::Style;

/// Readings in the story, 30 s of them at `--interval 0.25`.
pub const STORY: usize = 120;

/// Stays in the binary, optimised and stripped too: the release looks for it in what it ships.
#[used]
static MARK: [u8; 18] = *b"LOWTIDE-DEMO-BUILD";

const STAMP: &str = "DEMO";
const GIB: f64 = (1u64 << 30) as f64;
const CORES: u32 = 10;
/// Of them, performance cores; the others are efficiency cores.
const P_CORES: f64 = 4.0;
const SEED: u64 = 0x10_7DE;

/// A figure over the story: (reading, value), joined by straight lines.
type Curve = &'static [(usize, f64)];

const PRESSURE: Curve =
    &[(0, 31.0), (22, 34.0), (46, 56.0), (62, 72.0), (78, 91.0), (90, 93.0), (104, 48.0), (120, 31.0)];
/// The kernel's level is its own judgement, not a cut of the percentage; here it is one.
const WARNING_FROM: f64 = 50.0;
const CRITICAL_FROM: f64 = 80.0;

const TOTAL: f64 = 16.0;
const APP: Curve = &[(0, 6.4), (24, 6.6), (50, 7.6), (78, 6.2), (92, 6.0), (106, 6.8), (120, 6.4)];
const WIRED: Curve = &[(0, 2.2), (60, 2.6), (90, 2.8), (120, 2.2)];
const COMPRESSED: Curve = &[(0, 1.3), (30, 1.5), (60, 3.6), (84, 5.9), (92, 6.0), (108, 2.0), (120, 1.3)];
const CACHED: Curve = &[(0, 3.8), (40, 2.9), (84, 0.8), (94, 0.8), (120, 3.8)];
const SWAP: Curve = &[(0, 0.6), (34, 0.8), (60, 3.1), (84, 7.8), (92, 8.3), (108, 1.9), (120, 0.6)];

const BUSY: Curve =
    &[(0, 9.0), (20, 12.0), (27, 58.0), (44, 78.0), (70, 90.0), (90, 84.0), (97, 32.0), (108, 13.0), (120, 9.0)];
/// The performance cores alone. The efficiency cores have what is left of `BUSY`.
const P_BUSY: Curve =
    &[(0, 3.0), (20, 5.0), (27, 76.0), (44, 92.0), (70, 96.0), (90, 92.0), (97, 38.0), (108, 8.0), (120, 3.0)];
const GPU: Curve = &[(0, 7.0), (40, 12.0), (96, 9.0), (102, 26.0), (108, 22.0), (112, 9.0), (120, 7.0)];
/// Watts of the Neural Engine.
const ANE: Curve = &[(0, 0.0), (100, 0.0), (102, 1.6), (105, 2.7), (108, 2.1), (110, 0.0), (120, 0.0)];
const LOAD: Curve = &[(0, 2.1), (24, 2.0), (60, 8.4), (90, 13.2), (120, 2.1)];

/// An app: its name, the memory it holds in GiB, and its CPU use in percent of one core.
const APPS: [(&str, Curve, Curve); 8] = [
    (
        "cargo",
        &[(0, 0.0), (22, 0.0), (46, 2.9), (78, 7.1), (92, 7.4), (97, 0.0), (120, 0.0)],
        &[(0, 0.0), (22, 0.0), (27, 430.0), (44, 610.0), (70, 720.0), (90, 660.0), (97, 0.0), (120, 0.0)],
    ),
    ("Safari", &[(0, 2.6), (60, 2.9), (120, 2.6)], &[(0, 24.0), (30, 11.0), (100, 38.0), (120, 24.0)]),
    ("Xcode", &[(0, 2.2), (70, 3.4), (120, 2.2)], &[(0, 14.0), (40, 46.0), (90, 30.0), (120, 14.0)]),
    ("Slack", &[(0, 1.1), (120, 1.1)], &[(0, 6.0), (60, 9.0), (120, 6.0)]),
    ("Photos", &[(0, 0.8), (80, 0.7), (120, 0.8)], &[(0, 3.0), (120, 3.0)]),
    ("Music", &[(0, 0.5), (120, 0.5)], &[(0, 8.0), (120, 8.0)]),
    ("Mail", &[(0, 0.4), (120, 0.4)], &[(0, 2.0), (120, 2.0)]),
    ("Terminal", &[(0, 0.2), (120, 0.2)], &[(0, 4.0), (60, 12.0), (120, 4.0)]),
];

fn along(curve: Curve, at: usize) -> f64 {
    let at = at % STORY;
    let next = curve.partition_point(|&(x, _)| x <= at);
    let ((x0, y0), (x1, y1)) = (curve[next - 1], curve[next]);
    y0 + (y1 - y0) * (at - x0) as f64 / (x1 - x0) as f64
}

/// A little unrest from -1 to 1, the same for the same reading and `figure` (SplitMix64).
fn unrest(at: usize, figure: u64) -> f64 {
    let mut z = SEED.wrapping_add(((at % STORY) as u64 * 64 + figure).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as f64 / u64::MAX as f64 * 2.0 - 1.0
}

fn bytes(gib: f64) -> u64 {
    (gib * GIB) as u64
}

fn reading(at: usize) -> Reading {
    let pressure = along(PRESSURE, at);
    let level = match pressure {
        p if p >= CRITICAL_FROM => Level::Critical,
        p if p >= WARNING_FROM => Level::Warning,
        _ => Level::Normal,
    };
    let swap = along(SWAP, at);
    Reading {
        pressure: Pressure { percent: (pressure + unrest(at, 0) * 1.5).round() as u8, level },
        memory: Memory {
            total: bytes(TOTAL),
            app: bytes(along(APP, at)),
            wired: bytes(along(WIRED, at)),
            compressed: bytes(along(COMPRESSED, at)),
            cached: bytes(along(CACHED, at)),
            swap_used: bytes(swap),
            // macOS adds swap files of 1 GiB as it needs them.
            swap_total: bytes(swap.ceil() + 1.0),
        },
    }
}

fn cpu(at: usize) -> Cpu {
    let busy = (along(BUSY, at) + unrest(at, 1) * 6.0).round() as u8;
    let user = (f64::from(busy) * 0.78).round() as u8;
    let load = along(LOAD, at);
    let p = (along(P_BUSY, at) + unrest(at, 60) * 3.0).round().max(0.0);
    let cores = f64::from(CORES);
    let e = ((f64::from(busy) * cores - p * P_CORES) / (cores - P_CORES)).round().clamp(0.0, 100.0);
    let tier = |label, busy: f64| Some(Tier { label, busy: busy as u8 });
    let tiers = [tier('P', p), tier('E', e), None];
    Cpu { busy, user, system: busy - user, tiers, load: [load, load * 0.6 + 1.0, load * 0.3 + 1.7], cores: CORES }
}

fn chip(at: usize) -> Chip {
    let gpu = along(GPU, at) + unrest(at, 61) * 2.0;
    // At rest it draws nothing at all.
    let ane = along(ANE, at) * (1.0 + unrest(at, 62) * 0.1);
    Chip { gpu: Some(Small::new(gpu.round() as u8)), ane: Some(Small::new((ane * 10.0).round() as u8)) }
}

fn ranking(at: usize, top: usize) -> Ranking {
    let apps: Vec<AppUsage> = (2..)
        .zip(APPS)
        .map(|(figure, (name, memory, cpu))| AppUsage {
            name: name.to_owned(),
            bytes: bytes(along(memory, at)),
            cpu: (along(cpu, at) * (1.0 + unrest(at, figure) * 0.15)).round() as u32,
            processes: 1,
        })
        .collect();
    let mut memory = apps.clone();
    memory.retain(|a| a.bytes > 0);
    memory.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    memory.truncate(top);
    let mut cpu = apps;
    cpu.retain(|a| a.cpu > 0);
    cpu.sort_by_key(|a| std::cmp::Reverse(a.cpu));
    cpu.truncate(top);
    Ranking { memory, cpu }
}

/// Memory readings taken so far: where the story is, for the CPU and the apps too.
static TAKEN: AtomicUsize = AtomicUsize::new(0);

fn now() -> usize {
    TAKEN.load(Ordering::Relaxed).saturating_sub(1)
}

pub struct SystemProbe;

impl SystemProbe {
    pub fn new() -> io::Result<Self> {
        Ok(Self)
    }

    pub fn read(&self) -> io::Result<Reading> {
        Ok(reading(TAKEN.fetch_add(1, Ordering::Relaxed)))
    }
}

pub struct CpuProbe;

impl CpuProbe {
    pub fn new() -> Self {
        Self
    }

    pub fn read(&mut self) -> io::Result<Option<Cpu>> {
        Ok(Some(cpu(now())))
    }
}

pub struct ChipProbe;

impl ChipProbe {
    pub fn new() -> Self {
        Self
    }

    pub fn read(&mut self) -> Chip {
        chip(now())
    }
}

#[derive(Default)]
pub struct AppSampler(());

impl AppSampler {
    pub fn sample(&mut self, top: usize) -> Ranking {
        ranking(now(), top)
    }
}

/// The simulated Mac never sleeps, so a slow recording leaves no gaps in the graph.
pub fn awake_or_asleep_secs() -> f64 {
    0.0
}

/// Writes DEMO on the top row after everything else, in one place for a given pane so that it
/// does not jump about: right of the CPU or GPU figure (in a pane one or two rows high that is the
/// start of the graph), at the start of the graph where the CPU figures do not fit, and right of the level
/// where the graph does not fit either.
pub fn stamp(buffer: &mut Buffer, style: Style) {
    let area = buffer.area;
    if area.is_empty() {
        return;
    }
    let first = |x| buffer[(x, area.top())].symbol().chars().next().unwrap_or(' ');
    let top: Vec<char> = (area.left()..area.right()).map(first).collect();
    let find = |word: &str| {
        let word: Vec<char> = word.chars().collect();
        top.windows(word.len()).position(|w| w == word)
    };
    let at = match (find("cpu ").or_else(|| find("gpu ")), find("│"), find("%")) {
        (Some(cpu), _, _) => cpu + "P 100 E 100 │ ".chars().count(),
        (None, Some(_), _) => 0,
        (None, None, percent) => percent.unwrap_or(0) + "% critical ".len(),
    };
    let at = at.min(top.len().saturating_sub(STAMP.len())) as u16;
    buffer.set_stringn(area.left() + at, area.top(), STAMP, top.len(), style);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::app::App;
    use crate::theme::{Depth, Theme};
    use crate::ui;

    fn screen(at: usize, width: u16, height: u16, stamped: bool) -> Vec<String> {
        let mut app = App::new(Duration::from_secs(1), 3);
        for i in at..=at + STORY {
            app.record(Ok(reading(i)), Ok(Some(cpu(i))), chip(i));
        }
        app.rank(ranking(at, 3));
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|f| {
                ui::render(f, &app, &Theme::new(Depth::TrueColor));
                if stamped {
                    stamp(f.buffer_mut(), Style::new());
                }
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        (0..height).map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect()).collect()
    }

    #[test]
    fn the_story_goes_from_calm_to_critical_and_back() {
        let mut levels: Vec<Level> = (0..STORY).map(|i| reading(i).pressure.level).collect();
        levels.dedup();
        assert_eq!(levels, [Level::Normal, Level::Warning, Level::Critical, Level::Warning, Level::Normal]);
        let swap = |i| reading(i).memory.swap_used;
        assert!(swap(90) > 8 * swap(0));
        assert!(cpu(70).busy > 70 && cpu(0).busy < 20);
        assert_eq!(ranking(80, 1).memory[0].name, "cargo");
        assert_eq!(ranking(0, 1).memory[0].name, "Safari");
    }

    #[test]
    fn the_figures_are_possible_and_the_same_every_time_round() {
        for i in 0..STORY {
            let (r, c) = (reading(i), cpu(i));
            assert!(r.pressure.percent <= 100 && c.busy <= 100, "{i}: {r:?} {c:?}");
            assert!(r.memory.used() + r.memory.cached <= r.memory.total, "{i}: {r:?}");
            assert!(r.memory.swap_used <= r.memory.swap_total, "{i}: {r:?}");
            let apps = ranking(i, APPS.len());
            assert!(apps.cpu.iter().map(|a| a.cpu).sum::<u32>() <= CORES * 100, "{i}: {apps:?}");
            assert_eq!((r, c, apps), (reading(i + STORY), cpu(i + STORY), ranking(i + STORY, APPS.len())));
        }
    }

    #[test]
    fn the_tiers_add_up_to_the_cpu_and_the_neural_engine_comes_on_once() {
        for i in 0..STORY {
            let (c, p_share) = (cpu(i), P_CORES / f64::from(CORES));
            let [Some(p), Some(e), None] = c.tiers else { panic!("{c:?}") };
            assert!(p.busy <= 100 && chip(i).gpu.is_some_and(|g| g.get() <= 100), "{i}");
            let all = f64::from(p.busy) * p_share + f64::from(e.busy) * (1.0 - p_share);
            assert!((all - f64::from(c.busy)).abs() <= 1.0, "{i}: {c:?}");
        }
        let mut on: Vec<bool> = (0..STORY).map(|i| chip(i).ane.unwrap().get() > 0).collect();
        on.dedup();
        assert_eq!(on, [false, true, false]);
    }

    #[test]
    fn every_curve_covers_the_story_and_ends_where_it_began() {
        let apps = APPS.iter().flat_map(|&(_, memory, cpu)| [memory, cpu]);
        for curve in
            [PRESSURE, APP, WIRED, COMPRESSED, CACHED, SWAP, BUSY, P_BUSY, GPU, ANE, LOAD].into_iter().chain(apps)
        {
            assert!(curve.is_sorted_by(|a, b| a.0 < b.0), "{curve:?}");
            let (first, last) = (curve[0], curve[curve.len() - 1]);
            assert_eq!((first.0, last.0, first.1), (0, STORY, last.1), "{curve:?}");
        }
    }

    #[test]
    fn it_says_demo_at_every_size() {
        for height in 1..=7 {
            for width in [4, 12, 20, 40, 60, 100, 150, 200] {
                let rows = screen(85, width, height, true);
                assert!(rows[0].contains(STAMP), "{width}x{height}: {rows:#?}");
            }
        }
    }

    #[test]
    fn in_a_pane_with_room_the_stamp_hides_nothing_and_stays_put() {
        for height in 3..=7 {
            let mut places = Vec::new();
            for at in (0..STORY).step_by(5) {
                let (plain, stamped) = (screen(at, 150, height, false), screen(at, 150, height, true));
                assert_eq!(plain[1..], stamped[1..]);
                assert_eq!(stamped[0].replace(STAMP, "    "), plain[0]);
                places.push(stamped[0].chars().collect::<Vec<_>>().windows(4).position(|w| w == ['D', 'E', 'M', 'O']));
            }
            places.dedup();
            assert_eq!(places.len(), 1, "{height}: {places:?}");
        }
    }

    #[test]
    fn a_demo_says_so_in_its_version() {
        let crate::cli::Parsed::Exit(version) = crate::cli::parse(["--version".to_owned()]) else { panic!() };
        assert!(version.contains("demo"), "{version}");
    }
}
