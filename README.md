# HixLamp

Shows on the Caps Lock light what Claude Code is doing. For Windows. Caps Lock itself is never switched.

| Light | Meaning |
| --- | --- |
| Blinks slowly | Claude is working |
| Two short flashes, a pause, again and again | Claude is done or needs an answer |
| As usual | Nothing is happening |

The double flash stops when you open the window with that session or press `Ctrl+Alt+L`.

## Install

```powershell
.\scripts\install.ps1
```

Then click the key icon in the tray and choose "Подключить Claude Code". This adds hooks to `~/.claude/settings.json` and saves the previous version as `settings.before-hixlamp.json` next to it.

## Remove

1. In the tray menu choose "Отключить Claude Code", switch off "Запускать вместе с Windows", then "Выход".
2. Delete `%USERPROFILE%\.hixlamp`.

## Develop

`cargo test` runs everything that needs no keyboard. `HIXLAMP_HOME` moves the program's folder, so a trial copy doesn't see real sessions. See [the design](docs/design.md) (Russian).

The idea comes from [Caps Pulse](https://github.com/ilyamiskov/caps-pulse) for Mac. No code, design or icons were taken from it.
