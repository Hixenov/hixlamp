# HixLamp implementation plan

**Goal:** a Windows tray app that shows Claude Code's state on the Caps Lock light.
**Spec:** [design.md](design.md). Executed inline, one commit per task.
**Stack:** Rust 2024, `windows-sys` 0.61 (raw Win32), `serde_json` with `preserve_order`. No other dependencies.

## Constraints

- One exe: `--hook` handles one event and exits with code 0 whatever happens; no arguments means tray mode.
- Never toggle Caps Lock. Change only the caps bit; keep Num and Scroll as they are.
- Never store prompts or answers. No network, no ports, no admin rights.
- `settings.json` changes only from the tray menu, after a backup; a file that can't be parsed is not touched.
- Build output goes to `%USERPROFILE%\.cache\hixlamp-target` (E: is exFAT and nearly full).

## Files

| File | Responsibility |
| --- | --- |
| `src/session.rs` | event JSON → action; sessions + acknowledgements → signal |
| `src/pattern.rs` | signal + elapsed time + real caps state → light on/off |
| `src/store.rs` | one small JSON file per session |
| `src/hooks.rs` | add/remove our hooks in Claude Code's settings |
| `src/process.rs` | ancestor processes, liveness, foreground window |
| `src/keyboard.rs` | find keyboards with lights, read/write the caps bit |
| `src/icon.rs`, `src/tray.rs` | icon, menu, timer, hotkey, autostart |

## Tasks

1. `session.rs`, `pattern.rs` with unit tests.
2. `store.rs`, `hooks.rs`, `--hook` mode with unit tests.
3. `process.rs`, `keyboard.rs`.
4. `icon.rs`, `tray.rs`.
5. Build and install scripts, README, live check against a real `claude` run with a separate settings file.

## Review focus

- Parallel tools: tool A finishes while B waits for permission. The `Notification` hook (`permission_prompt`) brings "asking" back.
- Late or repeated events must not revive a signal the user has already seen, unless the event is new.
- `settings.json` with other people's hooks on the same events: kept in order, untouched.
- Claude killed without `SessionEnd`: signal disappears because the process is gone; a reused process id doesn't count as alive.
- Caps/Num pressed while the light is blinking: the pattern goes on, and the real state comes back afterwards.
