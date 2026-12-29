#!/usr/bin/env bash
# Runs HixLamp on a Mac with a stand-in for Claude Code. For the build machines
# of GitHub; on your own Mac use the menu item for testing the light.
set -euo pipefail

cargo build --locked
program=${CARGO_TARGET_DIR:-target}/debug/hixlamp
HIXLAMP_HOME=$(mktemp -d)
export HIXLAMP_HOME

"$program" --status
"$program" --try-light

"$program" &
pid=$!
sleep 3
kill -0 "$pid" || { echo "FAIL: it did not keep running"; exit 1; }
# The agent is the process that calls the hook: this script
echo '{"session_id":"one","hook_event_name":"Stop"}' | "$program" --hook
cat "$HIXLAMP_HOME"/sessions/*.json; echo
for _ in $(seq 12); do "$program" --status | tail -n 1; sleep 0.1; done
screencapture -x "${SCREENSHOT:-/tmp/hixlamp.png}" || true
"$program" --quit
for _ in $(seq 30); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
if kill -0 "$pid" 2>/dev/null; then echo "FAIL: it did not close"; exit 1; fi
"$program" --status
echo "ok"
