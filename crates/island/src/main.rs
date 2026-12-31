#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod features;
mod scene;

use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::core::Result;

fn main() -> Result<()> {
    notchee_win::log::start();
    match std::env::args().nth(1).as_deref() {
        Some(notchee_core::agent::HOOK_ARG) => {
            notchee_win::agent::receive();
            return Ok(());
        }
        // the installer runs it before deleting the exe, which Claude Code's hooks would otherwise still call.
        Some("--uninstall") => {
            if let Some(exe) = notchee_win::package::island_command()
                && let Err(e) = notchee_win::agent::remove_hooks_of(&exe)
            {
                notchee_win::report!("[Agent] can't update Claude Code's settings: {e}");
            }
            return Ok(());
        }
        Some(notchee_win::startup::ARG) => {
            std::process::exit(notchee_win::startup::answer(std::env::args().nth(2).as_deref()));
        }
        _ => {}
    }
    // SAFETY: called once at startup before any window exists.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    #[cfg(feature = "dev")]
    if let Some(done) = dev::run(&std::env::args().collect::<Vec<_>>()) {
        return done;
    }
    if features::update::install_on_launch() {
        return Ok(());
    }
    app::run()
}

/// measurement and snapshot modes; not shipped.
#[cfg(feature = "dev")]
mod dev {
    use notchee_core::i18n;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    use windows::core::Result;

    /// modes that exit instead of starting the island.
    pub fn run(args: &[String]) -> Option<Result<()>> {
        match args.get(1).map(String::as_str)? {
            "--snapshot" => {
                let dir = args.get(2).map_or("target/snapshot", String::as_str);
                i18n::set(notchee_win::locale::resolve(args.get(3).map_or(i18n::SYSTEM, String::as_str)));
                Some(crate::scene::snapshot::run(std::path::Path::new(dir)))
            }
            "--bench-content" => Some(crate::scene::bench_content(args.get(2).map(String::as_str))),
            _ => None,
        }
    }

    /// `--cycle N`: opens and closes N times without the mouse, then exits.
    pub fn cycle(hwnd: HWND) {
        let args: Vec<String> = std::env::args().collect();
        let Some(n) = args.windows(2).find(|w| w[0] == "--cycle").map(|w| w[1].parse().unwrap_or(10)) else {
            return;
        };
        let raw = hwnd.0 as isize;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            for _ in 0..n {
                for inside in [true, false] {
                    crate::app::shell::post_pointer(inside);
                    std::thread::sleep(std::time::Duration::from_millis(1400));
                }
            }
            // SAFETY: posting to a handle that is gone fails harmlessly and the message carries no pointers.
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        });
    }
}
