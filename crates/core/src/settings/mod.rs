mod appearance;
mod brightness;
mod island;
mod media;
mod notices;
mod pages;
mod pill;
mod shortcuts;
mod usage;
mod volume;

pub use appearance::{AppearanceSettings, Shape, Size, Theme};
pub use brightness::BrightnessSettings;
pub use island::{Autohide, Fullscreen, Hotkey, IslandSettings, Key, MouseButton};
pub use media::{MediaSettings, SENSITIVITY};
pub use notices::{AiUsage, GlowScreens, GlowStyle, NoticeSettings};
pub use pages::PageSettings;
pub use pill::{AiWindow, PillSettings};
pub use shortcuts::ShortcutSettings;
pub use usage::{UsageSettings, UsageShow};
pub use volume::VolumeSettings;

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, Item, Table};

/// missing fields fall back to defaults and unknown ones are ignored, keeping versions compatible.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub island: IslandSettings,
    pub volume: VolumeSettings,
    pub brightness: BrightnessSettings,
    pub media: MediaSettings,
    pub pill: PillSettings,
    pub usage: UsageSettings,
    pub notices: NoticeSettings,
    pub pages: PageSettings,
    pub shortcuts: ShortcutSettings,
    pub appearance: AppearanceSettings,
}

/// asks the settings app for the first-run tour; the island passes it when it writes the settings file.
pub const TOUR_ARG: &str = "--tour";

/// the settings file written on first run: a header, then each table with its comments.
pub fn default_file() -> String {
    let header = "\
# Notchee settings. The island applies changes as soon as you save.

";
    [
        header,
        island::DEFAULT,
        volume::DEFAULT,
        brightness::DEFAULT,
        media::DEFAULT,
        pill::DEFAULT,
        usage::DEFAULT,
        notices::default_text(),
        pages::DEFAULT,
        shortcuts::DEFAULT,
        appearance::DEFAULT,
    ]
    .concat()
}

pub fn parse(text: &str) -> Result<Settings, String> {
    let mut s: Settings = toml::from_str(text).map_err(|e: toml::de::Error| e.to_string())?;
    if let Ok(raw) = toml::from_str::<toml::Table>(text)
        && !raw.contains_key("pill")
    {
        let old = |table: &str, key: &str| raw.get(table)?.get(key)?.as_bool();
        s.pill = PillSettings::migrated(old("media", "pill"), old("notices", "timer"));
    }
    Ok(s)
}

/// updates values in place, keeping comments and unknown keys; with `base`, writes only changed fields.
pub fn write(text: &str, base: Option<&Settings>, s: &Settings) -> String {
    let defaults: DocumentMut = default_file().parse().unwrap();
    let mut doc: DocumentMut = text.parse().unwrap_or_else(|_| defaults.clone());
    let mut base = base.map(|b| (b, document(b)));
    // the number and the id name one screen, so changing either writes both over an edit made meanwhile.
    if let Some((b, doc)) = &mut base
        && (b.island.monitor, &b.island.monitor_id) != (s.island.monitor, &s.island.monitor_id)
        && let Some(island) = doc.get_mut("island").and_then(Item::as_table_mut)
    {
        island.remove("monitor");
        island.remove("monitor_id");
    }
    merge(doc.as_table_mut(), document(s).as_table(), base.as_ref().map(|(_, b)| b.as_table()), defaults.as_table());
    doc.to_string()
}

fn document(s: &Settings) -> DocumentMut {
    toml::to_string(s).expect("settings serialize to TOML").parse().unwrap()
}

