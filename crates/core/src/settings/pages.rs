//! the `[pages]` table of the settings file.

use serde::{Deserialize, Serialize};

use crate::tools::{Page, Pages};

/// page ids are strings so an id from a newer version doesn't break the file.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct PageSettings {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
}

impl Default for PageSettings {
    fn default() -> Self {
        Self {
            order: Page::ALL.map(|p| p.id().to_string()).to_vec(),
            hidden: Page::HIDDEN.map(|p| p.id().to_string()).to_vec(),
        }
    }
}

impl PageSettings {
    pub fn resolve(&self) -> Pages {
        Pages::new(&self.order, &self.hidden)
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[pages]
# Island pages from left to right: \"shelf\", \"clipboard\", \"media\", \"timer\", \"system\" (CPU
# and RAM), \"usage\" (what's left of Claude, Codex, Antigravity and Grok Build). Pages missing from
# the list are appended; \"system\" and \"usage\" then stay hidden.
order = [\"shelf\", \"clipboard\", \"media\", \"timer\", \"system\", \"usage\"]
# Hidden pages; Media can't be hidden. A hidden page doesn't run: the shelf takes no files, the
# clipboard keeps nothing and the timer resets.
hidden = [\"system\", \"usage\"]

";

#[cfg(test)]
mod tests {

    use crate::settings::{PageSettings, Settings, parse, write};
    use crate::tools::Page;

    #[test]
    fn pages_default_to_system_hidden_and_round_trip() {
        let s = parse("[volume]\nhud = false\n[system]\npage = true\n").unwrap();
        assert_eq!(s.pages, PageSettings::default(), "old files hide the system page");
        assert!(!s.pages.resolve().shows(Page::System) && !s.pages.resolve().shows(Page::Usage));
        let older = parse(
            "[pages]
order = [\"shelf\", \"media\", \"system\"]
hidden = []
",
        )
        .unwrap();
        assert!(older.pages.resolve().shows(Page::System));
        assert!(!older.pages.resolve().shows(Page::Usage), "a file from before the usage page keeps it hidden");
        let mut s = Settings::default();
        s.pages.order = vec!["timer".into(), "media".into(), "future".into()];
        s.pages.hidden = vec!["clipboard".into()];
        let text = write("[volume]\nhud = true\n", None, &s);
        assert!(
            text.contains("[pages]") && text.contains("# Island pages") && text.contains(r#"hidden = ["clipboard"]"#)
        );
        assert_eq!(parse(&text), Ok(s), "unknown ids stay in the file");
    }
}
