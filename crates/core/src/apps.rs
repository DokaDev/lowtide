//! The apps holding the most memory: every readable process's footprint, added up per app.
//!
//! How a process finds its app:
//!
//! 1. An app answers for its own processes (Chrome for its renderers and helpers), and the
//!    group is named after the app's bundle.
//! 2. Unless the process was started from a shell. A terminal, or an editor's built-in
//!    terminal, answers for everything typed into it, so a build or a dev server would vanish
//!    into "Ghostty" or "Code". Such a process instead counts under the command typed at the
//!    shell: an MCP server under the `claude` that started it, `rustc` under `cargo`.
//! 3. A process with no app (a daemon, a script) counts under the topmost process of its own
//!    that is not launchd or a shell, named after its executable, or for an interpreter
//!    (node, python…) after the script it runs.
//!
//! Groups with the same name are one row, so two versions of a tool, or two sessions of it,
//! add up.
//!
//! Footprints count compressed and swapped pages at full size, so the apps can add up to more
//! than the Mac's memory. They say how much an app holds, not how much RAM it occupies.
//!
//! Other users' processes (root daemons, WindowServer, kernel_task) cannot be read without
//! root, and are left out.

use std::collections::HashMap;

use crate::mac;

/// One app in the ranking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppUsage {
    pub name: String,
    /// The summed footprint of its processes, in bytes.
    pub bytes: u64,
    /// CPU use since the sweep before, in percent of one core as Activity Monitor shows it:
    /// 250 is two and a half cores busy.
    pub cpu: u32,
    pub processes: u32,
}

/// The apps of one sweep, ranked two ways.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranking {
    /// Largest footprint first.
    pub memory: Vec<AppUsage>,
    /// Busiest first; empty after the first sweep, which has nothing to compare with, and
    /// without apps using any CPU.
    pub cpu: Vec<AppUsage>,
}

/// What one process holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    /// Physical footprint in bytes: the figure of Activity Monitor's Memory column.
    pub footprint: u64,
    /// When the process started; with the pid, it tells a reused pid from the old process.
    pub start: u64,
    /// The same start, in nanoseconds on the awake clock of [`ProcSource::now`].
    pub started_ns: u64,
    /// CPU time used so far, user and system, in nanoseconds.
    pub cpu_ns: u64,
}

/// Where process facts come from: the kernel, or a script in tests.
pub trait ProcSource {
    /// Fills `out` with every pid.
    fn pids(&mut self, out: &mut Vec<i32>);
    /// The footprint, or `None` for a process that cannot be read, has gone, or is a zombie.
    fn usage(&self, pid: i32) -> Option<Usage>;
    /// The pid of the process responsible for `pid`.
    fn responsible(&self, pid: i32) -> Option<i32>;
    fn path(&self, pid: i32) -> Option<String>;
    /// The parent pid and the short process name.
    fn info(&self, pid: i32) -> Option<(i32, String)>;
    /// The arguments it was started with.
    fn args(&self, pid: i32) -> Option<Vec<String>>;
    /// Nanoseconds on a clock that stops while the Mac sleeps, as process CPU time does; process
    /// start times are on it too.
    fn now(&self) -> u64;
}

/// The running Mac.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacProcs;

impl ProcSource for MacProcs {
    fn pids(&mut self, out: &mut Vec<i32>) {
        mac::list_pids(out);
    }
    fn usage(&self, pid: i32) -> Option<Usage> {
        mac::usage(pid)
    }
    fn responsible(&self, pid: i32) -> Option<i32> {
        mac::responsible(pid)
    }
    fn path(&self, pid: i32) -> Option<String> {
        mac::path(pid)
    }
    fn info(&self, pid: i32) -> Option<(i32, String)> {
        mac::short_info(pid)
    }
    fn args(&self, pid: i32) -> Option<Vec<String>> {
        mac::args(pid)
    }
    fn now(&self) -> u64 {
        mac::awake_ns()
    }
}

