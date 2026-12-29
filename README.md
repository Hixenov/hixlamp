# HixLamp

The Caps Lock light calls you when Claude Code needs you. For Windows, Linux with KDE Plasma, and macOS (trial). Caps Lock itself is never switched, and the program never sees which keys you press.

| Light | Meaning |
| --- | --- |
| Blinks slowly | Claude is waiting for your answer |
| Two short flashes, a pause, again and again | Claude is done |
| As usual | Claude is working, or nothing is happening |

The blinking stops when you open the window with that session or press `Ctrl+Alt+L` (on a Mac `Control+Option+L`).

## Install

You need [Rust](https://rustup.rs).

**Windows**

```powershell
.\scripts\install.ps1
```

**HixOS:** the package `hixlamp`.

**macOS (trial: tested only on a virtual Mac, not on a real keyboard)**

```sh
./scripts/install-macos.sh
```

**Another Linux:** see `package()` in the [PKGBUILD](https://github.com/Hixenov/HixOS/blob/main/repo/hixlamp/PKGBUILD) for which file goes where. KWin answers the program only if `hixlamp.desktop` is in `/usr/share/applications` and names the full path. Without KDE the light works, but opening the window doesn't stop it.

Then click the key icon and choose "Подключить Claude Code". This adds hooks to `~/.claude/settings.json` and saves the previous version as `settings.before-hixlamp.json` next to it.

## Remove

1. In the menu choose "Отключить Claude Code", switch off the start at sign-in, then "Выход".
2. Delete the program's folder: `%USERPROFILE%\.hixlamp` on Windows, `~/.hixlamp` on a Mac. On HixOS remove the package and `~/.local/state/hixlamp`.

## If something is off

On Linux and macOS `hixlamp --status` prints what the program can see: the window in front, Caps Lock, and the light.

## Develop

`cargo test` runs everything that needs no keyboard; GitHub runs it on all three systems. `HIXLAMP_HOME` moves the program's folder, so a trial copy doesn't see real sessions. Quit the installed copy first: only one runs at a time. See [the design](docs/design.md) (Russian).

The idea comes from [Caps Pulse](https://github.com/ilyamiskov/caps-pulse) for Mac. No code, design or icons were taken from it.
