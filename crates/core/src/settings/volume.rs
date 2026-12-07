//! the `[volume]` table of the settings file.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct VolumeSettings {
    pub hud: bool,
    /// the Windows volume and brightness flyout is one window, so both hide together.
    pub hide_windows: bool,
    pub mixer: bool,
}

impl Default for VolumeSettings {
    fn default() -> Self {
        Self { hud: true, hide_windows: true, mixer: true }
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[volume]
# Briefly show the volume HUD when the volume changes (volume keys, another app).
hud = true
# Hide the Windows volume and brightness flyout. Both are one window and hide together; applies
# even when the island's HUDs are off. The Windows flyout returns when the island exits.
hide_windows = true
# Mixer button next to the volume slider on the Media page. It opens each app's volume under the
# island, the same setting as the Windows volume mixer: an app's own slider doesn't move.
mixer = true

";

#[cfg(test)]
mod tests {

    use crate::settings::{Settings, parse, write};

    #[test]
    fn mixer_defaults_on_and_round_trips() {
        assert!(
            parse(
                "[volume]
hud = false
"
            )
            .unwrap()
            .volume
            .mixer,
            "old files get the mixer"
        );
        let mut s = Settings::default();
        s.volume.mixer = false;
        let text = write(
            "[volume]
hud = true
",
            None,
            &s,
        );
        assert!(text.contains("mixer = false") && text.contains("# Mixer button next to"));
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn hide_windows_defaults_on_and_round_trips() {
        assert!(parse("[volume]\nhud = false\n").unwrap().volume.hide_windows, "old files hide too");
        let mut s = Settings::default();
        s.volume.hide_windows = false;
        let text = write("[volume]\nhud = true\n", None, &s);
        assert!(text.contains("hide_windows = false") && text.contains("# Hide the Windows volume"));
        assert_eq!(parse(&text), Ok(s));
    }
}
