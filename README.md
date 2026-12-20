# lowtide

Memory pressure of your Mac, in a terminal pane a few rows high.

If you keep Activity Monitor open just to watch the Memory Pressure graph, lowtide puts that
graph in a tmux pane instead, with CPU use drawn over it, the figures that explain both, and
the apps behind them.

```
 250% cargo         │ cpu  59%        │        ⢀⣀⠤⠔⠊⠉⠑⠢⣀ │  62% warning           │  7.3G claude
  19% claude        │ usr  33 sys  26 │ ⠉⠒⠤⣀⣀⠤⠒⠉⠁       ⠈⠢ │ used  14.7G/18.0G      │  6.0G Google Chrome
  11% Slack         │ load   7.3      │                  │ comp   5.6G swap   8.9G │  1.6G ChatGPT
```

- **The graph** draws two lines in braille, 0 to 100 %: memory pressure in the colour of its
  level (green, yellow, red, as in Activity Monitor), CPU in purple.
- **Left:** CPU use of all cores together, user and system, the load average, and the apps
  using the most CPU, in percent of one core as Activity Monitor shows it.
- **Right:** memory pressure, then the figures of Activity Monitor's Memory tab: used (app
  memory, wired and compressed together), comp (what the compressor occupies) and swap in
  use; then the apps holding the most memory.
- **Apps** add up the footprint of every process an app answers for, the figure of Activity
  Monitor's Memory column, so Chrome is one line and not thirty. What you start from a shell
  counts under the command you typed: a dev server under `next`, MCP servers under the
  `claude` session that started them, `rustc` under `cargo`.

lowtide itself stays out of the way: one thread, about 3 MB, well under 1 % of one core.

## Install

Requires macOS and Rust 1.88 or newer (the repository pins 1.93.0 for development, which
rustup fetches by itself). lowtide is not on crates.io; install it from a clone:

```sh
cargo install --locked --path crates/tui
```

## Use

```sh
lowtide                 # the screen; give it a pane 1 to 7 rows high
lowtide -n 5            # rank 5 apps
lowtide -i 2            # read every 2 seconds
lowtide --once          # one line of text
lowtide --tmux          # one line with tmux colours, for status-right
```

Keys: `q` quits, `z` / `Z` zoom the graph out and back in. A character column of the graph
holds two readings side by side, or 20, 120 or 600 when zoomed out.

The layout follows the pane:

| Rows | Memory figures                                        | CPU figures               | Apps per side (with `-n`) |
|------|-------------------------------------------------------|---------------------------|---------------------------|
| 1    | pressure, swap                                        | cpu                       | 1                         |
| 2    | + compressed                                          | + user and system         | 2                         |
| 3    | + used                                                | + load (1 minute)         | 3                         |
| 4    | swap shows its total                                  | load 1, 5, 15 min, cores  | up to 4                   |
| 5    | + the time a graph column stands for (`z` changes it) |                           | up to 5                   |
| 6, 7 | + cached files, wired                                 |                           | up to 6, 7                |

Three apps a side unless `-n` asks for more. When the pane narrows, the busiest apps go
first, then the memory apps, the CPU figures and the graph.

In tmux, a thin pane under your work:

```sh
tmux split-window -v -l 3 lowtide
```

or in the status bar:

```tmux
set -g status-right '#(~/.cargo/bin/lowtide --tmux)'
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
private macOS call looked up at run time. Without it lowtide groups by the app bundle on each
process's path.

## Licence

MIT or Apache-2.0, at your option.
