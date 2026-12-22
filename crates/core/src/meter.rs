use std::time::{Duration, Instant};

pub const BARS: usize = 5;
pub const INTERVAL: Duration = Duration::from_millis(33);
pub const BAR_WIDTH: f32 = 3.0;
pub const BAR_GAP: f32 = 2.0;
pub const BAR_MIN: f32 = 3.0;
const DELAY: [usize; BARS] = [4, 2, 0, 2, 4];
const WEIGHT: [f32; BARS] = [0.6, 0.85, 1.0, 0.85, 0.6];
const HISTORY: usize = 5;
/// auto gain: music peaks drift within a narrow range, so a fixed floor would pin the bars at the top.
const SPAN_DB: f32 = 12.0;
const TOP_FALL_DB: f32 = 0.15;
/// keeps noise from being blown up to full height at very low volume.
const TOP_MIN_DB: f32 = -48.0;
const SILENCE_DB: f32 = -60.0;
/// a slower release can't follow typical read-to-read changes and the bars freeze.
const RELEASE: f32 = 0.35;

pub fn width() -> f32 {
    BARS as f32 * BAR_WIDTH + (BARS - 1) as f32 * BAR_GAP
}

/// `comp` mirrors this formula as an expression; keep them in sync.
pub fn bar_height(level: f32, max: f32) -> f32 {
    BAR_MIN + (max - BAR_MIN) * level.clamp(0.0, 1.0)
}

/// bends a level by the bars' sensitivity: above 1 lifts quiet parts, below 1 calms them; silence and full stay put.
pub fn react(level: f32, sensitivity: f32) -> f32 {
    level.clamp(0.0, 1.0).powf(1.0 / sensitivity.max(0.01))
}

fn decibels(peak: f32) -> f32 {
    if peak <= 0.0 { -96.0 } else { (20.0 * peak.log10()).max(-96.0) }
}

#[derive(Clone, Debug)]
pub struct Meter {
    left: [f32; HISTORY],
    right: [f32; HISTORY],
    levels: [f32; BARS],
    top: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self { left: [0.0; HISTORY], right: [0.0; HISTORY], levels: [0.0; BARS], top: TOP_MIN_DB }
    }
}

impl Meter {
    pub fn push(&mut self, left: f32, right: f32) -> [f32; BARS] {
        let (left, right) = (decibels(left), decibels(right));
        self.top = (self.top - TOP_FALL_DB).max(left).max(right).max(TOP_MIN_DB);
        let floor = self.top - SPAN_DB;
        let level = |db: f32| if db <= SILENCE_DB { 0.0 } else { ((db - floor) / SPAN_DB).clamp(0.0, 1.0) };
        self.left.rotate_right(1);
        self.right.rotate_right(1);
        self.left[0] = level(left);
        self.right[0] = level(right);
        let center = BARS / 2;
        for (i, level) in self.levels.iter_mut().enumerate() {
            let d = DELAY[i];
            let source = match i.cmp(&center) {
                std::cmp::Ordering::Less => self.left[d],
                std::cmp::Ordering::Greater => self.right[d],
                std::cmp::Ordering::Equal => self.left[d].max(self.right[d]),
            };
            *level = (source * WEIGHT[i]).max(*level - RELEASE).max(0.0);
        }
        self.levels
    }

    pub fn levels(&self) -> [f32; BARS] {
        self.levels
    }
}

/// fixed duration so the bass band gets enough FFT bins at any sample rate.
const WINDOW: Duration = Duration::from_millis(40);
const BANDS_HZ: [(f32, f32); BARS] =
    [(40.0, 150.0), (150.0, 400.0), (400.0, 1200.0), (1200.0, 3500.0), (3500.0, 12000.0)];
const BAND_GAP_DB: f32 = 24.0;
const SPECTRUM_TOP_MIN_DB: f32 = -60.0;
const SPECTRUM_SILENCE_DB: f32 = -70.0;

pub struct Spectrum {
    rate: f32,
    ring: Vec<f32>,
    pos: usize,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    top: [f32; BARS],
    levels: [f32; BARS],
}

