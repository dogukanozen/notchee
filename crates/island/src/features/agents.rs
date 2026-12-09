//! Claude Code's turns: its hooks leave a signal in the inbox, the island shows it as a card. The hooks are in
//! Claude Code's settings only while the card is on.

use std::cell::Cell;
use std::sync::Mutex;

use notchee_core::agent::{Signal, Turn};
use notchee_core::notice::Notice;
use notchee_core::settings::Settings;
use notchee_core::usage::Tool;
use notchee_win::agent;
use notchee_win::window::post;
use windows::Win32::Foundation::{HWND, LRESULT, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::core::HSTRING;

pub const WM_APP_AGENT: u32 = crate::app::ids::message("agents");

static READY: Mutex<Vec<Signal>> = Mutex::new(Vec::new());

thread_local! {
    /// what the hooks were last set to, so other settings changes leave Claude Code's file alone.
    static HOOKED: Cell<Option<bool>> = const { Cell::new(None) };
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

fn spawn(hwnd: HWND) {
    if WATCHING.replace(true) {
        return;
    }
    let raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("agents".into()).spawn(move || {
        let Some(dir) = agent::watched() else {
            notchee_win::report!("[Agent] can't make the inbox folder");
            return;
        };
        // SAFETY: the path is a nul-terminated string that outlives the call.
        let handle = match unsafe {
            FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME)
        } {
            Ok(h) => h,
            Err(e) => {
                notchee_win::report!("[Agent] can't watch the inbox: {e}");
                return;
            }
        };
        loop {
            // SAFETY: handle is the change notification opened above and never closed while the loop runs.
            if unsafe { WaitForSingleObject(handle, INFINITE) } != WAIT_OBJECT_0 {
                return;
            }
            // SAFETY: handle is the change notification opened above and never closed while the loop runs.
            if unsafe { FindNextChangeNotification(handle) }.is_err() {
                return;
            }
            let signals = agent::take();
            if !signals.is_empty() {
                READY.lock().unwrap().extend(signals);
                post(HWND(raw as _), WM_APP_AGENT, 0);
            }
        }
    });
}

fn apply(hwnd: HWND, on: bool) {
    if HOOKED.replace(Some(on)) == Some(on) {
        return;
    }
    let exe = notchee_win::package::island_command().filter(|_| on);
    if let Err(e) = agent::set_hooks(exe.as_deref()) {
        notchee_win::report!("[Agent] can't update Claude Code's settings: {e}");
    }
    if on {
        agent::clear();
        spawn(hwnd);
    }
}

pub struct AgentCards;

impl crate::app::feature::Feature for AgentCards {
    fn start(&self, hwnd: HWND, settings: &Settings) {
        crate::app::router::on(WM_APP_AGENT, |hwnd, _, _| {
            let signals = std::mem::take(&mut *READY.lock().unwrap());
            if crate::app::settings::current().notices.claude_code {
                if signals.iter().any(|s| s.turn == Turn::Done) {
                    crate::features::usage::turn_ended(Tool::Claude);
                }
                for s in signals {
                    crate::app::shell::with_scene(|scene| scene.notice(Notice::Agent { turn: s.turn, name: s.name }));
                    crate::app::topmost::check(hwnd);
                }
            }
            Some(LRESULT(0))
        });
        apply(hwnd, settings.notices.claude_code);
    }

    fn settings(&self, hwnd: HWND, settings: &Settings) {
        apply(hwnd, settings.notices.claude_code);
    }
}
