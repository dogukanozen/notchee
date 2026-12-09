use notchee_core::settings::{Hotkey, IslandSettings};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;

pub const VISIBILITY: i32 = 1;
pub const LOCK: i32 = 2;

pub fn register(hwnd: HWND, island: &IslandSettings) {
    one(hwnd, VISIBILITY, island.hotkey, "hide/show");
    // if both use the same combo, hide/show wins.
    let lock = island.lock_hotkey.filter(|h| Some(*h) != island.hotkey);
    if lock.is_none() && island.lock_hotkey.is_some() {
        notchee_win::report!("[Shell] lock shortcut equals hide/show, not registered");
    }
    one(hwnd, LOCK, lock, "lock");
}

fn one(hwnd: HWND, id: i32, hotkey: Option<Hotkey>, name: &str) {
    // SAFETY: hotkeys belong to the island window on its thread.
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
    }
    let Some(h) = hotkey else { return };
    if !notchee_win::hotkey::register(Some(hwnd), id, h) {
        notchee_win::report!("[Shell] {name} shortcut registration failed ({h}); another app may be using it");
    }
}

pub struct Hotkeys;

impl crate::app::feature::Feature for Hotkeys {
    fn start(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        register(hwnd, &settings.island);
        crate::app::router::on(windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY, |hwnd, wparam, _| {
            match wparam.0 as i32 {
                LOCK => {
                    crate::app::shell::with_scene(|s| s.set_locked(!s.locked()));
                }
                _ => crate::app::shell::toggle_hidden(hwnd),
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }

    fn settings(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        register(hwnd, &settings.island);
    }
}
