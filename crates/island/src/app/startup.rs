//! the startup marker next to the settings file; the rules are in `notchee_core::startup`.

use std::cell::Cell;
use std::path::PathBuf;

use notchee_core::startup::{Launch, SETTLE};
use notchee_win::store::path;
use notchee_win::window::{kill_timer, set_timer};
use windows::Win32::Foundation::{HWND, LRESULT};
use windows::Win32::UI::WindowsAndMessaging::{ENDSESSION_CLOSEAPP, PostQuitMessage, WM_ENDSESSION};

use crate::app::router;

const SETTLED: usize = crate::app::ids::timer("startup.settled");

thread_local! {
    static LAUNCH: Cell<Launch> = const { Cell::new(Launch::Normal) };
}

fn marker() -> Option<PathBuf> {
    path().and_then(|p| p.parent().map(|d| d.join("starting")))
}

/// runs before anything that could crash; the marker stays until `settled`.
pub fn begin() {
    let Some(file) = marker() else { return };
    let previous = std::fs::read_to_string(&file).ok();
    let (launch, text) = Launch::begin(previous.as_deref());
    let _ = std::fs::create_dir_all(file.parent().unwrap());
    if let Err(e) = std::fs::write(&file, text) {
        notchee_win::report!("[Startup] marker write failed: {e}");
    }
    if let Launch::Recovery { failed } = launch {
        notchee_win::report!(
            "[Startup] {failed} launch(es) in a row died before settling; Windows' flyout stays as it is"
        );
    }
    LAUNCH.set(launch);
}

/// true when the last launch died early; parts that change other programs stay off until the next launch.
pub fn recovery() -> bool {
    LAUNCH.get().recovery()
}

pub fn arm(hwnd: HWND) {
    // Store updates close the app via Restart Manager and relaunch it only when registered; GitHub builds use the
    // installer's `/LAUNCH=1` flag instead.
    if notchee_win::package::packaged() {
        notchee_win::startup::register_restart();
    }
    router::on_timer(SETTLED, |hwnd, id| {
        kill_timer(hwnd, id);
        settled();
    });
    // a sign-out or package update may end the process before it settles, which isn't a crash.
    router::on(WM_ENDSESSION, |_, wparam, lparam| {
        if wparam.0 != 0 {
            settled();
            if (lparam.0 as u32) & ENDSESSION_CLOSEAPP != 0 {
                // SAFETY: posted from the window thread to exit cleanly before the updater replaces the package.
                unsafe { PostQuitMessage(0) };
                return Some(LRESULT(0));
            }
        }
        None
    });
    set_timer(hwnd, SETTLED, SETTLE.as_millis() as u32);
}

pub fn settled() {
    let Some(file) = marker() else { return };
    match std::fs::remove_file(&file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => notchee_win::report!("[Startup] marker remove failed: {e}"),
    }
}
