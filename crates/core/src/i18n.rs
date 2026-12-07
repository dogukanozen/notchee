//! UI text. English is the source language; other locales fall back to it key by key.
//!
//! A message is text with `{name}` placeholders, or an object of CLDR plural categories
//! (`zero`, `one`, `two`, `few`, `many`, `other`) chosen by the `count` argument.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::{Arc, RwLock};

use intl_pluralrules::{PluralCategory, PluralRuleType, PluralRules};
use serde::{Deserialize, Serialize};
use unic_langid::LanguageIdentifier;

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

pub const SOURCE: &str = "en";
pub const SYSTEM: &str = "system";
pub const PLURALS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Message {
    Text(String),
    Plural(BTreeMap<String, String>),
}

pub type Messages = BTreeMap<String, Message>;

pub fn tags() -> impl Iterator<Item = &'static str> {
    LOCALES.iter().map(|(tag, _)| *tag)
}

pub fn parse(text: &str) -> Result<Messages, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

fn areas(tag: &str) -> &'static [(&'static str, &'static str)] {
    LOCALES.iter().find(|(t, _)| *t == tag).map_or(&[], |(_, areas)| areas)
}

/// untranslated entries come out of translation tools empty; they fall back like missing ones.
fn load(tag: &str) -> Messages {
    let mut messages = Messages::new();
    for (_, text) in areas(tag) {
        messages.extend(parse(text).unwrap_or_default());
    }
    clean(messages)
}

fn clean(mut messages: Messages) -> Messages {
    messages.retain(|_, m| match m {
        Message::Text(s) => !s.is_empty(),
        Message::Plural(forms) => {
            forms.retain(|_, s| !s.is_empty());
            forms.contains_key("other")
        }
    });
    messages
}

/// the language's own name, for the language list.
pub fn name(tag: &str) -> String {
    match load(tag).remove("language.name") {
        Some(Message::Text(s)) => s,
        _ => tag.to_string(),
    }
}

/// an available tag as chosen, otherwise the first Windows preference that matches, trimming
/// subtags (`pt-BR` → `pt`), then by language alone (`pt` → `pt-BR`); English when nothing does.
pub fn negotiate(choice: &str, preferred: &[String]) -> &'static str {
    let chosen = (choice != SYSTEM).then_some(choice);
    let wanted: Vec<&str> = chosen.into_iter().chain(preferred.iter().map(String::as_str)).collect();
    let find = |t: &str| tags().find(|a| a.eq_ignore_ascii_case(t));
    for w in &wanted {
        let mut t = *w;
        loop {
            if let Some(a) = find(t) {
                return a;
            }
            match t.rfind('-') {
                Some(i) => t = &t[..i],
                None => break,
            }
        }
    }
    let language = |t: &str| t.split('-').next().unwrap_or("").to_ascii_lowercase();
    wanted.iter().find_map(|w| tags().find(|a| language(a) == language(w))).unwrap_or(SOURCE)
}

pub struct Catalog {
    tag: &'static str,
    messages: Messages,
    rules: Option<PluralRules>,
}

impl Catalog {
    pub fn new(tag: &'static str) -> Self {
        Self::with(tag, if tag == SOURCE { Messages::new() } else { load(tag) })
    }

    fn with(tag: &'static str, own: Messages) -> Self {
        let mut messages = load(SOURCE);
        messages.extend(clean(own));
        let rules = |t: &str| {
            t.parse::<LanguageIdentifier>().ok().and_then(|l| PluralRules::create(l, PluralRuleType::CARDINAL).ok())
        };
        let rules = rules(tag).or_else(|| rules(tag.split('-').next().unwrap_or(tag)));
        Self { tag, messages, rules }
    }

