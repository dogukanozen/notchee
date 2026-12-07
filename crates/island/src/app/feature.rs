use notchee_core::settings::Settings;
use windows::Win32::Foundation::HWND;

/// a feature plugs into the island through this trait and one line in `features.rs`; it keeps its own state and
/// registers its messages and timers with the router in `start`.
pub trait Feature: Sync {
    /// runs once on the window thread after the scene exists.
    fn start(&self, hwnd: HWND, settings: &Settings);

    /// runs after the settings file changed.
    fn settings(&self, _hwnd: HWND, _settings: &Settings) {}

    /// the taskbar, tray and media sessions belong to Explorer and are gone after it restarts.
    fn explorer_restarted(&self, _hwnd: HWND) {}

    /// runs in reverse start order after the island has hidden.
    fn stop(&self, _hwnd: HWND) {}
}
