//! the Store build runs inside an MSIX package, GitHub builds run without one; the same exe takes either road by
//! asking for its package identity. The names here match `packaging/AppxManifest.xml`.

use std::path::PathBuf;
use std::sync::OnceLock;

use windows::Storage::ApplicationData;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFamilyName;
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::UI::Shell::{AO_NONE, ApplicationActivationManager, IApplicationActivationManager};
use windows::core::{HSTRING, PWSTR, Result};

/// the island's `Application` in the manifest.
pub const ISLAND_APP: &str = "Notchee";
/// the settings app's `Application` in the manifest.
pub const SETTINGS_APP: &str = "Settings";
/// the manifest's `StartupTask`.
pub const STARTUP_TASK: &str = "NotcheeStartup";
/// the manifest's `AppExecutionAlias` for the island.
const ALIAS: &str = "notchee.exe";

/// the package family name, or `None` when the process has no package.
pub fn family_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(|| {
        let mut len = 0u32;
        // SAFETY: a null buffer with length 0 only asks for the needed length.
        let first = unsafe { GetCurrentPackageFamilyName(&mut len, None) };
        if first != ERROR_INSUFFICIENT_BUFFER {
            // APPMODEL_ERROR_NO_PACKAGE: a build without a package.
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        // SAFETY: buf holds len utf-16 units, the length the first call asked for.
        let r = unsafe { GetCurrentPackageFamilyName(&mut len, Some(PWSTR(buf.as_mut_ptr()))) };
        if r != ERROR_SUCCESS {
            crate::report!("[Package] family name failed: {r:?}");
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]))
    })
    .as_deref()
}

pub fn packaged() -> bool {
    family_name().is_some()
}

/// the package's own folder for settings; the virtualised AppData view isn't relied on.
pub fn local_state() -> Option<&'static PathBuf> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            packaged().then_some(())?;
            let path = ApplicationData::Current().and_then(|d| d.LocalFolder()).and_then(|f| f.Path());
            match path {
                Ok(p) => Some(PathBuf::from(p.to_os_string())),
                Err(e) => {
                    crate::report!("[Package] local folder failed: {e:?}");
                    None
                }
            }
        })
        .as_ref()
}

/// starts another app of this package; launching its exe directly would run it without the package's identity.
pub fn activate(app: &str, arguments: &str) -> Result<()> {
    let Some(family) = family_name() else { return Err(windows::core::Error::empty()) };
    let id = HSTRING::from(format!("{family}!{app}"));
    // SAFETY: com is set up on this thread first, the activation manager is used only here, and both strings outlive
    // the call.
    unsafe {
        // the island's first launch opens the tour before its window thread has set up com; on a thread that already
        // has it this changes nothing.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let manager: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
        manager.ActivateApplication(&id, &HSTRING::from(arguments), AO_NONE)?;
    }
    Ok(())
}

/// what another program should run to reach the island: inside a package the exe sits in a versioned folder that
/// changes with each update, so the alias stands in for it.
pub fn island_command() -> Option<PathBuf> {
    if packaged() {
        return std::env::var_os("LOCALAPPDATA")
            .map(|d| PathBuf::from(d).join("Microsoft").join("WindowsApps").join(ALIAS));
    }
    std::env::current_exe().ok().map(|p| p.with_file_name(ALIAS))
}

/// the island's alias in this package's own folder; the shared one goes to whichever package took `notchee.exe` last.
pub fn own_island_alias() -> Option<PathBuf> {
    let family = family_name()?;
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Microsoft").join("WindowsApps").join(family).join(ALIAS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_run_has_no_package() {
        assert!(!packaged());
        assert!(local_state().is_none());
        assert!(activate(SETTINGS_APP, "").is_err());
        assert!(own_island_alias().is_none());
    }

    #[test]
    fn without_a_package_other_programs_run_the_island_next_to_this_exe() {
        let exe = island_command().unwrap();
        assert_eq!(exe.file_name().unwrap(), "notchee.exe");
        assert_eq!(exe.parent(), std::env::current_exe().unwrap().parent());
    }
}