    pub fn tag(&self) -> &'static str {
        self.tag
    }

    pub fn messages(&self) -> &Messages {
        &self.messages
    }

    /// a missing key shows as itself so it is noticed, never as an empty string.
    pub fn get(&self, key: &str, args: &[(&str, &dyn Display)]) -> String {
        let text = match self.messages.get(key) {
            None => return key.to_string(),
            Some(Message::Text(s)) => s.as_str(),
            Some(Message::Plural(forms)) => {
                let count = args.iter().find(|(n, _)| *n == "count").map(|(_, v)| v.to_string());
                let category = count.and_then(|c| self.rules.as_ref()?.select(c.as_str()).ok());
                category
                    .and_then(|c| forms.get(category_name(c)))
                    .or_else(|| forms.get("other"))
                    .map_or("", String::as_str)
            }
        };
        fill(text, args)
    }
}

fn category_name(c: PluralCategory) -> &'static str {
    match c {
        PluralCategory::ZERO => "zero",
        PluralCategory::ONE => "one",
        PluralCategory::TWO => "two",
        PluralCategory::FEW => "few",
        PluralCategory::MANY => "many",
        PluralCategory::OTHER => "other",
    }
}

fn fill(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').and_then(|close| Some((close, args.iter().find(|(n, _)| *n == &after[..close])?))) {
            Some((close, (_, value))) => {
                out.push_str(&value.to_string());
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// placeholder names in a message, for checking translations against the source.
pub fn placeholders(text: &str) -> Vec<&str> {
    text.split('{').skip(1).filter_map(|s| s.split_once('}').map(|(name, _)| name)).collect()
}

static CURRENT: RwLock<Option<Arc<Catalog>>> = RwLock::new(None);

pub fn current() -> Arc<Catalog> {
    if let Some(c) = CURRENT.read().unwrap().as_ref() {
        return c.clone();
    }
    CURRENT.write().unwrap().get_or_insert_with(|| Arc::new(Catalog::new(SOURCE))).clone()
}

/// returns whether the language changed, so the caller redraws only then.
pub fn set(tag: &'static str) -> bool {
    let mut c = CURRENT.write().unwrap();
    if c.as_ref().is_some_and(|c| c.tag == tag) {
        return false;
    }
    *c = Some(Arc::new(Catalog::new(tag)));
    true
}

#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::current().get($key, &[])
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::current().get($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+])
    };
}

pub fn decimal(value: f64, digits: usize) -> String {
    format!("{value:.digits$}").replace('.', &t!("number.decimal"))
}

