# HixLamp

The Caps Lock light calls you when Claude Code needs you. For Windows, Linux with KDE Plasma, and macOS (trial). Caps Lock itself is never switched, and the program never sees which keys you press.

| Light | Meaning |
| --- | --- |
| Blinks slowly | Claude is waiting for your answer |
| Two short flashes, a pause, again and again | Claude is done |
| As usual | Claude is working, or nothing is happening |

The blinking stops when you open the window with that session or press `Ctrl+Alt+L` (on a Mac `Control+Option+L`).

## Install

**HixOS:** `sudo pacman -Syu hixlamp`, then start HixLamp from the menu.

For the rest, take the file for your system from the [latest release](https://github.com/Hixenov/hixlamp/releases/latest).

**Windows:** the folder has to be a permanent one, Claude Code will call the program from there. In the folder with the downloaded file:

```powershell
Expand-Archive hixlamp-*-windows-x86_64.zip "$env:USERPROFILE\.hixlamp" -Force
& "$env:USERPROFILE\.hixlamp\hixlamp.exe"
```

The program isn't signed, so Windows may warn about it. If you would rather not trust a ready-made file, build it yourself, see below. To update, choose "Выход" in the menu first.

**Linux with KDE Plasma:**

```sh
sudo tar -C / -xzf hixlamp-*-linux-x86_64.tar.gz
```

Then start HixLamp from the menu. KWin answers the program only if `hixlamp.desktop` is in `/usr/share/applications` and names the full path. Without KDE the light works, but opening the window doesn't stop it.

**macOS (trial: tested only on a virtual Intel Mac, not on a real keyboard):** build it yourself, macOS stops unsigned programs that a browser downloaded. The file in the release is for those who know how to deal with that.

### Build it yourself

You need [Rust](https://rustup.rs). `.\scripts\install.ps1` on Windows and `./scripts/install-macos.sh` on a Mac build the program, put it in its folder and start it. For Linux see the [PKGBUILD](https://github.com/Hixenov/HixOS/blob/main/repo/hixlamp/PKGBUILD).

### Connect Claude Code

Click the key icon and choose "Подключить Claude Code". This adds hooks to `~/.claude/settings.json` and saves the previous version as `settings.before-hixlamp.json` next to it.

## Remove

1. In the menu choose "Отключить Claude Code", switch off the start at sign-in, then "Выход".
2. Delete the program's folder: `%USERPROFILE%\.hixlamp` on Windows, `~/.hixlamp` on a Mac. On HixOS remove the package and `~/.local/state/hixlamp`; on another Linux that folder and the files named by `tar -tzf` for the archive.

## If something is off

On Linux and macOS `hixlamp --status` prints what the program can see: the window in front, Caps Lock, and the light.

## Develop

`cargo test` runs everything that needs no keyboard; GitHub runs it on all three systems. `HIXLAMP_HOME` moves the program's folder, so a trial copy doesn't see real sessions. Quit the installed copy first: only one runs at a time. A tag `v*` builds the files and a draft release. See [the design](docs/design.md) (Russian).

The idea comes from [Caps Pulse](https://github.com/ilyamiskov/caps-pulse) for Mac. No code, design or icons were taken from it.