/// Terminal apps, by bundle name: they answer for every process started in them, even one
/// whose shell has exited.
const TERMINALS: &[&str] =
    &["alacritty", "ghostty", "hyper", "iterm", "iterm2", "kitty", "rio", "tabby", "terminal", "warp", "wezterm"];

/// Shells and terminal multiplexers: what is started from them stands for itself.
const SHELLS: &[&str] =
    &["bash", "dash", "fish", "ksh", "login", "nu", "screen", "sh", "tcsh", "tmux", "xonsh", "zellij", "zsh"];

/// Interpreters, named after the script they run rather than themselves.
const INTERPRETERS: &[&str] = &["bun", "deno", "node", "nodejs", "perl", "php", "ruby"];

/// Script names that say nothing, so the directory above them names the group.
const GENERIC_SCRIPTS: &[&str] = &["app", "cli", "index", "main", "run", "server", "start", "__main__"];

/// Directories between a package and its entry script.
const BUILD_DIRS: &[&str] = &[".bin", "bin", "build", "dist", "lib", "out", "src", "node_modules"];

/// How far up the parent chain to look; real chains are a handful deep.
const MAX_DEPTH: usize = 32;

fn is_terminal(app_name: &str) -> bool {
    TERMINALS.iter().any(|t| t.eq_ignore_ascii_case(app_name))
}

fn is_shell(comm: &str) -> bool {
    let comm = comm.trim_start_matches('-'); // a login shell is `-zsh`
    SHELLS.contains(&comm)
}

