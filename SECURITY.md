# Security policy

## Supported versions

Only the latest release (currently `main`, pre-release) receives security fixes.

## Reporting a vulnerability

Please do not open a public issue. Report it privately through GitHub:
[**Report a vulnerability**](https://github.com/dogukanozen/notchee/security/advisories/new) (Security tab →
Advisories). Include the Notchee version, your Windows build, the steps to reproduce and what an attacker gains.

You will get an answer within a week. Once a fix is released, the advisory is published and you are credited
unless you prefer otherwise.

## Scope

Most useful are reports about the places where Notchee handles data that is not its own:

- reading AI tool tokens and calling their usage endpoints (`crates/win/src/usage.rs`),
- the Claude Code hooks it writes and the `--claude-hook` and `--uninstall` entry points (`crates/win/src/agent.rs`, `crates/island/src/main.rs`),
- files dropped on the shelf and clipboard contents,
- the settings file and the settings app's Tauri commands and content security policy.

Notchee runs with the user's own rights and never asks for elevation. Problems that require an attacker who can
already run code as that user, or change files in the user's profile, are generally out of scope.
