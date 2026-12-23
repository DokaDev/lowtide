//! lowtide in a terminal of its own, which is resized, typed into, and closed under it as a window
//! or a pane does. `expect`, which comes with macOS, holds the terminal and tells how lowtide ended.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const LOWTIDE: &str = env!("CARGO_BIN_EXE_lowtide");
/// How long a test may take, on however slow a machine. That is longer than lowtide's own limits, so
/// every test looks at how it ended too.
const LIMIT: Duration = Duration::from_secs(60);

/// Opens the terminal, says the pid of lowtide and waits for its first screen. `TEST_LINE`
/// is what to run in the terminal: a line of shell, with lowtide as `$0` and `BECOME` as `$1`.
const OPEN: &str = r#"
set timeout 30
set stty_init "rows 5 cols 120"
set env(TERM) xterm-256color
proc await {pattern} {
    global expect_out
    expect -re $pattern {} timeout { puts "no $pattern"; exit 1 } eof { puts "ended before $pattern"; exit 1 }
}
proc resize {rows cols} {
    global spawn_out
    exec /bin/stty rows $rows cols $cols < $spawn_out(slave,name)
}
log_user 0
spawn -noecho /bin/sh -c $env(TEST_LINE) $env(TEST_LOWTIDE) $env(TEST_BECOME)
await {pid=(\d+)\.}
set pid $expect_out(1,string)
puts "pid $pid"
flush stdout
# The scale of the graph, at the end of the first frame.
await {s/col}
"#;
/// Says how it ended: `exit 0`, or the signal.
const END: &str = r#"
set end [wait]
if {[llength $end] > 4} { puts "ended [lindex $end 5]" } else { puts "ended exit [lindex $end 3]" }
"#;

/// Has the shell say its pid and become lowtide.
const BECOME: &str = r#"echo "pid=$$."; exec "$0""#;
const ALONE: &str = r#"eval "$1""#;

struct Expect {
    child: Child,
    said: Receiver<String>,
    pid: Option<String>,
}

impl Expect {
    /// How lowtide ended after `steps`.
    #[track_caller]
    fn run(line: &str, steps: &str) -> String {
        let mut child = Command::new("/usr/bin/expect")
            .args(["-c", &format!("{OPEN}\n{steps}\n{END}")])
            .envs([("TEST_LINE", line), ("TEST_LOWTIDE", LOWTIDE), ("TEST_BECOME", BECOME)])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (say, said) = mpsc::channel();
        thread::spawn(move || out.lines().map_while(Result::ok).try_for_each(|line| say.send(line)));
        let mut expect = Expect { child, said, pid: None };
        let until = Instant::now() + LIMIT;
        loop {
            match expect.said.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(line) => match line.split_once(' ') {
                    Some(("pid", pid)) => expect.pid = Some(pid.to_owned()),
                    Some(("ended", how)) => return how.to_owned(),
                    _ => panic!("{line}"),
                },
                Err(RecvTimeoutError::Timeout) => panic!("lowtide still runs"),
                Err(RecvTimeoutError::Disconnected) => panic!("expect ended early"),
            }
        }
    }
}

impl Drop for Expect {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let Some(pid) = &self.pid else { return };
        // Only a process that is still this lowtide.
        let ps = Command::new("/bin/ps").args(["-ww", "-o", "command=", "-p", pid]).output();
        if ps.is_ok_and(|ps| String::from_utf8_lossy(&ps.stdout).contains(LOWTIDE)) {
            let _ = Command::new("/bin/kill").args(["-KILL", pid]).status();
        }
    }
}

#[test]
fn ends_with_its_terminal() {
    assert_eq!(Expect::run(ALONE, "close"), "exit 0");
}

#[test]
fn ends_with_the_terminal_of_its_shell() {
    // The shell catches the hangup only to tell how lowtide ended.
    assert_eq!(Expect::run(r#"trap : HUP; /bin/sh -c "$1" "$0"; exit "$?""#, "close"), "exit 0");
}

#[test]
fn ends_with_its_terminal_where_hangups_are_ignored() {
    assert_eq!(Expect::run(r#"trap "" HUP; /bin/sh -c "$1" "$0"; exit "$?""#, "close"), "exit 0");
}

#[test]
fn a_closed_terminal_ends_it_in_the_middle_of_an_escape_sequence() {
    let how = Expect::run(ALONE, r#"send "\033\["; after 300; close"#);
    // The limit on CPU time, or the alarm where the machine is too busy to reach it first.
    assert!(["SIGPROF", "SIGALRM"].contains(&how.as_str()), "{how}");
}

#[test]
fn a_signal_ends_it_in_the_middle_of_an_escape_sequence() {
    assert_eq!(Expect::run(ALONE, r#"send "\033\["; after 300; exec /bin/kill -TERM $pid"#), "SIGALRM");
}

#[test]
fn a_key_after_a_resize_is_heard() {
    let steps = "resize 6 100; after 1000; resize 5 90; after 1000; send q; await_end";
    let await_end = r#"proc await_end {} { expect eof {} timeout { puts "the key was not heard"; exit 1 } }"#;
    assert_eq!(Expect::run(ALONE, &format!("{await_end}\n{steps}")), "exit 0");
}
