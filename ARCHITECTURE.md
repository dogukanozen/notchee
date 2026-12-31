# Architecture

This document describes how Notchee is put together and the rules that keep it light and smooth. Read it before
your first change; it is short on purpose. Details live next to the code, in module docs (`//!`) and in the
tests.

## Bird's-eye view

Notchee is two programs that share one settings file:

- **The island** (`notchee.exe`) is a borderless, always-on-top window at the top of a screen. It builds a scene
  once on the Windows compositor (DWM through `Windows.UI.Composition`) and hands it ready-made animation curves.
  Static content is drawn into surfaces with Direct2D and DirectWrite, once per change. Data sources (media,
  audio, power, devices, clipboard…) push events to it; nothing polls.
- **The settings app** (`notchee-settings.exe`) is a Tauri 2 window (WebView2) with plain HTML, CSS and JavaScript.
  It runs only while open and writes `%APPDATA%\Notchee\settings.toml`. The island watches that file and applies
  changes live.
- **One exe, two roads.** Builds from GitHub run without a package; the Microsoft Store build runs inside an MSIX
  package. `win::package` asks for the package identity, and the settings folder (the package's `LocalState`),
  start with Windows (the manifest's `StartupTask`) and opening the settings app (by its AUMID) follow it. GitHub
  builds share one per-user install, `%APPDATA%\Notchee` and startup entry; the release channel (Stable or Nightly,
  `core::channel`) is fixed at build time only for display and update comparisons, so switching channels replaces
  the build in place.

Everything that can be decided without Windows lives in a platform-free core, where it is tested.

## Crates

```
crates/
  core/      notchee-core      platform-free: state, layout, spring motion, settings model, i18n, parsing
  win/       notchee-win       Windows work shared by both programs
  island/    notchee           the island executable
  settings/  notchee-settings  the settings app (Tauri)
locales/                       UI text, one folder per language, one file per area
```

Dependencies point one way: `island` and `settings` depend on `win` and `core`; `win` depends on `core`; `core`
depends on neither and never touches Windows APIs.

```mermaid
flowchart LR
  core["notchee-core (platform-free)"]
  win["notchee-win (shared Win32)"]
  island["notchee (island exe)"]
  settings["notchee-settings (Tauri UI)"]
  toml["settings.toml in AppData"]
  dwm["Windows.UI.Composition and Direct2D"]

  win --> core
  island --> win
  island --> core
  settings --> win
  settings --> core
  settings -. writes .-> toml
  toml -. watched by .-> island
  island --> dwm
```

### `core`

State and decisions, all unit-tested:

- Sizes in DIPs, layout of everything clickable (`content.rs`, `menu.rs`, `tools.rs`); drawing and hit testing
  both read from here.
- Motion: `spring.rs` describes movement (target + spring parameters) and samples it into keyframes.
- Media source picking and timeline (`media.rs`), audio, brightness, notices (cards), shelf, clipboard, usage
  parsing, wheel and touchpad accumulation (`wheel.rs`).
- Shell decisions: which mode the island shows, how it is concealed (`conceal.rs`), whether the window in front
  is fullscreen or maximized (`foreground.rs`), and deadlines turned into timer delays (`clock.rs`).
- `settings/`: one file per TOML table. Each carries its struct, its commented default text and its tests.
- `i18n.rs`: catalog loading, plurals, the `t!` macro and guard tests over the whole source tree.
- `tests/properties.rs`: property tests ([proptest](https://docs.rs/proptest)) for rules that must hold for any
  input: springs settle on their target, saving over any settings file reads back what was saved, Notchee's
  Claude Code hooks come and go leaving the user's own entries alone, and outside input never panics.

### `win`

Windows work needed by both programs: safe window calls (`window.rs`: posting messages, timers, visibility,
foreground, cursor), package identity (`package.rs`), the settings file store and folder watcher (`store.rs`),
start-with-Windows (`startup.rs`), the update check's request (`update.rs`),
display list, app list and icons, hotkeys, locale resolution, process helpers, AI tool readers (`usage.rs`,
`agent.rs`).

### `island`

Three folders; `main.rs` only declares them.

- `app/`: startup (`app::run`), the window procedure, shell state, the message **router**, message ids, the
  settings watcher and the `Feature` trait.
- `features/`: data sources, one file per feature, each implementing `Feature`.
- `scene/`: compositor regions (each with its own state struct, `build` and methods), `paint/` (the `Painter`,
  one file per region), theme, menu, and the measurement modes.

`examples/` holds probes: small programs that measure how a Windows API really behaves before code depends on it.
`tests/snapshot.rs` (with the `dev` feature) runs `--snapshot` on the built island and checks every sheet is drawn.

### `settings`

- `src/main.rs`: Tauri commands, single instance, file watcher → `settings-changed` event.
- `src/store.rs`: three-way save on top of `core::settings::write`.
- `ui/`: `bridge.js` (Tauri bridge; fake data in a plain browser), `app.js` (helpers, language, theme, navigation,
  saving), `pages/<page>.js`, `pics.js` (option illustrations), `style.css`.
- `scripts/`: UI tests and Windows automation (see [CONTRIBUTING.md](CONTRIBUTING.md#checks)).

## How things flow

**Startup.** `app::run` creates the window and the scene, then calls `start` on every feature in `features::ALL`.
A feature registers its own window messages and timers with `app::router` and starts its listener thread. Before
`app::run`, an installed GitHub build that already downloaded an update hands over to its installer and exits.

**Events.** Data sources listen on their own threads. They post to the window thread only when a shown value
changes, using a message number derived from the feature's name (`app::ids::message("name")`). The router hands
the message to the feature; the window procedure never grows a case per feature.

**Settings.** The settings app writes the file; the island's watcher parses it and calls `Feature::settings`
on each feature. A missing field takes its default, an unknown field is ignored, and a broken file keeps the
previous settings.

**Drawing.** Content is painted into surfaces when it changes. Motion is computed in `core`, sampled into linear
keyframes and started on the compositor, which runs it even while the process is busy.

## Adding things

- **A feature:** a new file in `island/src/features/`, one alphabetical line in `features/mod.rs` (module and
  `ALL`), and an implementation of `Feature` (`start`, and `settings`, `explorer_restarted`, `stop` when needed).
  Register messages and timers from `start`. Do not edit the window procedure or the startup order. Logic that
  does not need Windows goes into `core` with tests.
- **A scene region:** its own file in `scene/` with a state struct, `build` and methods; its drawing in
  `scene/paint/`. Build order is paint order.
- **A setting:** the table's file in `core/settings/` (field, commented default text, test), then the control in
  the settings app page that owns it, then its label in `locales/en/<area>.json`.
- **UI text:** a key in `locales/en/<area>.json`, where the file name is the key's first segment (`timer.start`
  lives in `timer.json`). Use `t!("key")` in Rust and `t('key')` or `data-i18n` in the settings app. Keys must be
  literal strings so the guard tests can find them.
- **A language:** a new `locales/<tag>/` folder with the same files. No code changes.
- **A settings page:** `ui/pages/<name>.js` adds a setup function to `window.pages` and gets a `<script>` tag in
  `index.html` before `app.js`.

## Rules

These are the invariants reviewers check. Breaking one needs a measured reason in the pull request.

### Motion

- The process never produces animation frames. Motion is computed in `core`, then sampled into keyframes for the
  compositor (`core::spring::Motion`). The compositor's own springs and easing are not used.
- Motion is interruptible: when the target changes, the value continues from its current position and velocity;
  it never jumps.
- `core` describes motion, the scene only applies it. Thresholds are read from `core` constants, not copied into
  compositor expressions.
- The window does not resize during animation; the shape grows inside a fixed window.

### Lightness

- No work while idle: no polling, no periodic timers. Everything arrives as an event, and static content is drawn
  once per change.
- The only exceptions are user choices that come with a setting and stop while hidden: background adaptation and
  following the mouse. A new exception must be off by default.
- Wall-clock moments (a reset, a timer's end) are not left to relative waits alone: `SetTimer` and wait timeouts
  stop during Modern Standby. Re-arm from the wall clock when the display turns back on.
- Performance claims are measured (`--features dev` modes, probes,
  `crates/settings/scripts/measure.ps1`), not estimated. If a change moves idle cost, the README's performance
  numbers are measured again in the same pull request.

### Window and mouse

- Never steal focus, never show in the taskbar, always on top. The menu and typed time entry take focus and give
  it back to the previous window; cards and alerts never take it.
- Transparent areas pass clicks through: at rest the hit region is the body only.
- "Is the mouse inside" is decided against the target mode's body rectangle, not the window bounds.
- Every clickable element reacts to hover and press, and acts on release over itself (sliding off cancels).
  Elements the source does not allow look disabled and do not react.
- The wheel works only over areas that react to the mouse; horizontal scrolling turns pages anywhere on the open
  island.
- No action depends on input only some devices have. Everything works with left click, right click, two-finger
  scroll and the keyboard; extra mouse buttons are options.

### Sharpness

- The process is per-monitor DPI aware: sizes in DIPs, drawing at physical resolution.
- Text on transparent surfaces uses grayscale antialiasing; edges are always antialiased.
- The GPU device is created on the adapter driving the window's monitor.

### Shell state and threads

- Shell state lives in `Cell`s, not one `RefCell<App>`. Window calls send messages that re-enter the window
  procedure, and a nested borrow with `panic = "abort"` takes the process down.
- Custom messages, timers, visibility, foreground and cursor go through `notchee_win::window`; do not write new
  raw Win32 calls for them. `post` accepts only the `WM_APP` range, because system messages may carry pointers.

### `unsafe`

- Every `unsafe` block carries a one-sentence `// SAFETY:` comment saying why it is sound
  (`clippy::undocumented_unsafe_blocks` is enforced in CI). Probes in `examples/` are exempt.
- A function that reads a raw pointer (such as a message's `lparam`) is an `unsafe fn` with a `# Safety` section,
  and its caller explains why the contract holds.

### Text and errors

- UI text never appears in code; it comes from `locales/`. Source language is English, and code, logs, errors and
  tests are always English.
- Numbers and percentages are formatted through `i18n` (`percent`, `decimal`), never with `format!("{p}%")`.
- Text width depends on the language: measure, don't assume.
- Error lines go through `notchee_win::report!("[Tag] …")`: the debug console, and `notchee.log` next to the
  settings file, which a build without a console would otherwise lose. The file moves to `notchee.old.log` past
  256 KB, a panic leaves its message there, and About → Error log shows it. Lines never contain user content (song
  titles, clipboard text, file paths, window titles). In hot paths, report only changes.

### Other apps' data

- Notchee reads another app's files only for a feature the user turned on, and never writes them except its own
  entries (Claude Code hooks), which it removes when turned off.
- Tokens are never refreshed, stored or logged.
- Tool folders come from the tool's own environment variable (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GROK_HOME`) or the
  default under the user profile; paths are never tied to one machine.

## Out of scope

To keep the island small and local, these are not planned: weather and widget grids, free-form theme editors or
theme stores, AI-generated content, a full notification center, and integrations that need an account or OAuth
(calendars and similar belong to a future out-of-process plugin system).
