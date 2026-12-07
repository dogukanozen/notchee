//! partial deltas reset when the target changes, so a scroll begun on the slider can't switch the source.

use std::time::{Duration, Instant};

pub const NOTCH: i32 = 120;
/// a free-spinning wheel sends hundreds of notches a second and each switch reloads the session.
pub const SOURCE_INTERVAL: Duration = Duration::from_millis(120);
pub const VOLUME_STEP: u32 = 2;
pub const BRIGHTNESS_STEP: u32 = 5;

pub struct Notches<T> {
    target: Option<T>,
    rest: i32,
}

impl<T> Default for Notches<T> {
    fn default() -> Self {
        Self { target: None, rest: 0 }
    }
}

impl<T: PartialEq> Notches<T> {
    pub fn add(&mut self, target: T, delta: i32) -> i32 {
        if self.target.as_ref() != Some(&target) {
            self.target = Some(target);
            self.rest = 0;
        }
        self.rest += delta;
        let steps = self.rest / NOTCH;
        self.rest -= steps * NOTCH;
        steps
    }

    pub fn reset(&mut self) {
        self.target = None;
        self.rest = 0;
    }
}

/// extra notches are dropped, not queued, so stepping stops when the wheel stops.
#[derive(Default)]
pub struct Throttle {
    last: Option<Instant>,
}

impl Throttle {
    pub fn pass(&mut self, steps: i32, interval: Duration, now: Instant) -> i32 {
        if steps == 0 || self.last.is_some_and(|at| now < at + interval) {
            return 0;
        }
        self.last = Some(now);
        steps.signum()
    }
}

/// longer than a notch so the sideways drift of a vertical scroll doesn't turn pages.
pub const SWIPE_DISTANCE: i32 = 2 * NOTCH;
pub const SWIPE_GAP: Duration = Duration::from_millis(250);
/// touchpad messages arrive ~7 ms apart while touching and ~15.6 ms apart while Windows coasts.
const COAST_TICK: Duration = Duration::from_millis(12);
const COAST_RUN: u8 = 3;
const TOUCH_RUN: u8 = 2;

#[derive(Default)]
pub struct Swipe {
    rest: i32,
    last: Option<Instant>,
    spent: bool,
    coast: u8,
    touch: u8,
}

impl Swipe {
    pub fn add(&mut self, delta: i32, now: Instant) -> i32 {
        let gap = self.last.map(|at| now.saturating_duration_since(at));
        self.last = Some(now);
        match gap {
            Some(g) if g < SWIPE_GAP => {
                if self.spent {
                    self.watch(g);
                }
            }
            _ => self.restart(),
        }
        if self.spent || delta == 0 {
            return 0;
        }
        if self.rest.signum() == -delta.signum() {
            self.rest = 0;
        }
        self.rest += delta;
        if self.rest.abs() < SWIPE_DISTANCE {
            return 0;
        }
        self.spent = true;
        self.rest = 0;
        self.coast = 0;
        delta.signum()
    }

    fn watch(&mut self, gap: Duration) {
        if gap >= COAST_TICK {
            self.coast = self.coast.saturating_add(1);
            self.touch = 0;
        } else if self.coast >= COAST_RUN {
            self.touch += 1;
            if self.touch >= TOUCH_RUN {
                self.restart();
            }
        } else {
            self.coast = 0;
        }
    }

    fn restart(&mut self) {
        *self = Self { last: self.last, ..Self::default() };
    }
}

