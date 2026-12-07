use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::BOOL;

pub struct Display {
    pub number: u32,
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