impl Spectrum {
    pub fn new(rate: u32) -> Self {
        let size = ((rate as f32 * WINDOW.as_secs_f32()) as usize).next_power_of_two().clamp(512, 16384);
        let n = size as f32;
        Self {
            rate: rate as f32,
            ring: vec![0.0; size],
            pos: 0,
            window: (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos()).collect(),
            re: vec![0.0; size],
            im: vec![0.0; size],
            top: [SPECTRUM_TOP_MIN_DB; BARS],
            levels: [0.0; BARS],
        }
    }

    pub fn feed(&mut self, mono: impl IntoIterator<Item = f32>) {
        let size = self.ring.len();
        for s in mono {
            self.ring[self.pos] = s;
            self.pos = (self.pos + 1) % size;
        }
    }

    fn bands(&mut self) -> [f32; BARS] {
        let size = self.ring.len();
        for i in 0..size {
            self.re[i] = self.ring[(self.pos + i) % size] * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        let n = size as f32;
        let full = n * n / 16.0;
        BANDS_HZ.map(|(lo, hi)| {
            let from = ((lo * n / self.rate).ceil() as usize).max(1);
            let to = ((hi * n / self.rate).floor() as usize).min(size / 2);
            let power: f32 = (from..=to.max(from)).map(|k| self.re[k] * self.re[k] + self.im[k] * self.im[k]).sum();
            10.0 * (power / full + 1e-12).log10()
        })
    }

    pub fn push(&mut self) -> [f32; BARS] {
        let db = self.bands();
        for (top, d) in self.top.iter_mut().zip(db) {
            *top = (*top - TOP_FALL_DB).max(d);
        }
        let floor = (self.top.iter().fold(f32::MIN, |a, &b| a.max(b)) - BAND_GAP_DB).max(SPECTRUM_TOP_MIN_DB);
        for ((top, level), d) in self.top.iter_mut().zip(&mut self.levels).zip(db) {
            *top = top.max(floor);
            let target =
                if d <= SPECTRUM_SILENCE_DB { 0.0 } else { ((d - (*top - SPAN_DB)) / SPAN_DB).clamp(0.0, 1.0) };
            *level = target.max(*level - RELEASE).max(0.0);
        }
        self.levels
    }

    pub fn levels(&self) -> [f32; BARS] {
        self.levels
    }
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        let (wr, wi) = (angle.cos(), angle.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (cr, ci) = (cr * wr - ci * wi, cr * wi + ci * wr);
            }
        }
        len <<= 1;
    }
}

/// short pauses between tracks shouldn't shrink and regrow the pill.
pub const LIVE_LINGER: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    on: bool,
    off_at: Option<Instant>,
}

impl Live {
    pub fn on(&self) -> bool {
        self.on
    }

    pub fn update(&mut self, playing: bool, now: Instant) -> bool {
        if playing {
            self.off_at = None;
            return !std::mem::replace(&mut self.on, true);
        }
        if self.on && self.off_at.is_none() {
            self.off_at = Some(now + LIVE_LINGER);
        }
        self.poll(now)
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        match self.off_at {
            Some(at) if now >= at => {
                self.off_at = None;
                self.on = false;
                true
            }
            _ => false,
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.off_at
    }

    pub fn reset(&mut self) -> bool {
        self.off_at = None;
        std::mem::replace(&mut self.on, false)
    }
}

/// when to open a sound capture that broke off again: soon, since the device is usually back at once, but far less
/// often while it keeps breaking.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reopen {
    broke: Option<Instant>,
    due: Option<Instant>,
}

impl Reopen {
    pub const SOON: Duration = Duration::from_secs(1);
    pub const LATER: Duration = Duration::from_secs(30);
    /// a capture that breaks again within this long keeps breaking.
    const STEADY: Duration = Duration::from_secs(60);

    pub fn broke(&mut self, now: Instant) {
        let again = self.broke.is_some_and(|t| now.saturating_duration_since(t) < Self::STEADY);
        self.broke = Some(now);
        self.due = Some(now + if again { Self::LATER } else { Self::SOON });
    }

    /// true once when the wait is over.
    pub fn take(&mut self, now: Instant) -> bool {
        self.due.take_if(|t| *t <= now).is_some()
    }

