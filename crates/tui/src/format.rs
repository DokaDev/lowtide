//! Byte counts as short text: 1024-based, one decimal in GiB.

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// `15.0G`, `850M`, `12K`. Below 10 GiB one decimal, above it whole numbers where a
/// decimal would only add width (`128G`).
pub fn bytes(n: u64) -> String {
    if n >= 100 * GIB {
        format!("{}G", (n + GIB / 2) / GIB)
    } else if n >= GIB {
        format!("{:.1}G", n as f64 / GIB as f64)
    } else if n >= MIB {
        format!("{}M", (n + MIB / 2) / MIB)
    } else {
        format!("{}K", n.div_ceil(KIB))
    }
}

/// A span of seconds as `90s`, `5m`, `2h`, `1h30m`.
pub fn span(secs: u64) -> String {
    match secs {
        0..120 => format!("{secs}s"),
        120..7200 if !secs.is_multiple_of(3600) || secs < 3600 => format!("{}m", secs.div_ceil(60)),
        _ if secs.is_multiple_of(3600) => format!("{}h", secs / 3600),
        _ => format!("{}h{}m", secs / 3600, (secs % 3600).div_ceil(60)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_pick_a_short_unit() {
        assert_eq!(bytes(0), "0K");
        assert_eq!(bytes(1), "1K");
        assert_eq!(bytes(850 * MIB), "850M");
        assert_eq!(bytes(15 * GIB), "15.0G");
        assert_eq!(bytes(18 * GIB + GIB / 2), "18.5G");
        assert_eq!(bytes(128 * GIB), "128G");
    }

    #[test]
    fn spans_read_naturally() {
        assert_eq!(span(45), "45s");
        assert_eq!(span(120), "2m");
        assert_eq!(span(600), "10m");
        assert_eq!(span(3600), "1h");
        assert_eq!(span(7200), "2h");
        assert_eq!(span(5400), "90m");
        assert_eq!(span(9000), "2h30m");
    }
}
