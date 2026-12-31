//! the flyout is suppressed by keeping its window minimized and hidden; restore is show-without-activate then hide.
use std::cell::Cell;
use std::time::{Duration, Instant};

use notchee_win::window::{exists, visible};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const CLASS: PCWSTR = w!("XamlExplorerHostIslandWindow");
const PAIR: Duration = Duration::from_millis(500);
const EXIT_WAIT: Duration = Duration::from_secs(3);
/// styles we add; the Windows window doesn't have them on its own.
const ADDED: u32 = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;

thread_local! {
    /// the first call must clear suppression left over by a crashed session, even when off.
    static ON: Cell<Option<bool>> = const { Cell::new(None) };
    static OSD: Cell<isize> = const { Cell::new(0) };
    static PENDING: Cell<isize> = const { Cell::new(0) };
    static HOOK: Cell<isize> = const { Cell::new(0) };
    static CHANGED: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOWN: Cell<Option<(isize, Instant)>> = const { Cell::new(None) };
}

pub fn apply(on: bool) {
    if ON.replace(Some(on)) == Some(on) && (HOOK.get() != 0) == on {
        return;
    }
    if on {
        start();
        return;
    }
    let found = known();
    OSD.set(0);
    match found {
        Some(h) if visible(h) => {
            PENDING.set(h.0 as isize);
            hook(explorer());
        }
        Some(h) => {
            restore(h);
            unhook();
        }
        None => unhook(),
    }
}

pub fn reset() {
    OSD.set(0);
    PENDING.set(0);
    if on() {
        start();
    } else {
        unhook();
    }
}

pub fn stop() {
    unhook();
    let pending = HWND(PENDING.replace(0) as _);
    let h = if on() { known() } else { Some(pending).filter(|h| !h.is_invalid()) };
    if let Some(h) = h {
        let until = Instant::now() + EXIT_WAIT;
        while visible(h) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        restore(h);
    }
}

pub fn changed() {
    if !on() || OSD.get() != 0 {
        return;
    }
    let now = Instant::now();
    if let Some((raw, at)) = SHOWN.take()
        && now - at < PAIR
        && exists(HWND(raw as _))
    {
        suppress(HWND(raw as _));
        return;
    }
    CHANGED.set(Some(now));
}

fn on() -> bool {
    ON.get() == Some(true)
}

fn start() {
    PENDING.set(0);
    CHANGED.set(None);
    SHOWN.set(None);
    let pid = explorer();
    hook(pid);
    if let Some(h) = find(pid) {
        suppress(h);
    }
}

fn hook(pid: u32) {
    unhook();
    if pid == 0 {
        return;
    }
    // SAFETY: the callback is a plain function that lives for the process and the hook is out of context.
    let hook = unsafe {
        SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT)
    };
    HOOK.set(hook.0 as isize);
}

fn unhook() {
    let raw = HOOK.replace(0);
    if raw != 0 {
        // SAFETY: raw is the hook stored by start and is unhooked once.
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(raw as _));
        }
    }
}

/// asked through the shell's desktop window: a replacement dock can own the first `Shell_TrayWnd` while Explorer draws the flyout.
fn explorer() -> u32 {
    let mut pid = 0;
    // SAFETY: GetShellWindow has no preconditions, pid is a local the call fills, and a null window leaves it zero.
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid)) };
    pid
}

fn known() -> Option<HWND> {
    let h = HWND(OSD.get() as _);
    if OSD.get() != 0 && exists(h) {
        return Some(h);
    }
    find(explorer())
}

fn untitled_host(h: HWND) -> bool {
    let mut buf = [0u16; 64];
    // SAFETY: buf is a local buffer the call fills within its length.
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    // SAFETY: h is a window handle; calls on a closed one fail harmlessly.
    unsafe { GetWindowTextLengthW(h) == 0 && CLASS.as_wide() == &buf[..n] }
}

/// with several candidates left, nothing is guessed.
fn find(pid: u32) -> Option<HWND> {
    if pid == 0 {
        return None;
    }
    let mut after = None;
    let mut found = None;
    // SAFETY: after is none or a handle from the previous step and the class is a static wide string.
    while let Ok(h) = unsafe { FindWindowExW(None, after, CLASS, None) } {
        after = Some(h);
        let mut owner = 0;
        // SAFETY: owner is a local the call fills.
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        // SAFETY: IsIconic on a stale handle returns false.
        let idle = !visible(h) || unsafe { IsIconic(h) }.as_bool();
        if owner == pid && idle && untitled_host(h) && smaller_than_monitor(h) {
            if found.is_some() {
                return None;
            }
            found = Some(h);
        }
    }
    found
}

fn smaller_than_monitor(h: HWND) -> bool {
    let mut r = RECT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: r is a local and info carries its cbSize.
    unsafe {
        if GetWindowRect(h, &mut r).is_err()
            || !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
        {
            return false;
        }
    }
    let m = info.rcMonitor;
    r.right - r.left < m.right - m.left && r.bottom - r.top < m.bottom - m.top
}

fn suppress(h: HWND) {
    OSD.set(h.0 as isize);
    // SAFETY: h is the explorer flyout, only restyled and hidden; calls on a closed one fail harmlessly.
    unsafe {
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & ADDED != ADDED {
            SetWindowLongW(h, GWL_EXSTYLE, (ex | ADDED) as i32);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        }
        if !IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

fn restore(h: HWND) {
    // SAFETY: h is the flyout touched by suppress, restored the same way; calls on a closed one fail harmlessly.
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(h, SW_HIDE);
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if ex & ADDED != 0 {
            SetWindowLongW(h, GWL_EXSTYLE, (ex & !ADDED) as i32);
        }
    }
}

extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let raw = h.0 as isize;
    if event == EVENT_OBJECT_HIDE {
        if raw == PENDING.get() {
            PENDING.set(0);
            restore(h);
            if !on() {
                unhook();
            }
        } else if on()
            && OSD.get() == 0
            && untitled_host(h)
            && let Some(found) = find(explorer())
        {
            suppress(found);
        }
        return;
    }
    if !on() {
        return;
    }
    if OSD.get() != 0 && !exists(HWND(OSD.get() as _)) {
        OSD.set(0);
    }
    if raw == OSD.get() {
        // SAFETY: IsIconic on a stale handle returns false.
        if !unsafe { IsIconic(h) }.as_bool() {
            suppress(h);
        }
        return;
    }
    if OSD.get() != 0 || !untitled_host(h) {
        return;
    }
    let now = Instant::now();
    if CHANGED.take().is_some_and(|at| now - at < PAIR) {
        suppress(h);
    } else {
        SHOWN.set(Some((raw, now)));
    }
}

/// after a launch that died early the flyout is left to Windows, so a crash loop can't keep it hidden.
fn wanted(settings: &notchee_core::settings::Settings) -> bool {
    settings.volume.hide_windows && !crate::app::startup::recovery()
}

pub struct Osd;

impl crate::app::feature::Feature for Osd {
    fn start(&self, _: HWND, settings: &notchee_core::settings::Settings) {
        apply(wanted(settings));
    }

    fn settings(&self, _: HWND, settings: &notchee_core::settings::Settings) {
        apply(wanted(settings));
    }

    fn explorer_restarted(&self, _: HWND) {
        reset();
    }

    fn stop(&self, _: HWND) {
        stop();
    }
}