pub fn percent(value: impl Display) -> String {
    t!("unit.percent", value = value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn source_is_embedded_and_names_itself() {
        assert!(tags().any(|t| t == SOURCE));
        for tag in tags() {
            assert_ne!(name(tag), tag, "{tag}/common.json has no language.name");
        }
    }

    /// keys whose first segment is one of these live in `common.json`; every other key lives in the file named after
    /// its first segment, so each area of the island and the settings app has its own file.
    const COMMON: [&str; 7] = ["common", "key", "language", "mouse", "number", "state", "unit"];

    #[test]
    fn each_key_lives_once_in_its_area_file() {
        for tag in tags() {
            let mut seen = std::collections::BTreeSet::new();
            for (area, text) in areas(tag) {
                let messages = parse(text).unwrap_or_else(|e| panic!("{tag}/{area}.json does not parse: {e}"));
                for key in messages.keys() {
                    let prefix = key.split('.').next().unwrap_or_default();
                    let home = if COMMON.contains(&prefix) { "common" } else { prefix };
                    assert_eq!(*area, home, "{tag}: {key} belongs in {home}.json");
                    assert!(seen.insert(key.clone()), "{tag}: {key} is defined twice");
                }
            }
        }
    }

    #[test]
    fn translations_match_the_source() {
        let source = load(SOURCE);
        for tag in tags().filter(|t| *t != SOURCE) {
            for (key, message) in load(tag) {
                let original = source.get(&key).unwrap_or_else(|| panic!("{tag}: {key} is not in {SOURCE}/"));
                let names = |m: &Message| -> Vec<String> {
                    let mut v: Vec<String> = match m {
                        Message::Text(s) => placeholders(s).into_iter().map(String::from).collect(),
                        Message::Plural(f) => f.values().flat_map(|s| placeholders(s)).map(String::from).collect(),
                    };
                    v.sort();
                    v.dedup();
                    v
                };
                let (mine, theirs) = (names(&message), names(original));
                assert!(mine.iter().all(|n| theirs.contains(n)), "{tag}: {key} uses unknown placeholders {mine:?}");
                if let Message::Plural(forms) = &message {
                    assert!(
                        forms.keys().all(|k| PLURALS.contains(&k.as_str())),
                        "{tag}: {key} has an unknown plural form"
                    );
                }
            }
        }
    }

    /// every key the code uses is in the source catalog: `t!("…")` in Rust, `t('…')` and
    /// `data-i18n*="…"` in the settings page.
    #[test]
    fn code_uses_only_known_keys() {
        fn keys(text: &str, open: &str, close: char) -> Vec<String> {
            text.match_indices(open)
                .filter(|(i, _)| !text[..*i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-'))
                .filter_map(|(i, _)| text[i + open.len()..].split_once(close).map(|(k, _)| k.to_string()))
                .collect()
        }
        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs" || x == "js" || x == "html") {
                    out.push(p);
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        walk(&crates, &mut files);
        let source = load(SOURCE);
        let mut used = 0;
        for file in files.iter().filter(|f| !f.ends_with("i18n.rs")) {
            let text = std::fs::read_to_string(file).unwrap();
            let found = [keys(&text, "t!(\"", '"'), keys(&text, "t('", '\''), keys(&text, "data-i18n=\"", '"')]
                .into_iter()
                .chain(["label", "title", "placeholder"].map(|a| keys(&text, &format!("data-i18n-{a}=\""), '"')))
                .flatten();
            for key in found {
                used += 1;
                assert!(source.contains_key(&key), "{}: {key} is not in {SOURCE}/", file.display());
            }
        }
        assert!(used > 50, "key scan found only {used} keys");
    }

    #[test]
    fn negotiates_by_tag_then_language() {
        let prefs = |p: &[&str]| p.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(negotiate(SYSTEM, &prefs(&["tr-TR", "en-US"])), "tr");
        assert_eq!(negotiate(SYSTEM, &prefs(&["xx-YY", "tr"])), "tr");
        assert_eq!(negotiate(SYSTEM, &prefs(&["xx-YY"])), SOURCE);
        assert_eq!(negotiate(SYSTEM, &[]), SOURCE);
        assert_eq!(negotiate("tr", &prefs(&["en-US"])), "tr");
        assert_eq!(negotiate("xx", &prefs(&["tr-TR"])), "tr", "a removed language falls back to Windows");
        assert_eq!(negotiate("EN", &[]), "en");
    }

    #[test]
    fn fills_placeholders_and_keeps_unknown_braces() {
        assert_eq!(fill("{a} / {b}", &[("a", &1), ("b", &"x")]), "1 / x");
        assert_eq!(fill("{missing} {a", &[("a", &1)]), "{missing} {a");
        assert_eq!(fill("%{value}", &[("value", &50)]), "%50");
    }

    #[test]
    fn plural_follows_the_language() {
        let en = Catalog::new("en");
        assert_eq!(en.get("apps.count", &[("count", &1)]), "1 app");
        assert_eq!(en.get("apps.count", &[("count", &3)]), "3 apps");
        let tr = Catalog::new("tr");
        assert_eq!(tr.get("apps.count", &[("count", &1)]), "1 uygulama");
        assert_eq!(tr.get("apps.count", &[("count", &3)]), "3 uygulama");
        assert_eq!(en.get("no.such.key", &[]), "no.such.key");
    }

    #[test]
    fn missing_or_empty_translation_falls_back_to_english() {
        let c = Catalog::with("tr", parse(r#"{"menu.quit": "", "menu.lock": "Kilitle"}"#).unwrap());
        assert_eq!(c.get("menu.quit", &[]), "Quit");
        assert_eq!(c.get("menu.settings", &[]), "Settings");
        assert_eq!(c.get("menu.lock", &[]), "Kilitle");
    }
}
