# Contributing to Notchee

Thanks for your interest in Notchee. This guide covers how to report problems, set up a build, run the checks
and send a pull request. For how the code is organized and the rules it follows, read
[ARCHITECTURE.md](ARCHITECTURE.md) first.

## Before you start

**Open an issue before a pull request.** Every pull request links the issue it addresses with `Closes #<number>`
in its description; without one, a check fails and the pull request cannot be merged. For a bug, the report itself
is enough. For a feature or a larger change, wait until a maintainer agrees on the issue (it gets the `accepted`
label) before writing code: a pull request for a change nobody agreed on will likely be closed, and that is wasted
work for you.

- **Bugs:** search the existing issues, then open one with the bug template. The Windows build, your displays
  (count and scaling) and the steps that trigger it matter most.
- **Features:** describe the problem before the solution. Notchee aims to stay small, local and idle when you are
  not using it; check [Out of scope](ARCHITECTURE.md#out-of-scope) first.
- **Translations:** always welcome, and the only pull requests that need no issue, as long as they change nothing
  outside `locales/`. See [Translations](#translations).
- **Security issues:** do not open a public issue; follow [SECURITY.md](SECURITY.md).

## Use of AI

AI tools are welcome here, and parts of Notchee were written with them. The rules are about responsibility, not
the tool:

- **Disclose it.** Say in the pull request which tool you used and for what.
- **Understand it.** You must be able to explain every line you submit and how it interacts with the rest of the
  island without asking the AI. If you can't, the change is not ready.
- **Write to people yourself.** Issues, pull request descriptions and replies to reviewers are written by you.
  Using AI to translate or polish your own words is fine; pasting its answers is not.
- **No autonomous agents.** Pull requests and issues opened by an agent without a human driving it will be
  closed.
- **Verify on the desktop.** A green build does not prove that something looks or feels right. Run it and say
  what you tried.

Coding agents should read [AGENTS.md](AGENTS.md); it points them at the rules in this repository.

## Development setup

You need:

- Windows 10 1809 or later, or Windows 11.
- The latest stable [Rust](https://rustup.rs) with the MSVC toolchain, and Visual Studio Build Tools with the
  "Desktop development with C++" workload (MSVC and the Windows SDK).
- [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (preinstalled on Windows 11).
- [Node.js](https://nodejs.org) 22 or later, only for the settings app's UI tests and formatting. Building does not
  need Node; the UI is embedded by `cargo build`.

```powershell
git clone https://github.com/dogukanozen/notchee
cd notchee
cargo build -p notchee -p notchee-settings
.\target\debug\notchee.exe
```

- Debug builds keep a console window for error output; release builds have none.
- While the island runs, its exe is locked and the next build fails to replace it. Quit it from the tray menu or
  run `taskkill /IM notchee.exe`.
- The island and the settings app share `%APPDATA%\Notchee\settings.toml`. Back it up before experimenting if you
  use Notchee day to day.

## Checks

CI (`.github/workflows/ci.yml`) runs these checks, and a pull request must pass all of them:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo check --workspace --release --locked
$env:RUSTDOCFLAGS = '-D warnings'; cargo doc --workspace --no-deps --all-features --locked
node crates/settings/scripts/ui.test.cjs
npx --yes prettier@3 --check crates/settings/ui/*.js crates/settings/ui/pages/*.js crates/settings/ui/style.css crates/settings/scripts/ui.test.cjs
```

Other jobs in the same workflow:

- `deny` runs `cargo deny check` (see `deny.toml`) to verify dependencies, licenses and advisories.
- `check (arm64)` runs the tests and the release check on Windows on Arm.
- `msrv` checks the workspace with the oldest Rust it supports, the `rust-version` in `Cargo.toml`. Raise both
  together.
- `coverage` measures line coverage with `cargo-llvm-cov` and shows it in the run's summary. It is a report, not a
  gate: aim the next test at what it shows untested.
- `lint` checks the workflows with `actionlint` and `zizmor`, and unused dependencies with `cargo-machete`.

`--all-features` includes the `dev` feature, so `cargo test` also draws the island's snapshot sheets and checks that
each one has something on it. CI keeps the sheets as the run's `snapshot` artifact; look at them when your change
touches drawing.

A weekly `scheduled` workflow runs clippy and the tests on the stable and beta toolchains, the tests against the
newest compatible dependencies, and the advisory check, so breakage that needs no pull request shows up early.

### Writing tests

- Logic goes into `core` with unit tests next to it. Code in `island` that only decides something (a mode, a size,
  a delay) is moved to `core` and tested there; `island` keeps the Windows calls.
- A rule that must hold for any input (no panic on a broken file, a path that always ends on its target) is a
  property test in `crates/core/tests/properties.rs`. A failing case is shrunk and printed; add it as a unit test
  when you fix it.

While working, run only what you touched, for example `cargo test -p notchee-core` or `cargo check -p notchee`,
and run the full set once before you push.

To format the settings app's JavaScript and CSS with Prettier (configuration in `.prettierrc.json`):

```powershell
npx --yes prettier@3 --write crates/settings/ui/*.js crates/settings/ui/pages/*.js crates/settings/ui/style.css crates/settings/scripts/ui.test.cjs
```

### Measuring

Performance and platform behavior are measured, not assumed:

- **Measurement modes** need the `dev` feature: `cargo run -p notchee --features dev -- <mode>`.
  - `--snapshot <dir> [lang]` draws the island's content (media page, side pages, cards, mixer) to PNGs in that
    language, without a screen. Shapes the compositor draws (the body, sliders) are not in them.
  - `--cycle N` opens and closes the island N times without the mouse, then exits.
  - `--bench-content` times content drawing.
- **Probes** in `crates/island/examples/` check how a Windows API really behaves before code relies on it:
  `cargo run -p notchee --example media_probe`.
- **Settings app scripts** in `crates/settings/scripts/` (run with `pwsh` against a release build):
  - `drive.ps1` drives the window through UI Automation and restores your settings afterwards.
  - `measure.ps1` measures startup time, memory and exe size.
  - `icon.ps1` renders `icons/*.svg` into `icon.ico`, Nightly's violet `icon-nightly.ico` and the MSIX images in
    `packaging/assets` after an icon change.

If your change touches drawing, animation or idle behavior, include before and after numbers in the pull request.

### Releases

There are two channels. **Stable** goes to the Microsoft Store as an MSIX package and to GitHub releases as an
installer; **Nightly** is a GitHub pre-release built from `main` and never goes to the Store. Both GitHub channels
share one per-user install and settings folder, so switching channels replaces the build in place (`NOTCHEE_CHANNEL=nightly`
sets the build's channel identity, see `crates/core/src/channel.rs`). Which channel a build learns of updates from is
a setting, defaulting to the build's own channel; the workflows stamp each build with its time (`NOTCHEE_BUILT`) so
either build can compare itself with Nightly releases.

- The tag sets the version. Nobody bumps `Cargo.toml` by hand: the build writes the tag's version into the
  workspace, and once the release is out a bot commit (`chore: bump version to …`) brings `main` to it.
- `.github/workflows/store-train.yml` runs every Wednesday and Saturday at 17:17 UTC: the newest Nightly that has
  been out for three days becomes the next patch tag, its release is published, and the package goes to the Microsoft
  Store with the `feat` and `fix` commits since the last tag as "What's new". The repository variable `STORE_TRAIN=off`
  pauses it. If the previous Store submission is still in certification, the Store job fails; re-run it once that one
  is through.
- Minor and major releases are tagged by hand: pushing a `vX.Y.Z` tag runs `.github/workflows/release.yml`, which
  tests and builds both architectures and leaves a draft release with the installers, `SHA256SUMS`,
  `THIRD_PARTY_NOTICES.md`, a CycloneDX bill of materials and notes from the commits. A maintainer reviews the draft
  and publishes it; published releases cannot be changed. Once the repository variables `MSIX_IDENTITY_NAME`,
  `MSIX_PUBLISHER` and `MSIX_PUBLISHER_DISPLAY_NAME` hold the package identity from Partner Center, the same run
  leaves the Store's `.msixupload` as a workflow artifact; a hand-tagged release goes to the Store by hand.
- `.github/workflows/nightly.yml` runs every night and publishes `nightly-YYYYMMDD-HHMM` when `main` changed; it keeps
  the newest seven. A Nightly carries the next patch number after the last stable tag.
- Installers are unsigned and install per user, without an administrator prompt. The Store signs its package.
- Build them locally from release exes with `packaging/installer.ps1` (needs Inno Setup 6) and
  `packaging/msix.ps1` (needs the Windows SDK). Before a Store release, try the packaged build itself, since Nightly
  only covers the build without a package: `msix.ps1 -KeepLayout`, then
  `Add-AppxPackage -Register dist\msix\layout-x64\AppxManifest.xml` (Developer Mode).

The installers get a build provenance attestation, which anyone can check:

```powershell
gh attestation verify notchee-v0.1.0-windows-x64-setup.exe --repo dogukanozen/notchee
```

## Code style

- `rustfmt` with the repository settings (120 columns). Clippy must be clean with `-D warnings`.
- Every `unsafe` block has a `// SAFETY:` comment; see [`unsafe`](ARCHITECTURE.md#unsafe).
- Comments explain why, not what. Module docs (`//!`) say what a module is for in a sentence or two.
- Code, comments, logs, errors and tests are in English. UI text lives in `locales/`, never in code.
- Prefer the smallest change that fits the existing design. Follow the nearest existing code before inventing a
  new pattern, and put logic that does not need Windows into `core` with tests.
- New dependencies need a reason in the pull request. Reuse what the workspace already has.

## Translations

Each language is a folder under `locales/` with one JSON file per screen area. English (`locales/en`) is the
source.

1. Copy `locales/en` to `locales/<tag>` (for example `de` or `pt-BR`).
2. Translate the values, not the keys. Set `language.name` in `common.json` to the language's own name
   ("Deutsch").
3. Keep `{placeholders}` as they are. Plural messages use CLDR categories (`one`, `other`, …) for your language.
4. Run `cargo test -p notchee-core`; the tests catch unknown keys and placeholders.

A missing translation falls back to English, so a partial translation is still useful.

## Pull requests

- Link the issue with `Closes #<number>` (see [Before you start](#before-you-start)).
- Keep each pull request to one change. Refactors and behavior changes go in separate pull requests.
- Title in the [Conventional Commits](https://www.conventionalcommits.org) style used in the history, in the
  imperative: `feat: show a card when a Bluetooth device connects`, `fix: keep the timer after sleep`. A check
  enforces it, because pull requests are squash-merged and the title becomes the commit message.
- `main` only changes through reviewed pull requests: CI, the title check and the linked issue check must pass,
  and the code owner must approve.
- Describe what changed and why, and how you tested it: the checks, plus what you did on the desktop (displays,
  scaling, theme, touchpad or mouse).
- If the change is visible, attach a screenshot or a short recording.
- If you change a setting's behavior or a layout, update the settings app's preview and illustrations in the same
  pull request.

## License

Unless you explicitly state otherwise, any contribution you submit for inclusion in Notchee is licensed under the
[MIT license](LICENSE), without any additional terms or conditions.
