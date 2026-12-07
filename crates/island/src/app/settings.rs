use std::path::PathBuf;
use std::sync::Mutex;

use notchee_core::settings::{Settings, TOUR_ARG, default_file, parse};
use notchee_win::store::{edit, path, watch};
use notchee_win::window::post;
use windows::Win32::Foundation::HWND;

pub const WM_APP_SETTINGS: u32 = crate::app::ids::message("settings");

static CURRENT: Mutex<Option<Settings>> = Mutex::new(None);

pub fn current() -> Settings {
    CURRENT.lock().unwrap().clone().unwrap_or_default()
}

fn app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.with_file_name("notchee-settings.exe");
    exe.exists().then_some(exe)
}

fn launch(exe: &PathBuf, args: &[&str]) {
    if let Err(e) = std::process::Command::new(exe).args(args).spawn() {
        eprintln!("[Settings] settings app failed to open: {e}");
    }
}

pub fn open() {
    match app() {
        Some(exe) => launch(&exe, &[]),
        None => edit(),
    }
}

/// called before the window thread so the first scene uses the right settings.
pub fn start(hwnd: HWND) {
    let Some(file) = path() else { return };
    let first_run = !file.exists();
    if first_run {
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        if let Err(e) = std::fs::write(&file, default_file()) {
            eprintln!("[Settings] settings file write failed: {e}");
        }
    }
    load(&file);
    if first_run && let Some(exe) = app() {
        launch(&exe, &[TOUR_ARG]);
    }
    let raw = hwnd.0 as isize;
    watch(move || {
        if load(&file) {
            post(HWND(raw as _), WM_APP_SETTINGS, 0);
        }
    });
}

fn load(file: &PathBuf) -> bool {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("[Settings] settings file read failed: {e}");
            return false;
        }
    };
    match parse(&text) {
        Ok(s) => {
            let mut cur = CURRENT.lock().unwrap();
            let changed = cur.as_ref() != Some(&s);
            *cur = Some(s);
            changed
        }
        Err(e) => {
            eprintln!("[Settings] settings file is broken, keeping the previous settings: {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_change_counts_and_a_broken_file_keeps_the_last_settings() {
        let file = std::env::temp_dir().join(format!("notchee-settings-{}.toml", std::process::id()));
        let defaults = default_file();
        std::fs::write(&file, &defaults).unwrap();
        load(&file);
        assert!(!load(&file), "the same file again is no change");

        std::fs::write(&file, defaults.replace("follow_mouse = false", "follow_mouse = true")).unwrap();
        assert!(load(&file));
        assert!(current().island.follow_mouse);

        std::fs::write(&file, "[island").unwrap();
        assert!(!load(&file));
        assert!(current().island.follow_mouse, "a broken file keeps the previous settings");

        std::fs::remove_file(&file).unwrap();
        assert!(!load(&file), "a missing file changes nothing");
    }
}
