use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

use notchee_core::channel::Channel;
use notchee_core::mark;
use notchee_core::settings::{Hotkey, IslandSettings, MouseButton, Settings};
use notchee_core::t;
use notchee_win::window::{kill_timer, post, set_timer};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
    RegDeleteTreeW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::app::feature::Feature;
use crate::app::router;
use crate::app::shell::{self, with_scene};
use crate::scene::menu::Line;

pub const WM_APP_TRAY: u32 = crate::app::ids::message("tray");
/// the lock changed; the mark eases toward it outside the scene borrow the caller may hold.
const WM_APP_TRAY_LOCK: u32 = crate::app::ids::message("tray.lock");
const TIMER_MORPH: usize = crate::app::ids::timer("tray.morph");
const FRAME_MS: u32 = 15;
const ID: u32 = 1;

thread_local! {
    /// 1 while the mark shows the notch, 0 once locking has flattened it.
    static DIP: Cell<f32> = const { Cell::new(1.0) };
    /// the last morph frame, while one runs.
    static FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    /// whether the open menu has the update row, so a check finishing meanwhile doesn't shift the rows.
    static UPDATE_ROW: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Visibility,
    Lock,
    Settings,
    /// shown only while a newer build is out.
    Update,
    Quit,
}

pub const ROWS: [Option<Item>; 5] =
    [Some(Item::Visibility), Some(Item::Lock), Some(Item::Settings), None, Some(Item::Quit)];

/// `ROWS`, with the update row after Settings when a newer build is out.
fn rows(update: bool) -> Vec<Option<Item>> {
    let mut rows = ROWS.to_vec();
    if update {
        rows.insert(3, Some(Item::Update));
    }
    rows
}

pub fn lines(hidden: bool, island: &IslandSettings, locked: bool, update: Option<&str>) -> Vec<Line> {
    let button = match island.lock {
        MouseButton::Middle => Some(t!("mouse.middle")),
        MouseButton::Right => Some(t!("mouse.right")),
        MouseButton::Back => Some(t!("mouse.back")),
        MouseButton::Forward => Some(t!("mouse.forward")),
        MouseButton::Off => None,
    };
    let text = |h: Option<Hotkey>| h.map(|h| h.to_string());
    rows(update.is_some())
        .iter()
        .map(|row| {
            let Some(item) = row else { return Line::Separator };
            let (label, accel, checked) = match item {
                Item::Visibility => {
                    (if hidden { t!("menu.show") } else { t!("menu.hide") }, text(island.hotkey), false)
                }
                Item::Lock => (t!("menu.lock"), text(island.lock_hotkey).or(button.clone()), locked),
                Item::Settings => (t!("menu.settings"), None, false),
                Item::Update => (t!("menu.update", version = update.unwrap_or_default()), None, false),
                Item::Quit => (t!("menu.quit"), None, false),
            };
            Line::Item { label, accel, checked }
        })
        .collect()
}

/// Explorer broadcasts this on restart; the icon must be re-added.
pub fn taskbar_created() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    // SAFETY: the message name is a static wide string.
    *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ID, ..Default::default() }
}

pub fn add(hwnd: HWND) {
    let mut d = data(hwnd);
    d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    d.uCallbackMessage = WM_APP_TRAY;
    d.hIcon = icon();
    for (dst, src) in d.szTip.iter_mut().zip(Channel::current().name().encode_utf16()) {
        *dst = src;
    }
    d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: d is a filled NOTIFYICONDATAW for the island window and the icon is destroyed once after the shell copies it.
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() {
            notchee_win::report!("[Shell] tray icon add failed");
        }
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        let _ = DestroyIcon(d.hIcon);
    }
    // the shell writes this exe's entry while it adds the icon.
    carry_over_choice();
}

/// the shell's tray icon settings, one subkey per exe and icon.
const ICON_SETTINGS: PCWSTR = w!(r"Control Panel\NotifyIconSettings");

