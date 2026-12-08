# <img src="assets/HeMiDock.png" width="40" height="40" alt=""> HeMiDock

[![Latest release](https://img.shields.io/github/v/release/Hemal1k/HeMiDock?label=release)](https://github.com/Hemal1k/HeMiDock/releases/latest) [![Downloads](https://img.shields.io/github/downloads/Hemal1k/HeMiDock/total)](https://github.com/Hemal1k/HeMiDock/releases) [![License: MIT](https://img.shields.io/github/license/Hemal1k/HeMiDock)](LICENSE) ![Windows 10 / 11](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4)

A replacement of the Windows taskbar for Windows 10 and 11: a dock with the apps, the notification area, status icons and the
clock, its own Start menu, a control center, a calendar with the notifications and a window manager. Light and dark.
Written in Rust: one small exe, fast to start, nothing else to install.

**[Download](https://github.com/Hemal1k/HeMiDock/releases/latest)** · [Project page](https://hemal1k.github.io/hemidock.html) · [Report a problem](https://github.com/Hemal1k/HeMiDock/issues)

![HeMiDock](.github/screenshot.png)

> The downloads are not code-signed, so Windows SmartScreen may warn the first time (More info → Run anyway). Each release has `SHA256SUMS.txt` to check them.

## Download

| File | For |
|---|---|
| `HeMiDock-Setup.exe` | The installer – just for you (no administrator) or for all users (Program Files), x64 or ARM64. It installs over an earlier HeMiDock and keeps its settings. New versions are offered by the app itself (or by [HeMi Launcher](https://github.com/Hemal1k/HeMiLauncher) when it is installed). |
| `HeMiDock-Portable.exe` | Just the program for x64; run it from any folder. Updates by hand – or by HeMi Launcher. |
| `HeMiDock-Portable-arm64.exe` | The same for Windows on ARM. |

Requirements: Windows 10 2004 or newer / Windows 11, x64 or ARM64. No runtime to install.

## Features

- **Dock** at any edge of the screen in place of the taskbar: pinned and running apps with window previews, magnification, the
  notification area, status icons (network, Bluetooth, volume, battery, keyboard language, microphone / camera / location in use,
  Windows Security, updates waiting), the clock, virtual desktops, system monitor, Recycle Bin, Downloads, Show desktop.
- **Top bar** (optional, like macOS) with the system menu, the active app and now playing.
- **Start menu** in three looks; search of apps, Windows settings, files, calculations and conversions; quick controls right in the results ("volume", "wifi", "power mode", "lock"…); quick search
  (Alt + Space); the Start button menu (Win + X).
- **Control center**: quick buttons, sound with a mixer of apps, brightness, battery and power mode, media (every app that plays, to switch between), Wi-Fi networks to connect to, Bluetooth devices – also adding new ones –, scheduled shutdown.
- **Calendar** with the notifications of Windows and the events of Outlook or an internet calendar.
- **Window manager**: zones, always on top, workspaces, rules for apps.
- **Keyboard shortcuts** for every action; settings with search, export / import and automatic backups.
- **English and Czech** – follows the language of Windows, or set it in Settings → General (shared with the other HeMi apps). The installer is in English and Czech too.

Settings are in `%AppData%\HeMi\HeMiDock`.

## Network

HeMiDock connects to the internet only for these:

- **Updates** – the GitHub API (`api.github.com`) for a newer release, when looking for updates is on (or on Check now), and GitHub for the download.
- **Weather** (off by default) – [Open-Meteo](https://open-meteo.com): the name of the city for the search, then its coordinates for the weather.
- **Currency conversion** – when you convert a currency in the search: the daily exchange rates of the European Central Bank (`ecb.europa.eu`), at most every 12 hours.
- **Internet calendar** – only the `.ics` address you enter.
- **Web pages pinned to the dock** – when you drop a web address on the dock: that page and its icon (`favicon.ico`), for the icon of the pin.

## Building

Needs [Rust](https://rustup.rs) (stable, MSVC target) on Windows.

```
cargo build --release
```

The exe is `build\release\HeMiDock.exe` (`.cargo\config.toml` sets the build folder and puts the C runtime inside the exe, so it
runs without the Visual C++ Redistributable). Stop a running dock first (`HeMiDock.exe --exit`) – only one runs at a time.
Such a build is a test build: it keeps its settings in `testdata\config` of the project and leaves the start at sign-in and the
updates alone. The released program is built with `--features app/production`.

Command line: `--open start|search|control|calendar|settings[:page]`, `--exit`, `--measure` (start times and load into the log).
Logs are written only in debug mode (Settings → About): `%AppData%\HeMi\HeMiDock\Logs`, one file a day (a new part after 1 MB),
kept for a week.

`release.ps1` builds the downloads into `build\dist` (needs [Inno Setup 6](https://jrsoftware.org/isinfo.php)): the installer
(`installer\HeMiDock.iss`) and the portable exe files (x64 and ARM64). A release published on GitHub runs the same script in
`.github\workflows\release.yml` and gets the files attached. The version is in `Cargo.toml`.

## Project

A Cargo workspace; the windows are plain Win32 windows on the compositor of Windows (`Windows.UI.Composition`), drawn with
Direct2D and DirectWrite.

| Crate | Contents |
|---|---|
| `crates\app` | The program: start-up, the dock, the top bar, Start, quick search, the control center, the calendar, the settings, updates. |
| `crates\ui` | Windows without a frame, drawing, text, animations synced to the screen, menus and controls. |
| `crates\shell` | The taskbar side of the shell: tray icons and app windows, app bar, task list, zones. |
| `crates\system` | The state of the PC for the status icons: network, Bluetooth, sound, battery, media, notifications. |
| `crates\logic` | Logic without Windows: apps and search, calculations and conversions, texts in two languages. |
| `crates\config` | The settings files (`settings.json` and the others) and their backups. |
| `installer` | The Inno Setup script of the installer. |

`notices.ps1` writes `assets\ThirdPartyNotices.txt` (Settings → About → Licenses) from the crates in the exe.

Problems and ideas are welcome in [Issues](https://github.com/Hemal1k/HeMiDock/issues).

## License

[MIT](LICENSE). Parts of `crates\shell` follow [ManagedShell](https://github.com/cairoshell/ManagedShell) (Apache License 2.0,
see `assets\ManagedShell-LICENSE.txt`).
