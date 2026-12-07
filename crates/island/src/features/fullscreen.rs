//! the shell notification is only a trigger; it doesn't name the monitor and can misreport the desktop.

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_FOREGROUND: u32 = crate::app::ids::message("fullscreen.foreground");
const WM_APP_ZOOM: u32 = crate::app::ids::message("fullscreen.zoom");

pub fn watch() {
    // SAFETY: the callback is a plain function that lives for the process and the hook is out of context.
    unsafe {
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        if hook.is_invalid() {
            eprintln!(
                "[Shell] can't watch the foreground window; leaving fullscreen is seen only through the shell notification"
            );
        }
    }
}

extern "system" fn foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    notchee_win::window::post(crate::app::shell::window(), WM_APP_FOREGROUND, 0);
}

thread_local! {
    static ZOOM: std::cell::Cell<Option<Zoom>> = const { std::cell::Cell::new(None) };
}

/// the foreground window whose maximizing is watched, and what it was when last seen.
#[derive(Clone, Copy)]
struct Zoom {
    hook: isize,
    window: isize,
    zoomed: bool,
}

/// maximizing brings no shell or foreground event, so location changes of the foreground window's own thread are
/// watched; that thread gets no cursor events (400 mouse moves over it brought none).
pub fn watch_zoom(on: bool) {
    // SAFETY: the old hook is ours and removed once; the callback is a plain function that lives for the process.
    unsafe {
        if let Some(z) = ZOOM.take() {
            let _ = UnhookWinEvent(HWINEVENTHOOK(z.hook as _));
        }
        let fg = GetForegroundWindow();
        if !on || fg.is_invalid() {
            return;
        }
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(fg, Some(&mut pid));
        let hook = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(location),
            pid,
            thread,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        if hook.is_invalid() {
            eprintln!("[Shell] can't watch the foreground window for maximizing");
            return;
        }
        ZOOM.set(Some(Zoom { hook: hook.0 as isize, window: fg.0 as isize, zoomed: IsZoomed(fg).as_bool() }));
    }
}

extern "system" fn location(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    let Some(mut z) = ZOOM.get() else { return };
    if hwnd.0 as isize != z.window || object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    // SAFETY: IsZoomed takes any window handle and fails harmlessly on a stale one.
    let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
    if zoomed != z.zoomed {
        z.zoomed = zoomed;
        ZOOM.set(Some(z));
        notchee_win::window::post(crate::app::shell::window(), WM_APP_ZOOM, 0);
    }
}

/// whether the foreground window covers the island's screen, and whether it is a framed maximized window there;
/// Chrome fullscreen stays maximized but drops the frame, so it counts as fullscreen.
pub fn active(island: HWND) -> (bool, bool) {
    // SAFETY: island is the island window, so its monitor lookup is valid.
    let mon = unsafe { MonitorFromWindow(island, MONITOR_DEFAULTTONEAREST) };
    foreground_on(mon)
}

/// whether the foreground window covers screen `mon` as a fullscreen app.
pub fn covers(mon: HMONITOR) -> bool {
    foreground_on(mon).0
}

fn foreground_on(mon: HMONITOR) -> (bool, bool) {
    // SAFETY: fg may be any window or null and every call on it fails harmlessly; info carries its cbSize.
    unsafe {
        let fg = GetForegroundWindow();
        let framed = GetWindowLongW(fg, GWL_STYLE) as u32 & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0;
        if fg.is_invalid() {
            return (false, false);
        }
        let zoomed = IsZoomed(fg).as_bool() && framed;
        let mut class = [0u16; 64];
        let n = GetClassNameW(fg, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        let shell = matches!(
            class.as_ref(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "XamlExplorerHostIslandWindow"
                | "XamlExplorerHostIslandWindow_WASDK"
        );
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut r = RECT::default();
        let here = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) == mon;
        let covers = here
            && !zoomed
            && GetMonitorInfoW(mon, &mut info).as_bool()
            && GetWindowRect(fg, &mut r).is_ok()
            && r.left <= info.rcMonitor.left
            && r.top <= info.rcMonitor.top
            && r.right >= info.rcMonitor.right
            && r.bottom >= info.rcMonitor.bottom;
        let fullscreen = covers && !shell;
        let maximized = zoomed && here && !shell;
        (fullscreen, maximized)
    }
}

fn watches_zoom(s: &notchee_core::settings::Settings) -> bool {
    s.island.autohide == notchee_core::settings::Autohide::Maximized
}

pub struct Fullscreen;

impl crate::app::feature::Feature for Fullscreen {
    fn start(&self, _: HWND, settings: &notchee_core::settings::Settings) {
        watch();
        watch_zoom(watches_zoom(settings));
        crate::app::router::on(WM_APP_ZOOM, |hwnd, _, _| {
            crate::app::shell::update_fullscreen(hwnd);
            Some(windows::Win32::Foundation::LRESULT(0))
        });
        crate::app::router::on(WM_APP_FOREGROUND, |hwnd, _, _| {
            watch_zoom(watches_zoom(&crate::app::settings::current()));
            if notchee_win::window::foreground() != hwnd && crate::features::tools::end_entry(hwnd, false) {
                crate::app::shell::with_scene(|s| s.tools_changed());
            }
            crate::app::shell::update_fullscreen(hwnd);
            crate::app::topmost::check(hwnd);
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }

    fn settings(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        watch_zoom(watches_zoom(settings));
        crate::app::shell::update_fullscreen(hwnd);
    }

    fn stop(&self, _: HWND) {
        watch_zoom(false);
    }
}
