//! the release channel. A build's own channel is fixed at build time: `NOTCHEE_CHANNEL=nightly` builds Nightly,
//! anything else Stable. Both GitHub channels share [`Channel::APP_NAME`] for the install folder, settings folder and
//! start-with-Windows entry so switching channels replaces the build in place; [`Channel::name`] is the display name
//! Windows shows. The channel updates come from is a setting (`[notices] update_channel`), defaulting to the
//! build's own channel.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Nightly,
}

impl Channel {
    /// shared install, settings folder and start-with-Windows entry name across GitHub channels.
    pub const APP_NAME: &str = "Notchee";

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

    /// the display name Windows shows (file description).
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "Notchee",
            Self::Nightly => "Notchee Nightly",
        }
    }

    /// the tray tooltip text.
    pub fn tooltip(self) -> &'static str {
        match self {
            Self::Stable => "Notchee",
            Self::Nightly => "Notchee (Nightly)",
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
    fn channel_display_names_and_shared_app_name() {
        assert_eq!(Channel::APP_NAME, "Notchee");
        assert_eq!(Channel::Stable.name(), "Notchee");
        assert_eq!(Channel::Nightly.name(), "Notchee Nightly");
        assert_eq!(Channel::Stable.tooltip(), "Notchee");
        assert_eq!(Channel::Nightly.tooltip(), "Notchee (Nightly)");
    }
}
