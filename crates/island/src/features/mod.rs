//! every feature the island starts, one per line in alphabetical order, here and in `ALL`.

pub mod agents;
pub mod appbar;
pub mod audio;
pub mod brightness;
pub mod capture;
pub mod clipboard;
pub mod devices;
pub mod fullscreen;
pub mod hotkey;
pub mod locks;
pub mod media;
pub mod osd;
pub mod power;
pub mod shelf;
pub mod shortcut;
pub mod system;
pub mod tools;
pub mod tray;
pub mod update;
pub mod usage;

use crate::app::feature::Feature;

pub static ALL: &[&dyn Feature] = &[
    &crate::features::agents::AgentCards,
    &crate::features::appbar::Appbar,
    &crate::features::audio::Audio,
    &crate::features::brightness::Brightness,
    &crate::features::capture::CaptureDot,
    &crate::features::clipboard::Clipboard,
    &crate::features::devices::Devices,
    &crate::features::fullscreen::Fullscreen,
    &crate::features::hotkey::Hotkeys,
    &crate::features::locks::Locks,
    &crate::features::media::Media,
    &crate::features::osd::Osd,
    &crate::features::power::PowerCards,
    &crate::features::shelf::Shelf,
    &crate::features::tools::Tools,
    &crate::features::tray::Tray,
    &crate::features::update::Updates,
    &crate::features::usage::UsageCards,
];
