//! The ids under which the kernel's power controller (CLPC) reports the energy of the Neural
//! Engine on macOS 27, by the driver of the chip. macOS 27 leaves the older counters, the group
//! `Energy Model` of IOReport, at 0, and does not list these.
//!
//! The ids are from macmon (<https://github.com/vladkens/macmon>), `src/clpc.rs` at commit
//! ee660bb486d97f2b7a7a304a827223ebbc4a0227, which took them from the kernels of macOS 27.0 to
//! 27.2.1 (its `docs/clpc-discovery.md`). Only those of the Neural Engine are here. macmon's
//! licence, also in the third-party notices (about.hbs):
//!
//! MIT License
//!
//! Copyright (c) 2024 vladkens
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.

/// Where the Neural Engine is in the driver's table of reports: the high half of the id.
const ANE_INDEX_27: u64 = 24;

/// The low half of the id, by the bundle of the driver.
const ANE_KEYS_27: [(&str, u32); 17] = [
    ("com.apple.driver.AppleT6000CLPCv3", 0x9aaa_17f8),
    ("com.apple.driver.AppleT6002CLPC", 0x14d5_a574),
    ("com.apple.driver.AppleT6020CLPC", 0x7415_fb0f),
    ("com.apple.driver.AppleT6022CLPC", 0x3c09_7307),
    ("com.apple.driver.AppleT6030CLPC", 0xb899_0c38),
    ("com.apple.driver.AppleT6031CLPC", 0x313a_3be1),
    ("com.apple.driver.AppleT6032CLPC", 0x63dc_8e25),
    ("com.apple.driver.AppleT6041CLPC", 0x7849_fb5c),
    ("com.apple.driver.AppleT6050CLPC", 0x8c0f_1c59),
    ("com.apple.driver.AppleT6050dCLPC", 0x188b_d883),
    ("com.apple.driver.AppleT8103CLPCv3", 0x0667_fb81),
    ("com.apple.driver.AppleT8112CLPC", 0xea08_9c36),
    ("com.apple.driver.AppleT8122CLPC", 0x960a_fe2f),
    ("com.apple.driver.AppleT8132CLPC", 0x1ff4_a9ec),
    ("com.apple.driver.AppleT8140CLPC", 0x569d_941b),
    ("com.apple.driver.AppleT8142CLPC", 0xbc5e_fdf0),
    ("com.apple.driver.AppleT8152CLPC", 0x9380_c6bb),
];

/// The id of the Neural Engine's energy on macOS 27, or `None` for a driver not in the table.
pub(super) fn ane_id_27(bundle: &str) -> Option<u64> {
    ANE_KEYS_27.iter().find(|(b, _)| *b == bundle).map(|&(_, key)| ANE_INDEX_27 << 32 | u64::from(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_whole_and_only_for_known_drivers() {
        assert_eq!(ane_id_27("com.apple.driver.AppleT8112CLPC"), Some(0x18_ea08_9c36));
        assert_eq!(ane_id_27("com.apple.driver.AppleT8142CLPC"), Some(0x18_bc5e_fdf0));
        assert_eq!(ane_id_27("com.apple.driver.AppleT9999CLPC"), None);
        assert_eq!(ane_id_27("AppleT8112CLPC"), None);
        let mut keys = ANE_KEYS_27.map(|(_, key)| key);
        keys.sort_unstable();
        assert!(keys.is_sorted_by(|a, b| a < b), "a key is there twice");
    }
}
