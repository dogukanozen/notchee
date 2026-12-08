//! whether the window in front is fullscreen or maximized on the island's screen.

/// a rectangle in screen pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    /// reaching every edge counts, as fullscreen apps often overhang the screen.
    pub fn covers(&self, other: &Bounds) -> bool {
        self.left <= other.left && self.top <= other.top && self.right >= other.right && self.bottom >= other.bottom
    }
}

/// the desktop, the taskbars and the shell's flyouts cover the screen without being an app in front.
pub fn is_shell(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "XamlExplorerHostIslandWindow"
            | "XamlExplorerHostIslandWindow_WASDK"
    )
}

/// what is known about the window in front.
#[derive(Clone, Copy, Debug, Default)]
pub struct Front<'a> {
    pub class: &'a str,
    /// it is on the island's screen.
    pub here: bool,
    /// maximized with a frame; a frameless maximized window is judged by its size instead.
    pub zoomed: bool,
    /// `None` when the window or the screen could not be measured.
    pub window: Option<Bounds>,
    pub screen: Option<Bounds>,
}

/// fullscreen and maximized are told apart: a maximized window leaves the taskbar, a fullscreen one covers it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub fullscreen: bool,
    pub maximized: bool,
}

impl Front<'_> {
    pub fn state(&self) -> State {
        if is_shell(self.class) || !self.here {
            return State::default();
        }
        let covers = match (self.window, self.screen) {
            (Some(window), Some(screen)) => window.covers(&screen),
            _ => false,
        };
        State { fullscreen: covers && !self.zoomed, maximized: self.zoomed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Bounds = Bounds { left: 0, top: 0, right: 1920, bottom: 1080 };

    fn front(window: Bounds) -> Front<'static> {
        Front { class: "Chrome_WidgetWin_1", here: true, zoomed: false, window: Some(window), screen: Some(SCREEN) }
    }

    #[test]
    fn a_window_covering_the_screen_is_fullscreen() {
        assert_eq!(front(SCREEN).state(), State { fullscreen: true, maximized: false });
        let overhang = Bounds { left: -8, top: -8, right: 1928, bottom: 1088 };
        assert!(front(overhang).state().fullscreen, "games often overhang the screen");
        let short = Bounds { bottom: 1040, ..SCREEN };
        assert!(!front(short).state().fullscreen, "a window above the taskbar is not fullscreen");
    }

    #[test]
    fn a_framed_maximized_window_is_maximized_not_fullscreen() {
        let f = Front { zoomed: true, ..front(SCREEN) };
        assert_eq!(f.state(), State { fullscreen: false, maximized: true });
    }

    #[test]
    fn the_shell_and_other_screens_never_count() {
        for class in ["Progman", "WorkerW", "Shell_TrayWnd", "XamlExplorerHostIslandWindow_WASDK"] {
            let f = Front { class, zoomed: true, ..front(SCREEN) };
            assert_eq!(f.state(), State::default(), "{class}");
        }
        let elsewhere = Front { here: false, zoomed: true, ..front(SCREEN) };
        assert_eq!(elsewhere.state(), State::default());
    }

    #[test]
    fn unmeasured_windows_are_not_fullscreen() {
        assert!(!Front { window: None, ..front(SCREEN) }.state().fullscreen);
        assert!(!Front { screen: None, ..front(SCREEN) }.state().fullscreen);
    }
}
