//! safe forms of the window calls the island repeats; each passes plain values only.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{self as wm, WM_APP};

/// last number of the private message range that starts at `WM_APP`.
pub const LAST_APP_MESSAGE: u32 = 0xBFFF;

/// queues a private message; system messages may carry pointers, so only the `WM_APP` range goes through here.
/// a window that is gone drops it.
pub fn post(hwnd: HWND, msg: u32, wparam: usize) {
    assert!((WM_APP..=LAST_APP_MESSAGE).contains(&msg), "{msg:#x} is not a private message");
    // SAFETY: a private message carries no pointer and the island's handlers read wparam as a number.
    let _ = unsafe { wm::PostMessageW(Some(hwnd), msg, WPARAM(wparam), LPARAM(0)) };
}

/// the low and high words of a message parameter as signed numbers, e.g. a wheel delta in the high word.
pub fn signed_words(value: usize) -> (i32, i32) {
    ((value & 0xFFFF) as u16 as i16 as i32, ((value >> 16) & 0xFFFF) as u16 as i16 as i32)
}

/// the point a mouse message carries; it is negative on a display left of or above the main one.
pub fn point(lparam: LPARAM) -> (i32, i32) {
    signed_words(lparam.0 as usize)
}

/// arrives as `WM_TIMER`; setting a running id again restarts it.
pub fn set_timer(hwnd: HWND, id: usize, ms: u32) {
    // SAFETY: without a callback the timer only posts WM_TIMER, and a closed window makes the call fail.
    unsafe { wm::SetTimer(Some(hwnd), id, ms, None) };
}

pub fn kill_timer(hwnd: HWND, id: usize) {
    // SAFETY: KillTimer takes plain values and fails for an unknown timer or a closed window.
    let _ = unsafe { wm::KillTimer(Some(hwnd), id) };
}

/// false for a hidden window and for a handle that is gone.
pub fn visible(hwnd: HWND) -> bool {
    // SAFETY: IsWindowVisible takes any value and returns false for a stale handle.
    unsafe { wm::IsWindowVisible(hwnd) }.as_bool()
}

/// handles are reused, so a true answer may name a different window than before.
pub fn exists(hwnd: HWND) -> bool {
    // SAFETY: IsWindow takes any value, including a handle that is gone.
    unsafe { wm::IsWindow(Some(hwnd)) }.as_bool()
}

/// null while no window has focus, e.g. during a switch.
pub fn foreground() -> HWND {
    // SAFETY: GetForegroundWindow has no preconditions.
    unsafe { wm::GetForegroundWindow() }
}

/// in screen pixels; the origin when the position can't be read, e.g. on the secure desktop.
pub fn cursor() -> POINT {
    let mut p = POINT::default();
    // SAFETY: p is a local the call fills.
    let _ = unsafe { wm::GetCursorPos(&mut p) };
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_keep_their_sign() {
        assert_eq!(signed_words(0x0014_000A), (10, 20));
        assert_eq!(signed_words(0xFF88_0000), (0, -120), "a wheel notch toward the user");
        assert_eq!(signed_words(0x7FFF_8000), (-32768, 32767));
        assert_eq!(signed_words(usize::MAX), (-1, -1), "bits above the low 32 are ignored");
    }

    #[test]
    fn points_left_of_the_main_display_are_negative() {
        let packed = ((-40i16 as u16 as isize) << 16) | (-1920i16 as u16 as isize);
        assert_eq!(point(LPARAM(packed)), (-1920, -40));
    }

    #[test]
    #[should_panic(expected = "not a private message")]
    fn a_system_message_is_refused() {
        post(HWND::default(), wm::WM_SETTINGCHANGE, 0);
    }

    #[test]
    fn a_window_that_is_gone_answers_no() {
        let gone = HWND(0xDEAD_0000_usize as _);
        assert!(!exists(gone));
        assert!(!visible(gone));
        post(gone, WM_APP + 1, 0);
        set_timer(gone, 1, 10);
        kill_timer(gone, 1);
    }
}
