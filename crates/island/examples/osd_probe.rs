//! logs which window draws the Windows flyout: `cargo run -p notchee --example osd_probe`.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DWMWA_CLOAKED, DwmGetWindowAttribute, DwmSetWindowAttribute};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

static START: OnceLock<Instant> = OnceLock::new();
static HIDE: OnceLock<Option<String>> = OnceLock::new();
static RECTS: Mutex<Option<HashMap<isize, RECT>>> = Mutex::new(None);

fn log(what: &str) {
    let t = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{t:9.3}s  {what}");
    let _ = out.flush();
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn process_of(hwnd: HWND) -> (u32, String) {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let name = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
            .ok()
            .and_then(|h| {
                let mut buf = [0u16; 512];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
                let _ = CloseHandle(h);
                ok.ok()?;
                let path = String::from_utf16_lossy(&buf[..len as usize]);
                Some(path.rsplit('\\').next().unwrap_or(&path).to_string())
            })
            .unwrap_or_else(|| "?".into())
    };
    (pid, name)
}

fn rect_of(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    r
}

fn cloaked(hwnd: HWND) -> u32 {
    let mut v = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut _ as *mut _, size_of::<u32>() as u32) };
    v
}

fn describe(hwnd: HWND) -> String {
    let r = rect_of(hwnd);
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let (pid, proc) = process_of(hwnd);
    format!(
        "{:#x} class={:?} title={:?} process={proc}({pid}) visible={} cloaked={} topmost={} rect=({},{})-({},{}) {}x{}",
        hwnd.0 as isize,
        class_of(hwnd),
        title_of(hwnd),
        unsafe { IsWindowVisible(hwnd) }.as_bool(),
        cloaked(hwnd),
        ex & WS_EX_TOPMOST.0 != 0,
        r.left,
        r.top,
        r.right,
        r.bottom,
        r.right - r.left,
        r.bottom - r.top,
    )
}

fn is_candidate(hwnd: HWND) -> bool {
    let class = class_of(hwnd);
    if ["Xaml", "NativeHWNDHost", "OSD", "Flyout"].iter().any(|k| class.contains(k)) {
        return true;
    }
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    let proc = process_of(hwnd).1.to_lowercase();
    ex & WS_EX_TOPMOST.0 != 0 && ["explorer.exe", "shellhost.exe", "shellexperiencehost.exe"].contains(&proc.as_str())
}

extern "system" fn enum_cb(hwnd: HWND, _: LPARAM) -> BOOL {
    if is_candidate(hwnd) {
        log(&format!("candidate {}", describe(hwnd)));
    }
    true.into()
}

extern "system" fn child_cb(hwnd: HWND, _: LPARAM) -> BOOL {
    log(&format!("    child {:#x} class={:?}", hwnd.0 as isize, class_of(hwnd)));
    true.into()
}

extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    if hwnd.is_invalid() || id_object != 0 || id_child != 0 {
        return;
    }
    let top = unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd;
    let name = match event {
        EVENT_OBJECT_SHOW => "SHOWN",
        EVENT_OBJECT_HIDE => "HIDDEN",
        EVENT_OBJECT_CLOAKED => "CLOAKED",
        EVENT_OBJECT_UNCLOAKED => "UNCLOAKED",
        EVENT_OBJECT_LOCATIONCHANGE => {
            if !top {
                return;
            }
            let r = rect_of(hwnd);
            let mut rects = RECTS.lock().unwrap();
            let prev = rects.get_or_insert_with(HashMap::new).insert(hwnd.0 as isize, r);
            if prev == Some(r) {
                return;
            }
            "MOVED"
        }
        _ => return,
    };
    let kind = if top { "top" } else { "child" };
    log(&format!("{name} [{kind}] {}", describe(hwnd)));
    if top && matches!(event, EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED) {
        unsafe {
            let _ = EnumChildWindows(Some(hwnd), Some(child_cb), LPARAM(0));
        }
    }
    if matches!(event, EVENT_OBJECT_SHOW | EVENT_OBJECT_LOCATIONCHANGE)
        && class_of(hwnd) == "XamlExplorerHostIslandWindow"
    {
        let r = rect_of(hwnd);
        let at = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        let under = unsafe { WindowFromPoint(at) };
        let root = unsafe { GetAncestor(under, GA_ROOT) };
        log(&format!(
            "  at ({},{}) {:#x} class={:?} root={:?}",
            at.x,
            at.y,
            under.0 as isize,
            class_of(under),
            class_of(root)
        ));
    }
    // Alt+Tab uses the same class; the untitled one is the flyout.
    if matches!(event, EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED)
        && HIDE.get().and_then(|c| c.as_deref()) == Some(class_of(hwnd).as_str())
        && title_of(hwnd).is_empty()
    {
        let was = unsafe { ShowWindow(hwnd, SW_HIDE) }.as_bool();
        log(&format!("  SW_HIDE sent (visible before={was}) → now {}", describe(hwnd)));
    }
}

