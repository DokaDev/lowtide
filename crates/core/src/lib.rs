//! lowtide-core: the memory pressure of a Mac, its memory figures and the apps holding the most,
//! and how busy its cores, GPU and Neural Engine are, read from the kernel without root. No terminal code lives here.

#[cfg(not(target_os = "macos"))]
compile_error!("lowtide reads macOS kernel interfaces and runs on macOS only");

pub mod apps;
pub mod chip;
pub mod cpu;
pub mod history;
mod mac;
pub mod memory;

pub use apps::{AppSampler, AppUsage, Ranking};
pub use chip::{Chip, ChipProbe};
pub use cpu::{Cpu, CpuProbe, TIERS, Tier};
pub use history::{History, Sample, Small};
pub use mac::{
    Input, alarm_on, awake_or_asleep_secs, drop_input, end_if_spinning, end_sequence, last_words, read_without_waiting,
    resized, take_resizes_from, wait_for_input,
};
pub use memory::{Level, Memory, Pressure, Reading, SystemProbe};
