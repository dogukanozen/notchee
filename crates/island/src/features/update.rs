//! builds from GitHub ask GitHub for a newer release on launch, waking and unlocking, at most every six hours, on the
//! channel the user picked. When an installer asset matches this machine, it is downloaded and SHA-256 verified in the
//! background, then installed silently on the next launch or when the screen locks, whichever comes first; the tray
//! menu installs it sooner. Without a matching installer the menu opens the release page. Store builds never ask, the
//! Store updates them.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use notchee_core::channel::Channel;
use notchee_core::notice::Notice;
use notchee_core::settings::Settings;
use notchee_core::t;
use notchee_core::update::{self, Release, Staged};
use notchee_win::update::Check;
use notchee_win::window::post;
use windows::Win32::Foundation::{HWND, LRESULT};
use windows::Win32::UI::WindowsAndMessaging::{
    PBT_APMRESUMEAUTOMATIC, PostQuitMessage, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK,
    WTS_SESSION_UNLOCK,
};

const WM_APP_UPDATE: u32 = crate::app::ids::message("update");
const FOUND_NONE: usize = 0;
const FOUND_ONE: usize = 1;
const FAILED: usize = 2;

#[derive(Clone)]
enum Found {
    Ready(Staged),
    Manual(Release),
}

impl Found {
    fn tag(&self) -> &str {
        match self {
            Self::Ready(s) => &s.tag,
            Self::Manual(r) => &r.tag,
        }
    }
}

