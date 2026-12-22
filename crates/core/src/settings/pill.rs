//! the `[pill]` table of the settings file: what the closed island shows and how much room it leaves.

use serde::{Deserialize, Serialize};

use crate::content::{Anchor, Part};

/// part ids are strings so an id from a newer version doesn't break the file.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct PillSettings {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
    /// DIPs beside the parts on show.
    pub space: i32,
    /// the usage as a number beside each AI tool's ring.
    pub percent: bool,
    /// which of Claude's, Codex's and Antigravity's windows their rings show; Grok Build only has months.
    pub ai_window: AiWindow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiWindow {
    /// while it runs (`Usage::shown`).
    #[default]
    FiveHour,
    Weekly,
}

impl Default for PillSettings {
    fn default() -> Self {
        let ids = |p: &[Part]| p.iter().map(|p| p.id().to_string()).collect();
        Self {
            left: ids(&[Part::Cover]),
            center: ids(&[Part::Mic]),
            right: ids(&[Part::Timer, Part::Bars]),
            space: 73,
            percent: false,
            ai_window: AiWindow::FiveHour,
        }
    }
}

impl PillSettings {
    /// left, middle and right; an unknown id is skipped and a part named twice stays where it first appears.
    pub fn zones(&self) -> [Vec<Part>; 3] {
        let mut seen = Vec::new();
        [&self.left, &self.center, &self.right].map(|zone| {
            zone.iter()
                .filter_map(|id| Part::from_id(id))
                .filter(|p| {
                    let first = !seen.contains(p);
                    seen.push(*p);
                    first
                })
                .collect()
        })
    }

    pub fn shows(&self, part: Part) -> bool {
        self.zones().iter().flatten().any(|&p| p == part)
    }

    /// its zone's; a part left out holds on to the side the song-change banner puts it on.
    pub fn anchor(&self, part: Part) -> Anchor {
        let [left, center, right] = self.zones();
        if left.contains(&part) {
            Anchor::Left
        } else if right.contains(&part) {
            Anchor::Right
        } else if center.contains(&part) {
            Anchor::Center
        } else {
            match part {
                Part::Cover => Anchor::Left,
                Part::Bars => Anchor::Right,
                _ => Anchor::Center,
            }
        }
    }

    pub fn space(&self) -> f32 {
        self.space.max(0) as f32
    }

    /// a file from before the pill could be arranged: `[media] pill = false` left out the cover and bars,
    /// `[notices] timer = false` the timer's ring.
    pub(super) fn migrated(music: Option<bool>, timer: Option<bool>) -> Self {
        let mut s = Self::default();
        let drop = |zone: &mut Vec<String>, part: Part| zone.retain(|id| id != part.id());
        for zone in [&mut s.left, &mut s.center, &mut s.right] {
            if music == Some(false) {
                drop(zone, Part::Cover);
                drop(zone, Part::Bars);
            }
            if timer == Some(false) {
                drop(zone, Part::Timer);
            }
        }
        s
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[pill]
# What the closed island shows from its left end, in its middle and up to its right end: \"cover\"
# and \"bars\" (react to sound, read ~30 times a second) while music plays, \"mic\" while an app uses
# the microphone or camera, \"timer\" while one runs, \"claude\", \"codex\" and \"antigravity\" (their
# usage, read with their own sign-in; Antigravity while it's open) while the window below runs, \"grok\"
# (Grok Build and Cursor) while any of the month is spent.
# Parts left out don't show.
left = [\"cover\"]
center = [\"mic\"]
right = [\"timer\", \"bars\"]
# Room beside the parts, in DIPs; the island is never narrower than its parts nor wider than 360.
space = 73
# The usage as a number beside the Claude, Codex, Antigravity and Grok Build rings.
percent = false
# The AI tools' window in their rings: \"five_hour\" while it runs, or \"weekly\" while any of the week is spent.
# Grok Build always shows its month.
ai_window = \"five_hour\"

";

#[cfg(test)]
mod tests {

    use crate::content::{Anchor, Part};
    use crate::settings::{PillSettings, Settings, default_file, parse, write};

    #[test]
    fn unknown_and_repeated_parts_drop_and_the_rest_round_trip() {
        let mut s = Settings::default();
        s.pill.left = vec!["codex".into(), "future".into(), "cover".into()];
        s.pill.center = vec!["cover".into()];
        s.pill.right = vec!["bars".into(), "codex".into()];
        s.pill.space = 20;
        assert_eq!(s.pill.zones(), [vec![Part::Codex, Part::Cover], vec![], vec![Part::Bars]]);
        assert_eq!((s.pill.anchor(Part::Codex), s.pill.anchor(Part::Bars)), (Anchor::Left, Anchor::Right));
        assert_eq!(s.pill.anchor(Part::Timer), Anchor::Center, "left out");
        assert!(!s.pill.shows(Part::Mic));
        let text = write("[volume]\nhud = true\n", None, &s);
        assert!(
            text.contains("[pill]") && text.contains("# What the closed island shows") && text.contains("space = 20")
        );
        assert_eq!(parse(&text), Ok(s), "unknown ids stay in the file");
        assert_eq!(PillSettings { space: -5, ..Default::default() }.space(), 0.0);
    }

    #[test]
    fn files_from_before_the_pill_keep_what_they_showed() {
        let default = PillSettings::default();
        let old =
            |media: &str, notices: &str| parse(&format!("[media]\n{media}\n[notices]\n{notices}\n")).unwrap().pill;
        assert_eq!(old("pill = true", "timer = true"), default);
        assert_eq!(old("bars = true", "charging = true"), default, "a missing old key takes today's default");
        let quiet = old("pill = false", "timer = true");
        assert_eq!(quiet.zones(), [vec![], vec![Part::Mic], vec![Part::Timer]]);
        let none = old("pill = false", "timer = false");
        assert_eq!(none.zones(), [vec![], vec![Part::Mic], vec![]]);
        let kept = parse("[media]\npill = false\n[pill]\nleft = [\"cover\"]\n").unwrap().pill;
        assert_eq!(kept.zones()[0], vec![Part::Cover], "a [pill] table wins over the old keys");
        assert_eq!(parse(&default_file()).unwrap().pill, default);
    }

    #[test]
    fn a_migrated_pill_is_written_whole_on_the_next_save() {
        let text = "[media]\npill = false\n[notices]\ntimer = true\n";
        let base = parse(text).unwrap();
        let mut s = base.clone();
        s.volume.hud = false;
        let out = write(text, Some(&base), &s);
        assert!(out.contains("pill = false"), "the old key stays in the file:\n{out}");
        assert_eq!(parse(&out).unwrap().pill, base.pill, "not the default table:\n{out}");
    }
}
