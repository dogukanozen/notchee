//! the `[notices]` table of the settings file.

use serde::{Deserialize, Serialize};

use crate::channel::Channel;
use crate::glow::Call;
use crate::notice::Notice;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct NoticeSettings {
    pub charging: bool,
    pub low_battery: bool,
    pub bluetooth: bool,
    pub lock_keys: bool,
    pub mic_camera: bool,
    pub ai_usage: AiUsage,
    /// percent between cards in `Steps`.
    pub ai_usage_step: u8,
    /// on, the island adds its hooks to Claude Code's settings; off takes them out.
    pub claude_code: bool,
    /// on, a build from GitHub asks GitHub every six hours for a newer one and installs it; Store builds never ask.
    pub updates: bool,
    /// where updates come from; defaults to the channel this build belongs to.
    pub update_channel: Channel,
    /// the cards that also light the screen's top edge, by `glow::Call` id; empty lights nothing.
    pub glow: Vec<String>,
    pub glow_style: GlowStyle,
    pub glow_screens: GlowScreens,
}

/// how the light along the top edge looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GlowStyle {
    /// a thin line running out from the island to both edges.
    #[default]
    Line,
    /// an even band along the whole edge, fading downward.
    Curtain,
    /// brightest round the island, thinning toward the edges.
    Centered,
}

/// which screens the light shows on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GlowScreens {
    #[default]
    Island,
    All,
}

/// which cards an AI tool's usage earns; off with no AI ring in the pill keeps the island from reading it at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiUsage {
    #[default]
    Off,
    /// each time another `ai_usage_step` percent of a window is used up.
    Steps,
    /// when 20% and 10% of a window are left.
    Low,
}

impl Default for NoticeSettings {
    fn default() -> Self {
        Self {
            charging: true,
            low_battery: true,
            bluetooth: true,
            lock_keys: true,
            mic_camera: true,
            ai_usage: AiUsage::Off,
            ai_usage_step: 10,
            claude_code: false,
            updates: true,
            update_channel: Channel::current(),
            glow: vec!["claude_done".into(), "claude_asks".into()],
            glow_style: GlowStyle::Line,
            glow_screens: GlowScreens::Island,
        }
    }
}

impl NoticeSettings {
    pub fn step(&self) -> u8 {
        self.ai_usage_step.clamp(5, 50)
    }

    pub fn allows(&self, n: &Notice) -> bool {
        match n {
            Notice::Charging { .. } => self.charging,
            Notice::LowBattery { .. } => self.low_battery,
            Notice::Device { .. } => self.bluetooth,
            Notice::Lock { .. } => self.lock_keys,
            Notice::Capture { .. } => self.mic_camera,
            Notice::Usage { .. } | Notice::UsageRenewed { .. } => self.ai_usage != AiUsage::Off,
            Notice::Agent { .. } => self.claude_code,
            Notice::Update { .. } => self.updates,
            Notice::Volume | Notice::Brightness => true,
        }
    }

    /// how the card lights the top edge, if it is one the user picked.
    pub fn glows(&self, n: &Notice) -> Option<Call> {
        Call::of(n).filter(|c| self.glow.iter().any(|id| id == c.id))
    }
}

