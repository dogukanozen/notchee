//! measures Raw Input lock-key events without logging keys: `cargo run -p notchee --example lock_probe`.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::ffi::c_void;
use std::io::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL};
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

static START: OnceLock<Instant> = OnceLock::new();
const RECHECK: usize = 1;
const STATS: usize = 2;

thread_local! {
    static DOWN: RefCell<HashSet<u16>> = RefCell::new(HashSet::new());
    static COUNT: Cell<u64> = const { Cell::new(0) };
    static SPENT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static WORST: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    static PENDING: Cell<u16> = const { Cell::new(0) };
}

fn log(what: &str) {
    let t = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{t:9.3}s  {what}");
    let _ = out.flush();
}

fn lock_name(vk: u16) -> Option<&'static str> {
    match vk {
        v if v == VK_CAPITAL.0 => Some("Caps"),
        v if v == VK_NUMLOCK.0 => Some("Num"),
        v if v == VK_SCROLL.0 => Some("Scroll"),
        _ => None,
    }
}

fn toggled(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) & 1 != 0 }
}

unsafe fn on_input(hwnd: HWND, lparam: LPARAM) {
    let t0 = Instant::now();
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(lparam.0 as _),
            RID_INPUT,
            Some(&mut raw as *mut _ as *mut c_void),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || raw.header.dwType != RIM_TYPEKEYBOARD.0 {
        return;
    }
    let kb = unsafe { raw.data.keyboard };
    let up = kb.Flags as u32 & RI_KEY_BREAK != 0;
    let repeat = DOWN.with_borrow_mut(|d| {
        if up {
            d.remove(&kb.VKey);
            false
        } else {
            !d.insert(kb.VKey)
        }
    });
    let state = lock_name(kb.VKey).map(|name| (name, toggled(kb.VKey)));
    let spent = t0.elapsed();
    COUNT.set(COUNT.get() + 1);
    SPENT.set(SPENT.get() + spent);
    WORST.set(WORST.get().max(spent));
    if let Some((name, on)) = state {
        let what = if up {
            "released"
        } else if repeat {
            "repeat"
        } else {
            "pressed"
        };
        log(&format!("{name} {what}  GetKeyState={on}  ({} µs)", spent.as_micros()));
        if !up && !repeat {
            PENDING.set(kb.VKey);
            unsafe { SetTimer(Some(hwnd), RECHECK, 50, None) };
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_INPUT => unsafe { on_input(hwnd, lparam) },
        WM_TIMER if wparam.0 == RECHECK => unsafe {
            let _ = KillTimer(Some(hwnd), RECHECK);
            let vk = PENDING.get();
            log(&format!("  50 ms later {} GetKeyState={}", lock_name(vk).unwrap_or("?"), toggled(vk)));
        },
        WM_TIMER if wparam.0 == STATS => {
            let n = COUNT.replace(0);
            if n > 0 {
                let spent = SPENT.replace(Duration::ZERO);
                let worst = WORST.replace(Duration::ZERO);
                log(&format!(
                    "last 10 s: {n} messages, average {:.1} µs, max {} µs",
                    spent.as_secs_f64() * 1e6 / n as f64,
                    worst.as_micros()
                ));
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn main() -> Result<()> {
    START.get_or_init(Instant::now);
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("NotcheeLockProbe");
        RegisterClassW(&WNDCLASSW {
            hInstance: instance.into(),
            lpfnWndProc: Some(wndproc),
            lpszClassName: class,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Notchee lock probe"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let keyboard = RAWINPUTDEVICE { usUsagePage: 0x01, usUsage: 0x06, dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd };
        RegisterRawInputDevices(&[keyboard], size_of::<RAWINPUTDEVICE>() as u32)?;
        SetTimer(Some(hwnd), STATS, 10_000, None);
        log(&format!(
            "start Caps={} Num={} Scroll={}",
            toggled(VK_CAPITAL.0),
            toggled(VK_NUMLOCK.0),
            toggled(VK_SCROLL.0)
        ));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