fn merge(dst: &mut Table, src: &Table, base: Option<&Table>, defaults: &Table) {
    for (key, item) in src.iter() {
        let old = base.and_then(|b| b.get(key));
        if let (Item::Value(new), Some(Item::Value(old))) = (item, old)
            && new.to_string() == old.to_string()
        {
            continue;
        }
        let missing = !dst.contains_key(key);
        if missing && let Some((k, d)) = defaults.get_key_value(key) {
            let mut d = d.clone();
            // the comment before the first table is the file header and stays in place.
            if let Item::Table(t) = &mut d {
                t.decor_mut().set_prefix("\n");
            }
            dst.insert_formatted(k, d);
        }
        match (dst.get_mut(key), item) {
            // a table the file lacked holds the defaults now, not what `base` read.
            (Some(Item::Table(d)), Item::Table(s)) => merge(
                d,
                s,
                old.and_then(Item::as_table).filter(|_| !missing),
                defaults.get(key).and_then(Item::as_table).unwrap_or(&Table::new()),
            ),
            (Some(Item::Value(d)), Item::Value(s)) => {
                let decor = d.decor().clone();
                *d = s.clone();
                *d.decor_mut() = decor;
            }
            _ => {
                dst.insert(key, item.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_matches_defaults() {
        assert_eq!(parse(&default_file()), Ok(Settings::default()));
    }

    #[test]
    fn missing_and_unknown_fields_are_tolerated() {
        assert_eq!(parse(""), Ok(Settings::default()));
        let s = parse("[volume]\nhud = false\nfuture = 1\n[other]\nx = 2\n").unwrap();
        assert!(!s.volume.hud);
    }

    #[test]
    fn write_keeps_comments_and_unknown_fields() {
        assert_eq!(write(&default_file(), None, &Settings::default()), default_file());
        let mut s = Settings::default();
        s.island.hotkey = None;
        s.volume.hud = false;
        s.shortcuts.apps = vec!["Chrome".into(), r"C:\Apps\x.exe".into()];
        let text = write(&format!("{}\n[future]\nx = 1 # kept\n", default_file()), None, &s);
        assert_eq!(parse(&text), Ok(s));
        assert!(
            text.contains("# Briefly show the volume HUD")
                && text.contains("x = 1 # kept")
                && text.contains("hud = false")
        );
    }

    #[test]
    fn write_brings_missing_fields_with_their_comments() {
        let mut s = Settings::default();
        s.island.monitor = 2;
        let text = write("[volume]\nhud = true\n", None, &s);
        assert_eq!(parse(&text), Ok(s));
        assert!(
            text.contains("# Shortcut that hides")
                && text.contains("# Screen the island sits on")
                && text.contains("monitor = 2")
        );
        assert!(!text.contains("# Notchee settings"), "the header comment must not move with the table:\n{text}");
    }

    #[test]
    fn write_keeps_outside_edits_it_did_not_make() {
        let base = Settings::default();
        let mut s = base.clone();
        s.island.monitor = 2;
        let outside = default_file().replace("hud = true", "hud = false");
        let text = write(&outside, Some(&base), &s);
        let got = parse(&text).unwrap();
        assert_eq!((got.island.monitor, got.volume.hud), (2, false));
    }

    #[test]
    fn write_never_mixes_two_screens() {
        let mut base = Settings::default();
        base.island.monitor = 2;
        let mut s = base.clone();
        s.island.monitor = 0;
        let outside = "[island]\nmonitor = 3\nmonitor_id = \"B\"\n";
        let got = parse(&write(outside, Some(&base), &s)).unwrap();
        assert!(got.island.on_main_screen(), "{:?}", got.island);
        let got = parse(&write(outside, Some(&base), &base)).unwrap();
        assert_eq!((got.island.monitor, got.island.monitor_id.as_str()), (3, "B"), "untouched here, so it stays");
    }

    #[test]
    fn write_repairs_broken_file() {
        let s = Settings { volume: VolumeSettings { hud: false, ..Default::default() }, ..Default::default() };
        let text = write("[volume\nhud = ", None, &s);
        assert_eq!(parse(&text), Ok(s));
        assert!(text.starts_with("# Notchee settings"));
    }

    #[test]
    fn broken_file_is_an_error() {
        assert!(parse("[volume\nhud = ").is_err());
        assert!(parse("[volume]\nhud = \"yes\"").is_err());
        assert!(parse("[appearance]\ntheme = \"blue\"").is_err());
    }
}
