//! start with Windows: a `Run` entry named after the channel without a package, the manifest's `StartupTask` inside
//! one. Windows shows a package's startup task only to the app that declares it, the island; the settings app
//! reaches it by running the island with [`ARG`].

use notchee_core::channel::Channel;
use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::System::Registry::*;
use windows::core::*;

use crate::package;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

/// `notchee.exe --startup [on|off]`: the island turns the startup task on or off, then exits with 1 when it is on.
pub const ARG: &str = "--startup";

fn command() -> Option<String> {
    std::env::current_exe().ok().map(|p| format!("\"{}\"", p.with_file_name("notchee.exe").display()))
}

fn entry() -> HSTRING {
    HSTRING::from(Channel::current().name())
}

/// an entry pointing to another build counts as off.
pub fn enabled() -> bool {
    if package::packaged() {
        return through_island(None);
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
        through_island(Some(on));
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
        crate::report!("[Startup] start with Windows update failed: {r:?}");
    }
}

/// the island's side of [`ARG`]: the exit code for `notchee.exe --startup <arg>`.
pub fn answer(arg: Option<&str>) -> i32 {
    // a task the user turned off in Task Manager can't be turned back on from here; it then answers off.
    let r = match arg {
        Some("on") => task().and_then(|t| t.RequestEnableAsync()?.join().map(|_| ())),
        Some("off") => task().and_then(|t| t.Disable()),
        _ => Ok(()),
    };
    if let Err(e) = r {
        crate::report!("[Startup] start with Windows update failed: {e:?}");
    }
    let on = task()
        .and_then(|t| t.State())
        .is_ok_and(|s| matches!(s, StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy));
    i32::from(on)
}

fn island_args(on: Option<bool>) -> Vec<&'static str> {
    let mut args = vec![ARG];
    args.extend(on.map(|on| if on { "on" } else { "off" }));
    args
}

/// runs the island through the package's alias, which starts it as the island's app; true when it answers on.
fn through_island(on: Option<bool>) -> bool {
    let Some(exe) = package::own_island_alias() else { return false };
    match std::process::Command::new(exe).args(island_args(on)).status() {
        Ok(s) => s.code() == Some(1),
        Err(e) => {
            crate::report!("[Startup] can't run the island: {e}");
            false
        }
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

    #[test]
    fn the_settings_app_asks_the_island_to_read_or_switch_the_task() {
        assert_eq!(island_args(None), [ARG]);
        assert_eq!(island_args(Some(true)), [ARG, "on"]);
        assert_eq!(island_args(Some(false)), [ARG, "off"]);
    }

    #[test]
    fn without_a_package_the_island_answers_off() {
        assert_eq!(answer(None), 0);
    }
}
