//! whether the island is kept out of sight, and what still brings it back.

use crate::settings::{Autohide, Fullscreen};

/// how the island is kept out of sight: not at all, only until a gauge or card comes, also until the mouse reaches
/// the top edge, or entirely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conceal {
    None,
    Alerts,
    Peek,
    Full,
}

/// what the screen and the user's settings say right now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    /// hidden from the tray or with the shortcut.
    pub user_hidden: bool,
    /// a fullscreen app is in front on the island's screen.
    pub fullscreen: bool,
    /// a maximized window is in front on the island's screen.
    pub maximized: bool,
}

impl Conceal {
    /// the user hiding it wins, then the fullscreen setting over a fullscreen app, then autohide.
    pub fn new(screen: Screen, fullscreen: Fullscreen, autohide: Autohide) -> Self {
        if screen.user_hidden {
            return Conceal::Full;
        }
        if screen.fullscreen {
            match fullscreen {
                Fullscreen::Hide => return Conceal::Full,
                Fullscreen::Alerts => return Conceal::Alerts,
                Fullscreen::Show => {}
            }
        }
        match autohide {
            Autohide::Always => Conceal::Peek,
            Autohide::Maximized if screen.maximized => Conceal::Peek,
            Autohide::Maximized | Autohide::Off => Conceal::None,
        }
    }

    /// an alert always shows; a gauge or card brings back an island hidden for alerts or autohide, and so does the
    /// mouse at the top edge (`peeking`) for autohide.
    pub fn shows(self, alert: bool, notice: bool, peeking: bool) -> bool {
        alert
            || match self {
                Conceal::None => true,
                Conceal::Alerts => notice,
                Conceal::Peek => notice || peeking,
                Conceal::Full => false,
            }
    }

    /// the mouse never opens an island shown over a fullscreen app only for its alerts.
    pub fn takes_mouse(self) -> bool {
        self != Conceal::Alerts
    }
}

/// the top edge lights only where the island could show: not while the user hid it, and over a fullscreen app only
/// when the island shows there too.
pub fn glow_allowed(screen: Screen, fullscreen: Fullscreen) -> bool {
    !screen.user_hidden && (!screen.fullscreen || fullscreen == Fullscreen::Show)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULLSCREEN: [Fullscreen; 3] = [Fullscreen::Hide, Fullscreen::Alerts, Fullscreen::Show];
    const AUTOHIDE: [Autohide; 3] = [Autohide::Off, Autohide::Maximized, Autohide::Always];

    fn screens() -> impl Iterator<Item = Screen> {
        (0..8).map(|b| Screen { user_hidden: b & 1 != 0, fullscreen: b & 2 != 0, maximized: b & 4 != 0 })
    }

    #[test]
    fn hiding_by_hand_wins_over_every_setting() {
        for screen in screens().filter(|s| s.user_hidden) {
            for (f, a) in FULLSCREEN.into_iter().flat_map(|f| AUTOHIDE.map(|a| (f, a))) {
                assert_eq!(Conceal::new(screen, f, a), Conceal::Full);
                assert!(!glow_allowed(screen, f));
            }
        }
    }

    #[test]
    fn fullscreen_setting_applies_only_over_a_fullscreen_app() {
        let over = Screen { fullscreen: true, ..Screen::default() };
        assert_eq!(Conceal::new(over, Fullscreen::Hide, Autohide::Off), Conceal::Full);
        assert_eq!(Conceal::new(over, Fullscreen::Alerts, Autohide::Off), Conceal::Alerts);
        assert_eq!(Conceal::new(over, Fullscreen::Show, Autohide::Off), Conceal::None);
        assert_eq!(Conceal::new(over, Fullscreen::Show, Autohide::Always), Conceal::Peek);
        assert_eq!(Conceal::new(Screen::default(), Fullscreen::Hide, Autohide::Off), Conceal::None);
    }

    #[test]
    fn autohide_on_maximized_waits_for_a_maximized_window() {
        let maximized = Screen { maximized: true, ..Screen::default() };
        assert_eq!(Conceal::new(maximized, Fullscreen::Show, Autohide::Maximized), Conceal::Peek);
        assert_eq!(Conceal::new(Screen::default(), Fullscreen::Show, Autohide::Maximized), Conceal::None);
        assert_eq!(Conceal::new(Screen::default(), Fullscreen::Show, Autohide::Always), Conceal::Peek);
    }

    #[test]
    fn what_brings_it_back() {
        for kind in [Conceal::None, Conceal::Alerts, Conceal::Peek, Conceal::Full] {
            assert!(kind.shows(true, false, false), "{kind:?}: an alert always shows");
        }
        assert!(Conceal::None.shows(false, false, false));
        assert!(Conceal::Alerts.shows(false, true, false) && !Conceal::Alerts.shows(false, false, true));
        assert!(Conceal::Peek.shows(false, true, false) && Conceal::Peek.shows(false, false, true));
        assert!(!Conceal::Peek.shows(false, false, false));
        assert!(!Conceal::Full.shows(false, true, true));
    }

    #[test]
    fn glow_follows_where_the_island_could_show() {
        let over = Screen { fullscreen: true, ..Screen::default() };
        assert!(glow_allowed(Screen::default(), Fullscreen::Hide));
        assert!(glow_allowed(over, Fullscreen::Show));
        assert!(!glow_allowed(over, Fullscreen::Alerts) && !glow_allowed(over, Fullscreen::Hide));
    }

    #[test]
    fn only_the_alerts_only_island_ignores_the_mouse() {
        assert!(!Conceal::Alerts.takes_mouse());
        assert!(Conceal::None.takes_mouse() && Conceal::Peek.takes_mouse() && Conceal::Full.takes_mouse());
    }
}
