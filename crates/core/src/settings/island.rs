//! the `[island]` table of the settings file.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct IslandSettings {
    #[serde(deserialize_with = "hotkey", serialize_with = "hotkey_text")]
    pub hotkey: Option<Hotkey>,
    pub monitor: u32,
    /// from `screen::id`; empty in files older than it, where the number decides.
    pub monitor_id: String,
    pub follow_mouse: bool,
    /// right by default since touchpads rarely have a middle button.
    pub lock: MouseButton,
    #[serde(deserialize_with = "hotkey", serialize_with = "hotkey_text")]
    pub lock_hotkey: Option<Hotkey>,
    pub fullscreen: Fullscreen,
    pub autohide: Autohide,
}

impl Default for IslandSettings {
    fn default() -> Self {
        Self {
            hotkey: "Win+Shift+D".parse().ok(),
            monitor: 0,
            monitor_id: String::new(),
            follow_mouse: false,
            lock: MouseButton::Right,
            lock_hotkey: None,
            fullscreen: Fullscreen::Alerts,
            autohide: Autohide::Off,
        }
    }
}

impl IslandSettings {
    pub fn on_main_screen(&self) -> bool {
        self.monitor == 0 && self.monitor_id.is_empty()
    }
}

/// what the island does while a fullscreen app covers its screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fullscreen {
    Hide,
    /// hidden, but gauges and cards still come; the mouse doesn't open it.
    #[default]
    Alerts,
    Show,
}

/// when the island stays out of sight until the mouse reaches the top of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Autohide {
    #[default]
    Off,
    /// while the foreground window is maximized on the island's screen.
    Maximized,
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    Middle,
    #[default]
    Right,
    Back,
    Forward,
    Off,
}

fn hotkey<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Hotkey>, D::Error> {
    let text = String::deserialize(d)?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(serde::de::Error::custom)
}

fn hotkey_text<S: Serializer>(h: &Option<Hotkey>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&h.map(|h| h.to_string()).unwrap_or_default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    F(u8),
    Space,
}

/// requires a modifier so a bare key isn't taken from the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: Key,
}