/// this table in the default settings file, with the comments users read.
const DEFAULT_STABLE: &str = "\
[notices]
# Cards that briefly appear on the island. On plugging in the charger:
charging = true
# When the battery drops below 20% and 10% (while not charging):
low_battery = true
# When a paired Bluetooth device connects or disconnects:
bluetooth = true
# Whether Caps Lock or Num Lock is on after pressing it:
lock_keys = true
# When an app starts using the microphone or camera; while in use, a dot shows in the closed island
# (orange: microphone, green: camera; \"mic\" in [pill] places it):
mic_camera = true
# Cards for Claude's, Codex's, Antigravity's and Grok Build's usage, read with their own sign-in: \"steps\" each time
# another ai_usage_step percent of a window is used, \"low\" at 20% and 10% left, \"off\" for none (it
# isn't read then unless [pill] shows the tool). A window that ran low also shows a card when it starts over:
ai_usage = \"off\"
# Percent between \"steps\" cards, 5 to 50:
ai_usage_step = 10
# When Claude Code finishes a turn or waits on you (a question or a permission prompt). On adds Notchee's hooks
# to Claude Code's settings.json; off takes them out:
claude_code = false
# When a newer Notchee is on GitHub; asks GitHub at most every six hours, downloads it and installs it the next
# time Notchee starts or the screen locks. Builds from the Microsoft Store update through the Store and never ask:
updates = true
# Which builds those are: \"stable\" releases, or \"nightly\", built from the newest code every night (may break):
update_channel = \"stable\"
# Cards that also light the top edge of the screen: \"claude_done\" (Claude Code finished), \"claude_asks\" (it waits
# on you); [] lights nothing. Not while a fullscreen app covers the island's screen, unless [island] fullscreen
# is \"show\":
glow = [\"claude_done\", \"claude_asks\"]
# How it looks: \"line\" runs out from the island, \"curtain\" lights the whole edge, \"centered\" is brightest
# round the island:
glow_style = \"line\"
# Where: \"island\" for the island's screen, \"all\" for every screen:
glow_screens = \"island\"

";

const DEFAULT_NIGHTLY: &str = "\
[notices]
# Cards that briefly appear on the island. On plugging in the charger:
charging = true
# When the battery drops below 20% and 10% (while not charging):
low_battery = true
# When a paired Bluetooth device connects or disconnects:
bluetooth = true
# Whether Caps Lock or Num Lock is on after pressing it:
lock_keys = true
# When an app starts using the microphone or camera; while in use, a dot shows in the closed island
# (orange: microphone, green: camera; \"mic\" in [pill] places it):
mic_camera = true
# Cards for Claude's, Codex's, Antigravity's and Grok Build's usage, read with their own sign-in: \"steps\" each time
# another ai_usage_step percent of a window is used, \"low\" at 20% and 10% left, \"off\" for none (it
# isn't read then unless [pill] shows the tool). A window that ran low also shows a card when it starts over:
ai_usage = \"off\"
# Percent between \"steps\" cards, 5 to 50:
ai_usage_step = 10
# When Claude Code finishes a turn or waits on you (a question or a permission prompt). On adds Notchee's hooks
# to Claude Code's settings.json; off takes them out:
claude_code = false
# When a newer Notchee is on GitHub; asks GitHub at most every six hours, downloads it and installs it the next
# time Notchee starts or the screen locks. Builds from the Microsoft Store update through the Store and never ask:
updates = true
# Which builds those are: \"stable\" releases, or \"nightly\", built from the newest code every night (may break):
update_channel = \"nightly\"
# Cards that also light the top edge of the screen: \"claude_done\" (Claude Code finished), \"claude_asks\" (it waits
# on you); [] lights nothing. Not while a fullscreen app covers the island's screen, unless [island] fullscreen
# is \"show\":
glow = [\"claude_done\", \"claude_asks\"]
# How it looks: \"line\" runs out from the island, \"curtain\" lights the whole edge, \"centered\" is brightest
# round the island:
glow_style = \"line\"
# Where: \"island\" for the island's screen, \"all\" for every screen:
glow_screens = \"island\"

";

pub(super) fn default_text() -> &'static str {
    match Channel::current() {
        Channel::Stable => DEFAULT_STABLE,
        Channel::Nightly => DEFAULT_NIGHTLY,
    }
}

#[cfg(test)]
mod tests {

    use crate::channel::Channel;
    use crate::notice::Notice;
    use crate::settings::{AiUsage, GlowScreens, GlowStyle, NoticeSettings, Settings, parse, write};

    #[test]
    fn notices_default_on_filter_by_kind_and_round_trip() {
        let s = parse("[volume]\nhud = false\n").unwrap();
        assert_eq!(s.notices, NoticeSettings::default(), "old files show every card");
        let mut s = Settings::default();
        s.notices.bluetooth = false;
        s.notices.lock_keys = false;
        let n = &s.notices;
        assert!(!n.allows(&Notice::Device { name: "Buds".into(), connected: true }));
        assert!(!n.allows(&Notice::Lock { key: crate::notice::LockKey::Caps, on: true }));
        assert!(n.allows(&Notice::Charging { percent: 80 }) && n.allows(&Notice::LowBattery { percent: 10 }));
        assert!(n.allows(&Notice::Volume), "gauges have their own switches");
        assert!(n.allows(&Notice::Capture { camera: false, app: "Teams".into() }));
        let text = write("[volume]\nhud = true\n", None, &s);
        assert!(
            text.contains("bluetooth = false")
                && text.contains("# When a paired Bluetooth")
                && text.contains("lock_keys = false")
        );
        assert_eq!(parse(&text), Ok(s));
        let mut s = Settings::default();
        s.notices.mic_camera = false;
        assert!(!s.notices.allows(&Notice::Capture { camera: true, app: "Camera".into() }));
        let text = write(
            "[notices]
charging = true
",
            None,
            &s,
        );
        assert!(text.contains("mic_camera = false") && text.contains("# When an app starts using"));
        assert_eq!(parse(&text), Ok(s));
        let usage = Notice::UsageRenewed { tool: crate::usage::Tool::Claude };
        assert!(!NoticeSettings::default().allows(&usage), "reading the tools' usage is opt-in");
        let mut s = Settings::default();
        s.notices.ai_usage = AiUsage::Steps;
        assert_eq!(s.notices.step(), 10);
        s.notices.ai_usage_step = 25;
        assert!(s.notices.allows(&usage));
        let text = write(
            "[notices]
charging = true
",
            None,
            &s,
        );
        assert!(
            text.contains("ai_usage = \"steps\"")
                && text.contains("ai_usage_step = 25")
                && text.contains("# Cards for Claude's, Codex's")
        );
        assert_eq!(parse(&text), Ok(s));
        let odd = parse(
            "[notices]
ai_usage_step = 0
",
        )
        .unwrap()
        .notices;
        assert_eq!((odd.step(), NoticeSettings { ai_usage_step: 90, ..odd }.step()), (5, 50));
        let agent = Notice::Agent { turn: crate::agent::Turn::Done, name: "notchee".into() };
        assert!(!NoticeSettings::default().allows(&agent), "changing Claude Code's settings is opt-in");
        let mut s = Settings::default();
        s.notices.claude_code = true;
        assert!(s.notices.allows(&agent));
        let text = write(
            "[notices]
charging = true
",
            None,
            &s,
        );
        assert!(text.contains("claude_code = true") && text.contains("# When Claude Code finishes"));
        assert_eq!(parse(&text), Ok(s));
        let update = Notice::Update { version: "0.2.0".into() };
        assert!(NoticeSettings::default().allows(&update), "builds from GitHub learn of updates unless turned off");
        let mut s = Settings::default();
        s.notices.updates = false;
        assert!(!s.notices.allows(&update));
        let text = write(
            "[notices]
charging = true
",
            None,
            &s,
        );
        assert!(text.contains("updates = false") && text.contains("# When a newer Notchee"));
        assert_eq!(parse(&text), Ok(s));
        assert_eq!(
            NoticeSettings::default().update_channel,
            Channel::current(),
            "each build follows its own channel at first"
        );
        let other = if Channel::current() == Channel::Nightly { Channel::Stable } else { Channel::Nightly };
        let mut s = Settings::default();
        s.notices.update_channel = other;
        let text = write("[notices]\ncharging = true\n", None, &s);
        assert!(
            text.contains(&format!("update_channel = \"{}\"", other.id())) && text.contains("# Which builds those are")
        );
        assert_eq!(parse(&text), Ok(s));
        let odd = parse("[notices]\nupdate_channel = \"beta\"\n");
        assert!(odd.is_err(), "an unknown channel keeps the previous settings, as other bad values do");
    }

    #[test]
    fn glow_round_trips_and_old_files_get_the_default() {
        let old = parse(
            "[notices]
claude_code = true
",
        )
        .unwrap()
        .notices;
        assert_eq!(old.glow, ["claude_done", "claude_asks"]);
        assert_eq!((old.glow_style, old.glow_screens), (GlowStyle::Line, GlowScreens::Island));
        let mut s = Settings::default();
        s.notices.glow = vec!["claude_asks".into()];
        s.notices.glow_style = GlowStyle::Centered;
        s.notices.glow_screens = GlowScreens::All;
        let text = write(
            "[notices]
charging = true
",
            None,
            &s,
        );
        assert!(
            text.contains("glow = [\"claude_asks\"]")
                && text.contains("glow_style = \"centered\"")
                && text.contains("glow_screens = \"all\"")
                && text.contains("# Cards that also light the top edge")
        );
        assert_eq!(parse(&text), Ok(s));
        let none = parse(
            "[notices]
glow = []
",
        )
        .unwrap()
        .notices;
        assert!(none.glow.is_empty());
    }
}
