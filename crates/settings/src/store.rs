//! the file is reread each time and only values the window changed are written, so manual edits survive.

use std::sync::Mutex;

use notchee_core::settings::{self, Settings};
use notchee_win::store;

static BASE: Mutex<Option<Settings>> = Mutex::new(None);

fn read() -> String {
    store::path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

pub fn load() -> Settings {
    let parsed = settings::parse(&read()).ok();
    let s = parsed.clone().unwrap_or_default();
    *BASE.lock().unwrap() = parsed;
    s
}

pub fn changed() -> Option<Settings> {
    let parsed = settings::parse(&read()).ok()?;
    let mut base = BASE.lock().unwrap();
    if base.as_ref() == Some(&parsed) {
        return None;
    }
    *base = Some(parsed.clone());
    Some(parsed)
}

pub fn save(s: Settings) -> Result<(), String> {
    let text = read();
    let mut base = BASE.lock().unwrap();
    store::save(&rewrite(&text, base.as_ref(), &s)).map_err(|e| e.to_string())?;
    *base = Some(s);
    Ok(())
}

/// `text` with the fields the window changed since it read `base`; a broken file gets every field written.
fn rewrite(text: &str, base: Option<&Settings>, s: &Settings) -> String {
    let readable = settings::parse(text).is_ok();
    settings::write(text, base.filter(|_| readable), s)
}

#[cfg(test)]
mod tests {
    use notchee_core::settings::Autohide;

    use super::*;

    #[test]
    fn a_hand_edit_made_while_the_window_was_open_survives() {
        let base = settings::parse("").unwrap();
        let edited = "[island]\nmonitor = 2\n";
        let mut s = base.clone();
        s.island.autohide = Autohide::Always;
        let out = settings::parse(&rewrite(edited, Some(&base), &s)).unwrap();
        assert_eq!(out.island.monitor, 2, "the window did not touch the monitor");
        assert_eq!(out.island.autohide, Autohide::Always);
    }

    #[test]
    fn a_broken_file_gets_everything_the_window_shows() {
        let base = settings::parse("").unwrap();
        let mut s = base.clone();
        s.island.monitor = 3;
        assert_eq!(settings::parse(&rewrite("[island\nmonitor = ", Some(&base), &s)), Ok(s));
    }
}
