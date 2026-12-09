pub mod agent;
pub mod apps;
pub mod display;
pub mod hotkey;
pub mod icon;
pub mod locale;
pub mod log;
pub mod package;
pub mod process;
pub mod startup;
pub mod store;
pub mod update;
pub mod usage;
pub mod window;

/// an error line, `report!("[Tag] what failed: {e}")`: to the debug console, and to the log file once
/// [`log::start`] ran.
#[macro_export]
macro_rules! report {
    ($($arg:tt)*) => {{
        let line = format!($($arg)*);
        eprintln!("{line}");
        $crate::log::write(&line);
    }};
}
