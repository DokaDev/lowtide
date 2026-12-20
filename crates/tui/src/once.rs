//! `--once` and `--tmux`: one line, for scripts and tmux's status bar.

use lowtide_core::{AppUsage, Level, Reading};

use crate::format;

/// Dracula, as tmux colour codes.
fn tmux_colour(level: Level) -> &'static str {
    match level {
        Level::Normal => "#50fa7b",
        Level::Warning => "#f1fa8c",
        Level::Critical => "#ff5555",
        Level::Unknown => "#6272a4",
    }
}

/// `62% warning · used 15.0G · comp 6.0G · swap 7.5G · Google Chrome 3.9G`
pub fn plain(r: &Reading, apps: &[AppUsage]) -> String {
    let mut parts = vec![
        format!("{}% {}", r.pressure.percent, r.pressure.level.word()),
        format!("used {}", format::bytes(r.memory.used())),
        format!("comp {}", format::bytes(r.memory.compressed)),
        format!("swap {}", format::bytes(r.memory.swap_used)),
    ];
    parts.extend(apps.iter().map(|a| format!("{} {}", a.name, format::bytes(a.bytes))));
    parts.join(" · ")
}

/// `#[fg=#f1fa8c,bold]62%#[default] swap 7.5G`: short, since a status bar is shared.
pub fn tmux(r: &Reading, apps: &[AppUsage]) -> String {
    let mut s = format!(
        "#[fg={},bold]{}%#[default] swap {}",
        tmux_colour(r.pressure.level),
        r.pressure.percent,
        format::bytes(r.memory.swap_used)
    );
    for a in apps {
        // `#` starts a tmux format; doubled it is a literal `#`.
        s.push_str(&format!(" · {} {}", a.name.replace('#', "##"), format::bytes(a.bytes)));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use lowtide_core::{Memory, Pressure};

    fn reading() -> Reading {
        Reading {
            pressure: Pressure { percent: 62, level: Level::Warning },
            memory: Memory {
                total: 18 << 30,
                app: 5 << 30,
                wired: 4 << 30,
                compressed: 6 << 30,
                swap_used: 7 << 30,
                ..Memory::default()
            },
        }
    }

    #[test]
    fn plain_line() {
        let apps = [AppUsage { name: "Slack".into(), bytes: 3 << 29, processes: 6 }];
        assert_eq!(plain(&reading(), &apps), "62% warning · used 15.0G · comp 6.0G · swap 7.0G · Slack 1.5G");
    }

    #[test]
    fn tmux_line_escapes_hashes() {
        let apps = [AppUsage { name: "C#".into(), bytes: 1 << 30, processes: 1 }];
        assert_eq!(tmux(&reading(), &apps), "#[fg=#f1fa8c,bold]62%#[default] swap 7.0G · C## 1.0G");
    }
}
