//! the release channel. A build's own channel is fixed at build time: `NOTCHEE_CHANNEL=nightly` builds Nightly,
//! anything else Stable; it names the settings folder and the start-with-Windows entry, so both channels install side
//! by side. The channel updates come from is a setting (`[notices] update_channel`), Stable unless changed.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Nightly,
}

impl Channel {
    pub fn current() -> Self {
        Self::parse(option_env!("NOTCHEE_CHANNEL"))
    }

    fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("nightly") => Self::Nightly,
            _ => Self::Stable,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    /// the name Windows shows, which is also the settings folder and the start-with-Windows entry.
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "Notchee",
            Self::Nightly => "Notchee Nightly",
        }
    }

    /// when the release workflows built this exe, `YYYYMMDD-HHMM` in UTC (`NOTCHEE_BUILT`); `None` for a local build.
    pub fn built() -> Option<&'static str> {
        option_env!("NOTCHEE_BUILT").filter(|t| crate::update::is_stamp(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nightly_names_the_nightly_channel() {
        assert_eq!(Channel::parse(Some("nightly")), Channel::Nightly);
        assert_eq!(Channel::parse(Some(" Nightly\n")), Channel::Nightly);
        assert_eq!(Channel::parse(None), Channel::Stable);
        assert_eq!(Channel::parse(Some("")), Channel::Stable);
        assert_eq!(Channel::parse(Some("beta")), Channel::Stable);
    }

    #[test]
    fn the_channels_keep_apart_folders_and_entries() {
        assert_ne!(Channel::Stable.name(), Channel::Nightly.name());
        assert_eq!(Channel::Stable.name(), "Notchee", "a stable build keeps the folder earlier builds used");
    }
}
