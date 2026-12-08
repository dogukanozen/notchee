use std::time::{Duration, Instant};

use crate::settings::Shape;
use crate::spring::{SAMPLE_STEP, Spring, SpringParams};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Collapsed,
    Expanded,
    Hud,
}

impl Mode {
    /// what the island shows: hiding wins, then anything that wants it open, then a queued gauge or card.
    pub fn target(hidden: bool, wants_open: bool, notice: bool) -> Self {
        if hidden {
            Mode::Collapsed
        } else if wants_open {
            Mode::Expanded
        } else if notice {
            Mode::Hud
        } else {
            Mode::Collapsed
        }
    }
}

/// samples a copy of `start` every `SAMPLE_STEP` until it settles: one path per channel, all the same length,
/// each starting at the current value.
fn paths<T: Clone, const N: usize>(
    start: &T,
    animating: impl Fn(&T) -> bool,
    step: impl Fn(&mut T),
    values: impl Fn(&T) -> [f32; N],
) -> [Vec<f32>; N] {
    let mut sim = start.clone();
    let mut out: [Vec<f32>; N] = std::array::from_fn(|_| Vec::new());
    loop {
        for (path, value) in out.iter_mut().zip(values(&sim)) {
            path.push(value);
        }
        if !animating(&sim) {
            return out;
        }
        step(&mut sim);
    }
}

/// all sizes are in DIPs; the platform layer scales them by DPI.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub collapsed: (f32, f32),
    pub expanded: (f32, f32),
    pub hud: (f32, f32),
    pub squeezed: f32,
    pub locked_width: f32,
    /// the closed pill with music playing and the default parts and room; its height is every pill's.
    pub live: (f32, f32),
    pub live_radius: f32,
    /// the widest the closed pill grows, for its parts or the song name.
    pub banner: (f32, f32),
    pub collapsed_radius: f32,
    pub expanded_radius: f32,
    pub hud_radius: f32,
    pub ear: f32,
    pub top: f32,
    pub margin: f32,
    pub expand_spring: SpringParams,
    pub collapse_spring: SpringParams,
    pub enter_delay: Duration,
    pub leave_delay: Duration,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            collapsed: (180.0, 7.0),
            expanded: (480.0, 232.0),
            hud: (240.0, 32.0),
            squeezed: 28.0,
            locked_width: 64.0,
            live: (140.0, 24.0),
            live_radius: 12.0,
            banner: (360.0, 24.0),
            collapsed_radius: 4.0,
            expanded_radius: 30.0,
            hud_radius: 16.0,
            ear: 10.0,
            top: 0.0,
            margin: 32.0,
            expand_spring: SpringParams::new(0.48, 0.74),
            collapse_spring: SpringParams::new(0.40, 0.92),
            enter_delay: Duration::from_millis(70),
            leave_delay: Duration::from_millis(220),
        }
    }
}

impl Metrics {
    pub fn for_shape(shape: Shape) -> Self {
        let m = Self::default();
        match shape {
            Shape::Notch => m,
            Shape::Island => Self { top: 8.0, ear: 0.0, collapsed_radius: m.collapsed.1 * 0.5, ..m },
        }
    }

    pub fn canvas_size(&self) -> (f32, f32) {
        (self.expanded.0 + 2.0 * self.margin, self.top + self.expanded.1 + self.margin)
    }

    /// the window pixels that take the mouse in `mode` at `scale`, as left, top, right and bottom; `rest` is the
    /// closed body's size. a margin around the body keeps its edge easy to reach, wider while it is closed.
    pub fn hot_rect(&self, mode: Mode, rest: (f32, f32), scale: f32) -> (i32, i32, i32, i32) {
        let (cw, _) = self.canvas_size();
        let (w, h, pad_x, pad_y) = match mode {
            Mode::Collapsed => (rest.0, rest.1, 16.0, 5.0),
            Mode::Expanded => (self.expanded.0, self.expanded.1, self.ear, 0.0),
            Mode::Hud => (self.hud.0, self.hud.1, self.ear, 0.0),
        };
        let px = |v: f32| (v * scale).round().max(0.0) as i32;
        (px((cw - w) * 0.5 - pad_x), 0, px((cw + w) * 0.5 + pad_x), px(self.top + h + pad_y))
    }

