use std::io;
use std::path::PathBuf;
use std::time::Duration;

use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

pub fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Notchee").join("settings.toml"))
}

/// temp file then rename, so the island never reads a half-written file.
pub fn save(text: &str) -> io::Result<()> {
    let file = path().ok_or_else(|| io::Error::other("APPDATA is not set"))?;
    std::fs::create_dir_all(file.parent().unwrap())?;
    let tmp = file.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &file)
}

pub fn watch(changed: impl Fn() + Send + 'static) {
    let Some(dir) = path().and_then(|p| p.parent().map(|d| HSTRING::from(d.as_os_str()))) else { return };
    let _ = std::thread::Builder::new().name("settings-watch".into()).spawn(move || {
        let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME;
        // SAFETY: dir is a nul-terminated string that outlives the call.
        let Ok(handle) = (unsafe { FindFirstChangeNotificationW(&dir, false, filter) }) else {
            eprintln!("[Settings] can't watch the settings folder");
            return;
        };
        loop {
            // SAFETY: handle is the change notification opened above and never closed while the loop runs.
            if unsafe { WaitForSingleObject(handle, INFINITE) } != WAIT_OBJECT_0 {
                return;
            }
            // editors write in several steps; let them finish.
            std::thread::sleep(Duration::from_millis(150));
            // SAFETY: handle is the change notification opened above and never closed while the loop runs.
            if unsafe { FindNextChangeNotification(handle) }.is_err() {
                return;
            }
            changed();
        }
    });
}

pub fn edit() {
    let Some(file) = path() else { return };
    // SAFETY: the thread initialises com before using the shell and file outlives both calls.
    let _ = std::thread::Builder::new().name("edit".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let file = HSTRING::from(file.as_os_str());
        if ShellExecuteW(None, w!("open"), &file, None, None, SW_SHOWNORMAL).0 as isize <= 32 {
            ShellExecuteW(None, w!("open"), w!("notepad.exe"), &file, None, SW_SHOWNORMAL);
        }
    });
}
