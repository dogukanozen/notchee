use std::path::Path;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, w};

/// paths carry the user name, so only the file name is logged.
pub fn shown(app: &str) -> &str {
    let path = Path::new(app);
    if path.is_absolute() { path.file_name().and_then(|n| n.to_str()).unwrap_or("?") } else { app }
}

/// launching can take seconds; don't block the window thread.
pub fn open(app: &str) {
    let target = if Path::new(app).is_absolute() { app.to_owned() } else { format!(r"shell:AppsFolder\{app}") };
    // SAFETY: the thread initialises com before using the shell and target outlives the call.
    let _ = std::thread::Builder::new().name("shortcut".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let r = ShellExecuteW(None, w!("open"), &HSTRING::from(&target), None, None, SW_SHOWNORMAL);
        if r.0 as isize <= 32 {
            notchee_win::report!("[Shortcut] shortcut failed to open ({}): {}", shown(&target), r.0 as isize);
        }
    });
}