/// the newest release the last check found and the channel it looked on, left by its thread.
static FOUND: Mutex<Option<(Channel, Found)>> = Mutex::new(None);

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static WANTED: Cell<Channel> = const { Cell::new(Channel::Stable) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn current_found() -> Option<Found> {
    let channel = WANTED.get();
    if let Some((_, found)) = FOUND.lock().unwrap().clone().filter(|(c, _)| *c == channel) {
        return Some(found);
    }
    if notchee_win::package::packaged() {
        return None;
    }
    notchee_win::update::load_ready(Some(channel), env!("CARGO_PKG_VERSION")).map(Found::Ready)
}

/// label for the tray menu row when a newer release is available or already staged.
pub fn menu_label() -> Option<String> {
    match current_found()? {
        Found::Ready(staged) => {
            let version = update::label(&staged.tag);
            Some(if staged.switches_channel() {
                t!("menu.update_switch", version = version)
            } else {
                t!("menu.update_restart", version = version)
            })
        }
        Found::Manual(release) => Some(t!("menu.update", version = update::label(&release.tag))),
    }
}

fn open_page(url: &str) {
    if let Err(e) = std::process::Command::new("explorer.exe").arg(url).spawn() {
        notchee_win::report!("[Update] release page failed to open: {e}");
    }
}

/// applies a verified staged installer silently and exits so it can replace the exe in place, or falls back to
/// the release page.
pub fn act() {
    let Some(found) = current_found() else { return };
    match found {
        Found::Ready(staged) => match notchee_win::update::apply(&staged) {
            Ok(()) => {
                // SAFETY: posted from the window thread to exit cleanly so the silent installer can replace the exe.
                unsafe { PostQuitMessage(0) };
            }
            Err(e) => {
                let url = staged.url.clone();
                failed(staged, &e);
                open_page(&url);
            }
        },
        Found::Manual(release) => open_page(&release.url),
    }
}

/// leaves the release page as the way to get a release whose installer didn't run.
fn failed(staged: Staged, e: &str) {
    notchee_win::report!("[Update] install failed: {e}");
    notchee_win::update::clear_staged();
    *FOUND.lock().unwrap() =
        Some((staged.channel, Found::Manual(Release { tag: staged.tag, url: staged.url, installer: None })));
}

/// installs the staged update without asking and is true when its installer took over. It reads the settings file itself:
/// the settings in memory can lag behind it, and are the defaults, with updates on, while the file is broken.
fn install_unattended(own: Option<HWND>) -> bool {
    // the installer closes every copy, and only this one knows whether a restart loses anything.
    if crate::app::other_island(own) {
        return false;
    }
    let Some(text) = notchee_win::store::path().and_then(|p| std::fs::read_to_string(p).ok()) else { return false };
    let Ok(settings) = notchee_core::settings::parse(&text) else { return false };
    if !settings.notices.updates {
        return false;
    }
    let Some(staged) = notchee_win::update::unattended(settings.notices.update_channel, env!("CARGO_PKG_VERSION"))
    else {
        return false;
    };
    notchee_win::update::apply_unattended(&staged).unwrap_or_else(|e| {
        failed(staged, &e);
        false
    })
}

/// runs before the island has a window; true when the installer will start the new version instead.
pub fn install_on_launch() -> bool {
    install_unattended(None)
}

/// a locked screen hides the restart; anything the user set up that a restart would lose waits for the next lock.
fn install_on_lock(hwnd: HWND) {
    if crate::app::shell::user_hidden() || crate::app::shell::locked() || crate::features::tools::in_use() {
        return;
    }
    if install_unattended(Some(hwnd)) {
        // SAFETY: posted from the window thread to exit cleanly so the silent installer can replace the exe.
        unsafe { PostQuitMessage(0) };
    }
}

fn check(hwnd: HWND) {
    let now = Instant::now();
    if !ON.get() || !update::due(LAST.get(), now) {
        return;
    }
    LAST.set(Some(now));
    let raw = hwnd.0 as isize;
    let channel = WANTED.get();
    let _ = std::thread::Builder::new().name("update".into()).spawn(move || {
        let answer = match ask(channel) {
            Ok(Some(found)) => {
                *FOUND.lock().unwrap() = Some((channel, found));
                FOUND_ONE
            }
            Ok(None) => {
                *FOUND.lock().unwrap() = None;
                FOUND_NONE
            }
            Err(e) => {
                notchee_win::report!("[Update] check failed: {e}");
                FAILED
            }
        };
        post(HWND(raw as _), WM_APP_UPDATE, answer);
    });
}

fn ask(channel: Channel) -> Result<Option<Found>, String> {
    let release = match notchee_win::update::check(channel, env!("CARGO_PKG_VERSION"))? {
        Check::Available(release) => release,
        Check::UpToDate | Check::LocalBuild => return Ok(None),
    };
    if release.installer.is_none() {
        return Ok(Some(Found::Manual(release)));
    }
    match notchee_win::update::stage(channel, &release, |_| {}) {
        Ok(staged) => Ok(Some(Found::Ready(staged))),
        Err(e) => {
            notchee_win::report!("[Update] download failed: {e}");
            Ok(Some(Found::Manual(release)))
        }
    }
}

/// the release whose card was shown, so each release shows its card once.
fn announced_file() -> Option<PathBuf> {
    notchee_win::store::path().and_then(|p| p.parent().map(|d| d.join("update")))
}

fn first_time(tag: &str) -> bool {
    let Some(file) = announced_file() else { return true };
    if std::fs::read_to_string(&file).is_ok_and(|t| t.trim() == tag) {
        return false;
    }
    if let Err(e) = std::fs::write(&file, tag) {
        notchee_win::report!("[Update] announced release write failed: {e}");
    }
    true
}

fn apply(hwnd: HWND, settings: &Settings) {
    let on = settings.notices.updates && !notchee_win::package::packaged();
    ON.set(on);
    if WANTED.replace(settings.notices.update_channel) != settings.notices.update_channel {
        // another channel is asked at once instead of hours later.
        LAST.set(None);
    }
    if on {
        if let Some(staged) =
            notchee_win::update::load_ready(Some(settings.notices.update_channel), env!("CARGO_PKG_VERSION"))
        {
            *FOUND.lock().unwrap() = Some((settings.notices.update_channel, Found::Ready(staged)));
        }
        check(hwnd);
    } else {
        *FOUND.lock().unwrap() = None;
        LAST.set(None);
    }
}

pub struct Updates;

impl crate::app::feature::Feature for Updates {
    fn start(&self, hwnd: HWND, settings: &Settings) {
        if !notchee_win::package::packaged() {
            notchee_win::update::cleanup_stale(env!("CARGO_PKG_VERSION"));
        }
        crate::app::router::on(WM_APP_UPDATE, |hwnd, wparam, _| {
            match wparam.0 {
                // the next wake tries again instead of hours later.
                FAILED => LAST.set(None),
                FOUND_ONE if ON.get() => {
                    if let Some(found) = current_found()
                        && first_time(found.tag())
                    {
                        crate::app::shell::with_scene(|s| {
                            s.notice(Notice::Update { version: update::label(found.tag()) })
                        });
                        crate::app::topmost::check(hwnd);
                    }
                }
                _ => {}
            }
            Some(LRESULT(0))
        });
        crate::app::router::on(WM_POWERBROADCAST, |hwnd, wparam, _| {
            if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                check(hwnd);
            }
            None
        });
        crate::app::router::on(WM_WTSSESSION_CHANGE, |hwnd, wparam, _| {
            match wparam.0 as u32 {
                WTS_SESSION_LOCK => install_on_lock(hwnd),
                // a PC that never sleeps would otherwise only check on launch.
                WTS_SESSION_UNLOCK => check(hwnd),
                _ => {}
            }
            None
        });
        apply(hwnd, settings);
    }

    fn settings(&self, hwnd: HWND, settings: &Settings) {
        apply(hwnd, settings);
    }
}