pub fn step(percent: u32, size: u32, steps: i32) -> u32 {
    let p = percent.min(100) as i32;
    if steps == 0 {
        return p as u32;
    }
    let size = size.max(1) as i32;
    let first = if steps > 0 { (p / size + 1) * size } else { (p + size - 1) / size * size - size };
    (first + (steps - steps.signum()) * size).clamp(0, 100) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touchpad_fragments_fill_a_notch_per_target() {
        let mut n = Notches::default();
        assert_eq!(n.add('v', 50), 0);
        assert_eq!(n.add('v', 50), 0);
        assert_eq!(n.add('v', 50), 1, "150 fills one notch, 30 left");
        assert_eq!(n.add('v', 90), 1);
        assert_eq!(n.add('v', -360), -3);
        assert_eq!(n.add('v', 100), 0);
        assert_eq!(n.add('s', 100), 0, "a new target drops the leftover");
        assert_eq!(n.add('s', 20), 1);
        n.reset();
        assert_eq!(n.add('s', 100), 0);
    }

    #[test]
    fn throttle_passes_one_step_per_interval_and_drops_the_rest() {
        let (mut t, every, t0) = (Throttle::default(), Duration::from_millis(100), Instant::now());
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert_eq!(t.pass(-3, every, at(0)), -1, "a burst moves one step");
        assert_eq!(t.pass(-1, every, at(40)), 0);
        assert_eq!(t.pass(1, every, at(99)), 0);
        assert_eq!(t.pass(1, every, at(100)), 1);
        assert_eq!(t.pass(0, every, at(300)), 0, "no notch, no step, interval not restarted");
        assert_eq!(t.pass(1, every, at(301)), 1);
        assert_eq!(t.pass(-1, every, at(350)), 0, "dropped notches are not owed later");
        assert_eq!(t.pass(-1, every, at(420)), -1);
    }

    #[test]
    fn swipe_turns_one_page_per_gesture() {
        let (mut s, t0) = (Swipe::default(), Instant::now());
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert_eq!(s.add(100, at(0)), 0);
        assert_eq!(s.add(100, at(10)), 0);
        assert_eq!(s.add(100, at(20)), 1, "300 passes the distance");
        assert_eq!(s.add(400, at(30)), 0, "the rest of the gesture is spent");
        assert_eq!(s.add(400, at(240)), 0, "a coasting tail is the same gesture");
        assert_eq!(s.add(-300, at(530)), -1, "after a quiet gap a new gesture turns back");
        assert_eq!(s.add(-60, at(800)), 0);
        assert_eq!(s.add(150, at(810)), 0, "a reversal drops what was gathered");
        assert_eq!(s.add(100, at(820)), 1);
    }

    fn turns(events: &[(u64, i32)]) -> Vec<(u64, i32)> {
        let (mut s, t0) = (Swipe::default(), Instant::now());
        events
            .iter()
            .map(|&(ms, d)| (ms, s.add(d, t0 + Duration::from_millis(ms))))
            .filter(|&(_, step)| step != 0)
            .collect()
    }

    #[test]
    fn a_new_touch_during_the_coast_turns_again() {
        let mut e = vec![(0, -326)];
        e.extend((1..=10).map(|i| (i * 7, -200)));
        e.extend([
            (100, -441),
            (115, -454),
            (131, -415),
            (147, -423),
            (163, -410),
            (178, -397),
            (194, -350),
            (210, -300),
        ]);
        e.extend([(225, -674), (232, -278), (239, -353), (245, -357), (253, -520)]);
        e.extend([(280, -1266), (295, -983), (310, -891), (326, -700), (342, -500)]);
        e.push((700, -260));
        assert_eq!(turns(&e), [(0, -1), (239, -1), (700, -1)]);
    }

    #[test]
    fn one_gesture_and_its_coast_turn_once() {
        let mut e: Vec<(u64, i32)> = (0..10).map(|i| (i * 7, 150)).collect();
        e.extend([(81, 180), (88, 200), (95, 170)]);
        e.extend((0..30).map(|i| (120 + i * 15, 900 - i as i32 * 30)));
        assert_eq!(turns(&e), [(7, 1)], "a lone slow report while touching is not a new finger");
    }

    #[test]
    fn steps_snap_to_the_grid_and_stay_in_range() {
        assert_eq!(step(37, 2, 1), 38);
        assert_eq!(step(37, 2, -1), 36);
        assert_eq!(step(38, 2, 1), 40);
        assert_eq!(step(38, 2, -1), 36);
        assert_eq!(step(42, 5, 2), 50);
        assert_eq!(step(45, 5, -1), 40);
        assert_eq!(step(99, 2, 3), 100);
        assert_eq!(step(1, 5, -1), 0);
        assert_eq!(step(0, 2, -1), 0);
        assert_eq!(step(64, 2, 0), 64);
    }
}
