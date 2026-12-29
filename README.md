<div align="center">

<img src="crates/settings/icons/icon.svg" width="96" alt="Notchee icon">

# Notchee

**A notch-style island for Windows.** Media, volume, brightness and small everyday tools at the top of your
screen, out of the way until your mouse goes there.

[![CI](https://github.com/dogukanozen/notchee/actions/workflows/ci.yml/badge.svg)](https://github.com/dogukanozen/notchee/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](#license)
![Windows 10 1809+ and 11](https://img.shields.io/badge/Windows-10%201809%2B%20%7C%2011-0078D4)

<a href="https://apps.microsoft.com/detail/9PGRNLJQQZZ7"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/store-badge-light.svg"><img src="docs/images/store-badge-dark.svg" height="48" alt="Download from the Microsoft Store"></picture></a>
&ensp;
<a href="https://github.com/dogukanozen/notchee/releases/latest"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/github-badge-light.svg"><img src="docs/images/github-badge-dark.svg" height="48" alt="Download from GitHub Releases"></picture></a>

<sub>Want the newest changes? Try a <a href="#install">Nightly build</a>.</sub>

<img src="docs/images/media.png" width="100%" alt="The open island under the top edge of the screen, showing the song that is playing with its progress, playback controls, a volume slider and three app shortcuts">

</div>

Notchee sits as a small pill at the top center of the screen. Move the mouse onto it and it springs open; move
away and it folds back. It is written in Rust on the Windows compositor, so animations stay smooth even when the
app is busy, and it does almost nothing while it waits: [about 0.3% of one CPU core and 32 MB of memory](#performance).

> [!NOTE]
> Notchee is in early development. You can also [build it from source](#build-from-source).

## Features

**Media**
- Now playing from any app that reports to Windows: cover art, title, controls and a progress bar you can drag
  to seek.
- When several apps are playing, it follows the one you are listening to.

**Volume and brightness**
- Replaces the built-in Windows volume and brightness indicators with its own.
- Sliders on the media page and a per-app volume mixer.

**Tools** (side pages)
- **Shelf:** drop files on the island, drag them out later.
- **Clipboard history:** text and images.
- **Timer.**
- **App shortcuts:** launch your favorite apps from the island.
- **System:** CPU and memory, sampled only while the page is visible (hidden by default).

<img src="docs/images/pages.png" width="100%" alt="Four side pages: clipboard history with text and an image, the timer at 15 minutes, and the Usage page with Claude, Codex and Antigravity rings in the dark and the light theme">

**Cards** that drop down for a moment and never steal focus: charging, low battery, Bluetooth devices,
Caps Lock and Num Lock, microphone and camera in use.

<img src="docs/images/cards.png" width="100%" alt="Six cards hanging from the top of the screen: volume, charging, a Bluetooth headset connected, Caps Lock on, Claude 5-hour usage at 60%, and a Claude Code turn finished">

**For developers** (all off by default)
- Remaining usage of Claude, Codex, Antigravity and Grok Build (with Cursor) as rings on the pill and on a Usage
  page, with cards when it runs low or resets.
- A card, and optionally a light along the screen's top edge, when Claude Code finishes a turn or waits for you.

**Make it yours**
- Arrange what the closed pill shows.
- Reorder or hide pages; notch or island shape; three sizes.
- 7 color themes and 6 glass themes (glass needs Windows 11), or follow the system.
- Choose the screen, or let it follow the mouse; hide it in fullscreen apps.
- English and Turkish.

All of this is set in a separate settings app, which only runs while it is open. A short tour shows the basics on
first run. See [Out of scope](ARCHITECTURE.md#out-of-scope) for what Notchee deliberately leaves out.

## Performance

An island is on screen all day, so what it costs while you are not using it matters most. All three apps below
were measured on the same laptop with their default settings, sitting idle:

```mermaid
xychart-beta
    title "Idle CPU, % of one core (lower is better)"
    x-axis ["Notchee", "WPF-based", "Electron-based"]
    y-axis "CPU %" 0 --> 6
    bar [0.3, 5.6, 3.5]
```

```mermaid
xychart-beta
    title "Memory, private working set in MB (lower is better)"
    x-axis ["Notchee", "WPF-based", "Electron-based"]
    y-axis "MB" 0 --> 200
    bar [32, 50, 185]
```

| Idle | Notchee | WPF-based alternative | Electron-based alternative |
|---|---|---|---|
| CPU (% of one core) | **0.3** | 5.6 | 3.5 |
| Memory, private working set | **32 MB** | 50 MB | 185 MB |
| Memory, working set | **90 MB** | 142 MB | 583 MB |
| Processes | **1** | 1 | 9 |

Where Notchee's CPU goes:

- **Waiting costs almost nothing.** There is no polling: media, volume, devices and the clipboard arrive as events
  from Windows. Nearly all of the 0.3% is *background adaptation*, which checks the color behind the closed island
  a few times a second so it can blend in. Turn it off in Theme and idle CPU drops below 0.1%.
- **Animations run in the Windows compositor, not in Notchee.** The motion is computed once and handed over as a
  curve, so the process does not draw frames. A full open and close costs about 11 ms of CPU in total.
- **Memory stays flat** at about 32 MB: one process, no browser engine. The settings app is separate and runs only
  while it is open.

<details>
<summary>How this was measured</summary>

- Laptop with an Intel Core i7-1185G7 (Iris Xe graphics), 32 GB RAM, Windows 11 (build 26300), one screen.
- December 2026, Notchee built from `main` in release mode; the Electron-based alternative is the current version
  from the Microsoft Store, the WPF-based alternative the latest release from its GitHub page (portable build).
- Each app ran with its default settings, no media playing and the mouse away from it. After a one-minute warm-up,
  three two-minute samples were taken and averaged. The WPF-based alternative was sampled while Notchee was also
  running; CPU and memory are counted per app, so the other app's work is not in its numbers.
- CPU and memory include every process the app starts (helpers and browser-engine children). Open and close
  cost comes from the `--cycle` mode described in [CONTRIBUTING.md](CONTRIBUTING.md#measuring).

</details>

## Requirements

- Windows 10 version 1809 or later, or Windows 11.
- [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) for the settings app (already
  installed on Windows 11).

## Install

Official builds come only from the channels listed here; a build from anywhere else is not from this project.

- **Stable:** from the [Microsoft Store](https://apps.microsoft.com/detail/9PGRNLJQQZZ7), which installs and
  updates it, or as an installer from the [latest release](https://github.com/dogukanozen/notchee/releases/latest):
  `notchee-v…-windows-x64-setup.exe` (`arm64` for Arm PCs).
- **Nightly:** built from `main` every night it has changed, as a
  [pre-release](https://github.com/dogukanozen/notchee/releases). Nightly builds can break. Download
  `notchee-nightly-…-windows-x64-setup.exe` (`arm64` for Arm PCs) and run it.

The installers are per user and need no administrator rights. They are not code-signed, so SmartScreen may warn
before the first run (**More info → Run anyway**); each release has a `SHA256SUMS` file and a build provenance
attestation to check the download against (`gh attestation verify <file> --repo dogukanozen/notchee`).

GitHub builds share one per-user install and settings folder; Nightly shows a violet icon to tell them apart. You can
switch between Stable and Nightly in place under **About → Update channel** (the Microsoft Store build stays on Store
updates). Uninstall from Windows **Settings → Apps**.

## Build from source

You need the latest stable [Rust](https://rustup.rs) with the MSVC toolchain (Visual Studio Build Tools with
the "Desktop development with C++" workload).

```powershell
git clone https://github.com/dogukanozen/notchee
cd notchee
cargo build --release --locked -p notchee -p notchee-settings
.\target\release\notchee.exe
```

`notchee.exe` is the island and `notchee-settings.exe` is the settings app; keep them in the same folder. To start
Notchee with Windows, turn on **Start with Windows** in the settings app.

## Usage

- **Open:** move the mouse to the island. It closes when the mouse leaves.
- **Switch pages:** scroll sideways (two-finger swipe on a touchpad).
- **Lock it closed:** right-click (configurable). While locked, the mouse doesn't open it; right-click again to
  unlock.
- **Hide and show:** <kbd>Win</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> (configurable).
- **Settings:** the gear on the open island, or the tray icon.

Settings live in `%APPDATA%\Notchee\settings.toml` (the Microsoft Store version keeps them in its own package
folder; *Show file* in the settings app opens it). The file is commented, and the island applies changes as soon
as it is saved, so you can also edit it by hand.

## Privacy

Notchee has no account, no telemetry and no analytics. Settings, caches and an error log stay in
`%APPDATA%\Notchee`. The log holds only what failed, never what you play, copy or open, and it leaves your PC only
if you attach it to a bug report. Notchee only reads the clipboard, media sessions and devices to show them to you.

Builds from GitHub ask `api.github.com` once a day whether a newer release is out, without a token or anything about
you; turn it off under About → Updates. The Microsoft Store version never asks: the Store updates it.

The developer features above are the only ones that read other apps' data, and only for the tools you turn on:

- **Claude usage** reads Claude Code's sign-in token from `.credentials.json` in its folder and asks
  `api.anthropic.com` for your usage. Without a valid one, it reads the percentages the Claude desktop app notes in
  `plan-usage-history.json`, only for the same account while Claude Code is signed in; the app's own sign-in is never
  read.
- **Codex usage** asks your installed Codex CLI (`codex app-server`) on this computer, also when you leave the ChatGPT
  app's window.
- **Antigravity usage** reads the running Antigravity server's local token and asks it on `127.0.0.1`.
- **Grok Build usage** reads Grok Build's sign-in token from `auth.json` in its folder and asks `api2.cursor.sh` for
  the usage of the Cursor account behind it.
- **Claude Code cards** add hooks to Claude Code's `settings.json`; turning them off, or uninstalling, removes only
  Notchee's own entries.

Tokens are never stored, refreshed or written to any log.

## Contributing

Questions, setup tips and ideas are welcome in
[GitHub Discussions](https://github.com/dogukanozen/notchee/discussions). Bug reports, translations and pull
requests are welcome too — start with [CONTRIBUTING.md](CONTRIBUTING.md); for how the code fits together, see
[ARCHITECTURE.md](ARCHITECTURE.md). If you work with an AI coding agent, it should read [AGENTS.md](AGENTS.md).

**Translations:** each language is a folder in [`locales/`](locales) (`English` — source, `Türkçe` — complete). Copy
`locales/en`, translate the values and build; no code changes are needed, and translation-only pull requests need no
issue.

## License

Licensed under the [MIT license](LICENSE).

Unless you explicitly state otherwise, any contribution you submit for inclusion in Notchee is licensed under the
MIT license, without any additional terms or conditions.

---

Notchee is an independent project and is not affiliated with Apple, Microsoft, Anthropic, OpenAI or Google.
Product names are trademarks of their owners.
