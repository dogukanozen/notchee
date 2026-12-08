use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::content::Button;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Controls {
    pub play: bool,
    pub pause: bool,
    pub next: bool,
    pub prev: bool,
    pub seek: bool,
}

impl Controls {
    /// whether the app playing takes `button` now; play and pause share one button.
    pub fn allows(&self, button: Button) -> bool {
        match button {
            Button::Prev => self.prev,
            Button::Next => self.next,
            Button::TogglePlay => self.play || self.pause,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub duration: f32,
    pub position: f32,
    pub rate: f32,
    pub at: Instant,
}

impl Timeline {
    /// Spotify sends no rate, so a playing source is assumed to run at 1.
    pub fn new(duration: f32, position: f32, rate: Option<f32>, status: Status, at: Instant) -> Option<Self> {
        if duration <= 0.0 {
            return None;
        }
        let rate = if status == Status::Playing { rate.unwrap_or(1.0).max(0.0) } else { 0.0 };
        Some(Self { duration, position: position.clamp(0.0, duration), rate, at })
    }

    pub fn position_at(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.at).as_secs_f32();
        (self.position + elapsed * self.rate).clamp(0.0, self.duration)
    }

    pub fn progress_at(&self, now: Instant) -> f32 {
        self.position_at(now) / self.duration
    }

    pub fn seek(&mut self, progress: f32, now: Instant) {
        self.position = progress.clamp(0.0, 1.0) * self.duration;
        self.at = now;
    }

    pub fn elapsed_text(&self, position: f32) -> String {
        clock(position, self.duration >= 3600.0)
    }

    pub fn total_text(&self) -> String {
        clock(self.duration, self.duration >= 3600.0)
    }

    pub fn next_second_at(&self, now: Instant) -> Option<Duration> {
        let pos = self.position_at(now);
        (self.rate > 0.0 && pos < self.duration)
            .then(|| Duration::from_secs_f32(((pos.floor() + 1.0).min(self.duration) - pos) / self.rate))
    }

    pub fn remaining_at(&self, now: Instant) -> Option<Duration> {
        (self.rate > 0.0).then(|| Duration::from_secs_f32((self.duration - self.position_at(now)) / self.rate))
    }

    /// Spotify resends the same position every few seconds while paused; that isn't new information.
    fn same_course(&self, other: &Self, now: Instant) -> bool {
        (self.duration - other.duration).abs() < 0.5
            && self.rate == other.rate
            && (self.position_at(now) - other.position_at(now)).abs() < 0.25
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub source: String,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub status: Status,
    pub timeline: Option<Timeline>,
    pub controls: Controls,
    pub cover: Option<Arc<[u8]>>,
    pub sources: usize,
    pub index: usize,
}

impl NowPlaying {
    pub fn is_presentable(&self) -> bool {
        !self.title.trim().is_empty()
    }

    pub fn same_as(&self, other: &Self, now: Instant) -> bool {
        let course = match (&self.timeline, &other.timeline) {
            (Some(a), Some(b)) => a.same_course(b, now),
            (None, None) => true,
            _ => false,
        };
        course
            && self.source == other.source
            && self.app == other.app
            && self.title == other.title
            && self.artist == other.artist
            && self.status == other.status
            && self.controls == other.controls
            && self.cover == other.cover
            && self.sources == other.sources
            && self.index == other.index
    }
}

pub fn clock(secs: f32, hours: bool) -> String {
    let t = secs.max(0.0) as u32;
    if hours { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

/// rides out transient source states, e.g. Chrome's placeholder logo cover between videos.
pub struct Presence {
    shown: Option<NowPlaying>,
    hide_at: Option<Instant>,
    held: Option<(NowPlaying, Instant)>,
    placeholder: Option<(String, Arc<[u8]>)>,
    linger: Duration,
}

const STAND_IN_HOLD: Duration = Duration::from_millis(1500);
const COVER_HOLD: Duration = Duration::from_millis(800);

impl Presence {
    pub fn new(linger: Duration) -> Self {
        Self { shown: None, hide_at: None, held: None, placeholder: None, linger }
    }

    fn awaits_cover(&self, n: &NowPlaying) -> bool {
        let Some((source, cover)) = &self.placeholder else { return false };
        self.shown.as_ref().is_some_and(|s| {
            s.source == n.source
                && *source == n.source
                && n.cover.as_ref() == Some(cover)
                && s.cover != n.cover
                && (s.title != n.title || s.artist != n.artist)
        })
    }

    fn is_stand_in(&self, n: &NowPlaying) -> bool {
        self.shown.as_ref().is_some_and(|s| {
            s.status == Status::Playing
                && n.status != Status::Playing
                && s.source == n.source
                && s.app == n.app
                && (s.title != n.title || s.artist != n.artist)
        })
    }

    pub fn update(&mut self, next: Option<NowPlaying>, now: Instant) -> Option<Option<NowPlaying>> {
        if let Some(n) = next.as_ref().filter(|n| !n.is_presentable())
            && let Some(cover) = &n.cover
        {
            self.placeholder = Some((n.source.clone(), cover.clone()));
        }
        match next.filter(NowPlaying::is_presentable) {
            Some(n) => {
                self.hide_at = None;
                if self.shown.as_ref().is_some_and(|s| s.same_as(&n, now)) {
                    self.held = None;
                    return None;
                }
                let hold = if self.is_stand_in(&n) {
                    Some(STAND_IN_HOLD)
                } else if self.awaits_cover(&n) {
                    Some(COVER_HOLD)
                } else {
                    None
                };
                if let Some(hold) = hold {
                    let until = self.held.as_ref().map_or(now + hold, |(_, t)| *t);
                    self.held = Some((n, until));
                    return None;
                }
                self.held = None;
                self.shown = Some(n.clone());
                Some(Some(n))
            }
            None => {
                if self.shown.is_some() && self.hide_at.is_none() {
                    self.hide_at = Some(now + self.linger);
                }
                None
            }
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        [self.hide_at, self.held.as_ref().map(|(_, t)| *t)].into_iter().flatten().min()
    }

    pub fn poll(&mut self, now: Instant) -> Option<Option<NowPlaying>> {
        if let Some(t) = self.hide_at
            && now >= t
        {
            self.hide_at = None;
            self.held = None;
            self.shown = None;
            return Some(None);
        }
        if self.held.as_ref().is_some_and(|(_, t)| now >= *t) {
            let (n, _) = self.held.take()?;
            self.shown = Some(n.clone());
            return Some(Some(n));
        }
        None
    }
}

/// keyed by app id and index since sessions get new objects whenever the list changes.
pub fn source_keys<S: AsRef<str>>(apps: &[S]) -> Vec<String> {
    apps.iter()
        .enumerate()
        .map(|(i, app)| {
            let app = app.as_ref();
            let n = apps[..i].iter().filter(|a| a.as_ref() == app).count();
            format!("{app}#{n}")
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub key: String,
    pub app: String,
    pub playing: bool,
}

pub const RETURN_TO_PLAYING: Duration = Duration::from_secs(5);

/// the island picks the source since the system jumps away when the shown session drops briefly.
pub struct SourcePicker {
    shown: Option<String>,
    lost_at: Option<Instant>,
    was_playing: Vec<String>,
    linger: Duration,
    return_at: Option<Instant>,
    stopped_at: Option<Instant>,
    wake: Option<Instant>,
}

impl SourcePicker {
    pub fn new(linger: Duration) -> Self {
        Self {
            shown: None,
            lost_at: None,
            was_playing: Vec::new(),
            linger,
            return_at: None,
            stopped_at: None,
            wake: None,
        }
    }

    pub fn shown(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    pub fn set_open(&mut self, open: bool, now: Instant) {
        self.return_at = if open { None } else { self.return_at.or(Some(now + RETURN_TO_PLAYING)) };
        self.wake = self.return_due();
    }

    fn return_due(&self) -> Option<Instant> {
        let at = self.return_at?;
        Some(self.stopped_at.map_or(at, |t| at.max(t + self.linger)))
    }

    pub fn pick(&mut self, sources: &[Source], system: Option<&str>, now: Instant) -> Option<&str> {
        let playing: Vec<String> = sources.iter().filter(|s| s.playing).map(|s| s.key.clone()).collect();
        let started: Vec<&String> = playing.iter().filter(|a| !self.was_playing.contains(a)).collect();
        let present = |app: &str| sources.iter().any(|s| s.key == app);
        let shown_playing = self.shown.as_ref().is_some_and(|s| playing.contains(s));
        if shown_playing {
            self.stopped_at = None;
        } else if self.shown.as_ref().is_some_and(|s| self.was_playing.contains(s)) {
            self.stopped_at = Some(now);
        }
        let back = self.return_due().is_some_and(|at| now >= at);

        let switch_to = if self.shown.is_none() {
            None
        } else {
            started
                .iter()
                .filter(|a| Some(a.as_str()) != self.shown.as_deref())
                .min_by_key(|a| Some(a.as_str()) != system)
                .map(|a| a.to_string())
                .or_else(|| {
                    (back && !shown_playing)
                        .then(|| playing.iter().min_by_key(|a| Some(a.as_str()) != system).cloned())
                        .flatten()
                })
        };
        if let Some(app) = switch_to {
            self.shown = Some(app);
            self.lost_at = None;
            self.stopped_at = None;
        } else if self.shown.as_deref().is_some_and(present) {
            self.lost_at = None;
        } else if self.shown.is_some() && now < *self.lost_at.get_or_insert(now) + self.linger {
        } else {
            self.lost_at = None;
            self.stopped_at = None;
            self.shown = system
                .filter(|s| present(s))
                .map(str::to_string)
                .or_else(|| playing.first().cloned())
                .or_else(|| sources.first().map(|s| s.key.clone()));
        }
        let idle = !self.shown.as_ref().is_some_and(|s| playing.contains(s));
        self.wake = self.return_due().filter(|at| idle && *at > now);
        self.was_playing = playing;
        self.shown.as_deref()
    }

    pub fn deadline(&self) -> Option<Instant> {
        [self.lost_at.map(|t| t + self.linger), self.wake].into_iter().flatten().min()
    }

    /// wraps around because the cover click only goes forward.
    pub fn cycle(&mut self, sources: &[Source], forward: bool) -> Option<&str> {
        self.go(sources, forward, true)
    }

    pub fn step(&mut self, sources: &[Source], forward: bool) -> Option<&str> {
        self.go(sources, forward, false)
    }

    fn go(&mut self, sources: &[Source], forward: bool, wrap: bool) -> Option<&str> {
        if sources.is_empty() {
            return self.shown.as_deref();
        }
        let n = sources.len();
        let i = self.shown.as_deref().and_then(|s| sources.iter().position(|x| x.key == s));
        let next = match (i, forward) {
            (Some(i), true) if i + 1 < n => i + 1,
            (Some(i), false) if i > 0 => i - 1,
            (Some(i), _) if !wrap => i,
            (Some(_), true) => 0,
            (Some(_), false) => n - 1,
            (None, _) => 0,
        };
        self.shown = Some(sources[next].key.clone());
        self.lost_at = None;
        self.stopped_at = None;
        self.shown.as_deref()
    }
}

pub const BANNER_HOLD: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Banner {
    seen: Option<(String, String)>,
    until: Option<Instant>,
}

impl Banner {
    pub fn update(&mut self, playing: Option<&NowPlaying>, quiet: bool, now: Instant) -> bool {
        let Some(p) = playing.filter(|p| p.status == Status::Playing && p.is_presentable()) else {
            return false;
        };
        let key = (p.source.clone(), p.title.clone());
        if self.seen.as_ref() == Some(&key) {
            return false;
        }
        let first = self.seen.replace(key).is_none();
        if first || quiet {
            return false;
        }
        self.until = Some(now + BANNER_HOLD);
        true
    }

    pub fn on(&self) -> bool {
        self.until.is_some()
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        match self.until {
            Some(at) if now >= at => {
                self.until = None;
                true
            }
            _ => false,
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.until
    }

    pub fn clear(&mut self) -> bool {
        self.until.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(app: &str, playing: bool) -> Source {
        Source { key: app.into(), app: app.into(), playing }
    }

    #[test]
    fn source_drop_out_does_not_jump_to_other() {
        let t0 = Instant::now();
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let both = [src("Chrome", true), src("SoundCloud", false)];
        assert_eq!(p.pick(&both, Some("Chrome"), t0), Some("Chrome"));
        let t1 = t0 + Duration::from_millis(100);
        assert_eq!(p.pick(&[src("SoundCloud", false)], Some("SoundCloud"), t1), Some("Chrome"));
        let t2 = t1 + Duration::from_millis(400);
        assert_eq!(p.pick(&both, Some("SoundCloud"), t2), Some("Chrome"));
        assert_eq!(p.deadline(), None);
    }

    #[test]
    fn source_keys_survive_a_recreated_session() {
        assert_eq!(source_keys(&["Chrome", "SoundCloud"]), ["Chrome#0", "SoundCloud#0"]);
        assert_eq!(source_keys(&["SoundCloud", "Chrome"]), ["SoundCloud#0", "Chrome#0"]);
        assert_eq!(source_keys(&["Player", "Chrome", "Player"]), ["Player#0", "Chrome#0", "Player#1"]);
    }

    #[test]
    fn chrome_back_within_a_second_on_skip_keeps_its_place() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut p = SourcePicker::new(ms(1500));
        let keys = |apps: &[&str]| source_keys(apps);
        let both = |chrome: bool| {
            let k = keys(&["SoundCloud", "Chrome"]);
            [src(&k[0], false), src(&k[1], chrome)]
        };
        assert_eq!(p.pick(&both(true), Some("Chrome#0"), t0), Some("Chrome#0"));
        let alone = [src(&keys(&["SoundCloud"])[0], false)];
        assert_eq!(p.pick(&alone, Some("SoundCloud#0"), t0 + ms(10)), Some("Chrome#0"));
        assert_eq!(p.pick(&alone, Some("SoundCloud#0"), t0 + ms(963)), Some("Chrome#0"), "longest measured gap");
        assert_eq!(p.pick(&both(false), Some("SoundCloud#0"), t0 + ms(970)), Some("Chrome#0"));
        assert_eq!(p.pick(&both(true), Some("Chrome#0"), t0 + ms(1200)), Some("Chrome#0"));
        assert_eq!(p.deadline(), None);
    }

    #[test]
    fn lasting_drop_out_falls_back_to_system() {
        let t0 = Instant::now();
        let mut p = SourcePicker::new(Duration::from_millis(500));
        p.pick(&[src("Chrome", true), src("SoundCloud", false)], Some("Chrome"), t0);
        let only = [src("SoundCloud", false)];
        p.pick(&only, Some("SoundCloud"), t0);
        assert_eq!(p.pick(&only, Some("SoundCloud"), t0 + Duration::from_millis(500)), Some("SoundCloud"));
    }

    #[test]
    fn other_source_starting_to_play_takes_over_even_after_manual_pick() {
        let t0 = Instant::now();
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let idle = [src("Chrome", true), src("Spotify.exe", false)];
        p.pick(&idle, Some("Chrome"), t0);
        assert_eq!(p.cycle(&idle, true), Some("Spotify.exe"));
        assert_eq!(p.pick(&idle, Some("Chrome"), t0), Some("Spotify.exe"));
        let started = [src("Chrome", true), src("Spotify.exe", true)];
        assert_eq!(p.pick(&started, Some("Spotify.exe"), t0), Some("Spotify.exe"));
        let paused = [src("Chrome", false), src("Spotify.exe", true)];
        p.pick(&paused, Some("Spotify.exe"), t0);
        let resumed = [src("Chrome", true), src("Spotify.exe", true)];
        assert_eq!(p.pick(&resumed, Some("Spotify.exe"), t0), Some("Chrome"));
    }

    #[test]
    fn cycle_wraps_both_ways() {
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let s = [src("A", false), src("B", false), src("C", false)];
        p.pick(&s, Some("A"), Instant::now());
        assert_eq!(p.cycle(&s, false), Some("C"));
        assert_eq!(p.cycle(&s, true), Some("A"));
    }

    #[test]
    fn closed_island_returns_to_the_playing_source() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let list = [src("Chrome", false), src("Spotify", true), src("SoundCloud", false)];
        p.pick(&list, Some("Spotify"), t0);
        assert_eq!(p.step(&list, false), Some("Chrome"), "left on a paused source");
        p.set_open(false, s(1));
        assert_eq!(p.deadline(), Some(s(6)));
        assert_eq!(p.pick(&list, Some("Spotify"), s(5)), Some("Chrome"), "not yet");
        assert_eq!(p.pick(&list, Some("Spotify"), s(6)), Some("Spotify"));
        assert_eq!(p.deadline(), None, "checked once");

        p.step(&list, false);
        p.set_open(true, s(10));
        p.set_open(false, s(11));
        p.set_open(true, s(13));
        assert_eq!(p.pick(&list, Some("Spotify"), s(20)), Some("Chrome"), "reopened before 5 s");

        p.set_open(false, s(21));
        let quiet = [src("Chrome", false), src("Spotify", false)];
        assert_eq!(p.pick(&quiet, Some("Spotify"), s(26)), Some("Chrome"), "nothing playing, stays");

        let both = [src("Chrome", true), src("Spotify", true)];
        p.pick(&both, Some("Spotify"), s(27));
        assert_eq!(p.step(&both, false), Some("Chrome"));
        p.set_open(false, s(28));
        assert_eq!(p.pick(&both, Some("Spotify"), s(33)), Some("Chrome"), "shown plays, stays");
    }

    #[test]
    fn closed_island_returns_when_the_shown_source_stops_later() {
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        let mut p = SourcePicker::new(Duration::from_millis(1500));
        let both = [src("Spotify", true), src("Chrome", true)];
        assert_eq!(p.pick(&both, Some("Spotify"), t0), Some("Spotify"));
        p.set_open(false, ms(1000));
        assert_eq!(p.pick(&both, Some("Spotify"), ms(6000)), Some("Spotify"), "shown plays, stays");
        assert_eq!(p.deadline(), None);

        let skip = [src("Spotify", false), src("Chrome", true)];
        assert_eq!(p.pick(&skip, Some("Chrome"), ms(20_000)), Some("Spotify"), "a stop may be a skip");
        assert_eq!(p.deadline(), Some(ms(21_500)));
        assert_eq!(p.pick(&both, Some("Spotify"), ms(20_700)), Some("Spotify"), "skip over, stays");
        assert_eq!(p.deadline(), None);

        let dropped = [src("Chrome", true)];
        assert_eq!(p.pick(&dropped, Some("Chrome"), ms(30_000)), Some("Spotify"), "a drop waits too");
        assert_eq!(p.pick(&both, Some("Spotify"), ms(30_900)), Some("Spotify"));

        let paused = [src("Spotify", false), src("Chrome", true)];
        p.pick(&paused, Some("Chrome"), ms(40_000));
        assert_eq!(p.pick(&paused, Some("Chrome"), ms(41_500)), Some("Chrome"));

        p.set_open(true, ms(50_000));
        p.pick(&paused, Some("Chrome"), ms(50_000));
        assert_eq!(p.step(&paused, false), Some("Spotify"));
        p.set_open(false, ms(51_000));
        assert_eq!(p.pick(&paused, Some("Chrome"), ms(55_000)), Some("Spotify"), "not yet");
        assert_eq!(p.pick(&paused, Some("Chrome"), ms(56_000)), Some("Chrome"));
    }

    #[test]
    fn step_stops_at_both_ends() {
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let s = [src("A", false), src("B", false), src("C", false)];
        p.pick(&s, Some("A"), Instant::now());
        assert_eq!(p.step(&s, false), Some("A"), "first stays first");
        assert_eq!(p.step(&s, true), Some("B"));
        assert_eq!(p.step(&s, true), Some("C"));
        assert_eq!(p.step(&s, true), Some("C"), "last stays last");
        assert_eq!(p.step(&s, false), Some("B"));
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let two = [src("A", false), src("B", false)];
        p.pick(&two, Some("A"), Instant::now());
        assert_eq!(p.step(&two, true), Some("B"));
        assert_eq!(p.step(&two, true), Some("B"));
        assert_eq!(p.step(&two, false), Some("A"));
    }

    fn track(title: &str, t0: Instant, pos: f32, status: Status) -> NowPlaying {
        NowPlaying {
            source: "session-1".into(),
            app: "Spotify.exe".into(),
            title: title.into(),
            artist: "Rihanna".into(),
            status,
            timeline: Timeline::new(200.0, pos, None, status, t0),
            controls: Controls::default(),
            cover: None,
            sources: 1,
            index: 0,
        }
    }

    #[test]
    fn clock_reads_like_a_player() {
        assert_eq!(clock(0.0, false), "0:00");
        assert_eq!(clock(42.9, false), "0:42");
        assert_eq!(clock(256.5, false), "4:16");
        assert_eq!(clock(605.0, false), "10:05");
        assert_eq!(clock(3845.0, true), "1:04:05");
        assert_eq!(clock(42.0, true), "0:00:42");
        let long = Timeline::new(3845.0, 42.0, None, Status::Paused, Instant::now()).unwrap();
        assert_eq!((long.elapsed_text(42.0), long.total_text()), ("0:00:42".into(), "1:04:05".into()));
    }

    #[test]
    fn next_second_follows_rate_and_stops_when_still() {
        let t0 = Instant::now();
        let playing = Timeline::new(200.0, 10.25, Some(1.0), Status::Playing, t0).unwrap();
        assert!((playing.next_second_at(t0).unwrap().as_secs_f32() - 0.75).abs() < 1e-3);
        let fast = Timeline::new(200.0, 10.0, Some(2.0), Status::Playing, t0).unwrap();
        assert!((fast.next_second_at(t0).unwrap().as_secs_f32() - 0.5).abs() < 1e-3);
        let paused = Timeline::new(200.0, 10.25, Some(1.0), Status::Paused, t0).unwrap();
        assert_eq!(paused.next_second_at(t0), None);
        let ended = Timeline::new(200.0, 200.0, Some(1.0), Status::Playing, t0).unwrap();
        assert_eq!(ended.next_second_at(t0), None);
    }

    #[test]
    fn missing_rate_means_realtime_while_playing() {
        let t0 = Instant::now();
        let tl = Timeline::new(200.0, 10.0, None, Status::Playing, t0).unwrap();
        assert_eq!(tl.position_at(t0 + Duration::from_secs(5)), 15.0);
        let tl = Timeline::new(200.0, 10.0, Some(1.0), Status::Paused, t0).unwrap();
        assert_eq!(tl.position_at(t0 + Duration::from_secs(5)), 10.0);
        assert_eq!(tl.remaining_at(t0), None);
    }

    #[test]
    fn seek_continues_from_new_position() {
        let t0 = Instant::now();
        let mut tl = Timeline::new(200.0, 10.0, Some(1.0), Status::Playing, t0).unwrap();
        let t1 = t0 + Duration::from_secs(5);
        tl.seek(0.5, t1);
        assert_eq!(tl.position_at(t1), 100.0);
        assert_eq!(tl.position_at(t1 + Duration::from_secs(2)), 102.0);
        tl.seek(1.5, t1);
        assert_eq!(tl.progress_at(t1), 1.0);
    }

    #[test]
    fn zero_duration_is_transient() {
        assert!(Timeline::new(0.0, 0.0, Some(1.0), Status::Playing, Instant::now()).is_none());
    }

    #[test]
    fn paused_heartbeat_is_not_news() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        assert!(p.update(Some(track("A", t0, 2.0, Status::Paused)), t0).is_some());
        let t1 = t0 + Duration::from_millis(4500);
        assert!(p.update(Some(track("A", t1, 2.0, Status::Paused)), t1).is_none());
    }

    #[test]
    fn playing_reanchor_on_same_course_is_not_news() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t0, 10.0, Status::Playing)), t0);
        let t1 = t0 + Duration::from_secs(3);
        assert!(p.update(Some(track("A", t1, 13.05, Status::Playing)), t1).is_none());
        assert!(p.update(Some(track("A", t1, 60.0, Status::Playing)), t1).is_some());
    }

    #[test]
    fn brief_drop_out_keeps_track() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t0, 0.0, Status::Playing)), t0);
        let t1 = t0 + Duration::from_secs(1);
        assert!(p.update(None, t1).is_none());
        assert!(p.update(Some(track("", t1, 0.0, Status::Stopped)), t1).is_none());
        assert_eq!(p.poll(t1 + Duration::from_millis(400)), None);
        let t2 = t1 + Duration::from_millis(400);
        assert!(matches!(p.update(Some(track("B", t2, 0.0, Status::Playing)), t2), Some(Some(_))));
        assert_eq!(p.poll(t1 + Duration::from_secs(2)), None);
    }

    #[test]
    fn lasting_drop_out_hides() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t0, 0.0, Status::Playing)), t0);
        p.update(None, t0);
        assert_eq!(p.deadline(), Some(t0 + Duration::from_millis(500)));
        assert_eq!(p.poll(t0 + Duration::from_millis(500)), Some(None));
    }

    #[test]
    fn stand_in_during_skip_is_not_shown() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t0, 10.0, Status::Playing)), t0);
        assert!(p.update(Some(track("Other tab", t0, 5.0, Status::Paused)), t0).is_none());
        let t1 = t0 + Duration::from_millis(750);
        let shown = p.update(Some(track("B", t1, 0.0, Status::Playing)), t1);
        assert!(matches!(shown, Some(Some(n)) if n.title == "B"));
        assert_eq!(p.deadline(), None);
        assert_eq!(p.poll(t0 + Duration::from_secs(3)), None);
    }

    #[test]
    fn lasting_stand_in_is_shown_after_hold() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t0, 10.0, Status::Playing)), t0);
        p.update(Some(track("Other tab", t0, 5.0, Status::Paused)), t0);
        let t1 = t0 + Duration::from_secs(1);
        assert!(p.update(Some(track("Other tab", t1, 5.0, Status::Paused)), t1).is_none());
        assert_eq!(p.deadline(), Some(t0 + STAND_IN_HOLD));
        assert_eq!(p.poll(t1), None);
        let shown = p.poll(t0 + STAND_IN_HOLD);
        assert!(matches!(shown, Some(Some(n)) if n.title == "Other tab"));
    }

    fn with_cover(mut n: NowPlaying, bytes: &[u8]) -> NowPlaying {
        n.cover = Some(bytes.into());
        n
    }

    #[test]
    fn browser_logo_on_skip_waits_for_the_real_cover() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut p = Presence::new(ms(1500));
        p.update(Some(with_cover(track("A", t0, 10.0, Status::Playing), b"cover A")), t0);
        assert!(p.update(Some(with_cover(track("", t0, 0.0, Status::Stopped), b"logo")), t0 + ms(5)).is_none());
        let t1 = t0 + ms(270);
        assert!(p.update(Some(with_cover(track("B", t1, 0.0, Status::Playing), b"logo")), t1).is_none());
        assert_eq!(p.deadline(), Some(t1 + COVER_HOLD));
        let t2 = t1 + ms(381);
        let shown = p.update(Some(with_cover(track("B", t2, 0.4, Status::Playing), b"cover B")), t2);
        assert!(matches!(shown, Some(Some(n)) if n.title == "B" && n.cover.as_deref() == Some(&b"cover B"[..])));
        assert_eq!(p.deadline(), None);
    }

    #[test]
    fn a_track_with_only_the_logo_is_shown_after_the_hold() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut p = Presence::new(ms(1500));
        p.update(Some(with_cover(track("A", t0, 10.0, Status::Playing), b"cover A")), t0);
        p.update(Some(with_cover(track("", t0, 0.0, Status::Stopped), b"logo")), t0);
        p.update(Some(with_cover(track("B", t0, 0.0, Status::Playing), b"logo")), t0);
        assert_eq!(p.poll(t0 + ms(500)), None);
        assert!(matches!(p.poll(t0 + COVER_HOLD), Some(Some(n)) if n.title == "B"));
        let next = with_cover(track("C", t0, 0.0, Status::Playing), b"logo");
        assert!(p.update(Some(next), t0 + ms(900)).is_some(), "the logo is already on screen, nothing flashes");
    }

    #[test]
    fn own_pause_is_shown_at_once() {
        let t0 = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t0, 10.0, Status::Playing)), t0);
        assert!(matches!(p.update(Some(track("A", t0, 10.0, Status::Paused)), t0), Some(Some(_))));
    }

    #[test]
    fn separate_sessions_of_one_app_can_be_selected() {
        let t = Instant::now();
        let mut p = SourcePicker::new(Duration::from_millis(500));
        let source = |key: &str| Source { key: key.into(), app: "Player".into(), playing: false };
        let sources = [source("one"), source("two")];
        assert_eq!(p.pick(&sources, Some("one"), t), Some("one"));
        assert_eq!(p.cycle(&sources, true), Some("two"));
        assert_eq!(p.pick(&sources, Some("one"), t), Some("two"));
        assert_eq!(p.cycle(&sources, true), Some("one"));
    }
    #[test]
    fn switching_sessions_is_not_a_transient_track_from_the_old_session() {
        let t = Instant::now();
        let mut p = Presence::new(Duration::from_millis(500));
        p.update(Some(track("A", t, 0.0, Status::Playing)), t);
        let mut other = track("B", t, 0.0, Status::Paused);
        other.source = "session-2".into();
        assert!(matches!(p.update(Some(other), t), Some(Some(n)) if n.source == "session-2"));
    }

    #[test]
    fn banner_announces_a_new_playing_track_only() {
        let t = Instant::now();
        let play = |title: &str| track(title, t, 0.0, Status::Playing);
        let mut b = Banner::default();
        assert!(!b.update(Some(&play("A")), false, t), "first track is not a change");
        assert!(!b.update(Some(&track("A", t, 5.0, Status::Paused)), false, t));
        assert!(!b.update(Some(&play("A")), false, t), "resume is not a change");
        let mut late = play("A");
        late.artist = "Someone".into();
        assert!(!b.update(Some(&late), false, t), "late artist is not a change");
        assert!(!b.update(None, false, t));

        assert!(b.update(Some(&play("B")), false, t));
        assert!(b.on() && b.deadline() == Some(t + BANNER_HOLD));
        assert!(!b.poll(t + BANNER_HOLD - Duration::from_millis(1)));
        assert!(b.poll(t + BANNER_HOLD) && !b.on());

        assert!(!b.update(Some(&play("C")), true, t), "quiet change is only seen");
        assert!(!b.update(Some(&play("C")), false, t), "and not announced later");
        assert!(!b.update(Some(&track("D", t, 0.0, Status::Paused)), false, t), "paused track waits");
        assert!(b.update(Some(&play("D")), false, t), "announced once it plays");
        let mut other = play("D");
        other.source = "session-2".into();
        assert!(b.update(Some(&other), false, t + Duration::from_secs(1)), "another source playing");
        assert_eq!(b.deadline(), Some(t + Duration::from_secs(1) + BANNER_HOLD));
        assert!(b.clear() && !b.on() && !b.clear());
    }

    #[test]
    fn toggle_works_while_either_play_or_pause_does() {
        let only_pause = Controls { pause: true, ..Controls::default() };
        assert!(only_pause.allows(Button::TogglePlay));
        assert!(!only_pause.allows(Button::Next) && !only_pause.allows(Button::Prev));
        assert!(!Controls::default().allows(Button::TogglePlay));
        let skip = Controls { next: true, prev: true, ..Controls::default() };
        assert!(skip.allows(Button::Next) && skip.allows(Button::Prev) && !skip.allows(Button::TogglePlay));
    }
}
