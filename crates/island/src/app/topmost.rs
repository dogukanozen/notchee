//! the system can slide the island under normal windows while its topmost flag stays set, so it is raised again.
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn check(hwnd: HWND) {
    // SAFETY: hwnd is the island window and every other handle comes from the z-order walk; calls on a closed one fail harmlessly.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let mut ours = RECT::default();
        if GetWindowRect(hwnd, &mut ours).is_err() {
            return;
        }
        let topmost = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let mut covered = false;
        let mut next = GetWindow(hwnd, GW_HWNDPREV);
        while let Ok(w) = next
            && !covered
        {
            covered = covers(w, &ours) && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0;
            next = GetWindow(w, GW_HWNDPREV);
        }
        if topmost && !covered {
            return;
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

fn covers(w: HWND, ours: &RECT) -> bool {
    let mut r = RECT::default();
    let mut cloaked = 0u32;
    // SAFETY: w comes from the z-order walk and cloaked is a u32 passed with its size.
    unsafe {
        if !IsWindowVisible(w).as_bool() || GetWindowRect(w, &mut r).is_err() {
            return false;
        }
        let _ = DwmGetWindowAttribute(w, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, size_of::<u32>() as u32);
    }
    cloaked == 0 && r.left < ours.right && ours.left < r.right && r.top < ours.bottom && ours.top < r.bottom
}
