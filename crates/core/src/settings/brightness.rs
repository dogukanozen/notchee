//! the `[brightness]` table of the settings file.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct BrightnessSettings {
    pub hud: bool,
    pub slider: bool,
}

impl Default for BrightnessSettings {
    fn default() -> Self {
        Self { hud: true, slider: true }
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[brightness]
# Briefly show the brightness HUD when the laptop screen's brightness changes (brightness keys,
# Windows). Has no effect without a built-in screen.
hud = true
# Brightness slider under the volume slider on the Media page. Hidden without a built-in screen.
slider = true

";

#[cfg(test)]
mod tests {

    use crate::settings::{default_file, parse, write};

    #[test]
    fn brightness_hud_is_its_own_switch() {
        let s = parse(
            "[brightness]
hud = false
",
        )
        .unwrap();
        assert!(!s.brightness.hud && s.volume.hud && s.brightness.slider, "old files keep the slider");
        let text = write(&default_file(), None, &s);
        assert!(
            text.contains(
                "[brightness]
# Briefly show the brightness HUD"
            ) && text.contains(
                "[volume]
# Briefly show the volume HUD"
            )
        );
        assert_eq!(parse(&text), Ok(s));
    }
}
