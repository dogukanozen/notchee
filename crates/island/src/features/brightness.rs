//! reads via the power notification and writes via WMI on its own MTA thread; `wParam` 1 marks an external change.
use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use notchee_core::brightness::Echo;
use windows::Win32::Foundation::{E_FAIL, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_DEFAULT, RPC_C_AUTHZ_DEFAULT};
use windows::Win32::System::SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE};
use windows::core::*;

pub const WM_APP_BRIGHTNESS: u32 = crate::app::ids::message("brightness");

enum Cmd {
    Set(u8),
    Rebind,
}

#[derive(Clone, Copy, Default)]
struct State {
    present: bool,
    percent: Option<u8>,
}

static STATE: Mutex<State> = Mutex::new(State { present: false, percent: None });
static TX: Mutex<Option<mpsc::Sender<Cmd>>> = Mutex::new(None);

thread_local! {
    /// our own writes echo back late with intermediate values, so they're ignored.
    static OURS: RefCell<Echo> = RefCell::new(Echo::default());
    /// the system changes brightness on dim and wake; the value is taken without showing the HUD.
    static SYSTEM: RefCell<Echo> = RefCell::new(Echo::default());
    static DIMMED: Cell<bool> = const { Cell::new(false) };
}

pub fn latest() -> Option<u8> {
    let s = *STATE.lock().unwrap();
    s.present.then_some(s.percent).flatten()
}

pub fn set_level(level: f32) -> u8 {
    let percent = notchee_core::brightness::percent(level);
    OURS.with_borrow_mut(|e| e.wrote(Instant::now()));
    STATE.lock().unwrap().percent = Some(percent);
    send(Cmd::Set(percent));
    percent
}

pub fn rebind() {
    send(Cmd::Rebind);
}

fn send(c: Cmd) {
    if let Some(tx) = TX.lock().unwrap().as_ref() {
        let _ = tx.send(c);
    }
}

fn post(hwnd: isize, external: bool) {
    notchee_win::window::post(HWND(hwnd as _), WM_APP_BRIGHTNESS, external as usize);
}

pub fn register(hwnd: HWND) {
    for guid in [GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS, GUID_CONSOLE_DISPLAY_STATE] {
        // SAFETY: hwnd is the island window and guid is a local that outlives the call.
        if let Err(e) = unsafe { RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE) }
        {
            notchee_win::report!("[Brightness] brightness notification unavailable: {e}");
        }
    }
}

/// # Safety
/// `lparam` must come from a `WM_POWERBROADCAST` message.
pub unsafe fn changed(wparam: WPARAM, lparam: LPARAM) -> Option<bool> {
    if wparam.0 as u32 != PBT_POWERSETTINGCHANGE {
        return None;
    }
    // SAFETY: lparam comes from WM_POWERBROADCAST, as required, and PBT_POWERSETTINGCHANGE makes it a POWERBROADCAST_SETTING.
    let s = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
    if s.DataLength < 4 {
        return None;
    }
    // SAFETY: DataLength was checked to hold at least four bytes.
    let value = unsafe { (s.Data.as_ptr() as *const u32).read_unaligned() };
    let now = Instant::now();
    if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
        // 0 off, 1 on, 2 dimmed.
        if DIMMED.replace(value != 1) && value == 1 {
            crate::features::usage::display_on();
        }
        SYSTEM.with_borrow_mut(|e| e.wrote(now));
        return None;
    }
    if s.PowerSetting != GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS || !OURS.with_borrow(|e| e.external(now)) {
        return None;
    }
    let mut state = STATE.lock().unwrap();
    let percent = value.min(100) as u8;
    let first = state.percent.is_none();
    if state.percent == Some(percent) {
        return None;
    }
    state.percent = Some(percent);
    let present = state.present;
    drop(state);
    present.then(|| !first && !DIMMED.get() && SYSTEM.with_borrow(|e| e.external(now)))
}

pub fn spawn(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    let (tx, rx) = mpsc::channel();
    *TX.lock().unwrap() = Some(tx);
    let _ = std::thread::Builder::new().name("brightness".into()).spawn(move || {
        if let Err(e) = run(raw, rx) {
            notchee_win::report!("[Brightness] brightness source failed to open: {e}");
        }
    });
}

struct Panel {
    svc: IWbemServices,
    path: BSTR,
    input: IWbemClassObject,
}

