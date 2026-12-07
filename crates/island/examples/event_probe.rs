//! logs how power, brightness and Bluetooth events arrive: `cargo run -p notchee --example event_probe`.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING, GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS,
    GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS,
};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_collections::{IIterable, IMapView};

const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const AQS: &str = "(System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" OR \
                   System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\") AND \
                   System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True";

/// device id → (name, connected).
type Names = HashMap<String, (String, Option<bool>)>;

static START: OnceLock<Instant> = OnceLock::new();
static NAMES: Mutex<Option<Names>> = Mutex::new(None);

fn log(what: &str) {
    let t = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{t:9.3}s  {what}");
    let _ = out.flush();
}

fn connected(props: &IMapView<HSTRING, IInspectable>) -> Option<bool> {
    let v = props.Lookup(&HSTRING::from(CONNECTED)).ok()?;
    v.cast::<IReference<bool>>().ok()?.Value().ok()
}

fn power_status() -> String {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe {
        let _ = GetSystemPowerStatus(&mut s);
    }
    format!(
        "AC={} battery={}% flags=0x{:02x} saver={}",
        s.ACLineStatus, s.BatteryLifePercent, s.BatteryFlag, s.SystemStatusFlag
    )
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_POWERBROADCAST {
        match wparam.0 as u32 {
            PBT_POWERSETTINGCHANGE => {
                let s = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
                let value = if s.DataLength >= 4 {
                    unsafe { (s.Data.as_ptr() as *const u32).read_unaligned() }
                } else {
                    s.Data[0] as u32
                };
                let name = match s.PowerSetting {
                    g if g == GUID_ACDC_POWER_SOURCE => "power source (0 AC, 1 battery, 2 UPS)",
                    g if g == GUID_BATTERY_PERCENTAGE_REMAINING => "battery percentage",
                    g if g == GUID_POWER_SAVING_STATUS => "battery saver",
                    g if g == GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS => "built-in screen brightness",
                    g if g == GUID_CONSOLE_DISPLAY_STATE => "display (0 off, 1 on, 2 dimmed)",
                    _ => "unknown setting",
                };
                log(&format!("PBT_POWERSETTINGCHANGE {name} = {value}"));
            }
            PBT_APMPOWERSTATUSCHANGE => log(&format!("PBT_APMPOWERSTATUSCHANGE {}", power_status())),
            other => log(&format!("WM_POWERBROADCAST {other:#x}")),
        }
        return LRESULT(1);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn watch_bluetooth() -> Result<DeviceWatcher> {
    *NAMES.lock().unwrap() = Some(HashMap::new());
    let props: IIterable<HSTRING> = vec![HSTRING::from(CONNECTED)].into();
    let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &HSTRING::from(AQS),
        &props,
        DeviceInformationKind::AssociationEndpoint,
    )?;
    w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(|_, info| {
        if let Some(info) = info.as_ref() {
            let id = info.Id()?.to_string();
            let name = info.Name()?.to_string();
            let c = connected(&info.Properties()?);
            log(&format!("BT added: {name} connected={c:?}"));
            NAMES.lock().unwrap().as_mut().unwrap().insert(id, (name, c));
        }
        Ok(())
    }))?;
    w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, update| {
        if let Some(update) = update.as_ref() {
            let id = update.Id()?.to_string();
            let c = connected(&update.Properties()?);
            let mut names = NAMES.lock().unwrap();
            let entry = names.as_mut().unwrap().entry(id.clone()).or_insert((id, None));
            let changed = c.is_some() && c != entry.1;
            log(&format!("BT updated: {} connected={c:?}{}", entry.0, if changed { "  ← CHANGED" } else { "" }));
            if c.is_some() {
                entry.1 = c;
            }
        }
        Ok(())
    }))?;
    w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, update| {
        if let Some(update) = update.as_ref() {
            log(&format!("BT removed: {}", update.Id()?));
        }
        Ok(())
    }))?;
    w.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(|_, _| {
        log("BT initial scan done");
        Ok(())
    }))?;
    w.Start()?;
    Ok(w)
}

fn main() -> Result<()> {
    START.get_or_init(Instant::now);
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        let instance = GetModuleHandleW(None)?;
        let class = w!("NotcheeEventProbe");
        RegisterClassW(&WNDCLASSW {
            hInstance: instance.into(),
            lpfnWndProc: Some(wndproc),
            lpszClassName: class,
            ..Default::default()
        });
        // broadcast messages only reach top-level windows; it stays hidden.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Notchee event probe"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        for guid in [
            GUID_ACDC_POWER_SOURCE,
            GUID_BATTERY_PERCENTAGE_REMAINING,
            GUID_POWER_SAVING_STATUS,
            GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS,
            GUID_CONSOLE_DISPLAY_STATE,
        ] {
            RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE)?;
        }
        log(&format!("start {}", power_status()));
        let _watcher = watch_bluetooth()?;
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
