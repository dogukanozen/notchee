use std::path::PathBuf;
use std::sync::Mutex;

use notchee_core::settings::{Settings, TOUR_ARG, default_file, parse};
use notchee_win::package;
use notchee_win::store::{adopt, edit, path, watch};
use notchee_win::window::post;
use windows::Win32::Foundation::HWND;

pub const WM_APP_SETTINGS: u32 = crate::app::ids::message("settings");

static CURRENT: Mutex<Option<Settings>> = Mutex::new(None);

pub fn current() -> Settings {
    CURRENT.lock().unwrap().clone().unwrap_or_default()
}

enum App {
    /// the settings app of this package, started through the package so it gets the same settings folder.
    Packaged,
    Beside(PathBuf),
}

fn app() -> Option<App> {
    if package::packaged() {
        return Some(App::Packaged);
    }
    let exe = std::env::current_exe().ok()?.with_file_name("notchee-settings.exe");
    exe.exists().then_some(App::Beside(exe))
}

fn launch(app: &App, args: &[&str]) {
    let r = match app {
        App::Packaged => package::activate(package::SETTINGS_APP, &args.join(" ")).map_err(|e| e.to_string()),
        App::Beside(exe) => std::process::Command::new(exe).args(args).spawn().map(|_| ()).map_err(|e| e.to_string()),
    };
    if let Err(e) = r {
        notchee_win::report!("[Settings] settings app failed to open: {e}");
    }
}

pub fn open() {
    match app() {
        Some(app) => launch(&app, &[]),
        None => edit(),
    }
}

/// called before the window thread so the first scene uses the right settings.
pub fn start(hwnd: HWND) {
    adopt();
    let Some(file) = path() else { return };
    let first_run = !file.exists();
    if first_run {
        let _ = std::fs::create_dir_all(file.parent().unwrap());
        if let Err(e) = std::fs::write(&file, default_file()) {
            notchee_win::report!("[Settings] settings file write failed: {e}");
        }
    }
    load(&file);
    if first_run && let Some(app) = app() {
        launch(&app, &[TOUR_ARG]);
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
            notchee_win::report!("[Settings] settings file read failed: {e}");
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
            notchee_win::report!("[Settings] settings file is broken, keeping the previous settings: {e}");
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