    /// `pill` is the closed pill's width while it shows something; the lock wins.
    pub fn rest(&self, locked: bool, pill: Option<f32>) -> ((f32, f32), f32) {
        if locked {
            ((self.locked_width, self.collapsed.1), self.collapsed_radius)
        } else if let Some(width) = pill {
            ((width.clamp(self.live.1, self.banner.0), self.live.1), self.live_radius)
        } else {
            (self.collapsed, self.collapsed_radius)
        }
    }
}

#[derive(Clone)]
pub struct Island {
    pub metrics: Metrics,
    mode: Mode,
    locked: bool,
    pill: Option<f32>,
    width: Spring,
    height: Spring,
    radius: Spring,
}

impl Island {
    pub fn new(metrics: Metrics) -> Self {
        let p = metrics.collapse_spring;
        Self {
            mode: Mode::Collapsed,
            locked: false,
            pill: None,
            width: Spring::new(metrics.collapsed.0, p, 0.1),
            height: Spring::new(metrics.collapsed.1, p, 0.1),
            radius: Spring::new(metrics.collapsed_radius, p, 0.1),
            metrics,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_locked(&mut self, on: bool) {
        self.locked = on;
    }

    pub fn set_pill(&mut self, width: Option<f32>) {
        self.pill = width;
    }

    pub fn is_live(&self) -> bool {
        self.pill.is_some() && !self.locked
    }

    pub fn born_locked(mut self, on: bool) -> Self {
        self.locked = on;
        if on {
            self.width = Spring::new(self.metrics.locked_width, self.metrics.collapse_spring, 0.1);
        }
        self
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        let m = &self.metrics;
        let (collapsed, collapsed_radius) = m.rest(self.locked, self.pill);
        let (size, radius, p) = match mode {
            Mode::Collapsed => (collapsed, collapsed_radius, m.collapse_spring),
            Mode::Expanded => (m.expanded, m.expanded_radius, m.expand_spring),
            Mode::Hud => (m.hud, m.hud_radius, m.expand_spring),
        };
        // height leads width slightly so the morph doesn't read as a uniformly scaling box.
        let lead = SpringParams::new(p.response * 0.88, p.damping_fraction);
        self.width.animate_to(size.0, p);
        self.height.animate_to(size.1, lead);
        self.radius.animate_to(radius, p);
    }

    pub fn is_animating(&self) -> bool {
        !(self.width.is_settled() && self.height.is_settled() && self.radius.is_settled())
    }

    pub fn step(&mut self, dt: f32) {
        self.width.step(dt);
        self.height.step(dt);
        self.radius.step(dt);
    }

    /// mirrors an animation that something else, e.g. DWM, is playing.
    pub fn advance(&mut self, seconds: f32) {
        let mut left = seconds;
        while left > 0.0 && self.is_animating() {
            let dt = left.min(1.0 / 120.0);
            self.step(dt);
            left -= dt;
        }
    }

    /// names match the compositor property set.
    pub fn channels(&self) -> [(&'static str, &Spring); 3] {
        [("Width", &self.width), ("Height", &self.height), ("Radius", &self.radius)]
    }

    /// the keyframes to play for each of `channels`, in the same order.
    pub fn paths(&self) -> [Vec<f32>; 3] {
        paths(self, Self::is_animating, |i| i.step(SAMPLE_STEP), |i| i.channels().map(|(_, s)| s.value))
    }

    /// width and height in DIPs, never below one.
    pub fn size(&self) -> (f32, f32) {
        (self.width.value.max(1.0), self.height.value.max(1.0))
    }
}

/// the part of the opening, from closed (0) to open (1), over which the content fades in.
pub const CONTENT_FADE: (f32, f32) = (0.55, 0.95);

pub const SHAKE_SPRING: SpringParams = SpringParams::new(0.11, 0.22);
pub const SHAKE_KICK: f32 = 260.0;

const SQUEEZE_SPRING: SpringParams = SpringParams::new(0.32, 0.86);
const LIFT_SPRING: SpringParams = SpringParams::new(0.28, 1.0);
const HANDOFF: f32 = 0.8;

#[derive(Clone, Copy, Debug)]
pub struct Presence {
    hidden: bool,
    squeeze: Spring,
    lift: Spring,
}

impl Presence {
    pub fn new(hidden: bool) -> Self {
        let v = hidden as u8 as f32;
        Self { hidden, squeeze: Spring::new(v, SQUEEZE_SPRING, 0.001), lift: Spring::new(v, LIFT_SPRING, 0.001) }
    }

    pub fn hidden(&self) -> bool {
        self.hidden
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        self.retarget();
    }

    fn retarget(&mut self) {
        if self.hidden {
            self.squeeze.animate_to(1.0, SQUEEZE_SPRING);
            if self.squeeze.value >= HANDOFF {
                self.lift.animate_to(1.0, LIFT_SPRING);
            }
        } else {
            self.lift.animate_to(0.0, LIFT_SPRING);
            if self.lift.value <= 1.0 - HANDOFF {
                self.squeeze.animate_to(0.0, SQUEEZE_SPRING);
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        let goal = self.hidden as u8 as f32;
        !(self.squeeze.is_settled()
            && self.lift.is_settled()
            && self.squeeze.target == goal
            && self.lift.target == goal)
    }

    pub fn step(&mut self, dt: f32) {
        self.squeeze.step(dt);
        self.lift.step(dt);
        self.retarget();
    }

    pub fn advance(&mut self, seconds: f32) {
        let mut left = seconds;
        while left > 0.0 && self.is_animating() {
            let dt = left.min(1.0 / 120.0);
            self.step(dt);
            left -= dt;
        }
    }

    /// names match the compositor property set.
    pub fn channels(&self) -> [(&'static str, &Spring); 2] {
        [("Squeeze", &self.squeeze), ("Lift", &self.lift)]
    }

    /// the keyframes to play for each of `channels`, in the same order.
    pub fn paths(&self) -> [Vec<f32>; 2] {
        paths(self, Self::is_animating, |p| p.step(SAMPLE_STEP), |p| p.channels().map(|(_, s)| s.value))
    }
}

/// delays hover changes so passing by doesn't open it and brief overshoots don't close it.
pub struct HoverIntent {
    inside: bool,
    pending: Option<(Mode, Instant)>,
    current: Mode,
}

impl Default for HoverIntent {
    fn default() -> Self {
        Self { inside: false, pending: None, current: Mode::Collapsed }
    }
}

impl HoverIntent {
    pub fn pointer(&mut self, inside: bool, now: Instant, m: &Metrics) {
        if inside == self.inside {
            return;
        }
        self.inside = inside;
        let want = if inside { Mode::Expanded } else { Mode::Collapsed };
        self.pending = if want == self.current {
            None
        } else {
            let delay = if inside { m.enter_delay } else { m.leave_delay };
            Some((want, now + delay))
        };
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.map(|(_, t)| t)
    }

    pub fn mode(&self) -> Mode {
        self.current
    }

    pub fn poll(&mut self, now: Instant) -> Option<Mode> {
        match self.pending {
            Some((mode, t)) if now >= t => {
                self.pending = None;
                self.current = mode;
                Some(mode)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn island_shape_floats_without_ears() {
        let (notch, island) = (Metrics::for_shape(Shape::Notch), Metrics::for_shape(Shape::Island));
        assert_eq!((notch.top, notch.ear), (0.0, Metrics::default().ear));
        assert!(island.top > 0.0 && island.ear == 0.0);
        assert_eq!(island.canvas_size().1, notch.canvas_size().1 + island.top);
        assert!(island.collapsed_radius <= island.collapsed.1 * 0.5);
        assert_eq!(island.expanded, notch.expanded);
    }

    #[test]
    fn brief_pass_over_does_not_expand() {
        let m = Metrics::default();
        let t0 = Instant::now();
        let mut h = HoverIntent::default();
        h.pointer(true, t0, &m);
        h.pointer(false, t0 + Duration::from_millis(30), &m);
        assert_eq!(h.poll(t0 + Duration::from_secs(1)), None);
    }

    #[test]
    fn dwell_expands_then_leave_collapses() {
        let m = Metrics::default();
        let t0 = Instant::now();
        let mut h = HoverIntent::default();
        h.pointer(true, t0, &m);
        assert_eq!(h.poll(t0 + m.enter_delay), Some(Mode::Expanded));
        let t1 = t0 + Duration::from_secs(1);
        h.pointer(false, t1, &m);
        assert_eq!(h.poll(t1 + Duration::from_millis(100)), None);
        assert_eq!(h.poll(t1 + m.leave_delay), Some(Mode::Collapsed));
    }

    fn run(p: &mut Presence) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        while p.is_animating() {
            p.step(1.0 / 120.0);
            out.push((p.squeeze.value, p.lift.value));
            assert!(out.len() < 600);
        }
        out
    }

    #[test]
    fn hide_squeezes_before_lifting() {
        let mut p = Presence::new(false);
        p.set_hidden(true);
        let frames = run(&mut p);
        let first_lift = frames.iter().position(|f| f.1 > 0.001).unwrap();
        assert!(frames[first_lift].0 >= HANDOFF);
        assert_eq!(*frames.last().unwrap(), (1.0, 1.0));
    }

    #[test]
    fn show_lowers_before_widening() {
        let mut p = Presence::new(true);
        p.set_hidden(false);
        let frames = run(&mut p);
        let first_widen = frames.iter().position(|f| f.0 < 0.999).unwrap();
        assert!(frames[first_widen].1 <= 1.0 - HANDOFF);
        assert_eq!(*frames.last().unwrap(), (0.0, 0.0));
    }

    #[test]
    fn reversing_mid_hide_continues_without_jump() {
        let mut p = Presence::new(false);
        p.set_hidden(true);
        for _ in 0..30 {
            p.step(1.0 / 120.0);
        }
        let before = (p.squeeze.value, p.lift.value);
        p.set_hidden(false);
        assert_eq!((p.squeeze.value, p.lift.value), before);
        let frames = run(&mut p);
        assert_eq!(*frames.last().unwrap(), (0.0, 0.0));
    }

    #[test]
    fn shake_is_small_and_short() {
        let mut s = Spring::new(0.0, SHAKE_SPRING, 0.01);
        s.velocity = SHAKE_KICK;
        let (mut peak, mut t) = (0.0f32, 0.0);
        while !s.is_settled() {
            s.step(1.0 / 120.0);
            peak = peak.max(s.value.abs());
            t += 1.0 / 120.0;
        }
        assert!((3.0..6.0).contains(&peak), "tepe {peak} DIP");
        assert!(t < 0.6, "{t} s");
        assert_eq!(s.value, 0.0);
    }

    #[test]
    fn locked_island_collapses_shorter() {
        let m = Metrics::default();
        let mut i = Island::new(m);
        i.set_locked(true);
        i.set_mode(Mode::Collapsed);
        i.advance(3.0);
        assert_eq!(i.size().0, m.locked_width);
    }

    #[test]
    fn the_pill_grows_while_collapsed_within_its_bounds_and_lock_wins() {
        let m = Metrics::default();
        let mut i = Island::new(m);
        let rest = |i: &mut Island| {
            i.set_mode(Mode::Collapsed);
            i.advance(3.0);
            i.size()
        };
        i.set_pill(Some(m.live.0));
        assert_eq!(rest(&mut i), m.live);
        assert!(i.is_live());
        i.set_pill(Some(m.banner.0));
        assert_eq!(rest(&mut i), m.banner);
        assert_eq!(m.banner.1, m.live.1, "parts only slide sideways");
        i.set_pill(Some(1000.0));
        assert_eq!(rest(&mut i).0, m.banner.0, "never wider than the cap");
        i.set_pill(Some(1.0));
        assert_eq!(rest(&mut i).0, m.live.1, "never narrower than it is tall");
        i.set_locked(true);
        assert_eq!(rest(&mut i), (m.locked_width, m.collapsed.1));
        assert!(!i.is_live());
        i.set_locked(false);
        i.set_pill(None);
        assert_eq!(rest(&mut i), m.collapsed);
        assert!(m.live.1 < m.hud.1 && m.live.1 > m.collapsed.1);
        assert!(m.banner.0 < m.expanded.0);
    }

    #[test]
    fn island_born_locked_starts_short_and_stays_still() {
        let m = Metrics::default();
        let i = Island::new(m).born_locked(true);
        assert_eq!(i.size().0, m.locked_width);
        assert!(!i.is_animating());
        let mut j = Island::new(m).born_locked(false);
        assert_eq!(j.size().0, m.collapsed.0);
        j.set_mode(Mode::Collapsed);
        assert!(!j.is_animating());
    }

    #[test]
    fn island_expands_and_settles() {
        let mut i = Island::new(Metrics::default());
        assert!(!i.is_animating());
        i.set_mode(Mode::Expanded);
        let mut frames = 0;
        while i.is_animating() {
            i.step(1.0 / 120.0);
            frames += 1;
            assert!(frames < 600);
        }
        assert_eq!(i.size(), Metrics::default().expanded);
    }

    #[test]
    fn hiding_wins_then_open_then_notice() {
        for wants_open in [false, true] {
            for notice in [false, true] {
                assert_eq!(Mode::target(true, wants_open, notice), Mode::Collapsed);
            }
        }
        assert_eq!(Mode::target(false, true, true), Mode::Expanded);
        assert_eq!(Mode::target(false, false, true), Mode::Hud);
        assert_eq!(Mode::target(false, false, false), Mode::Collapsed);
    }

    #[test]
    fn paths_start_here_end_on_target_and_share_a_length() {
        let m = Metrics::default();
        let mut i = Island::new(m);
        assert!(i.paths().iter().all(|p| p.len() == 1), "a settled island plays a single frame");
        i.set_mode(Mode::Expanded);
        let [w, h, r] = i.paths();
        assert!(w.len() > 2 && w.len() == h.len() && h.len() == r.len());
        assert_eq!((w[0], h[0], r[0]), (m.collapsed.0, m.collapsed.1, m.collapsed_radius));
        assert_eq!((*w.last().unwrap(), *h.last().unwrap()), m.expanded);
        assert_eq!(*r.last().unwrap(), m.expanded_radius);
        assert!(i.is_animating(), "sampling works on a copy");
    }

    #[test]
    fn presence_paths_end_out_of_sight() {
        let mut p = Presence::new(false);
        p.set_hidden(true);
        let [squeeze, lift] = p.paths();
        assert_eq!(squeeze.len(), lift.len());
        assert_eq!((squeeze[0], lift[0]), (0.0, 0.0));
        assert_eq!((*squeeze.last().unwrap(), *lift.last().unwrap()), (1.0, 1.0));
    }

    #[test]
    fn hot_area_is_centered_starts_at_the_top_and_scales() {
        for shape in [Shape::Notch, Shape::Island] {
            let m = Metrics::for_shape(shape);
            let (cw, _) = m.canvas_size();
            for mode in [Mode::Collapsed, Mode::Expanded, Mode::Hud] {
                let (l, t, r, b) = m.hot_rect(mode, m.collapsed, 1.0);
                assert_eq!(t, 0, "{mode:?}: pushing to the screen edge must count");
                assert!((l + r - cw.round() as i32).abs() <= 1, "{mode:?}: centered on the canvas");
                assert!(l >= 0 && r > l && b > 0);
                let (l2, _, r2, b2) = m.hot_rect(mode, m.collapsed, 2.0);
                assert!((l2 - 2 * l).abs() <= 1 && (r2 - 2 * r).abs() <= 1 && (b2 - 2 * b).abs() <= 1);
            }
        }
    }

    #[test]
    fn hot_area_covers_the_body_in_every_mode() {
        let m = Metrics::default();
        let (cw, _) = m.canvas_size();
        let body = |(w, h): (f32, f32)| ((cw - w) * 0.5, (cw + w) * 0.5, m.top + h);
        for (mode, size) in [(Mode::Collapsed, m.collapsed), (Mode::Expanded, m.expanded), (Mode::Hud, m.hud)] {
            let (l, _, r, b) = m.hot_rect(mode, m.collapsed, 1.0);
            let (bl, br, bb) = body(size);
            assert!(l as f32 <= bl && r as f32 >= br && b as f32 >= bb, "{mode:?}");
        }
        let closed = m.hot_rect(Mode::Collapsed, m.live, 1.0);
        assert!(closed.2 - closed.0 > m.live.0 as i32, "a wider pill widens its hot area");
    }
}
