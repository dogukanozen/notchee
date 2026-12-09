//! builds from GitHub ask GitHub for a newer release on launch and on waking, at most once a day, on the channel the
//! user picked (Stable unless changed); Store builds never ask, the Store updates them. A find shows a card once per
//! release and adds a menu row that opens its page.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use notchee_core::channel::Channel;
use notchee_core::notice::Notice;
use notchee_core::settings::Settings;
use notchee_core::update::{self, Release};
use notchee_win::window::post;
use windows::Win32::Foundation::{HWND, LRESULT};
use windows::Win32::UI::WindowsAndMessaging::{PBT_APMRESUMEAUTOMATIC, WM_POWERBROADCAST};

const WM_APP_UPDATE: u32 = crate::app::ids::message("update");
const FOUND_NONE: usize = 0;
const FOUND_ONE: usize = 1;
const FAILED: usize = 2;

/// the newest release the last check found and the channel it looked on, left by its thread.
static FOUND: Mutex<Option<(Channel, Release)>> = Mutex::new(None);

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static WANTED: Cell<Channel> = const { Cell::new(Channel::Stable) };
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// a find from before the channel changed doesn't count.
pub fn available() -> Option<Release> {
    FOUND.lock().unwrap().clone().filter(|(c, _)| *c == WANTED.get()).map(|(_, r)| r)
}

/// the release page, opened by the browser; nothing is downloaded here.
pub fn open() {
    let Some(found) = available() else { return };
    if let Err(e) = std::process::Command::new("explorer.exe").arg(&found.url).spawn() {
        notchee_win::report!("[Update] release page failed to open: {e}");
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

fn ask(channel: Channel) -> Result<Option<Release>, String> {
    match channel {
        Channel::Stable => notchee_win::update::latest()
            .map(|body| body.and_then(|b| update::newer_stable(env!("CARGO_PKG_VERSION"), &b))),
        // a build made by hand has no build time to compare with.
        Channel::Nightly => match Channel::built() {
            Some(built) => {
                notchee_win::update::recent().map(|body| body.and_then(|b| update::newer_nightly(built, &b)))
            }
            None => Ok(None),
        },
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
        // another channel is asked at once instead of a day later.
        LAST.set(None);
    }
    if on {
        check(hwnd);
    } else {
        *FOUND.lock().unwrap() = None;
        LAST.set(None);
    }
}

pub struct Updates;

impl crate::app::feature::Feature for Updates {
    fn start(&self, hwnd: HWND, settings: &Settings) {
        crate::app::router::on(WM_APP_UPDATE, |hwnd, wparam, _| {
            match wparam.0 {
                // the next wake tries again instead of a day later.
                FAILED => LAST.set(None),
                FOUND_ONE if ON.get() => {
                    if let Some(found) = available()
                        && first_time(&found.tag)
                    {
                        crate::app::shell::with_scene(|s| {
                            s.notice(Notice::Update { version: update::label(&found.tag) })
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
        apply(hwnd, settings);
    }

    fn settings(&self, hwnd: HWND, settings: &Settings) {
        apply(hwnd, settings);
    }
}
