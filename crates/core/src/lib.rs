//! lowtide-core: the memory pressure of a Mac, its memory figures and the apps holding the most,
//! read from the kernel without root. No terminal code lives here.

#[cfg(not(target_os = "macos"))]
compile_error!("lowtide reads macOS kernel interfaces and runs on macOS only");

pub mod apps;
pub mod cpu;
pub mod history;
mod mac;
pub mod memory;

pub use apps::{AppSampler, AppUsage, Ranking};
pub use cpu::{Cpu, CpuProbe};
pub use history::{History, Sample};
pub use mac::{Input, alarm_on, awake_or_asleep_secs, end_if_spinning, resized, take_resizes_from, wait_for_input};
pub use memory::{Level, Memory, Pressure, Reading, SystemProbe};