fn is_interpreter(name: &str) -> bool {
    INTERPRETERS.contains(&name)
        || name.strip_prefix("python").is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// The outermost app bundle on `path`: its path and its name without `.app`.
/// `/Applications/Google Chrome.app/Contents/Frameworks/…/Helper.app/…` → `Google Chrome`.
/// Only a real bundle (with `Contents/`) counts, not any folder that happens to end in `.app`.
pub fn outermost_app(path: &str) -> Option<(&str, &str)> {
    let end = path.find(".app/Contents/").map(|i| i + ".app".len())?;
    let bundle = &path[..end];
    let name = bundle.rsplit('/').next()?.strip_suffix(".app")?;
    (!name.is_empty()).then_some((bundle, name))
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(path)
}

/// The name of the script an interpreter runs: `node …/chrome-devtools-mcp/build/src/index.js`
/// → `chrome-devtools-mcp`, `python3 -m http.server` → `http.server`.
fn script_name(argv: &[String]) -> Option<String> {
    let mut rest = argv.iter().skip(1);
    while let Some(arg) = rest.next() {
        if arg == "-m" {
            return rest.next().cloned();
        }
        if arg.starts_with('-') {
            continue;
        }
        let parts: Vec<&str> = arg.split('/').filter(|p| !p.is_empty()).collect();
        let file = *parts.last()?;
        let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        if !GENERIC_SCRIPTS.contains(&stem) && !stem.is_empty() {
            return Some(stem.to_owned());
        }
        return parts.iter().rev().skip(1).find(|dir| !BUILD_DIRS.contains(dir)).map(|d| (*d).to_owned());
    }
    None
}

/// True when the name could be a person's word rather than a version or a hash: `claude`,
/// not `2.1.345`.
fn is_wordlike(name: &str) -> bool {
    name.chars().next().is_some_and(|c| !c.is_ascii_digit()) && name.chars().any(char::is_alphabetic)
}

/// What a process without an app is called.
fn display_name(source: &impl ProcSource, pid: i32) -> String {
    let path = source.path(pid);
    let comm = || source.info(pid).map(|(_, comm)| comm).filter(|c| !c.is_empty());
    let base = path.as_deref().map(basename).map(str::to_owned).or_else(comm).unwrap_or_else(|| format!("pid {pid}"));
    if is_interpreter(&base)
        && let Some(script) = source.args(pid).as_deref().and_then(script_name)
    {
        return script;
    }
    if is_wordlike(&base) {
        return base;
    }
    // A versioned executable (`…/versions/2.1.345`): the name it was started by says more.
    if let Some(argv0) = source.args(pid).and_then(|a| a.into_iter().next()).map(|a| basename(&a).to_owned())
        && is_wordlike(&argv0)
    {
        return argv0;
    }
    path.as_deref()
        .and_then(|p| p.rsplit('/').nth(1))
        .filter(|d| is_wordlike(d) && !d.is_empty())
        .map_or(base, str::to_owned)
}

/// The name of the group `pid` belongs to.
fn group_of(source: &impl ProcSource, pid: i32) -> String {
    let owner = source.responsible(pid).filter(|&o| o != pid);
    let owner_app = owner.and_then(|o| source.path(o)).and_then(|p| outermost_app(&p).map(|(_, n)| n.to_owned()));

    // Walk up from the process: does a shell stand between it and its owner?
    let mut chain = vec![pid];
    let mut from_shell = None; // the process right below the shell
    let mut parent_app = None;
    while chain.len() <= MAX_DEPTH {
        let current = *chain.last().unwrap_or(&pid);
        let Some((ppid, _)) = source.info(current) else { break };
        if ppid <= 1 || Some(ppid) == owner || chain.contains(&ppid) {
            break;
        }
        let parent_comm = source.info(ppid).map(|(_, c)| c).unwrap_or_default();
        if is_shell(&parent_comm) {
            from_shell = Some(current);
            break;
        }
        if let Some((_, name)) = source.path(ppid).as_deref().and_then(outermost_app) {
            parent_app = Some(name.to_owned());
            break;
        }
        chain.push(ppid);
    }

    if let Some(app) = &owner_app
        && from_shell.is_none()
        && !is_terminal(app)
    {
        return app.clone();
    }
    if let Some(top) = from_shell {
        // Typed at a shell: the command typed names the group, unless it is an app itself.
        return own_app(source, top).unwrap_or_else(|| display_name(source, top));
    }
    if let Some(app) = own_app(source, pid) {
        return app;
    }
    if let Some(app) = parent_app {
        return app;
    }
    if owner_app.as_deref().is_some_and(is_terminal) {
        // A terminal answers for it, but no shell is left above it (the shell exited, or it
        // was put in the background): it stands for itself.
        return display_name(source, pid);
    }
    let top = owner.filter(|_| owner_app.is_none()).unwrap_or(*chain.last().unwrap_or(&pid));
    display_name(source, top)
}

fn own_app(source: &impl ProcSource, pid: i32) -> Option<String> {
    source.path(pid).as_deref().and_then(outermost_app).map(|(_, name)| name.to_owned())
}

/// Past this many groups the caches start over, so a long run cannot grow them without bound.
const MAX_GROUPS: usize = 4096;

#[derive(Clone, Copy, Debug)]
struct Seen {
    group: usize,
    sweep: u64,
    /// Worked out a second time: a process caught between fork and exec is named after what it
    /// became, not the shell it was a moment before.
    settled: bool,
    /// CPU time at the last sweep.
    cpu_ns: u64,
}

/// Sweeps every process and ranks the apps. A sweep of ~1300 processes takes a few ms; the
/// group of each process is worked out when it is first seen and once more the sweep after.
#[derive(Debug)]
pub struct AppSampler<S: ProcSource = MacProcs> {
    source: S,
    pids: Vec<i32>,
    seen: HashMap<(i32, u64), Seen>,
    names: Vec<String>,
    index: HashMap<String, usize>,
    /// Per group: bytes, processes, CPU nanoseconds since the last sweep.
    totals: Vec<(u64, u32, u64)>,
    sweep: u64,
    /// When the last sweep ran, on [`ProcSource::now`]'s clock.
    swept_at: Option<u64>,
    unreadable: usize,
}

impl Default for AppSampler<MacProcs> {
    fn default() -> Self {
        Self::new(MacProcs)
    }
}

impl<S: ProcSource> AppSampler<S> {
    pub fn new(source: S) -> Self {
        Self {
            source,
            pids: Vec::new(),
            seen: HashMap::new(),
            names: Vec::new(),
            index: HashMap::new(),
            totals: Vec::new(),
            sweep: 0,
            swept_at: None,
            unreadable: 0,
        }
    }

    /// How many processes the last sweep could not read (other users', mostly root's).
    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    fn intern(&mut self, name: String) -> usize {
        if let Some(&g) = self.index.get(&name) {
            return g;
        }
        self.names.push(name.clone());
        self.totals.push((0, 0, 0));
        self.index.insert(name, self.names.len() - 1);
        self.names.len() - 1
    }

    /// The `top` apps holding the most memory, and the `top` busiest.
    pub fn sample(&mut self, top: usize) -> Ranking {
        if self.names.len() > MAX_GROUPS {
            self.seen.clear();
            self.names.clear();
            self.index.clear();
        }
        self.sweep += 1;
        self.unreadable = 0;
        let now = self.source.now();
        let last_sweep = self.swept_at.replace(now);
        let elapsed = last_sweep.map(|t| now.saturating_sub(t)).filter(|&e| e > 0).map(|e| e as f64 / 1e9);
        self.source.pids(&mut self.pids);
        self.totals.clear();
        self.totals.resize(self.names.len(), (0, 0, 0));

        for i in 0..self.pids.len() {
            let pid = self.pids[i];
            let Some(usage) = self.source.usage(pid) else {
                self.unreadable += 1;
                continue;
            };
            let key = (pid, usage.start);
            let previous = self.seen.get(&key).copied();
            let group = match previous {
                Some(seen) if seen.settled => seen.group,
                _ => {
                    let name = group_of(&self.source, pid);
                    self.intern(name)
                }
            };
            // A process first seen now counts all its CPU time if it started since the last sweep
            // (a short-lived compiler, say); an older one has nothing to compare with yet.
            let cpu = match previous {
                Some(seen) => usage.cpu_ns.saturating_sub(seen.cpu_ns),
                None if last_sweep.is_some_and(|t| usage.started_ns >= t) => usage.cpu_ns,
                None => 0,
            };
            self.seen.insert(key, Seen { group, sweep: self.sweep, settled: previous.is_some(), cpu_ns: usage.cpu_ns });
            let total = &mut self.totals[group];
            total.0 = total.0.saturating_add(usage.footprint);
            total.1 += 1;
            total.2 = total.2.saturating_add(cpu);
        }
        let sweep = self.sweep;
        self.seen.retain(|_, seen| seen.sweep == sweep);

        let apps: Vec<AppUsage> = self
            .totals
            .iter()
            .enumerate()
            .filter(|(_, t)| t.1 > 0)
            .map(|(g, &(bytes, processes, cpu_ns))| AppUsage {
                name: self.names[g].clone(),
                bytes,
                cpu: elapsed.map_or(0, |e| (cpu_ns as f64 / 1e9 / e * 100.0).round() as u32),
                processes,
            })
            .collect();
        let mut memory = apps.clone();
        memory.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        memory.truncate(top);
        let mut cpu: Vec<AppUsage> = apps.into_iter().filter(|a| a.cpu > 0).collect();
        cpu.sort_unstable_by(|a, b| b.cpu.cmp(&a.cpu).then_with(|| a.name.cmp(&b.name)));
        cpu.truncate(top);
        Ranking { memory, cpu }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Clone)]
    struct Proc {
        pid: i32,
        ppid: i32,
        mib: u64,
        start: u64,
        owner: Option<i32>,
        path: Option<String>,
        args: Option<Vec<String>>,
        cpu_ms: u64,
    }

    #[derive(Default)]
    struct Fake {
        procs: Vec<Proc>,
        lookups: Cell<u32>,
        clock: Cell<u64>,
    }

    impl Fake {
        fn add(&mut self, pid: i32, ppid: i32, mib: u64, owner: Option<i32>, path: &str) -> &mut Proc {
            self.procs.push(Proc {
                pid,
                ppid,
                mib,
                start: 1,
                owner,
                path: (!path.is_empty()).then(|| path.to_owned()),
                args: None,
                cpu_ms: 0,
            });
            self.procs.last_mut().unwrap()
        }
        fn get(&self, pid: i32) -> Option<&Proc> {
            self.procs.iter().find(|p| p.pid == pid)
        }
    }

    impl Proc {
        fn args(&mut self, args: &[&str]) {
            self.args = Some(args.iter().map(|s| (*s).to_owned()).collect());
        }
    }

    impl ProcSource for Fake {
        fn pids(&mut self, out: &mut Vec<i32>) {
            out.clear();
            out.extend(self.procs.iter().map(|p| p.pid));
        }
        fn usage(&self, pid: i32) -> Option<Usage> {
            self.get(pid).filter(|p| p.mib > 0).map(|p| Usage {
                footprint: p.mib << 20,
                start: p.start,
                started_ns: p.start,
                cpu_ns: p.cpu_ms * 1_000_000,
            })
        }
        fn responsible(&self, pid: i32) -> Option<i32> {
            self.lookups.set(self.lookups.get() + 1);
            self.get(pid).and_then(|p| p.owner)
        }
        fn path(&self, pid: i32) -> Option<String> {
            self.get(pid).and_then(|p| p.path.clone())
        }
        fn info(&self, pid: i32) -> Option<(i32, String)> {
            self.get(pid).map(|p| (p.ppid, p.path.as_deref().map(basename).unwrap_or("").chars().take(16).collect()))
        }
        fn args(&self, pid: i32) -> Option<Vec<String>> {
            self.get(pid).and_then(|p| p.args.clone())
        }
        fn now(&self) -> u64 {
            self.clock.get()
        }
    }

    fn top(f: Fake, n: usize) -> Vec<(String, u64, u32)> {
        let mut s = AppSampler::new(f);
        s.sample(n).memory.into_iter().map(|a| (a.name, a.bytes >> 20, a.processes)).collect()
    }

    fn row(name: &str, mib: u64, n: u32) -> (String, u64, u32) {
        (name.to_owned(), mib, n)
    }

    const CHROME: &str = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
    const RENDERER: &str = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
    const GHOSTTY: &str = "/Applications/Ghostty.app/Contents/MacOS/ghostty";
    const CODE: &str = "/Applications/Visual Studio Code.app/Contents/MacOS/Electron";
    const NODE: &str = "/Users/me/.nvm/versions/node/v24/bin/node";

    #[test]
    fn outermost_app_takes_the_first_real_bundle() {
        assert_eq!(outermost_app(RENDERER), Some(("/Applications/Google Chrome.app", "Google Chrome")));
        assert_eq!(outermost_app("/usr/bin/node"), None);
        assert_eq!(outermost_app("/x/.app/Contents/y"), None);
        assert_eq!(outermost_app("/Users/me/code/admin.app/node_modules/.bin/vite"), None);
    }

    #[test]
    fn helpers_add_up_under_their_app() {
        let mut f = Fake::default();
        f.add(10, 1, 500, Some(10), CHROME);
        f.add(11, 10, 300, Some(10), RENDERER);
        f.add(12, 1, 200, None, RENDERER); // no responsibility: the path still says Chrome
        assert_eq!(top(f, 3), [row("Google Chrome", 1000, 3)]);
    }

    #[test]
    fn what_is_typed_at_a_shell_counts_under_the_command() {
        let mut f = Fake::default();
        f.add(20, 1, 100, Some(20), GHOSTTY);
        f.add(21, 20, 5, Some(20), "/usr/bin/login");
        f.add(22, 21, 5, Some(20), "/bin/zsh");
        f.add(23, 22, 300, Some(20), "/Users/me/.cargo/bin/cargo");
        f.add(24, 23, 2000, Some(20), "/Users/me/.rustup/toolchains/x/bin/rustc");
        f.add(25, 22, 400, Some(20), "/Users/me/.local/share/claude/versions/2.1.345").args(&["claude"]);
        f.add(26, 25, 250, Some(20), NODE).args(&["node", "/u/node_modules/chrome-devtools-mcp/build/src/index.js"]);
        let rows = top(f, 5);
        assert_eq!(
            rows,
            [
                row("cargo", 2300, 2),
                row("claude", 650, 2),
                row("Ghostty", 100, 1),
                row("login", 5, 1),
                row("zsh", 5, 1)
            ]
        );
    }

    #[test]
    fn an_editor_terminal_is_a_shell_too_but_its_own_helpers_stay() {
        let mut f = Fake::default();
        f.add(30, 1, 400, Some(30), CODE);
        f.add(31, 30, 300, Some(30), "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)");
        f.add(32, 31, 200, Some(30), "/Users/me/.vscode/extensions/rust-analyzer/server/rust-analyzer");
        f.add(33, 30, 5, Some(30), "/bin/zsh");
        f.add(34, 33, 900, Some(30), NODE).args(&["node", "/u/app/node_modules/.bin/next", "dev"]);
        // The shell itself is the editor's; what is typed into it is not.
        assert_eq!(top(f, 3), [row("Visual Studio Code", 905, 4), row("next", 900, 1)]);
    }

    #[test]
    fn daemons_are_named_after_their_script_and_keep_their_children() {
        let mut f = Fake::default();
        f.add(40, 1, 600, Some(40), NODE).args(&["node", "/u/lib/node_modules/paperclipai/dist/index.js"]);
        f.add(41, 40, 100, Some(40), NODE).args(&["node", "/u/x/worker.js"]);
        f.add(42, 1, 50, Some(42), "/opt/homebrew/bin/python3.12").args(&["python3", "-u", "-m", "http.server"]);
        f.add(43, 1, 70, Some(43), NODE).args(&["node", "/u/tools/indexer/main.js"]);
        assert_eq!(top(f, 5), [row("paperclipai", 700, 2), row("indexer", 70, 1), row("http.server", 50, 1)]);
    }

    #[test]
    fn same_names_are_one_row() {
        let mut f = Fake::default();
        f.add(50, 1, 100, Some(50), "/u/claude/versions/2.1.345").args(&["claude"]);
        f.add(51, 1, 200, Some(51), "/u/claude/versions/2.1.351").args(&["claude"]);
        assert_eq!(top(f, 3), [row("claude", 300, 2)]);
    }

    #[test]
    fn unreadable_processes_are_counted_and_left_out() {
        let mut f = Fake::default();
        f.add(1, 0, 0, None, "/sbin/launchd"); // footprint 0 stands in for EPERM here
        f.add(60, 1, 10, None, "");
        let mut s = AppSampler::new(f);
        assert_eq!(s.sample(3).memory, [AppUsage { name: "pid 60".into(), bytes: 10 << 20, cpu: 0, processes: 1 }]);
        assert_eq!(s.unreadable(), 1);
    }

    #[test]
    fn groups_are_worked_out_twice_then_kept() {
        let mut f = Fake::default();
        f.add(10, 1, 500, Some(10), CHROME);
        f.add(11, 10, 300, Some(10), RENDERER);
        let mut s = AppSampler::new(f);
        s.sample(3);
        let first = s.source.lookups.get();
        s.sample(3);
        let second = s.source.lookups.get();
        assert_eq!(second, first * 2);
        s.sample(3);
        s.sample(3);
        assert_eq!(s.source.lookups.get(), second);
    }

    #[test]
    fn a_process_caught_before_exec_is_renamed_the_sweep_after() {
        let mut f = Fake::default();
        f.add(70, 1, 5, Some(70), "/bin/sh");
        let mut s = AppSampler::new(f);
        assert_eq!(s.sample(3).memory[0].name, "sh");
        s.source.procs[0].path = Some("/usr/local/bin/server".into());
        assert_eq!(s.sample(3).memory[0].name, "server");
    }

    #[test]
    fn a_reused_pid_is_grouped_again_and_gone_processes_are_forgotten() {
        let mut f = Fake::default();
        f.add(10, 1, 500, Some(10), CHROME);
        let mut s = AppSampler::new(f);
        assert_eq!(s.sample(3).memory[0].name, "Google Chrome");
        s.source.procs[0] = Proc { start: 2, mib: 7, path: Some("/usr/bin/vim".into()), ..s.source.procs[0].clone() };
        assert_eq!(s.sample(3).memory, [AppUsage { name: "vim".into(), bytes: 7 << 20, cpu: 0, processes: 1 }]);
        assert_eq!(s.seen.len(), 1);
    }

    #[test]
    fn ranking_is_largest_first_and_cut_at_top() {
        let mut f = Fake::default();
        for (pid, mib, path) in [(2, 10, "/a/one"), (3, 30, "/a/two"), (4, 20, "/a/three"), (5, 5, "/a/four")] {
            f.add(pid, 1, mib, Some(pid), path);
        }
        let names: Vec<_> = top(f, 3).into_iter().map(|r| r.0).collect();
        assert_eq!(names, ["two", "three", "one"]);
    }

    #[test]
    fn script_names() {
        let a = |v: &[&str]| script_name(&v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(a(&["node", "--max-old-space-size=4096", "/x/vite/bin/vite.js"]), Some("vite".into()));
        assert_eq!(a(&["node", "/x/node_modules/@scope/pkg/dist/index.js"]), Some("pkg".into()));
        assert_eq!(a(&["python3", "-m", "pytest"]), Some("pytest".into()));
        assert_eq!(a(&["node"]), None);
        assert!(is_interpreter("python3.12") && is_interpreter("node") && !is_interpreter("pythonista"));
    }

    #[test]
    fn cpu_is_the_time_used_between_sweeps_per_second() {
        let mut f = Fake::default();
        f.add(10, 1, 500, Some(10), CHROME);
        f.add(11, 10, 300, Some(10), RENDERER);
        f.add(20, 1, 900, Some(20), "/usr/local/bin/idle");
        let mut s = AppSampler::new(f);
        assert!(s.sample(3).cpu.is_empty());
        s.source.clock.set(2_000_000_000);
        s.source.procs[0].cpu_ms = 1000; // half a core over 2 s
        s.source.procs[1].cpu_ms = 4000; // two cores
        let r = s.sample(3);
        assert_eq!(r.cpu.len(), 1);
        assert_eq!((r.cpu[0].name.as_str(), r.cpu[0].cpu), ("Google Chrome", 250));
        assert_eq!(r.memory[0].name, "idle");
    }

    #[test]
    fn a_process_started_since_the_last_sweep_counts_all_its_cpu() {
        let mut f = Fake::default();
        f.add(10, 1, 50, Some(10), "/usr/bin/make");
        let mut s = AppSampler::new(f);
        s.source.clock.set(1_000_000_000);
        s.sample(3);
        s.source.clock.set(3_000_000_000);
        let p = s.source.add(11, 1, 100, Some(11), "/usr/bin/cc");
        p.start = 2_000_000_000; // started between the sweeps, 1 s of CPU since
        p.cpu_ms = 1000;
        let r = s.sample(3);
        assert_eq!((r.cpu[0].name.as_str(), r.cpu[0].cpu), ("cc", 50));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn samples_this_mac() {
        let mut s = AppSampler::default();
        let top = s.sample(3).memory;
        assert!(!top.is_empty());
        assert!(top.windows(2).all(|w| w[0].bytes >= w[1].bytes));
    }
}