/// a Store update moves the exe to a new folder; the icon keeps the choice made for the version it replaced.
fn carry_over_choice() {
    if !notchee_win::package::packaged() {
        return;
    }
    let Ok(own) = std::env::current_exe() else { return };
    let mut root = HKEY::default();
    // SAFETY: root receives the opened key and is closed at the end of this function.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, ICON_SETTINGS, None, KEY_READ | KEY_WRITE, &mut root) }.is_err() {
        return;
    }
    let entries: Vec<_> = subkeys(root)
        .into_iter()
        .filter_map(|key| {
            let sub = HSTRING::from(key.as_str());
            let path = text(root, &sub, w!("ExecutablePath"))?;
            let promoted = dword(root, &sub, w!("IsPromoted")).map(|v| v != 0);
            Some(notchee_core::tray::Entry { key, path, promoted })
        })
        .collect();
    let carry = notchee_core::tray::carry_over(&own.to_string_lossy(), &entries);
    if let Some((key, shown)) = carry.promote {
        let value = u32::from(shown);
        // SAFETY: value is a dword passed with its size and outlives the call.
        let r = unsafe {
            RegSetKeyValueW(
                root,
                &HSTRING::from(key),
                w!("IsPromoted"),
                REG_DWORD.0,
                Some(&value as *const u32 as *const _),
                size_of::<u32>() as u32,
            )
        };
        if r.is_err() {
            notchee_win::report!("[Shell] tray icon choice carry-over failed: {r:?}");
        }
    }
    for key in carry.remove {
        // SAFETY: root is open with write access and the subkey name is a nul-terminated string.
        let r = unsafe { RegDeleteTreeW(root, &HSTRING::from(key)) };
        if r.is_err() {
            notchee_win::report!("[Shell] old tray icon entry removal failed: {r:?}");
        }
    }
    // SAFETY: root was opened above and isn't used after this.
    unsafe {
        let _ = RegCloseKey(root);
    }
}

fn subkeys(key: HKEY) -> Vec<String> {
    let mut names = Vec::new();
    for i in 0.. {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: buf holds len utf-16 units and the other outputs are not asked for.
        let r = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if r.is_err() {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    names
}

fn text(key: HKEY, sub: &HSTRING, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: buf and len describe the same buffer in bytes.
    let r =
        unsafe { RegGetValueW(key, sub, name, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)) };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

fn dword(key: HKEY, sub: &HSTRING, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    // SAFETY: value is a dword and len is its size.
    let r = unsafe {
        RegGetValueW(key, sub, name, RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut len))
    };
    r.is_ok().then_some(value)
}

pub fn refresh(hwnd: HWND) {
    let mut d = data(hwnd);
    d.uFlags = NIF_ICON;
    d.hIcon = icon();
    // SAFETY: d is a filled NOTIFYICONDATAW for the island window and the icon is destroyed once after the shell copies it.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        let _ = DestroyIcon(d.hIcon);
    }
}

pub fn remove(hwnd: HWND) {
    // SAFETY: the data names the island window's own tray icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

pub fn wants_menu(wparam: WPARAM, lparam: LPARAM) -> Option<(POINT, bool)> {
    let event = (lparam.0 & 0xFFFF) as u32;
    let keyboard = event == (NIN_SELECT | NINF_KEY);
    let (x, y) = notchee_win::window::signed_words(wparam.0);
    let at = POINT { x, y };
    (event == WM_CONTEXTMENU || event == NIN_SELECT || keyboard).then_some((at, keyboard))
}

pub fn icon_rect(hwnd: HWND, at: POINT) -> RECT {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    };
    // SAFETY: id is a filled NOTIFYICONIDENTIFIER for the island window.
    unsafe { Shell_NotifyIconGetRect(&id) }.unwrap_or(RECT { left: at.x, top: at.y, right: at.x, bottom: at.y })
}

fn light_taskbar() -> bool {
    let mut value = 0u32;
    let mut len = size_of::<u32>() as u32;
    // SAFETY: value is a dword and len is its size.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut len),
        )
    };
    r.is_ok() && value != 0
}

fn icon() -> HICON {
    // SAFETY: both metrics calls take plain values.
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) }.max(16);
    // Nightly draws in the violet of its app icon (`icon.ps1`), so the two channels tell apart in the tray.
    let ink: u32 = match (Channel::current(), light_taskbar()) {
        (Channel::Stable, true) => 0x00_00_00,
        (Channel::Stable, false) => 0xFF_FF_FF,
        (Channel::Nightly, true) => 0x5B_45_C8,
        (Channel::Nightly, false) => 0xB4_A5_FF,
    };
    let n = size as usize;
    let scale = n as f32 / mark::SIZE;
    let stroke = mark::STROKE.max(mark::MIN_STROKE_PX / scale);
    let line = mark::line(DIP.get());
    let inside = |x: f32, y: f32| mark::covers(&line, stroke, x / scale, y / scale);
    const SS: usize = 4;
    // SAFETY: the dib section holds size * size 32-bit pixels, the slice written, and both bitmaps are deleted after the icon copies them.
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(color) = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        };
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, n * n);
        for (i, px) in pixels.iter_mut().enumerate() {
            let (px_x, px_y) = ((i % n) as f32, (i / n) as f32);
            let mut hits = 0;
            for sy in 0..SS {
                for sx in 0..SS {
                    let step = 1.0 / SS as f32;
                    hits += inside(px_x + (sx as f32 + 0.5) * step, px_y + (sy as f32 + 0.5) * step) as u32;
                }
            }
            let a = hits * 255 / (SS * SS) as u32;
            let c = |shift: u32| ((ink >> shift) & 0xFF) * a / 255;
            *px = (a << 24) | (c(16) << 16) | (c(8) << 8) | c(0);
        }
        let mask = CreateBitmap(size, size, 1, 1, None);
        let ii = ICONINFO { fIcon: TRUE, hbmMask: mask, hbmColor: color, ..Default::default() };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// the Windows theme changed; the icon and the island's palette follow it.
