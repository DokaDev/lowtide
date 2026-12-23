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

const AWAIT_END: &str = r#"proc await_end {} { expect eof {} timeout { puts "the key was not heard"; exit 1 } }"#;
/// The terminal is told to say no more of the mouse, and is out of the alternate screen.
const AWAIT_MOUSE_OFF: &str = r"await {\[\?1003l.*\[\?1049l}";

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

/// Alt-[ begins an escape sequence that never ends, and Alt-O another.
const HALF: &str = r#"send "\033\["; after 300"#;

#[test]
fn ends_with_its_terminal_in_the_middle_of_an_escape_sequence() {
    assert_eq!(Expect::run(ALONE, &format!("{HALF}\nclose")), "exit 0");
}

#[test]
fn a_signal_ends_it_in_the_middle_of_an_escape_sequence() {
    let steps = format!("{HALF}\nexec /bin/kill -TERM $pid\n{AWAIT_MOUSE_OFF}\nexpect eof");
    assert_eq!(Expect::run(ALONE, &steps), "exit 0");
}

/// Input without an event in it neither stops the screen nor takes the next key with it.
#[test]
fn what_is_no_event_holds_nothing_up() {
    // A side button pressed and let go, then only pressed, and the halves of sequences.
    for input in [r"\033\[<128;60;2M\033\[<128;60;2m", r"\033\[<129;60;2M", r"\033\[", r"\033O"] {
        // Two readings more, each with a part of the screen, and one key that is heard at once.
        let steps = format!(
            r#"
            send "{input}"
            after 500
            expect -timeout 0 -re {{.+}} {{}}
            set timeout 5
            await {{\[\d+;\d+H.*}}
            after 1500
            await {{\[\d+;\d+H.*}}
            send q
            set timeout 2
            "#
        );
        let how = Expect::run(ALONE, &format!("{AWAIT_END}\n{steps}\n{AWAIT_MOUSE_OFF}\nawait_end"));
        assert_eq!(how, "exit 0", "{input}");
    }
}

/// Where the terminal cannot be opened again, reads of it wait, and lowtide gets stuck in one.
const NOT_TO_BE_OPENED: &str = r#"chmod 0 "$(tty)"; eval "$1""#;

#[test]
fn a_closed_terminal_ends_it_when_stuck() {
    let how = Expect::run(NOT_TO_BE_OPENED, &format!("{HALF}\nclose"));
    // The limit on CPU time, or the alarm where the machine is too busy to reach it first.
    assert!(["SIGPROF", "SIGALRM"].contains(&how.as_str()), "{how}");
}

#[test]
fn a_signal_ends_it_when_stuck_and_the_terminal_is_put_back() {
    // The shell compares the modes of its terminal, and tells the signal as 128 + 14.
    let line = r#"chmod 0 "$(tty)"; was=$(stty -g); /bin/sh -c "$1" "$0"; how=$?
        [ "$(stty -g)" = "$was" ] || how="1"; exit "$how""#;
    let steps = format!("{HALF}\nexec /bin/kill -TERM $pid\n{AWAIT_MOUSE_OFF}\nexpect eof");
    assert_eq!(Expect::run(line, &steps), "exit 142");
}

#[test]
fn a_key_after_a_resize_is_heard() {
    let steps = "resize 6 100; after 1000; resize 5 90; after 1000; send q; await_end";
    assert_eq!(Expect::run(ALONE, &format!("{AWAIT_END}\n{steps}")), "exit 0");
}

#[test]
fn a_key_after_a_flood_of_mouse_events_is_heard() {
    // Up and down the graph, resized on the way. What lowtide draws is read as it comes.
    // Zoomed out the scale is 20s/col, of which only what is new is written.
    let flood = r#"
        for {set i 0} {$i < 3000} {incr i} {
            send "\033\[<35;[expr {30 + $i % 40}];[expr {1 + $i % 5}]M"
            if {$i % 40 == 0} { expect -timeout 0 -re {.+} {} }
            if {$i == 1500} { resize 6 110 }
        }
        send z
        await {0s/col}
        send q
    "#;
    assert_eq!(Expect::run(ALONE, &format!("{AWAIT_END}\n{flood}\n{AWAIT_MOUSE_OFF}\nawait_end")), "exit 0");
}

#[test]
fn the_first_byte_of_a_mouse_event_alone_is_no_key() {
    let cut = r#"send "\033"; after 5; send "\[<35;60;2M"; after 300; send z; await {0s/col}; send "\033""#;
    assert_eq!(Expect::run(ALONE, &format!("{AWAIT_END}\n{cut}\n{AWAIT_MOUSE_OFF}\nawait_end")), "exit 0");
}

#[test]
fn the_rest_of_a_cut_mouse_event_is_no_key_either() {
    // Its `m` would turn the mouse off; the `z` right after it is a key.
    let cut = r#"send "\033"; after 5; send "\[<0;60;2mz"; await {0s/col}; after 300"#;
    let on = r#"expect -timeout 0 -re {1003l} { puts "the mouse was turned off"; exit 1 }; send q"#;
    assert_eq!(Expect::run(ALONE, &format!("{AWAIT_END}\n{cut}\n{on}\n{AWAIT_MOUSE_OFF}\nawait_end")), "exit 0");
}

#[test]
fn a_signal_turns_the_mouse_off_too() {
    let term = "exec /bin/kill -TERM $pid";
    assert_eq!(Expect::run(ALONE, &format!("{term}\n{AWAIT_MOUSE_OFF}\nexpect eof")), "exit 0");
}
