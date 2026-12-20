//! lowtide-core: the memory pressure of a Mac, its memory figures and the apps holding the most,
//! read from the kernel without root. No terminal code lives here.

#[cfg(not(target_os = "macos"))]
compile_error!("lowtide reads macOS kernel interfaces and runs on macOS only");

pub mod apps;
pub mod history;
mod mac;
pub mod memory;

pub use apps::{AppSampler, AppUsage};
pub use history::History;
pub use mac::awake_or_asleep_secs;
pub use memory::{Level, Memory, Pressure, Reading, SystemProbe};
