use notchee_core::settings::{Hotkey, Key};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub fn register(hwnd: Option<HWND>, id: i32, h: Hotkey) -> bool {
    let mut mods = MOD_NOREPEAT;
    for (on, m) in [(h.ctrl, MOD_CONTROL), (h.alt, MOD_ALT), (h.shift, MOD_SHIFT), (h.win, MOD_WIN)] {
        if on {
            mods |= m;
        }
    }
    let vk = match h.key {
        Key::Char(c) => c as u32,
        Key::F(n) => VK_F1.0 as u32 + n as u32 - 1,
        Key::Space => VK_SPACE.0 as u32,
    };
    // SAFETY: RegisterHotKey takes plain values; without a window the hotkey binds to this thread.
    unsafe { RegisterHotKey(hwnd, id, mods, vk) }.is_ok()
}

pub fn taken(h: Hotkey) -> bool {
    const PROBE: i32 = 0xBFFF;
    if !register(None, PROBE, h) {
        return true;
    }
    // SAFETY: the probe id was registered on this thread just above.
    unsafe {
        let _ = UnregisterHotKey(None, PROBE);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_combination_is_taken_until_released() {
        let h = Hotkey { ctrl: true, alt: true, shift: true, win: true, key: Key::F(24) };
        assert!(!taken(h), "no one should hold ctrl+alt+shift+win+f24");
        assert!(register(None, 0xBFFE, h));
        assert!(taken(h));
        // SAFETY: the id was registered on this thread just above.
        let _ = unsafe { UnregisterHotKey(None, 0xBFFE) };
        assert!(!taken(h));
    }
}
