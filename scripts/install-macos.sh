#!/usr/bin/env bash
# Builds HixLamp, puts it into ~/.hixlamp and starts it. Needs Rust.
# Claude Code's settings are not touched: that is a menu item of the icon.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
cargo build --release --locked
folder=$HOME/.hixlamp
program=$folder/hixlamp
mkdir -p "$folder"
if [[ -x "$program" ]]; then "$program" --quit; sleep 1; fi
# A new file: macOS remembers the signature of the old one
rm -f "$program"
cp "${CARGO_TARGET_DIR:-target}/release/hixlamp" "$program"
nohup "$program" >/dev/null 2>&1 &
echo "HixLamp is running from $program"
