//! the mixer popup: one row per app with a sound session, whatever number of sessions it has.

use std::ops::Range;
use std::time::Duration;

use crate::content::Rect;
use crate::spring::{SAMPLE_STEP, SpringParams};
use crate::volume::Volume;

pub const ROWS: usize = 6;
pub const WIDTH: f32 = 320.0;
pub const PAD: f32 = 8.0;
pub const ROW: f32 = 48.0;
pub const RADIUS: f32 = 12.0;
/// the gap between the island and the popup.
pub const GAP: f32 = 6.0;
const ICON: f32 = 28.0;
const INSET: f32 = 8.0;

/// the popup grows out of the button from this scale and shrinks back into it.
pub const OPEN_SCALE: f32 = 0.1;
/// barely overshoots: the window is the popup's size, so a larger scale is clipped.
pub const OPEN_SPRING: SpringParams = SpringParams::new(0.32, 0.9);
pub const CLOSE_SPRING: SpringParams = SpringParams::new(0.26, 1.0);
/// the open progress below which the closing popup is no longer seen.
pub const GONE: f32 = 0.02;

#[derive(Clone, Debug, PartialEq)]
pub struct AppVolume {
    /// the exe file name, e.g. `Spotify.exe`; writes and icons key on it.
    pub app: String,
    pub name: String,
    pub volume: Volume,
    /// sound is playing now.
    pub active: bool,
}

/// whether a media source belongs to an app: sources name it `Spotify.exe`, `Chrome` or `Chrome._crx_…`.
pub fn same_app(exe: &str, source: &str) -> bool {
    let stem = |s: &str| s.split('.').next().unwrap_or(s).to_owned();
    !source.is_empty() && stem(exe).eq_ignore_ascii_case(&stem(source))
}

/// media sources first, the playing ones before the paused; then apps making sound; then the quiet rest; by
/// name within each. `sources` are the media sources' app ids with whether they play. While the popup stays
/// open the rows keep the order they had (`shown`) and new apps join at the end, so nothing moves under the
/// pointer.
pub fn arrange(mut apps: Vec<AppVolume>, sources: &[(String, bool)], shown: &[AppVolume]) -> Vec<AppVolume> {
    let rank = |a: &AppVolume| {
        let source = sources.iter().filter(|(id, _)| same_app(&a.app, id));
        match source.map(|(_, playing)| *playing).reduce(|x, y| x || y) {
            Some(playing) if playing || a.active => 0,
            Some(_) => 1,
            None if a.active => 2,
            None => 3,
        }
    };
    let place = |a: &AppVolume| shown.iter().position(|s| s.app == a.app).unwrap_or(usize::MAX);
    apps.sort_by_cached_key(|a| (place(a), rank(a), a.name.to_lowercase()));
    apps
}

/// the first row shown after `steps` wheel notches (up is positive), kept so the last rows fill the view.
pub fn scroll(first: usize, apps: usize, steps: i32) -> usize {
    first.saturating_add_signed(-steps as isize).min(apps.saturating_sub(ROWS))
}

/// the rows on show from `first`; a list that shrank under it shows what is left.
pub fn rows(first: usize, apps: usize) -> Range<usize> {
    first.min(apps)..first.saturating_add(ROWS).min(apps)
}

/// when the closing path `samples` has faded the popup out of sight, so its window can go before it settles.
pub fn gone_after(samples: &[f32]) -> Duration {
    let gone = samples.iter().position(|&v| v <= GONE).unwrap_or(samples.len());
    Duration::from_secs_f32(gone as f32 * SAMPLE_STEP)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Slider(usize, f32),
    /// the icon mutes and unmutes its app.
    Icon(usize),
}

