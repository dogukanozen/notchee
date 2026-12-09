# Agent guide

Instructions for AI coding agents working in this repository. Humans: the same rules are explained in
[CONTRIBUTING.md](CONTRIBUTING.md) and [ARCHITECTURE.md](ARCHITECTURE.md).

## Read first

- [ARCHITECTURE.md](ARCHITECTURE.md): crate boundaries, how to add a feature or setting, and the rules reviewers
  check. Read the sections for the area you are changing before editing.
- The module doc (`//!`) and tests of every file you touch.
- The nearest existing feature that does something similar. Match its shape instead of inventing a new one.

## Project in one paragraph

Notchee is a Windows-only island at the top of the screen, written in Rust. `crates/core` is platform-free and
holds state, layout, motion, settings and i18n, with tests. `crates/win` is shared Windows code. `crates/island`
is the island executable (`app/`, `features/`, `scene/`). `crates/settings` is a Tauri settings app with plain
HTML/CSS/JS in `ui/`. UI text lives in `locales/<tag>/<area>.json`.

## Commands

- Check one crate while working: `cargo check -p <crate>`, `cargo test -p notchee-core`.
- Before you finish, run the full gate once:
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
  - `cargo test --workspace --all-features --locked`
  - `cargo check --workspace --release --locked`
  - `cargo doc --workspace --no-deps --all-features --locked` with `RUSTDOCFLAGS=-D warnings`
  - `node crates/settings/scripts/ui.test.cjs`
  - `npx --yes prettier@3 --check crates/settings/ui/*.js crates/settings/ui/pages/*.js crates/settings/ui/style.css crates/settings/scripts/ui.test.cjs`
  - `cargo deny check` (when `cargo-deny` is installed)
- Settings app formatting: `npx --yes prettier@3 --write crates/settings/ui/*.js crates/settings/ui/pages/*.js crates/settings/ui/style.css crates/settings/scripts/ui.test.cjs`
- Do not build with `--release` unless measuring. If a build fails because `notchee.exe` is locked, the island is
  running; ask the user before stopping it.
- Never assume a clippy warning or test failure was already there; `main` is kept clean.
- `--all-features` turns on `dev`, so the test run includes `crates/island/tests/snapshot.rs`, which starts the
  island exe in snapshot mode. Rules that must hold for any input go in `crates/core/tests/properties.rs`.

## Hard rules

- **No polling, no periodic timers, no animation frames from the process.** Motion is described in `core`
  (`spring.rs`) and handed to the compositor as keyframes. Data arrives as events from a listener thread.
- **A feature is one file plus one line.** New file in `crates/island/src/features/`, one alphabetical line in
  `features/mod.rs` (module and `ALL`), implement `Feature`, and register messages and timers with `app::router`
  from `start`. Never add cases to the window procedure or change startup order. Message and timer numbers come
  from `app::ids::message("name")`; there is no central list.
- **Logic that does not need Windows goes into `core`, with tests.** `core` never imports `windows`.
- **Window calls go through `notchee_win::window`** (post, timers, visibility, foreground, cursor). `post` accepts
  only `WM_APP` messages.
- **Shell state uses `Cell`, not a shared `RefCell`.** Window calls re-enter the window procedure, and a nested
  borrow aborts the process (`panic = "abort"`).
- **Every `unsafe` block has a one-sentence `// SAFETY:` comment.** Functions that read raw pointers are
  `unsafe fn` with a `# Safety` section.
- **No UI text in code.** Add the key to `locales/en/<area>.json` (file name = first key segment), use
  `t!("literal.key")` in Rust and `t('literal.key')` or `data-i18n` in the settings app. Keys must be literal
  strings. Add the Turkish (`locales/tr`) value too when you can; missing values fall back to English.
- **Settings:** a new field goes into its table file in `crates/core/src/settings/` with its commented default
  text and a test. Unknown fields must stay ignored and broken files must keep the previous settings.
- **Errors only, through `report!("[Tag] …")`.** It prints to the debug console and appends to `notchee.log` next to
  the settings file (capped, one older file kept, never sent anywhere). Lines never contain user content (titles,
  clipboard, paths, window titles) or tokens, and nothing is logged only to say what happened. Measurement modes
  (`dev` feature) print their numbers to the console with `println!`/`eprintln!`.
- **Other apps' files are read only for features the user turned on**, and only Notchee's own entries are ever
  written. Never refresh, store or log a token.
- **No new dependencies** without a stated reason; prefer what the workspace already uses.
- **Keep the settings app's previews in step:** if you change layout, an icon or a setting's behavior, update
  `ui/pics.js` and the previews in the same change. Theme colors in `pics.js` mirror `Palette::resolve`.

## Style

- Follow `rustfmt.toml` (120 columns) and `.prettierrc.json`.
- Comments explain why, in plain English, starting lowercase like the existing ones. Do not narrate the code, and
  do not mention this conversation, prompts or earlier attempts in comments, commit messages or pull requests.
- Full words for names, early returns and `let ... else` over deep nesting, exhaustive `match` over `_` arms when
  new variants should be handled.
- Keep changes minimal. Do not reformat, rename or reorganize code you were not asked to touch.

## Verifying

- Tests and clippy prove the code builds and the logic holds. They do not prove that something looks right or
  that the mouse feels right. For any visible change, tell the user exactly what to check on the desktop instead
  of claiming it works.
- Use a probe in `crates/island/examples/` to measure an API's real behavior before relying on it, and the
  `--features dev` modes (`--snapshot`, `--cycle`, `--bench-content`) to measure drawing and animation.
- Back up `%APPDATA%\Notchee\settings.toml` before a test that changes settings, and restore it afterwards.

## Issues and pull requests

- Do not open issues or pull requests on your own. The human you work with opens them and writes the description.
- Work toward a pull request only for an existing issue, and for a feature only once it is labeled `accepted`. The
  pull request links it with `Closes #<number>`; a check fails without it.
- Commit messages follow the history: `feat: …`, `fix: …`, `chore: …`, imperative, lowercase, one line.
