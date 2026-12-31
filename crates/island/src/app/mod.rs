//! the island window: startup, message routing and the shell state features read.

pub mod feature;
pub mod ids;
pub mod router;
pub mod settings;
pub mod shell;
pub mod startup;
pub mod topmost;
mod window;

pub use window::other_island;

use notchee_core::island::Mode;
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage,
};
use windows::core::{Error, Result};

use crate::features;
use crate::scene;
use crate::scene::menu;

pub fn run() -> Result<()> {
    startup::begin();
    let hwnd = window::create()?;
    shell::set_window(hwnd);
    settings::start(hwnd);
    let current = settings::current();
    shell::set_language(&current.appearance.language);
    shell::set_shape(current.appearance.shape);
    let metrics = shell::metrics();
    let layout = shell::place(hwnd, &metrics)?.ok_or_else(|| Error::from(E_FAIL))?;

    // SAFETY: called once on the ui thread, which then pumps the messages the queue needs.
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?
    };
    let scene = scene::Scene::new(hwnd, metrics, layout, false, false)?;
    shell::post_region(hwnd, &metrics, layout, Mode::Collapsed, false);
    shell::set_scene(Some(scene));
    shell::start(hwnd);
    startup::arm(hwnd);
    for f in features::ALL {
        f.start(hwnd, &current);
    }
    #[cfg(feature = "dev")]
    crate::dev::cycle(hwnd);

    shell::arm_follow(hwnd);
    shell::watch_backdrop(hwnd, true);
    // SAFETY: hwnd is the island window created on this thread, which runs its message loop here.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        menu::close_now();
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    for f in features::ALL.iter().rev() {
        f.stop(hwnd);
    }
    // must be dropped before exit: inside ExitProcess the Intel driver spins forever on a dead thread.
    shell::set_scene(None);
    startup::settled();
    #[cfg(feature = "dev")]
    println!("exit, total process CPU: {:.0} ms", shell::process_cpu_ms());
    Ok(())
}

/// runs when the settings file changed: features first, then the shell, which may rebuild the scene.
fn settings_changed(hwnd: HWND) {
    let current = settings::current();
    for f in features::ALL {
        f.settings(hwnd, &current);
    }
    shell::settings_changed(hwnd, current);
}

fn explorer_restarted(hwnd: HWND) {
    for f in features::ALL {
        f.explorer_restarted(hwnd);
    }
    shell::relocate(hwnd);
}