/// an app's row: icon on the left, name and percent on the top line, the slider under them.
#[derive(Clone, Copy, Debug)]
pub struct MixerRow {
    pub icon: Rect,
    pub name: Rect,
    pub percent: Rect,
    pub bar: Rect,
    pub hit: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupLayout {
    pub width: f32,
    pub height: f32,
    rows: usize,
}

impl PopupLayout {
    /// sized to its rows, up to `ROWS`; an empty popup keeps one row for its message.
    pub fn new(apps: usize) -> Self {
        let rows = apps.clamp(1, ROWS);
        Self { width: WIDTH, height: 2.0 * PAD + rows as f32 * ROW, rows }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn row(&self, i: usize) -> MixerRow {
        let top = PAD + i as f32 * ROW;
        let (left, right) = (PAD + INSET, self.width - PAD - INSET);
        let cy = top + ROW * 0.5;
        let icon = Rect { left, top: cy - ICON * 0.5, right: left + ICON, bottom: cy + ICON * 0.5 };
        let tx = icon.right + 12.0;
        let percent = Rect { left: right - 40.0, top: top + 6.0, right, bottom: top + 24.0 };
        let name = Rect { left: tx, top: top + 6.0, right: percent.left - 8.0, bottom: top + 24.0 };
        let bar = Rect { left: tx, top: top + 31.0, right, bottom: top + 35.0 };
        let hit = Rect { left: tx - 6.0, top: top + 24.0, right: right + 6.0, bottom: top + ROW };
        MixerRow { icon, name, percent, bar, hit }
    }

    /// `shown` is how many rows have an app in them.
    pub fn hit(&self, x: f32, y: f32, shown: usize) -> Option<Hit> {
        (0..shown.min(self.rows)).find_map(|i| {
            let r = self.row(i);
            if r.hit.contains(x, y) {
                Some(Hit::Slider(i, self.level_at(i, x)))
            } else {
                r.icon.contains(x, y).then_some(Hit::Icon(i))
            }
        })
    }

    pub fn level_at(&self, i: usize, x: f32) -> f32 {
        let bar = self.row(i).bar;
        ((x - bar.left) / bar.width()).clamp(0.0, 1.0)
    }

    /// the wheel scrolls the list off the sliders.
    pub fn list(&self) -> Rect {
        Rect { left: 0.0, top: 0.0, right: self.width, bottom: self.height }
    }

    /// a thin bar on the right edge showing which part of a longer list is in view.
    pub fn scrollbar(&self, first: usize, apps: usize) -> Option<(Rect, Rect)> {
        if apps <= ROWS {
            return None;
        }
        let x = self.width - PAD * 0.5;
        let track = Rect { left: x - 1.5, top: PAD + 6.0, right: x + 1.5, bottom: self.height - PAD - 6.0 };
        let step = track.height() / apps as f32;
        let top = track.top + step * first as f32;
        Some((track, Rect { top, bottom: top + step * ROWS as f32, ..track }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, active: bool) -> AppVolume {
        AppVolume { app: format!("{name}.exe"), name: name.into(), volume: Volume { level: 1.0, muted: false }, active }
    }

    fn names(v: Vec<AppVolume>) -> Vec<String> {
        v.into_iter().map(|a| a.name).collect()
    }

    #[test]
    fn media_first_then_playing_then_quiet() {
        let apps = vec![
            app("Zoom", false),
            app("Discord", true),
            app("Claude", false),
            app("Spotify", false),
            app("chrome", true),
        ];
        let sources = [("Spotify.exe".to_string(), false), ("Chrome".to_string(), true)];
        assert_eq!(names(arrange(apps.clone(), &sources, &[])), ["chrome", "Spotify", "Discord", "Claude", "Zoom"]);
        assert_eq!(names(arrange(apps, &[], &[])), ["chrome", "Discord", "Claude", "Spotify", "Zoom"]);
    }

    #[test]
    fn open_rows_keep_their_order_and_new_apps_join_at_the_end() {
        let shown = arrange(vec![app("Spotify", true), app("Claude", false)], &[], &[]);
        assert_eq!(names(shown.clone()), ["Spotify", "Claude"]);
        let later = vec![app("Claude", true), app("Spotify", false), app("Edge", false), app("Discord", true)];
        assert_eq!(names(arrange(later, &[], &shown)), ["Spotify", "Claude", "Discord", "Edge"]);
    }

    #[test]
    fn sources_match_their_app() {
        assert!(same_app("Spotify.exe", "Spotify.exe"));
        assert!(same_app("chrome.exe", "Chrome"));
        assert!(same_app("chrome.exe", "Chrome._crx_eikjhbkpemcmdeeeamdpkgabmk"));
        assert!(!same_app("chrome.exe", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"));
        assert!(!same_app("chrome.exe", ""));
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        assert_eq!(scroll(0, 9, -1), 1, "down shows later rows");
        assert_eq!(scroll(0, 9, -5), 3, "the last rows fill the view");
        assert_eq!(scroll(3, 9, 1), 2);
        assert_eq!(scroll(1, 9, 3), 0);
        assert_eq!(scroll(0, ROWS, -1), 0, "nothing to scroll when all rows fit");
        assert_eq!(scroll(8, 8, 0), 2, "a shrunk list pulls the view back");
    }

    #[test]
    fn popup_grows_with_its_rows_up_to_the_cap() {
        assert_eq!(PopupLayout::new(0), PopupLayout::new(1), "empty keeps a row for its message");
        assert!(PopupLayout::new(3).height > PopupLayout::new(2).height);
        assert_eq!(PopupLayout::new(ROWS + 4), PopupLayout::new(ROWS));
        let l = PopupLayout::new(3);
        assert_eq!(l.height, 2.0 * PAD + 3.0 * ROW);
    }

    #[test]
    fn rows_put_name_and_percent_above_the_slider() {
        let l = PopupLayout::new(ROWS);
        for i in 0..ROWS {
            let r = l.row(i);
            assert!(r.name.right < r.percent.left && r.name.bottom <= r.bar.top && r.percent.bottom <= r.bar.top);
            assert!(r.icon.right < r.bar.left && r.bar.right <= l.width - PAD);
            assert!(r.bar.width() > 200.0, "{}", r.bar.width());
            let mid = (r.bar.top + r.bar.bottom) * 0.5;
            assert_eq!(l.hit(r.bar.left, mid, ROWS), Some(Hit::Slider(i, 0.0)));
            assert_eq!(l.hit(r.bar.right + 3.0, mid, ROWS), Some(Hit::Slider(i, 1.0)));
            assert_eq!(l.hit(r.icon.left + 1.0, r.icon.top + 1.0, ROWS), Some(Hit::Icon(i)));
            assert_eq!(l.hit(r.name.left + 1.0, r.name.top + 1.0, ROWS), None, "names aren't buttons");
            assert!(r.icon.bottom <= l.height - PAD && r.hit.bottom <= l.height - PAD);
        }
        let r = l.row(2);
        assert_eq!(l.hit(r.bar.left, r.bar.top, 2), None, "only rows with an app answer");
    }

    #[test]
    fn scrollbar_shows_the_rows_in_view() {
        let l = PopupLayout::new(9);
        assert_eq!(l.scrollbar(0, ROWS), None);
        let (track, top) = l.scrollbar(0, 9).unwrap();
        let (_, bottom) = l.scrollbar(3, 9).unwrap();
        assert_eq!(top.top, track.top);
        assert!((bottom.bottom - track.bottom).abs() < 1e-3);
        assert!(track.left > l.row(0).bar.right, "right of the sliders");
    }

    #[test]
    fn rows_stay_inside_the_list() {
        assert_eq!(rows(0, 3), 0..3);
        assert_eq!(rows(2, 20), 2..2 + ROWS);
        assert_eq!(rows(9, 4), 4..4, "a list that shrank shows nothing past its end");
        assert_eq!(rows(usize::MAX, 4), 4..4);
    }

    #[test]
    fn closing_ends_once_out_of_sight() {
        assert_eq!(gone_after(&[1.0, 0.5, GONE, 0.0]), Duration::from_secs_f32(2.0 * SAMPLE_STEP));
        assert_eq!(gone_after(&[]), Duration::ZERO);
        assert_eq!(gone_after(&[1.0, 0.5]), Duration::from_secs_f32(2.0 * SAMPLE_STEP), "a path cut short runs out");
    }
}
