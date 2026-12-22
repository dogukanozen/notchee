//! the `[usage]` table of the settings file: how each AI tool's usage reads wherever it shows.

use serde::{Deserialize, Serialize};

use crate::usage::Tool;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct UsageSettings {
    pub claude: UsageShow,
    pub codex: UsageShow,
    pub antigravity: UsageShow,
    pub grok: UsageShow,
}

/// what a tool's rings and numbers count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UsageShow {
    #[default]
    Left,
    Used,
}

impl UsageSettings {
    pub fn of(&self, tool: Tool) -> UsageShow {
        match tool {
            Tool::Claude => self.claude,
            Tool::Codex => self.codex,
            Tool::Antigravity => self.antigravity,
            Tool::Grok => self.grok,
        }
    }

    /// what a ring and its number show for a window of `tool` with `left` percent left.
    pub fn shown(&self, tool: Tool, left: u8) -> u8 {
        match self.of(tool) {
            UsageShow::Left => left,
            UsageShow::Used => 100 - left.min(100),
        }
    }
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[usage]
# What each AI tool's rings and numbers show, in the closed island, on the Usage page and in cards:
# \"left\" for the share of usage left, \"used\" for the share spent.
claude = \"left\"
codex = \"left\"
antigravity = \"left\"
grok = \"left\"

";

#[cfg(test)]
mod tests {
    use crate::settings::{Settings, UsageSettings, UsageShow, parse, write};
    use crate::usage::Tool;

    #[test]
    fn each_tool_shows_what_is_left_unless_set_to_what_is_spent() {
        let u = UsageSettings::default();
        assert_eq!((u.shown(Tool::Claude, 70), u.shown(Tool::Codex, 100)), (70, 100));
        let mut s = Settings::default();
        s.usage.codex = UsageShow::Used;
        assert_eq!((s.usage.shown(Tool::Claude, 70), s.usage.shown(Tool::Codex, 70)), (70, 30));
        assert_eq!(s.usage.shown(Tool::Codex, 100), 0, "unused");
        let text = write("[volume]\nhud = true\n", None, &s);
        assert!(text.contains("[usage]") && text.contains("codex = \"used\""));
        assert_eq!(parse(&text), Ok(s));
    }

    #[test]
    fn an_older_single_choice_reads_as_left() {
        let s = parse("[usage]\nshow = \"used\"\n").unwrap();
        assert_eq!(s.usage, UsageSettings::default());
    }
}
