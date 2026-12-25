use notchee_core::screen;
use notchee_core::settings::IslandSettings;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
use windows::core::{BOOL, PCWSTR};

pub struct Display {
    pub number: u32,
    /// from `screen::id`; empty when Windows names no monitor behind the display.
    pub id: String,
    pub primary: bool,
    pub size: (i32, i32),
    pub handle: HMONITOR,
}

pub fn list() -> Vec<Display> {
    unsafe extern "system" fn each(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: data is the vec passed by list, alive for the whole enumeration and touched by no one else.
        let out = unsafe { &mut *(data.0 as *mut Vec<Display>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: info carries its cbSize and mon comes from the enumeration.
        if unsafe { GetMonitorInfoW(mon, &mut info.monitorInfo) }.as_bool() {
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            let device = String::from_utf16_lossy(&info.szDevice[..len]);
            if let Some(number) = device.strip_prefix(r"\\.\DISPLAY").and_then(|n| n.parse().ok()) {
                let r = info.monitorInfo.rcMonitor;
                out.push(Display {
                    number,
                    id: monitor_id(&info.szDevice),
                    primary: info.monitorInfo.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
                    size: (r.right - r.left, r.bottom - r.top),
                    handle: mon,
                });
            }
        }
        TRUE
    }
    let mut out = Vec::<Display>::new();
    // SAFETY: out outlives the synchronous enumeration that writes to it through the callback.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    out.sort_by_key(|d| d.number);
    out
}

/// the screen the settings pick, or `None` while it isn't connected.
pub fn chosen<'a>(island: &IslandSettings, displays: &'a [Display]) -> Option<&'a Display> {
    if island.on_main_screen() {
        return displays.iter().find(|d| d.primary);
    }
    let connected: Vec<_> = displays.iter().map(|d| (d.number, d.id.as_str())).collect();
    screen::chosen(island, &connected).map(|at| &displays[at])
}

fn monitor_id(device: &[u16; 32]) -> String {
    for at in 0.. {
        let mut found = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        // SAFETY: device is the nul-terminated name Windows gave and found carries its cb.
        let more =
            unsafe { EnumDisplayDevicesW(PCWSTR(device.as_ptr()), at, &mut found, EDD_GET_DEVICE_INTERFACE_NAME) };
        if !more.as_bool() {
            break;
        }
        if found.StateFlags.contains(DISPLAY_DEVICE_ACTIVE) {
            let len = found.DeviceID.iter().position(|&c| c == 0).unwrap_or(found.DeviceID.len());
            return screen::id(&String::from_utf16_lossy(&found.DeviceID[..len])).unwrap_or_default().to_owned();
        }
    }
    String::new()
}
