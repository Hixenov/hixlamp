# HixLamp

The Caps Lock light calls you when Claude Code needs you. For Windows. Caps Lock itself is never switched.

| Light | Meaning |
| --- | --- |
| Blinks slowly | Claude is waiting for your answer |
| Two short flashes, a pause, again and again | Claude is done |
| As usual | Claude is working, or nothing is happening |

The blinking stops when you open the window with that session or press `Ctrl+Alt+L`.

## Install

```powershell
.\scripts\install.ps1
```

Then click the key icon in the tray and choose "Подключить Claude Code". This adds hooks to `~/.claude/settings.json` and saves the previous version as `settings.before-hixlamp.json` next to it.

## Remove

1. In the tray menu choose "Отключить Claude Code", switch off "Запускать вместе с Windows", then "Выход".
2. Delete `%USERPROFILE%\.hixlamp`.

## Develop

`cargo test` runs everything that needs no keyboard. `HIXLAMP_HOME` moves the program's folder, so a trial copy doesn't see real sessions. Quit the installed copy first: only one runs at a time. See [the design](docs/design.md) (Russian).

The idea comes from [Caps Pulse](https://github.com/ilyamiskov/caps-pulse) for Mac. No code, design or icons were taken from it.
