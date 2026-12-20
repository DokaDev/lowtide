# tide

Memory pressure of your Mac, in a terminal pane a few rows high.

If you keep Activity Monitor open just to watch the Memory Pressure graph, tide puts that
graph in a tmux pane instead, with the figures that explain it and the apps holding the most.

```
         ▂▇ ▂▇ ▂▇ ▂▇ ▂▇ ▂▇ │  62% warning           │  4.0G Google Chrome
      ▃██▃██▃██▃██▃██▃██▃██ │ used  15.0G/18.0G      │  1.5G Slack
     ███████████████████████ │ comp   6.0G swap   7.5G │  900M claude
```

- **Pressure** is the kernel's own measure, and its colour is the kernel's own level: green,
  yellow, red, as in Activity Monitor.
- **used / comp / swap** follow Activity Monitor's Memory tab: used is app memory, wired and
  compressed together; comp is what the compressor occupies; swap is swap in use.
- **Apps** add up the footprint of every process an app answers for, the figure of Activity
  Monitor's Memory column, so Chrome is one line and not thirty. What you start from a shell
  counts under the command you typed: a dev server under `next`, MCP servers under the
  `claude` session that started them, `rustc` under `cargo`.

tide itself stays out of the way: one thread, about 3 MB, well under 1 % of one core.

## Install

Requires macOS and Rust 1.88 or newer (the repository pins 1.93.0 for development, which
rustup fetches by itself). tide is not on crates.io; install it from a clone:

```sh
cargo install --locked --path crates/tui
```

If you use fish with the Tide prompt, its `tide` function hides this `tide`: run
`command tide`, or give the binary another name when installing
(`cargo install --locked --path crates/tui --root ~/.local` and rename it).

## Use

```sh
tide                 # the screen; give it a pane 1 to 7 rows high
tide -n 5            # rank 5 apps
tide -i 2            # read every 2 seconds
tide --once          # one line of text
tide --tmux          # one line with tmux colours, for status-right
```

Keys: `q` quits, `z` / `Z` zoom the graph out and back in (1, 10, 60 or 300 readings per
column).

The layout follows the pane:

| Rows | Figures                                                   | Apps (with `-n`) |
|------|-----------------------------------------------------------|------------------|
| 1    | pressure, swap                                            | 1                |
| 2    | + compressed                                              | 2                |
| 3    | + used                                                    | 3                |
| 4    | swap shows its total                                      | up to 4          |
| 5    | + the time a graph column stands for (`z` changes it)     | up to 5          |
| 6, 7 | + cached files, wired                                     | up to 6, 7       |

Three apps are ranked unless `-n` asks for more. When the pane narrows the apps go first,
then the graph.

In tmux, a thin pane under your work:

```sh
tmux split-window -v -l 3 tide
```

or in the status bar:

```tmux
set -g status-right '#(~/.cargo/bin/tide --tmux)'
set -g status-interval 5
```

tmux runs `#()` with its own `PATH`, so the full path is safest.

## What it cannot see

- **Other users' processes.** Without root, macOS does not tell one user the footprint of
  another's processes: root daemons, `WindowServer`, `kernel_task`. They are left out of the
  apps; the system-wide figures include them.
- **Apps add up to more than RAM.** A footprint counts compressed and swapped memory at full
  size. It says how much an app holds, not how much RAM it occupies.
Which app answers for a process comes from `responsibility_get_pid_responsible_for_pid`, a
private macOS call looked up at run time. Without it tide groups by the app bundle on each
process's path.

## Licence

MIT or Apache-2.0, at your option.
