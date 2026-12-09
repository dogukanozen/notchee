use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::*;

pub const WM_APP_APPBAR: u32 = crate::app::ids::message("appbar");

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: WM_APP_APPBAR,
        ..Default::default()
    }
}

pub fn register(hwnd: HWND) {
    // SAFETY: data is a filled APPBARDATA for the island window.
    if unsafe { SHAppBarMessage(ABM_NEW, &mut data(hwnd)) } == 0 {
        notchee_win::report!("[Shell] appbar registration failed; hiding in fullscreen won't work");
    }
}

pub fn unregister(hwnd: HWND) {
    // SAFETY: data is a filled APPBARDATA for the island window.
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut data(hwnd));
    }
}

pub struct Appbar;

impl crate::app::feature::Feature for Appbar {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        register(hwnd);
        crate::app::router::on(WM_APP_APPBAR, |hwnd, wparam, _| {
            use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
            match wparam.0 as u32 {
                ABN_FULLSCREENAPP => crate::app::shell::update_fullscreen(hwnd),
                ABN_POSCHANGED => {
                    crate::app::shell::relocate(hwnd);
                }
                _ => {}
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }

    fn explorer_restarted(&self, hwnd: HWND) {
        register(hwnd);
    }

    fn stop(&self, hwnd: HWND) {
        unregister(hwnd);
    }
}
