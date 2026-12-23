# lowtide

Memory pressure of your Mac, in a terminal pane a few rows high.

If you keep Activity Monitor open just to watch the Memory Pressure graph, lowtide puts that
graph in a tmux pane instead, with CPU or GPU use drawn over it, the figures that explain them,
and the apps behind them.

![lowtide in a pane five rows high: a build starts, memory pressure climbs from green through yellow to red while the Mac swaps, and falls back once the build ends](https://dokadev.github.io/lowtide/demo/hero.gif)

These are simulated values from a demo build of lowtide that is not shipped, marked DEMO on screen.

- **The graph** draws two lines in braille, 0 to 100 %: memory pressure in the colour of its
  level (green, yellow, red, as in Activity Monitor), and CPU in purple, or the GPU in pink after
  `g`. While the Neural Engine is at work its power is a third line, in sky blue; the top of the
  graph is 8 W for that one.
- **Left:** CPU use of all cores together, and of each kind of core on its own: `P` performance,
  `E` efficiency, `S` super, on Macs that have them. `gpu` is how busy the GPU is. `ane` is the
  power the Neural Engine draws, in watts: macOS does not say how busy it is. Then the load
  average, user and system, and the apps using the most CPU, in percent of one core as Activity
  Monitor shows it.
- **Right:** memory pressure, then the figures of Activity Monitor's Memory tab: used (app
  memory, wired and compressed together), comp (what the compressor occupies) and swap in
  use; then the apps holding the most memory.
- **Apps** add up the footprint of every process an app answers for, the figure of Activity
  Monitor's Memory column, so Chrome is one line and not thirty. What you start from a shell
  counts under the command you typed: a dev server under `next`, MCP servers under the
  `claude` session that started them, `rustc` under `cargo`.

lowtide itself stays out of the way: one thread, about 3 MB, well under 1 % of one core.

## Install

```sh
brew install dokadev/tap/lowtide
```

This installs a ready-made binary, for Apple Silicon Macs only. The same binary is in the
archive of each [release](https://github.com/DokaDev/lowtide/releases).

Or build it from source, on macOS with Rust 1.88 or newer (the repository pins 1.93.0 for
development, which rustup fetches by itself). lowtide is not on crates.io; install it from a
clone:

```sh
git clone https://github.com/DokaDev/lowtide
cd lowtide
cargo install --locked --path crates/tui
```

## Use

```sh
lowtide                 # the screen; give it a pane 1 to 7 rows high
lowtide -n 5            # rank 5 apps
lowtide -i 2            # read every 2 seconds
lowtide --no-mouse      # leave the mouse to the terminal
lowtide --once          # one line of text
lowtide --tmux          # one line with tmux colours, for status-right
```

Keys: `q` quits, `z` / `Z` zoom the graph out and back in, `g` draws the GPU in place of the CPU
and back, `m` turns the mouse off and on. A character column of the graph holds two readings side
by side, or 20, 120 or 600 when zoomed out, and then shows the highest.

Point at the graph with the mouse for the figures at that moment, and how long ago it was; zoomed
out they are the highest in that column, marked `max`. They go when the pointer leaves the graph or
rests for 5 seconds. While lowtide listens to the mouse, dragging selects no text in its pane (many
terminals still select with Shift or Option held; which key differs), and in tmux a drag or a right
click there does not open copy mode or the menu. `m` turns that off and on, `--no-mouse` starts
with it off. The wheel does nothing in lowtide, with or without it. In tmux, `set -g mouse on` lets
you point at lowtide from another pane; without it, lowtide's pane has to be the active one.

The layout follows the pane:

| Rows | Memory figures                                        | CPU figures                | Apps per side (with `-n`) |
|------|-------------------------------------------------------|----------------------------|---------------------------|
| 1    | pressure, swap                                        | cpu                        | 1                         |
| 2    | + compressed                                          | + each kind of core        | 2                         |
| 3    | + used                                                | + gpu, ane                 | 3                         |
| 4    | swap shows its total                                  | + load 1, 5, 15 min        | up to 4                   |
| 5    | + the time a graph column stands for (`z` changes it) | + user and system          | up to 5                   |
| 6, 7 | + cached files, wired                                 | + cores                    | up to 6, 7                |

A figure that this Mac does not give is left out, not shown as 0, and the next one moves up. In 1
or 2 rows `g` brings the GPU figure along with its line.

Three apps a side unless `-n` asks for more. When the pane narrows, the busiest apps go
first, then the memory apps, the CPU figures and the graph.

In tmux, a thin pane under your work:

```sh
tmux split-window -v -l 3 lowtide
```

![lowtide in a pane three rows high: memory pressure critical, a build at the top of both lists of apps](https://dokadev.github.io/lowtide/demo/small.png)

or in the status bar:

```tmux
set -g status-right '#(/opt/homebrew/bin/lowtide --tmux)'
set -g status-interval 5
```

tmux runs `#()` with its own `PATH`, so the full path is safest: the one above is Homebrew's, and
`cargo install` puts lowtide in `~/.cargo/bin`.

## What it cannot see

- **Other users' processes.** Without root, macOS does not tell one user the footprint of
  another's processes: root daemons, `WindowServer`, `kernel_task`. They are left out of the
  apps; the system-wide figures include them.
- **Apps add up to more than RAM.** A footprint counts compressed and swapped memory at full
  size. It says how much an app holds, not how much RAM it occupies.

Which app answers for a process comes from `responsibility_get_pid_responsible_for_pid`, a
private macOS call looked up at run time. Without it lowtide groups by the app bundle on each
process's path.

The power of the Neural Engine comes from IOReport, a private macOS library loaded at run time. On
macOS 27 its counter is at a place that depends on the chip, and lowtide has a table of those, from
[macmon](https://github.com/vladkens/macmon). On a chip that is not in the table, on a macOS newer
than 27, or without the library, there is no `ane`.

## The pictures

They are recorded with [VHS](https://github.com/charmbracelet/vhs) from the demo build (feature
`demo`: a simulated Mac, never shipped), again for each release. With `vhs`, `ttyd`, `ffmpeg` and
JetBrainsMono Nerd Font installed, `bash docs/demo/render.sh <out-dir>` makes them again, and
fails when a screen no longer matches its tape.

## Licence

MIT or Apache-2.0, at your option. The table of Neural Engine counters
(`crates/core/src/mac/clpc.rs`) is from macmon, under MIT.
