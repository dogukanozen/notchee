//! start with Windows: a `Run` entry named after the channel without a package, the manifest's `StartupTask` inside
//! one. The settings app sits next to the island in both, so both read and write the same entry.

use notchee_core::channel::Channel;
use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::System::Registry::*;
use windows::core::*;

use crate::package;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn command() -> Option<String> {
    std::env::current_exe().ok().map(|p| format!("\"{}\"", p.with_file_name("notchee.exe").display()))
}

fn entry() -> HSTRING {
    HSTRING::from(Channel::current().name())
}

/// an entry pointing to another build counts as off.
pub fn enabled() -> bool {
    if package::packaged() {
        return task()
            .and_then(|t| t.State())
            .is_ok_and(|s| matches!(s, StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy));
    }
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: buf and len describe the same buffer in bytes.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            &entry(),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut len),
        )
    };
    if r.is_err() {
        return false;
    }
    let value = String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]);
    command().is_some_and(|c| c.eq_ignore_ascii_case(&value))
}

pub fn set(on: bool) {
    if package::packaged() {
        // a task the user turned off in Task Manager can't be turned back on from here; `enabled` then stays false.
        let r = task().and_then(|t| if on { t.RequestEnableAsync()?.join().map(|_| ()) } else { t.Disable() });
        if let Err(e) = r {
            eprintln!("[Startup] start with Windows update failed: {e:?}");
        }
        return;
    }
    let name = entry();
    // SAFETY: wide is a nul-terminated utf-16 string passed with its byte length.
    let r = unsafe {
        match command().filter(|_| on) {
            Some(cmd) => {
                let wide: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    &name,
                    REG_SZ.0,
                    Some(wide.as_ptr() as *const _),
                    (wide.len() * 2) as u32,
                )
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &name),
        }
    };
    if r.is_err() {
        eprintln!("[Startup] start with Windows update failed: {r:?}");
    }
}

/// `GetAsync` finds no task in a package with two applications, so the package's list is searched by id.
fn task() -> Result<StartupTask> {
    let id = HSTRING::from(package::STARTUP_TASK);
    let tasks = StartupTask::GetForCurrentPackageAsync()?.join()?;
    for t in tasks {
        if t.TaskId()? == id {
            return Ok(t);
        }
    }
    Err(Error::empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_names_the_island_next_to_this_exe() {
        let cmd = command().unwrap();
        assert!(cmd.starts_with('"') && cmd.ends_with("notchee.exe\""), "{cmd}");
    }

    #[test]
    fn the_entry_is_named_after_the_channel() {
        assert_eq!(entry(), Channel::current().name());
    }
}
