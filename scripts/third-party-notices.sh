#!/bin/sh
# Writes THIRD-PARTY-NOTICES.html: the licenses of every crate built into the `lowtide` binary
# (the dependency tree of crates/tui, through cargo-about with about.toml and about.hbs), and of
# the code in it from other projects, which about.hbs names itself.
# Needs cargo-about: `cargo install --locked cargo-about --features cli`.
# Usage: scripts/third-party-notices.sh [output file]
set -eu
cd "$(dirname "$0")/.."
out=${1:-THIRD-PARTY-NOTICES.html}
cargo about generate --manifest-path crates/tui/Cargo.toml --locked --fail about.hbs > "$out"
echo "wrote $out"
