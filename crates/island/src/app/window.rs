//! the island's window procedure: routed messages first, then the pointer and the shell's own messages.

use notchee_core::settings::MouseButton;
use notchee_win::window::point;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use super::shell::{self, with_scene};
use super::{explorer_restarted, router, settings_changed};
use crate::app::settings;
use crate::features::tray;

const WM_MOUSELEAVE: u32 = 0x02A3;
const CLASS: PCWSTR = w!("NotcheeIsland");

/// whether another copy of the island runs in this session; `own` is this copy's window, once it has one.
pub fn other_island(own: Option<HWND>) -> bool {
    let mut last = None;
    // SAFETY: the class name is a static string and a window that closed meanwhile only ends the search.
    while let Ok(found) = unsafe { FindWindowExW(None, last, CLASS, None) } {
        if Some(found) != own {
            return true;
        }
        last = Some(found);
    }
    false
}

pub fn create() -> Result<HWND> {
    // SAFETY: the class and its window procedure are registered once and live for the process.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            w!("Notchee"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        crate::scene::theme::allow_glass(hwnd);
        Ok(hwnd)
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(answer) = router::dispatch(hwnd, msg, wparam, lparam) {
        return answer;
    }
    match msg {
        WM_MOUSEMOVE => {
            let (x, y) = point(lparam);
            with_scene(|s| s.drag(x, y));
            shell::set_inside(hwnd, shell::inside(x, y), true);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            shell::pointer_left();
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            let (x, y) = point(lparam);
            if with_scene(|s| s.press(x, y)) == Some(true) {
                // SAFETY: hwnd is the island window receiving this message on its own thread.
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = point(lparam);
            if with_scene(|s| s.end_drag()) == Some(false) {
                with_scene(|s| s.click(x, y));
            }
            shell::apply_visibility(hwnd);
            // SAFETY: capture is only released when the island window holds it.
            unsafe {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_MBUTTONUP | WM_RBUTTONUP | WM_XBUTTONUP => {
            let button = match msg {
                WM_MBUTTONUP => MouseButton::Middle,
                WM_RBUTTONUP => MouseButton::Right,
                _ if (wparam.0 >> 16) & 0xFFFF == XBUTTON1 as usize => MouseButton::Back,
                _ => MouseButton::Forward,
            };
            if button == settings::current().island.lock && shell::pointer_inside() {
                with_scene(|s| s.lock_click());
            }
            // returning TRUE stops the system from also issuing back/forward.
            LRESULT((msg == WM_XBUTTONUP) as isize)
        }
        WM_CAPTURECHANGED => {
            with_scene(|s| s.end_drag());
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = notchee_win::window::signed_words(wparam.0).1;
            // wheel message coordinates are screen-relative.
            let (x, y) = point(lparam);
            let mut p = POINT { x, y };
            // SAFETY: p is a local the call converts in place.
            unsafe {
                let _ = ScreenToClient(hwnd, &mut p);
            }
            with_scene(|s| s.wheel(delta, p.x, p.y));
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            if shell::pointer_inside() {
                with_scene(|s| s.swipe(notchee_win::window::signed_words(wparam.0).1));
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if wparam.0 as u32 == SPI_SETWORKAREA.0 {
                shell::relocate(hwnd);
            }
            // SAFETY: this arm handles WM_SETTINGCHANGE.
            if unsafe { tray::is_theme_change(lparam) } {
                shell::theme_changed();
            }
            LRESULT(0)
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            shell::relocate(hwnd);
            LRESULT(0)
        }
        WM_MOVE => {
            shell::moved(hwnd);
            LRESULT(0)
        }
        settings::WM_APP_SETTINGS => {
            settings_changed(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if !router::timer(hwnd, wparam.0) {
                // nobody owns it, so it would fire forever.
                notchee_win::window::kill_timer(hwnd, wparam.0);
                notchee_win::report!("[Shell] unclaimed timer {:#x} stopped", wparam.0);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: posted from the window thread while its window is being destroyed.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        m if m == tray::taskbar_created() => {
            explorer_restarted(hwnd);
            LRESULT(0)
        }
        // SAFETY: the arguments are this window procedure's own, passed through unchanged.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
