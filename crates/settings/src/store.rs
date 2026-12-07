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
    let readable = settings::parse(&text).is_ok();
    let out = settings::write(&text, base.as_ref().filter(|_| readable), &s);
    store::save(&out).map_err(|e| e.to_string())?;
    *base = Some(s);
    Ok(())
}