impl Panel {
    fn open() -> Result<Self> {
        // SAFETY: the thread is com-initialized in run and every interface is used on it.
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let svc = locator.ConnectServer(
                &BSTR::from("root\\wmi"),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )?;
            CoSetProxyBlanket(
                &svc,
                RPC_C_AUTHN_DEFAULT as u32,
                RPC_C_AUTHZ_DEFAULT,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            let path = BSTR::try_from(&first(
                &svc,
                "SELECT __PATH FROM WmiMonitorBrightnessMethods WHERE Active = TRUE",
                "__PATH",
            )?)?;
            let mut class = None;
            svc.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class),
                None,
            )?;
            let mut sig = None;
            class.ok_or_else(|| Error::from(E_FAIL))?.GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut sig,
                std::ptr::null_mut(),
            )?;
            let input = sig.ok_or_else(|| Error::from(E_FAIL))?.SpawnInstance(0)?;
            input.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            Ok(Self { svc, path, input })
        }
    }

    /// reading right after a write returns the old value, so it's read only when binding.
    fn current(&self) -> Result<u8> {
        let v = first(
            &self.svc,
            "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE",
            "CurrentBrightness",
        )?;
        Ok(u32::try_from(&v)?.min(100) as u8)
    }

    fn set(&self, percent: u8) -> Result<()> {
        // SAFETY: the interfaces were opened on this com thread.
        unsafe {
            self.input.Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)?;
            self.svc.ExecMethod(
                &self.path,
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &self.input,
                None,
                None,
            )
        }
    }
}

fn first(svc: &IWbemServices, query: &str, field: &str) -> Result<VARIANT> {
    // SAFETY: svc is a live interface on this com thread and v is a local the call fills.
    unsafe {
        let rows = svc.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(query),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        let mut row = [None];
        let mut n = 0;
        let _ = rows.Next(WBEM_INFINITE, &mut row, &mut n);
        let row = row[0].take().ok_or_else(|| Error::new(E_FAIL, "no built-in screen"))?;
        let mut v = VARIANT::default();
        row.Get(&HSTRING::from(field), 0, &mut v, None, None)?;
        Ok(v)
    }
}

fn bind(hwnd: isize) -> Option<Panel> {
    let panel = Panel::open().ok();
    let now = panel.as_ref().and_then(|p| p.current().ok());
    let mut state = STATE.lock().unwrap();
    let before = (state.present, state.percent);
    state.present = panel.is_some();
    state.percent = now.or(state.percent);
    if before != (state.present, state.percent) {
        post(hwnd, false);
    }
    panel
}

fn run(hwnd: isize, rx: Receiver<Cmd>) -> Result<()> {
    // SAFETY: initialises com for this brightness thread before any wmi call.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let mut panel = bind(hwnd);
    while let Ok(first) = rx.recv() {
        // drags send dozens of positions a second; only the last one is applied.
        let mut cmds = vec![first];
        cmds.extend(rx.try_iter());
        if cmds.iter().any(|c| matches!(c, Cmd::Rebind)) {
            panel = bind(hwnd);
        }
        if let (Some(p), Some(Cmd::Set(percent))) = (&panel, cmds.iter().rev().find(|c| matches!(c, Cmd::Set(_)))) {
            let _ = p.set(*percent);
        }
    }
    Ok(())
}

pub struct Brightness;

impl crate::app::feature::Feature for Brightness {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        register(hwnd);
        spawn(hwnd);
        crate::app::router::on(WM_APP_BRIGHTNESS, |hwnd, wparam, _| {
            let external = wparam.0 != 0;
            if external {
                crate::features::osd::changed();
            }
            crate::app::shell::with_scene(|s| s.brightness(latest(), external));
            if external {
                crate::app::topmost::check(hwnd);
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
        crate::app::router::on(windows::Win32::UI::WindowsAndMessaging::WM_POWERBROADCAST, |hwnd, wparam, lparam| {
            // SAFETY: the router runs this handler only for WM_POWERBROADCAST.
            if let Some(external) = unsafe { changed(wparam, lparam) } {
                if external {
                    crate::features::osd::changed();
                }
                crate::app::shell::with_scene(|s| s.brightness(latest(), external));
                if external {
                    crate::app::topmost::check(hwnd);
                }
            }
            Some(windows::Win32::Foundation::LRESULT(1))
        });
        crate::app::router::on(windows::Win32::UI::WindowsAndMessaging::WM_DISPLAYCHANGE, |_, _, _| {
            rebind();
            None
        });
    }
}