impl FromStr for Hotkey {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let parts: Vec<String> = s.split('+').map(|p| p.trim().to_ascii_lowercase()).collect();
        let (key, mods) = parts.split_last().ok_or("empty shortcut")?;
        let mut h = Hotkey { ctrl: false, alt: false, shift: false, win: false, key: Key::Space };
        for m in mods {
            let flag = match m.as_str() {
                "ctrl" | "control" => &mut h.ctrl,
                "alt" => &mut h.alt,
                "shift" => &mut h.shift,
                "win" => &mut h.win,
                _ => return Err(format!("unknown modifier: {m}")),
            };
            if std::mem::replace(flag, true) {
                return Err(format!("repeated modifier: {m}"));
            }
        }
        if !(h.ctrl || h.alt || h.shift || h.win) {
            return Err(format!("shortcut needs a modifier (Ctrl, Alt, Shift, Win): {s}"));
        }
        let mut chars = key.chars();
        h.key = match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphanumeric() => Key::Char(c.to_ascii_uppercase()),
            _ if key == "space" => Key::Space,
            _ => match key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
                Some(n @ 1..=24) => Key::F(n),
                _ => return Err(format!("unknown key: {key}")),
            },
        };
        Ok(h)
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (on, name) in [(self.win, "Win"), (self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Char(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "F{n}"),
            Key::Space => write!(f, "Space"),
        }
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[island]
# Shortcut that hides and shows the island. Modifiers: Ctrl, Alt, Shift, Win; key: A-Z, 0-9,
# F1-F24, Space. Leave empty (\"\") to turn it off.
hotkey = \"Win+Shift+D\"
# Screen the island sits on: 0 is the main screen; 1, 2… are Windows display numbers. Falls back
# to the main screen if not connected.
monitor = 0
# Which screen that is, filled in by the settings app: Windows can renumber screens when one is
# connected or removed. While set, it decides instead of the number; clear it to go by the number.
monitor_id = \"\"
# Move the island to the screen the mouse is on; when on, `monitor` is ignored. Polls the mouse a
# few times a second (a small but constant cost).
follow_mouse = false
# Mouse button that locks and closes the open island; while locked the mouse doesn't open it and
# the same button unlocks it: \"right\", \"middle\", \"back\", \"forward\", \"off\".
lock = \"right\"
# Shortcut that locks and unlocks the island; same format as `hotkey`. Leave empty (\"\") to turn
# it off.
lock_hotkey = \"\"
# While a fullscreen app (game, video) covers the island's screen: \"hide\" hides it; \"alerts\" hides
# it but the volume and brightness indicators and cards still appear, and the mouse doesn't open it;
# \"show\" keeps it on top as usual.
fullscreen = \"alerts\"
# Keep the island out of sight until the mouse reaches the top of the screen above it; indicators
# and cards still appear: \"off\", \"maximized\" (while the window in front is maximized), \"always\".
autohide = \"off\"

";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, default_file, parse, write};

    #[test]
    fn hotkey_parses_and_prints_back() {
        let h: Hotkey = " ctrl + Alt+d ".parse().unwrap();
        assert_eq!((h.ctrl, h.alt, h.shift, h.win, h.key), (true, true, false, false, Key::Char('D')));
        assert_eq!(h.to_string(), "Ctrl+Alt+D");
        assert_eq!("Win+F12".parse::<Hotkey>().unwrap().key, Key::F(12));
        assert_eq!("Shift+Space".parse::<Hotkey>().unwrap().key, Key::Space);
        for bad in ["D", "Ctrl+", "Ctrl+Ctrl+D", "Hyper+D", "Ctrl+F25", "Ctrl+Ş", "Ctrl+Enter"] {
            assert!(bad.parse::<Hotkey>().is_err(), "{bad}");
        }
    }

    #[test]
    fn empty_hotkey_disables_and_bad_hotkey_breaks_file() {
        assert_eq!(parse("[island]\nhotkey = \"\"").unwrap().island.hotkey, None);
        assert!(parse("[island]\nhotkey = \"Ctrl+Enter\"").is_err());
    }

    #[test]
    fn follow_mouse_defaults_off_and_round_trips() {
        assert!(!Settings::default().island.follow_mouse);
        let mut s = Settings::default();
        s.island.follow_mouse = true;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("# Move the island to the screen") && text.contains("follow_mouse = true"));
        assert_eq!(parse(&text), Ok(s));
        assert!(!parse("[island]\nmonitor = 2\n").unwrap().island.follow_mouse, "old files stay put");
    }

    #[test]
    fn monitor_id_defaults_empty_and_round_trips() {
        let old = parse("[island]\nmonitor = 2\n").unwrap();
        assert_eq!((old.island.monitor, old.island.monitor_id.as_str()), (2, ""), "old files go by the number");
        assert!(!old.island.on_main_screen() && Settings::default().island.on_main_screen());
        let mut s = Settings::default();
        s.island.monitor = 3;
        s.island.monitor_id = "DELD116#4&341e6355&0&UID4145".into();
        let text = write(&default_file(), None, &s);
        assert!(text.contains("# Which screen that is"));
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn lock_button_round_trips() {
        assert_eq!(parse("[island]\nlock = \"back\"").unwrap().island.lock, MouseButton::Back);
        assert!(parse("[island]\nlock = \"left\"").is_err());
        let mut s = Settings::default();
        s.island.lock = MouseButton::Off;
        let text = write(&default_file(), None, &s);
        assert!(text.contains("lock = \"off\"") && text.contains("# Mouse button that locks"));
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn lock_defaults_to_right_button_and_no_hotkey() {
        let s = parse("[island]\nmonitor = 2\n").unwrap();
        assert_eq!((s.island.lock, s.island.lock_hotkey), (MouseButton::Right, None));
        assert_eq!(
            parse("[island]\nlock = \"middle\"").unwrap().island.lock,
            MouseButton::Middle,
            "a chosen button stays"
        );
    }

    #[test]
    fn fullscreen_and_autohide_default_and_round_trip() {
        let s = parse(
            "[island]
monitor = 2
",
        )
        .unwrap();
        assert_eq!(
            (s.island.fullscreen, s.island.autohide),
            (Fullscreen::Alerts, Autohide::Off),
            "old files get the defaults"
        );
        assert!(
            parse(
                "[island]
fullscreen = \"never\""
            )
            .is_err()
        );
        let mut s = Settings::default();
        s.island.fullscreen = Fullscreen::Hide;
        s.island.autohide = Autohide::Maximized;
        let text = write(&default_file(), None, &s);
        assert!(
            text.contains("fullscreen = \"hide\"")
                && text.contains("autohide = \"maximized\"")
                && text.contains("# While a fullscreen app")
        );
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn lock_hotkey_round_trips() {
        let mut s = Settings::default();
        s.island.lock_hotkey = "Win+Shift+L".parse().ok();
        let text = write(&default_file(), None, &s);
        assert!(text.contains("lock_hotkey = \"Win+Shift+L\"") && text.contains("# Shortcut that locks and unlocks"));
        assert_eq!(parse(&text), Ok(s));
        assert!(parse("[island]\nlock_hotkey = \"L\"").is_err());
    }
}
