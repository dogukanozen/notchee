use std::cell::Cell;

use notchee_core::notice::{Notice, Power};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, PBT_POWERSETTINGCHANGE};

thread_local! {static POWER: Cell<Power> = Cell::new(Power::default());}

pub fn register(hwnd: HWND) {
    for guid in [GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING] {
        // SAFETY: hwnd is the island window and guid is a local that outlives the call.
        if let Err(e) = unsafe { RegisterPowerSettingNotification(HANDLE(hwnd.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE) }
        {
            notchee_win::report!("[Power] power notification unavailable: {e}");
        }
    }
}

/// # Safety
/// `lparam` must come from a `WM_POWERBROADCAST` message.
pub unsafe fn changed(wparam: WPARAM, lparam: LPARAM) -> Option<Notice> {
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
    let mut next = POWER.get();
    match s.PowerSetting {
        g if g == GUID_ACDC_POWER_SOURCE => next.plugged = Some(value == 0),
        g if g == GUID_BATTERY_PERCENTAGE_REMAINING => next.percent = Some(value.min(100) as u8),
        _ => return None,
    }
    POWER.replace(next).change(next)
}

pub struct PowerCards;

impl crate::app::feature::Feature for PowerCards {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        register(hwnd);
        crate::app::router::on(windows::Win32::UI::WindowsAndMessaging::WM_POWERBROADCAST, |hwnd, wparam, lparam| {
            // SAFETY: the router runs this handler only for WM_POWERBROADCAST.
            if let Some(n) = unsafe { changed(wparam, lparam) } {
                crate::app::shell::with_scene(|s| s.notice(n));
                crate::app::topmost::check(hwnd);
            }
            Some(windows::Win32::Foundation::LRESULT(1))
        });
    }
}