fn send_volume_keys() {
    std::thread::spawn(|| {
        let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    ..Default::default()
                },
            },
        };
        let inputs =
            [key(VK_VOLUME_UP, false), key(VK_VOLUME_UP, true), key(VK_VOLUME_DOWN, false), key(VK_VOLUME_DOWN, true)];
        for _ in 0..2 {
            std::thread::sleep(Duration::from_millis(1500));
            log("sending volume up + down keys");
            unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        }
    });
}

const OSD_CLASS: PCWSTR = w!("XamlExplorerHostIslandWindow");

fn find_osd() -> Option<HWND> {
    let mut after = None;
    loop {
        let hwnd = unsafe { FindWindowExW(None, after, OSD_CLASS, None) }.ok()?;
        if title_of(hwnd).is_empty() {
            return Some(hwnd);
        }
        after = Some(hwnd);
    }
}

fn apply(hwnd: HWND, mode: &str) {
    unsafe {
        match mode {
            "min" | "min-through" => {
                if mode == "min-through" {
                    // a minimized window still counts as visible and swallows clicks beneath it.
                    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
                    SetWindowLongW(hwnd, GWL_EXSTYLE, ex | (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as i32);
                    let r = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                    log(&format!("  SetLayeredWindowAttributes → {r:?}"));
                }
                let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            "alpha" => {
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
                let r = SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA);
                log(&format!("  SetLayeredWindowAttributes → {r:?}"));
            }
            "cloak" => {
                let on = BOOL(1);
                let r = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &on as *const _ as *const _, size_of::<BOOL>() as u32);
                log(&format!("  DWMWA_CLOAK → {r:?}"));
            }
            other => log(&format!("  unknown mode {other}")),
        }
    }
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    log(&format!("applied {mode}: minimized={} {}", style & WS_MINIMIZE.0 != 0, describe(hwnd)));
}

#[allow(non_snake_case)]
fn GetWindowPlacement_cmd(hwnd: HWND) -> u32 {
    let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let _ = unsafe { GetWindowPlacement(hwnd, &mut wp) };
    wp.showCmd
}

/// editing styles by hand doesn't change internal state, so restoring goes through the placement path.
fn restore(hwnd: HWND, rect: [i32; 4]) {
    unsafe {
        let [x, y, w, h] = rect;
        let placement = |cmd: SHOW_WINDOW_CMD| WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            showCmd: cmd.0 as u32,
            rcNormalPosition: RECT { left: x, top: y, right: x + w, bottom: y + h },
            ..Default::default()
        };
        let state = |hwnd: HWND| {
            let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut wp);
            format!("showCmd={} minimized={} {}", wp.showCmd, IsIconic(hwnd).as_bool(), describe(hwnd))
        };
        log(&format!("  initially {}", state(hwnd)));
        let r = SetWindowPlacement(hwnd, &placement(SW_HIDE));
        log(&format!("  SetWindowPlacement(SW_HIDE) → {r:?} · {}", state(hwnd)));
        if IsIconic(hwnd).as_bool() || GetWindowPlacement_cmd(hwnd) == SW_SHOWMINIMIZED.0 as u32 {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(hwnd, SW_HIDE);
            log(&format!("  SW_SHOWNOACTIVATE + SW_HIDE · {}", state(hwnd)));
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex & !((WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as i32));
        let off = BOOL(0);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &off as *const _ as *const _, size_of::<BOOL>() as u32);
    }
    log(&format!("restored {}", describe(hwnd)));
}

fn main() -> Result<()> {
    START.get_or_init(Instant::now);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hide = args.iter().position(|a| a == "--hide").and_then(|i| args.get(i + 1).cloned());
    HIDE.get_or_init(|| hide);
    let osd = find_osd();
    log(&format!("indicator window: {}", osd.map_or("not found".into(), describe)));
    if let Some(hwnd) = osd {
        let mut wp = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        let _ = unsafe { GetWindowPlacement(hwnd, &mut wp) };
        let n = wp.rcNormalPosition;
        log(&format!("placement showCmd={} normal=({},{})-({},{})", wp.showCmd, n.left, n.top, n.right, n.bottom));
        if let Some(i) = args.iter().position(|a| a == "--restore") {
            let nums: Vec<i32> = args[i + 1..].iter().filter_map(|a| a.parse().ok()).collect();
            let rect = nums.try_into().unwrap_or([875, 987, 169, 61]);
            restore(hwnd, rect);
            return Ok(());
        }
        if let Some(mode) = args.iter().position(|a| a == "--apply").and_then(|i| args.get(i + 1)) {
            apply(hwnd, mode);
        }
    }
    unsafe {
        log("— candidate top-level windows —");
        EnumWindows(Some(enum_cb), LPARAM(0))?;
        log("— events —");
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let _show = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE, None, Some(on_event), 0, 0, flags);
        let _loc = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(on_event),
            0,
            0,
            flags,
        );
        let _cloak = SetWinEventHook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, None, Some(on_event), 0, 0, flags);
        if args.iter().any(|a| a == "--key") {
            send_volume_keys();
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
