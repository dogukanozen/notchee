//! reads every tool's usage once and, for the given seconds, logs when their activity folders change:
//! `cargo run -p notchee --example usage_probe -- 120`. Prints parsed values only, never tokens or raw answers.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notchee_core::settings::AiWindow;
use notchee_core::usage::{
    Tool, Usage, claude_org, claude_token, grok_token, parse_antigravity, parse_claude, parse_claude_desktop,
    parse_codex, parse_grok,
};
use notchee_win::usage;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Threading::WaitForMultipleObjects;
use windows::core::HSTRING;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn show(tool: Tool, took: Duration, read: Result<Option<Usage>, String>) {
    let t = now();
    match read {
        Ok(Some(u)) => {
            let w = |w: Option<notchee_core::usage::Window>| match w {
                Some(w) => format!(
                    "used {:.1}% left {}% resets in {}",
                    w.used,
                    w.remaining(),
                    w.resets_at.map_or("-".into(), |r| format!("{}s", r as i64 - t as i64))
                ),
                None => "not running".into(),
            };
            if tool == Tool::Antigravity {
                println!(
                    "{:>11} {:>5}ms gemini (5h: {} | weekly: {}) | other (5h: {} | weekly: {}) | five-hour ring {:?} | weekly ring {:?}",
                    tool.name(),
                    took.as_millis(),
                    w(u.gemini.five_hour),
                    w(u.gemini.weekly),
                    w(u.other.five_hour),
                    w(u.other.weekly),
                    u.shown(AiWindow::FiveHour, t),
                    u.shown(AiWindow::Weekly, t)
                );
            } else if tool == Tool::Grok {
                println!(
                    "{:>11} {:>5}ms cursor models: {} | other models: {} | ring {:?}",
                    tool.name(),
                    took.as_millis(),
                    w(u.monthly.cursor),
                    w(u.monthly.other),
                    u.shown(AiWindow::FiveHour, t)
                );
            } else {
                println!(
                    "{:>11} {:>5}ms five-hour: {} | weekly: {} | five-hour ring {:?} | weekly ring {:?}",
                    tool.name(),
                    took.as_millis(),
                    w(u.five_hour),
                    w(u.weekly),
                    u.shown(AiWindow::FiveHour, t),
                    u.shown(AiWindow::Weekly, t)
                );
            }
        }
        Ok(None) => println!("{:>6} {:>5}ms answer didn't parse", tool.name(), took.as_millis()),
        Err(e) => println!("{:>6} {:>5}ms failed: {e}", tool.name(), took.as_millis()),
    }
}

fn reason(f: usage::Failure) -> String {
    match f.retry_after {
        Some(s) => format!("{} (retry after {s} s)", f.reason),
        None => f.reason,
    }
}

fn read(tool: Tool) {
    let start = Instant::now();
    let result = match tool {
        Tool::Claude => {
            let ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
            let credentials = usage::claude_credentials().unwrap_or_default();
            match claude_token(&credentials, ms) {
                Some(token) => usage::claude_usage(&token).map(|b| parse_claude(&b)).map_err(reason),
                None => {
                    println!("claude: no valid token, reading the desktop app's note");
                    usage::claude_desktop_history()
                        .map(|t| parse_claude_desktop(&t, claude_org(&credentials, ms).as_deref(), now()))
                        .ok_or_else(|| "no note from the desktop app".into())
                }
            }
        }
        Tool::Codex => match usage::codex_exe() {
            Some(exe) => usage::codex_usage(&exe).map(|l| parse_codex(&l, now())),
            None => Err("codex.exe not found".into()),
        },
        Tool::Antigravity => usage::antigravity_usage().map(|b| parse_antigravity(&b)),
        Tool::Grok => match usage::grok_credentials().and_then(|c| grok_token(&c, now())) {
            Some(token) => usage::grok_usage(&token).map(|b| parse_grok(&b)).map_err(reason),
            None => Err("no valid token".into()),
        },
    };
    show(tool, start.elapsed(), result);
}

fn main() {
    let seconds: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    println!("codex: {:?}", usage::codex_exe());
    for tool in Tool::ALL {
        read(tool);
    }
    if seconds == 0 {
        return;
    }
    let dirs: Vec<(Tool, PathBuf)> = [
        (Tool::Claude, usage::claude_activity()),
        (Tool::Codex, usage::codex_activity()),
        (Tool::Antigravity, usage::antigravity_activity()),
    ]
    .into_iter()
    .filter_map(|(t, d)| Some((t, d?)))
    .chain(usage::grok_activity().into_iter().map(|d| (Tool::Grok, d)))
    .collect();
    let mut handles: Vec<(Tool, HANDLE)> = Vec::new();
    for (tool, dir) in &dirs {
        let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
        match unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), true, filter) } {
            Ok(h) => handles.push((*tool, h)),
            Err(e) => println!("{:>6} can't watch {}: {e}", tool.name(), dir.display()),
        }
    }
    let start = Instant::now();
    let end = start + Duration::from_secs(seconds);
    let raw: Vec<HANDLE> = handles.iter().map(|(_, h)| *h).collect();
    while Instant::now() < end {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
        let r = unsafe { WaitForMultipleObjects(&raw, false, left) };
        if r == WAIT_TIMEOUT {
            break;
        }
        let i = (r.0 - WAIT_OBJECT_0.0) as usize;
        let Some((tool, h)) = handles.get(i) else { break };
        println!("{:>7.1}s {} folder changed", start.elapsed().as_secs_f32(), tool.name());
        let _ = unsafe { FindNextChangeNotification(*h) };
    }
    println!("after watching:");
    for tool in Tool::ALL {
        read(tool);
    }
}
