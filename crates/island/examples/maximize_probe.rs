//! measures which window events a maximize brings when the hook covers only one window's thread, and how many
//! arrive while the mouse just moves: `cargo run -p notchee --example maximize_probe -- <hwnd>`.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::cell::Cell;
use std::io::Write;
use std::sync::OnceLock;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::*;

static START: OnceLock<Instant> = OnceLock::new();
static TARGET: OnceLock<isize> = OnceLock::new();

thread_local! {
    static OTHER: Cell<u64> = const { Cell::new(0) };
    static ZOOMED: Cell<Option<bool>> = const { Cell::new(None) };
}

fn log(what: &str) {
    let t = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{t:9.3}s  {what}");
    let _ = out.flush();
}

extern "system" fn event(_: HWINEVENTHOOK, kind: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    let target = HWND(*TARGET.get().unwrap() as _);
    if hwnd == target && object == OBJID_WINDOW.0 && child == 0 {
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        if ZOOMED.replace(Some(zoomed)) != Some(zoomed) {
            log(&format!("event {kind:#x} on the window: zoomed={zoomed} (other events so far: {})", OTHER.get()));
        }
    } else {
        OTHER.set(OTHER.get() + 1);
    }
}

fn main() {
    START.get_or_init(Instant::now);
    let raw: isize = std::env::args().nth(1).and_then(|a| a.parse().ok()).expect("window handle");
    TARGET.get_or_init(|| raw);
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(HWND(raw as _), Some(&mut pid));
        let hook = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(event),
            pid,
            thread,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        log(&format!("hooked thread {thread}: {}", !hook.is_invalid()));
        let mut msg = MSG::default();
        SetTimer(None, 0, 20_000, None);
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER {
                break;
            }
            DispatchMessageW(&msg);
        }
        log(&format!("other events: {}", OTHER.get()));
    }
}
