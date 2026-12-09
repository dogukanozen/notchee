//! every key costs a `WM_INPUT`, so Raw Input is registered only while enabled.
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

use notchee_core::notice::{LockKey, LockPress, Notice};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CAPITAL, VK_NUMLOCK};
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::RI_KEY_BREAK;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static PRESS: RefCell<LockPress> = RefCell::new(LockPress::default());
}

pub fn register(hwnd: HWND, on: bool) {
    if ON.get() == on {
        return;
    }
    let device = RAWINPUTDEVICE {
        usUsagePage: 0x01,
        usUsage: 0x06,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { hwnd } else { HWND::default() },
    };
    // SAFETY: device is a local passed with its size.
    match unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) } {
        Ok(()) => {
            ON.set(on);
            PRESS.take();
        }
        Err(e) => notchee_win::report!(
            "[Locks] keyboard listener {}: {e}",
            if on { "failed to start" } else { "failed to stop" }
        ),
    }
}

pub fn input(lparam: LPARAM) -> Option<Notice> {
    let mut raw = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: raw is a local passed with its size; a stale input handle makes the call fail.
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
        return None;
    }
    // SAFETY: dwType was checked to be RIM_TYPEKEYBOARD, so the keyboard variant is the active one.
    let kb = unsafe { raw.data.keyboard };
    let key = match kb.VKey {
        v if v == VK_CAPITAL.0 => LockKey::Caps,
        v if v == VK_NUMLOCK.0 => LockKey::Num,
        _ => return None,
    };
    let up = kb.Flags as u32 & RI_KEY_BREAK != 0;
    if !PRESS.with_borrow_mut(|p| p.key(key, up)) {
        return None;
    }
    // SAFETY: GetKeyState takes a plain value.
    let on = unsafe { GetKeyState(kb.VKey as i32) } & 1 != 0;
    Some(Notice::Lock { key, on })
}

pub struct Locks;

impl crate::app::feature::Feature for Locks {
    fn start(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        register(hwnd, settings.notices.lock_keys);
        crate::app::router::on(windows::Win32::UI::WindowsAndMessaging::WM_INPUT, |hwnd, _, lparam| {
            if let Some(n) = input(lparam) {
                crate::app::shell::with_scene(|s| s.notice(n));
                crate::app::topmost::check(hwnd);
            }
            None
        });
    }

    fn settings(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        register(hwnd, settings.notices.lock_keys);
    }
}