    /// the device was bound again for another reason meanwhile.
    pub fn cancel(&mut self) {
        self.due = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_broken_capture_reopens_once_soon_and_rarely_while_it_keeps_breaking() {
        let start = Instant::now();
        let mut r = Reopen::default();
        assert!(!r.take(start), "nothing broke");
        r.broke(start);
        assert!(!r.take(start));
        let at = start + Reopen::SOON;
        assert!(r.take(at) && !r.take(at), "once");
        r.broke(at);
        assert!(!r.take(at + Reopen::SOON) && r.take(at + Reopen::LATER), "it broke right after");
        let much_later = at + Duration::from_secs(600);
        r.broke(much_later);
        assert!(r.take(much_later + Reopen::SOON), "it had held for a while");
        r.broke(much_later);
        r.cancel();
        assert!(!r.take(much_later + Reopen::LATER));
    }

    #[test]
    fn sensitivity_bends_levels_but_keeps_the_ends() {
        assert_eq!(react(0.25, 1.0), 0.25);
        assert!(react(0.25, 2.0) > 0.25 && react(0.25, 0.5) < 0.25);
        for k in [0.5, 1.0, 2.0] {
            assert_eq!((react(0.0, k), react(1.0, k)), (0.0, 1.0));
        }
        assert_eq!(react(1.5, 1.0), 1.0, "levels stay in range");
    }

    use super::*;

    fn amp(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    fn song(m: &mut Meter, offset: f32) -> Vec<f32> {
        let pattern = [-6.0, -12.0, -9.0, -16.0, -7.0, -14.0, -10.0, -18.0];
        (0..120)
            .map(|k| {
                let p = amp(pattern[k % pattern.len()] + offset);
                m.push(p, p)[2]
            })
            .collect()
    }

    #[test]
    fn bars_swing_the_same_for_quiet_and_loud_songs() {
        let loud = song(&mut Meter::default(), 0.0);
        let quiet = song(&mut Meter::default(), -20.0);
        let tail = |v: &[f32]| v[60..].to_vec();
        for (a, b) in tail(&loud).iter().zip(tail(&quiet)) {
            assert!((a - b).abs() < 1e-3, "{a} vs {b}");
        }
        let (lo, hi) = tail(&loud).iter().fold((1f32, 0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(hi > 0.9 && lo < 0.5, "a narrow peak range still swings the bar: {lo}..{hi}");
    }

    #[test]
    fn very_quiet_noise_is_not_amplified() {
        let mut m = Meter::default();
        for _ in 0..200 {
            m.push(amp(-70.0), amp(-70.0));
        }
        assert_eq!(m.levels(), [0.0; BARS]);
        for _ in 0..200 {
            m.push(amp(-56.0), amp(-56.0));
        }
        assert!(m.levels()[2] < 0.4, "gain stops at TOP_MIN_DB: {:?}", m.levels());
    }

    #[test]
    fn silence_stays_flat() {
        let mut m = Meter::default();
        for _ in 0..10 {
            assert_eq!(m.push(0.0, 0.0), [0.0; BARS]);
        }
    }

    #[test]
    fn a_beat_starts_in_the_middle_and_spreads_outward() {
        let mut m = Meter::default();
        let first = m.push(1.0, 1.0);
        assert_eq!(first, [0.0, 0.0, 1.0, 0.0, 0.0]);
        let mut frames = vec![first];
        for _ in 0..4 {
            frames.push(m.push(0.0, 0.0));
        }
        let peak_at = |i: usize| (0..frames.len()).max_by(|&a, &b| frames[a][i].total_cmp(&frames[b][i])).unwrap();
        assert_eq!((peak_at(2), peak_at(1), peak_at(3), peak_at(0), peak_at(4)), (0, 2, 2, 4, 4));
        assert!((frames[2][1] - WEIGHT[1]).abs() < 1e-6 && (frames[4][0] - WEIGHT[0]).abs() < 1e-6);
    }

    #[test]
    fn left_bars_follow_left_channel_and_right_bars_right() {
        let mut m = Meter::default();
        let mut levels = [0.0; BARS];
        for _ in 0..HISTORY {
            levels = m.push(1.0, 0.0);
        }
        assert!(levels[0] > 0.0 && levels[1] > 0.0 && levels[2] == 1.0);
        assert_eq!((levels[3], levels[4]), (0.0, 0.0));
    }

    #[test]
    fn bars_rise_at_once_and_fall_gradually() {
        let mut m = Meter::default();
        assert_eq!(m.push(1.0, 1.0)[2], 1.0);
        let next = m.push(0.0, 0.0)[2];
        assert!((next - (1.0 - RELEASE)).abs() < 1e-6, "{next}");
        let mut ticks = 1;
        while m.push(0.0, 0.0) != [0.0; BARS] {
            ticks += 1;
            assert!(ticks < 40);
        }
        let seconds = ticks as f32 * INTERVAL.as_secs_f32();
        assert!((0.05..0.2).contains(&seconds), "{seconds} s to rest");
    }

    #[test]
    fn bar_height_spans_dot_to_full() {
        assert_eq!(bar_height(0.0, 20.0), BAR_MIN);
        assert_eq!(bar_height(1.0, 20.0), 20.0);
        assert_eq!(bar_height(3.0, 20.0), 20.0);
        assert_eq!(width(), 23.0);
    }

    #[test]
    fn live_starts_at_once_and_ends_after_linger() {
        let t0 = Instant::now();
        let mut l = Live::default();
        assert!(!l.update(false, t0), "nothing played yet");
        assert!(l.update(true, t0) && l.on());
        assert!(!l.update(true, t0), "no change");
        assert!(!l.update(false, t0));
        assert_eq!(l.deadline(), Some(t0 + LIVE_LINGER));
        assert!(!l.poll(t0 + LIVE_LINGER / 2) && l.on());
        assert!(l.poll(t0 + LIVE_LINGER) && !l.on());
        assert_eq!(l.deadline(), None);
    }

    #[test]
    fn short_pause_between_tracks_keeps_live() {
        let t0 = Instant::now();
        let mut l = Live::default();
        l.update(true, t0);
        l.update(false, t0 + Duration::from_millis(100));
        assert!(!l.update(true, t0 + Duration::from_millis(850)));
        assert_eq!(l.deadline(), None);
        assert!(!l.poll(t0 + LIVE_LINGER * 2) && l.on());
    }

    fn tone(s: &mut Spectrum, hz: f32, amp: f32, rate: f32, t: &mut usize) {
        let samples: Vec<f32> =
            (0..1600).map(|k| amp * (std::f32::consts::TAU * hz * (*t + k) as f32 / rate).sin()).collect();
        *t += samples.len();
        s.feed(samples);
    }

    #[test]
    fn spectrum_puts_bass_left_and_treble_right() {
        for rate in [44_100, 48_000, 96_000] {
            for (hz, band) in [(80.0, 0), (250.0, 1), (700.0, 2), (2000.0, 3), (6000.0, 4)] {
                let mut s = Spectrum::new(rate);
                let mut t = 0;
                let mut levels = [0.0; BARS];
                for _ in 0..4 {
                    tone(&mut s, hz, 0.5, rate as f32, &mut t);
                    levels = s.push();
                }
                assert!(levels[band] > 0.99, "{rate} Hz rate, {hz} Hz: {levels:?}");
                for (i, &l) in levels.iter().enumerate() {
                    if i.abs_diff(band) > 1 {
                        assert_eq!(l, 0.0, "{rate} Hz rate, {hz} Hz leaks into bar {i}: {levels:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn spectrum_rests_in_silence_and_on_quiet_noise() {
        let mut s = Spectrum::new(48_000);
        for _ in 0..20 {
            s.feed([0.0; 1600]);
            assert_eq!(s.push(), [0.0; BARS]);
        }
        let mut t = 0;
        for _ in 0..4 {
            tone(&mut s, 80.0, 0.5, 48_000.0, &mut t);
            s.push();
        }
        for _ in 0..10 {
            s.feed([0.0; 1600]);
            s.push();
        }
        assert_eq!(s.levels(), [0.0; BARS], "falls back after the music stops");
    }

    #[test]
    fn fft_finds_a_pure_bin() {
        let n = 64;
        let mut re: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / n as f32).cos()).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let mag = |k: usize| (re[k] * re[k] + im[k] * im[k]).sqrt();
        assert!((mag(5) - n as f32 / 2.0).abs() < 1e-3);
        assert!(mag(4) < 1e-3 && mag(6) < 1e-3);
    }

    #[test]
    fn reset_ends_live_without_waiting() {
        let t0 = Instant::now();
        let mut l = Live::default();
        l.update(true, t0);
        l.update(false, t0);
        assert!(l.reset() && !l.on() && l.deadline().is_none());
        assert!(!l.reset());
    }
}