///
/// # Safety
/// `lparam` must come from a `WM_SETTINGCHANGE` message.
pub unsafe fn is_theme_change(lparam: LPARAM) -> bool {
    // SAFETY: lparam comes from WM_SETTINGCHANGE, as required, so it is null or a nul-terminated string.
    lparam.0 != 0 && unsafe { PCWSTR(lparam.0 as *const u16).to_string() }.is_ok_and(|s| s == "ImmersiveColorSet")
}

pub fn locked_changed(hwnd: HWND) {
    post(hwnd, WM_APP_TRAY_LOCK, 0);
}

fn morph(hwnd: HWND) {
    let now = Instant::now();
    let elapsed = FRAME.replace(Some(now)).map_or(0.0, |t| now.duration_since(t).as_secs_f32() * 1000.0);
    let locked = shell::locked();
    let dip = mark::step(DIP.get(), locked, elapsed);
    DIP.set(dip);
    refresh(hwnd);
    if mark::settled(dip, locked) {
        kill_timer(hwnd, TIMER_MORPH);
        FRAME.set(None);
    }
}

fn show_menu(hwnd: HWND, mut at: POINT, keyboard: bool) {
    if crate::scene::menu::just_dismissed() {
        return;
    }
    if !keyboard {
        at = notchee_win::window::cursor();
    }
    let island = crate::app::settings::current().island;
    let locked = with_scene(|s| s.locked()).unwrap_or(false);
    let update = crate::features::update::available().map(|r| notchee_core::update::label(&r.tag));
    UPDATE_ROW.set(update.is_some());
    let lines = lines(shell::user_hidden(), &island, locked, update.as_deref());
    let anchor = if keyboard { icon_rect(hwnd, at) } else { RECT { left: at.x, top: at.y, right: at.x, bottom: at.y } };
    if let Some(Err(e)) = with_scene(|s| s.open_menu(anchor, &lines, keyboard)) {
        notchee_win::report!("[Shell] menu failed to open: {e}");
    }
}

fn choose(hwnd: HWND, row: usize) {
    match rows(UPDATE_ROW.get()).get(row).copied().flatten() {
        Some(Item::Visibility) => shell::toggle_hidden(hwnd),
        Some(Item::Lock) => {
            with_scene(|s| s.set_locked(!s.locked()));
        }
        Some(Item::Settings) => crate::app::settings::open(),
        Some(Item::Update) => crate::features::update::open(),
        // SAFETY: posted from the window thread to end its own message loop.
        Some(Item::Quit) => unsafe { PostQuitMessage(0) },
        None => {}
    }
}

pub struct Tray;

impl Feature for Tray {
    fn start(&self, hwnd: HWND, _: &Settings) {
        add(hwnd);
        router::on(WM_APP_TRAY, |hwnd, wparam, lparam| {
            if let Some((at, keyboard)) = wants_menu(wparam, lparam) {
                show_menu(hwnd, at, keyboard);
            }
            Some(LRESULT(0))
        });
        router::on(crate::scene::menu::WM_APP_MENU, |hwnd, wparam, _| {
            choose(hwnd, wparam.0);
            Some(LRESULT(0))
        });
        router::on(WM_APP_TRAY_LOCK, |hwnd, _, _| {
            if FRAME.get().is_none() && !mark::settled(DIP.get(), shell::locked()) {
                FRAME.set(Some(Instant::now()));
                set_timer(hwnd, TIMER_MORPH, FRAME_MS);
            }
            Some(LRESULT(0))
        });
        router::on_timer(TIMER_MORPH, |hwnd, _| morph(hwnd));
        router::on(WM_SETTINGCHANGE, |hwnd, _, lparam| {
            // SAFETY: the router runs this handler only for WM_SETTINGCHANGE.
            if unsafe { is_theme_change(lparam) } {
                refresh(hwnd);
            }
            None
        });
    }

    fn explorer_restarted(&self, hwnd: HWND) {
        add(hwnd);
    }

    fn stop(&self, hwnd: HWND) {
        remove(hwnd);
    }
}
