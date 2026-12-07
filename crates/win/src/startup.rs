//! the settings app sits in the same folder, so both read and write the same entry.

use windows::Win32::System::Registry::*;
use windows::core::*;

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("Notchee");

fn command() -> Option<String> {
    std::env::current_exe().ok().map(|p| format!("\"{}\"", p.with_file_name("notchee.exe").display()))
}

/// an entry pointing to another build counts as off.
pub fn enabled() -> bool {
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: buf and len describe the same buffer in bytes.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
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
    // SAFETY: wide is a nul-terminated utf-16 string passed with its byte length.
    let r = unsafe {
        match command().filter(|_| on) {
            Some(cmd) => {
                let wide: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    NAME,
                    REG_SZ.0,
                    Some(wide.as_ptr() as *const _),
                    (wide.len() * 2) as u32,
                )
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME),
        }
    };
    if r.is_err() {
        eprintln!("[Startup] start with Windows update failed: {r:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_names_the_island_next_to_this_exe() {
        let cmd = command().unwrap();
        assert!(cmd.starts_with('"') && cmd.ends_with("notchee.exe\""), "{cmd}");
    }
}
