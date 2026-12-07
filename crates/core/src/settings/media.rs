//! the `[media]` table of the settings file.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct MediaSettings {
    pub bars: bool,
    pub spectrum: bool,
    pub progress: bool,
    /// how strongly the sound bars react; clamped to `SENSITIVITY`.
    pub sensitivity: f32,
}

pub const SENSITIVITY: (f32, f32) = (0.5, 2.0);

impl MediaSettings {
    pub fn sensitivity(&self) -> f32 {
        if self.sensitivity.is_finite() { self.sensitivity.clamp(SENSITIVITY.0, SENSITIVITY.1) } else { 1.0 }
    }
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self { bars: true, spectrum: true, progress: true, sensitivity: 1.0 }
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[media]
# Bars that react to sound, right of the title on the Media page. Reads the output ~30 times a
# second while music plays and the page is on screen.
bars = true
# Bars show frequencies, bass on the left and treble on the right (captures a copy of the output).
# false: volume level as a wave spreading from the center.
spectrum = true
# Progress bar and elapsed time under the track on the Media page.
progress = true
# How strongly the sound bars react, from 0.5 (calm) to 2.0 (lively).
sensitivity = 1.0

";

#[cfg(test)]
mod tests {

    use crate::settings::{Settings, parse, write};

    #[test]
    fn media_bars_default_on_page_off_in_pill_and_round_trip() {
        let s = parse("[volume]\nhud = false\n").unwrap();
        assert_eq!((s.media.bars, s.media.spectrum), (true, true), "old files get the defaults");
        let mut s = Settings::default();
        s.media.bars = false;
        s.brightness.slider = false;
        let text = write("[volume]\nhud = true\n", None, &s);
        assert!(text.contains("bars = false") && text.contains("# Bars that react to sound"));
        assert!(text.contains("slider = false") && text.contains("# Brightness slider under"));
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn progress_and_sensitivity_default_clamp_and_round_trip() {
        let s = parse(
            "[media]
bars = false
",
        )
        .unwrap();
        assert_eq!((s.media.progress, s.media.sensitivity()), (true, 1.0), "old files get the defaults");
        assert_eq!(
            parse(
                "[media]
sensitivity = 9.0"
            )
            .unwrap()
            .media
            .sensitivity(),
            2.0
        );
        assert_eq!(
            parse(
                "[media]
sensitivity = 0.1"
            )
            .unwrap()
            .media
            .sensitivity(),
            0.5
        );
        let mut s = Settings::default();
        s.media.progress = false;
        s.media.sensitivity = 1.6;
        let text = write(
            "[volume]
hud = true
",
            None,
            &s,
        );
        assert!(
            text.contains("progress = false") && text.contains("sensitivity = 1.6") && text.contains("# How strongly")
        );
        assert_eq!(parse(&text), Ok(s));
    }
}
