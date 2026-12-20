//! `--once` and `--tmux`: one line, for scripts and tmux's status bar.

use lowtide_core::{AppUsage, Cpu, Level, Reading};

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

/// `62% warning · used 15.0G · comp 6.0G · swap 7.5G · cpu 34% · Google Chrome 3.9G`
pub fn plain(r: &Reading, cpu: Option<&Cpu>, apps: &[AppUsage]) -> String {
    let mut parts = vec![
        format!("{}% {}", r.pressure.percent, r.pressure.level.word()),
        format!("used {}", format::bytes(r.memory.used())),
        format!("comp {}", format::bytes(r.memory.compressed)),
        format!("swap {}", format::bytes(r.memory.swap_used)),
    ];
    parts.extend(cpu.map(|c| format!("cpu {}%", c.busy)));
    parts.extend(apps.iter().map(|a| format!("{} {}", a.name, format::bytes(a.bytes))));
    parts.join(" · ")
}

/// `#[fg=#f1fa8c,bold]62%#[default] swap 7.5G cpu 34%`: short, since a status bar is shared.
pub fn tmux(r: &Reading, cpu: Option<&Cpu>, apps: &[AppUsage]) -> String {
    let mut s = format!(
        "#[fg={},bold]{}%#[default] swap {}",
        tmux_colour(r.pressure.level),
        r.pressure.percent,
        format::bytes(r.memory.swap_used)
    );
    if let Some(c) = cpu {
        s.push_str(&format!(" #[fg=#bd93f9]cpu {}%#[default]", c.busy));
    }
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
        let apps = [AppUsage { name: "Slack".into(), bytes: 3 << 29, cpu: 0, processes: 6 }];
        assert_eq!(plain(&reading(), None, &apps), "62% warning · used 15.0G · comp 6.0G · swap 7.0G · Slack 1.5G");
        let cpu = Cpu { busy: 34, ..Cpu::default() };
        assert_eq!(plain(&reading(), Some(&cpu), &[]), "62% warning · used 15.0G · comp 6.0G · swap 7.0G · cpu 34%");
    }

    #[test]
    fn tmux_line_escapes_hashes() {
        let apps = [AppUsage { name: "C#".into(), bytes: 1 << 30, cpu: 0, processes: 1 }];
        assert_eq!(tmux(&reading(), None, &apps), "#[fg=#f1fa8c,bold]62%#[default] swap 7.0G · C## 1.0G");
        let cpu = Cpu { busy: 34, ..Cpu::default() };
        assert_eq!(
            tmux(&reading(), Some(&cpu), &[]),
            "#[fg=#f1fa8c,bold]62%#[default] swap 7.0G #[fg=#bd93f9]cpu 34%#[default]"
        );
    }
}
