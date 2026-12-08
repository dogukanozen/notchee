use std::time::{Duration, Instant};

use crate::agent::Turn;
use crate::usage::{Span, Tool};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Volume,
    Brightness,
    Charging {
        percent: u8,
    },
    LowBattery {
        percent: u8,
    },
    Device {
        name: String,
        connected: bool,
    },
    Lock {
        key: LockKey,
        on: bool,
    },
    /// an app started using the camera, or the microphone without it.
    Capture {
        camera: bool,
        app: String,
    },
    /// an AI tool's usage window crossed a step; `resets_at` is in unix seconds.
    Usage {
        tool: Tool,
        span: Span,
        remaining: u8,
        resets_at: Option<u64>,
    },
    /// a window that had run low started over.
    UsageRenewed {
        tool: Tool,
    },
    /// Claude Code finished a turn, or waits on the user, in the session `name`.
    Agent {
        turn: Turn,
        name: String,
    },
    /// GitHub has a newer build than this one; `version` is what the card shows.
    Update {
        version: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockKey {
    Caps,
    Num,
}

impl Notice {
    pub fn is_gauge(&self) -> bool {
        matches!(self, Self::Volume | Self::Brightness)
    }

    /// answers to user input never wait in the queue and aren't resumed, since they'd be stale.
    fn answers_user(&self) -> bool {
        self.is_gauge() || matches!(self, Self::Lock { .. })
    }

    fn priority(&self) -> u8 {
        match self {
            Self::Charging { .. }
            | Self::Device { .. }
            | Self::Capture { .. }
            | Self::Usage { .. }
            | Self::UsageRenewed { .. }
            | Self::Agent { turn: Turn::Done, .. }
            | Self::Update { .. } => 0,
            Self::LowBattery { .. } | Self::Agent { turn: Turn::Asks, .. } => 1,
            Self::Volume | Self::Brightness | Self::Lock { .. } => 2,
        }
    }

    fn hold(&self) -> Duration {
        if self.answers_user() { Duration::from_millis(1500) } else { Duration::from_secs(3) }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Device { name: a, .. }, Self::Device { name: b, .. }) => a == b,
            (Self::Capture { camera: a, .. }, Self::Capture { camera: b, .. }) => a == b,
            (Self::Usage { tool: a, span: x, .. }, Self::Usage { tool: b, span: y, .. }) => a == b && x == y,
            (Self::UsageRenewed { tool: a }, Self::UsageRenewed { tool: b }) => a == b,
            (Self::Agent { name: a, .. }, Self::Agent { name: b, .. }) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

#[derive(Default)]
pub struct Notices {
    current: Option<(Notice, Instant)>,
    waiting: Vec<Notice>,
}

impl Notices {
    pub fn current(&self) -> Option<&Notice> {
        self.current.as_ref().map(|(n, _)| n)
    }

    pub fn visible(&self) -> bool {
        self.current.is_some()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.current.as_ref().map(|(_, t)| *t)
    }

    pub fn push(&mut self, notice: Notice, now: Instant) {
        self.waiting.retain(|w| !w.same(&notice));
        match self.current.take() {
            Some((shown, until)) if !shown.same(&notice) && shown.priority() > notice.priority() => {
                self.current = Some((shown, until));
                if !notice.answers_user() {
                    self.waiting.push(notice);
                }
            }
            shown => {
                if let Some((shown, _)) = shown
                    && !shown.same(&notice)
                    && !shown.answers_user()
                {
                    self.waiting.insert(0, shown);
                }
                let until = now + notice.hold();
                self.current = Some((notice, until));
            }
        }
    }

    pub fn poll(&mut self, now: Instant) -> bool {
        if !self.current.as_ref().is_some_and(|(_, t)| now >= *t) {
            return false;
        }
        self.current = None;
        self.next(now);
        true
    }

    pub fn clear(&mut self) {
        self.current = None;
        self.waiting.clear();
    }

    pub fn dismiss(&mut self, gauge: &Notice, now: Instant) {
        if self.current() == Some(gauge) {
            self.current = None;
            self.next(now);
        }
    }

    fn next(&mut self, now: Instant) {
        let best = (0..self.waiting.len()).max_by_key(|&i| (self.waiting[i].priority(), usize::MAX - i));
        if let Some(i) = best {
            let next = self.waiting.remove(i);
            let until = now + next.hold();
            self.current = Some((next, until));
        }
    }
}

/// a value counts only after staying unchanged for `delay`; the first value is the baseline.
pub struct Settle<V> {
    settled: Option<V>,
    pending: Option<(V, Instant)>,
    delay: Duration,
}

impl<V: Clone + PartialEq> Settle<V> {
    pub fn new(delay: Duration) -> Self {
        Self { settled: None, pending: None, delay }
    }

    pub fn set(&mut self, value: V, now: Instant) {
        if self.settled.is_none() {
            self.settled = Some(value);
        } else if self.settled.as_ref() == Some(&value) {
            self.pending = None;
        } else if self.pending.as_ref().is_none_or(|(v, _)| *v != value) {
            self.pending = Some((value, now + self.delay));
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().map(|(_, t)| *t)
    }

    pub fn poll(&mut self, now: Instant) -> Option<V> {
        let (value, at) = self.pending.take()?;
        if now < at {
            self.pending = Some((value, at));
            return None;
        }
        self.settled = Some(value.clone());
        Some(value)
    }
}

/// held keys autorepeat, so only the first press counts.
#[derive(Default)]
pub struct LockPress {
    down: [bool; 2],
}

impl LockPress {
    pub fn key(&mut self, key: LockKey, up: bool) -> bool {
        let down = &mut self.down[key as usize];
        let fresh = !up && !*down;
        *down = !up;
        fresh
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Power {
    pub plugged: Option<bool>,
    pub percent: Option<u8>,
}

impl Power {
    const LOW: [u8; 2] = [20, 10];

    pub fn change(self, next: Power) -> Option<Notice> {
        let percent = next.percent?;
        if self.plugged == Some(false) && next.plugged == Some(true) {
            return Some(Notice::Charging { percent });
        }
        let before = self.percent?;
        (next.plugged == Some(false) && Self::LOW.iter().any(|&low| before > low && percent <= low))
            .then_some(Notice::LowBattery { percent })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, connected: bool) -> Notice {
        Notice::Device { name: name.into(), connected }
    }

    #[test]
    fn repeated_volume_extends_and_never_waits() {
        let t = Instant::now();
        let s = Duration::from_millis(100);
        let mut n = Notices::default();
        n.push(Notice::Volume, t);
        n.push(Notice::Volume, t + s * 10);
        assert!(!n.poll(t + s * 20));
        assert!(n.poll(t + s * 25));
        assert!(!n.visible());

        n.push(device("Buds", true), t);
        n.push(Notice::LowBattery { percent: 20 }, t);
        assert_eq!(n.current(), Some(&Notice::LowBattery { percent: 20 }));
        n.push(Notice::Volume, t);
        assert_eq!(n.current(), Some(&Notice::Volume), "volume answers the user at once");
        assert!(n.poll(t + s * 15));
        assert_eq!(n.current(), Some(&Notice::LowBattery { percent: 20 }), "interrupted card comes back");
        assert!(n.poll(t + s * 45));
        assert_eq!(n.current(), Some(&device("Buds", true)));
        assert!(n.poll(t + s * 75));
        assert!(!n.visible(), "volume was not queued");
    }

    #[test]
    fn the_same_card_replaces_itself_and_clear_drops_all() {
        let t = Instant::now();
        let mut n = Notices::default();
        n.push(device("Buds", true), t);
        n.push(device("Mouse", true), t);
        n.push(device("Buds", false), t);
        assert_eq!(n.current(), Some(&device("Buds", false)));
        assert!(n.poll(t + Duration::from_secs(3)));
        assert_eq!(n.current(), Some(&device("Mouse", true)));
        assert!(n.poll(t + Duration::from_secs(6)));
        assert!(!n.visible(), "replaced Buds card does not come back");
        n.push(device("Buds", true), t);
        n.push(Notice::LowBattery { percent: 10 }, t);
        n.clear();
        assert!(!n.visible() && !n.poll(t + Duration::from_secs(60)));
    }

    #[test]
    fn dismissing_volume_shows_what_waited() {
        let t = Instant::now();
        let mut n = Notices::default();
        n.push(device("Mouse", true), t);
        n.push(Notice::Volume, t);
        n.dismiss(&Notice::Brightness, t);
        assert_eq!(n.current(), Some(&Notice::Volume), "another gauge stays");
        n.dismiss(&Notice::Volume, t);
        assert_eq!(n.current(), Some(&device("Mouse", true)));
        n.dismiss(&Notice::Volume, t);
        assert_eq!(n.current(), Some(&device("Mouse", true)));
    }

    #[test]
    fn gauges_replace_each_other_and_never_queue() {
        let t = Instant::now();
        let s = Duration::from_millis(100);
        let mut n = Notices::default();
        n.push(Notice::LowBattery { percent: 10 }, t);
        n.push(Notice::Volume, t);
        n.push(Notice::Brightness, t + s);
        assert_eq!(n.current(), Some(&Notice::Brightness));
        assert_eq!(n.deadline(), Some(t + s * 16));
        assert!(n.poll(t + s * 16));
        assert_eq!(n.current(), Some(&Notice::LowBattery { percent: 10 }), "volume was not queued");
        n.push(Notice::Brightness, t + s * 20);
        n.push(device("Buds", true), t + s * 21);
        assert_eq!(n.current(), Some(&Notice::Brightness), "a card waits behind a gauge");
    }

    #[test]
    fn lock_card_answers_at_once_and_is_not_queued() {
        let t = Instant::now();
        let caps = |on| Notice::Lock { key: LockKey::Caps, on };
        let mut n = Notices::default();
        n.push(Notice::LowBattery { percent: 10 }, t);
        n.push(caps(true), t);
        assert_eq!(n.current(), Some(&caps(true)), "a key press does not wait");
        assert_eq!(n.deadline(), Some(t + Duration::from_millis(1500)));
        n.push(caps(false), t);
        assert_eq!(n.current(), Some(&caps(false)), "the newer state replaces the older");
        n.push(Notice::Volume, t);
        assert!(n.poll(t + Duration::from_millis(1500)));
        assert_eq!(n.current(), Some(&Notice::LowBattery { percent: 10 }), "the lock card was not queued");
    }

    #[test]
    fn a_wait_on_the_user_goes_first_and_replaces_its_sessions_last_turn() {
        let t = Instant::now();
        let agent = |turn, name: &str| Notice::Agent { turn, name: name.into() };
        let mut n = Notices::default();
        n.push(agent(Turn::Done, "notchee"), t);
        n.push(agent(Turn::Done, "site"), t);
        n.push(agent(Turn::Asks, "notchee"), t);
        assert_eq!(n.current(), Some(&agent(Turn::Asks, "notchee")));
        n.push(agent(Turn::Done, "site"), t);
        assert_eq!(n.current(), Some(&agent(Turn::Asks, "notchee")), "a question isn't cut short by a turn's end");
        assert!(n.poll(t + Duration::from_secs(3)));
        assert_eq!(n.current(), Some(&agent(Turn::Done, "site")));
        assert!(n.poll(t + Duration::from_secs(6)));
        assert!(!n.visible(), "the session's earlier turn was replaced by its question");
    }

    #[test]
    fn holding_a_lock_key_counts_once() {
        let mut p = LockPress::default();
        assert!(p.key(LockKey::Caps, false));
        assert!(!p.key(LockKey::Caps, false), "repeat");
        assert!(p.key(LockKey::Num, false), "keys are apart");
        assert!(!p.key(LockKey::Caps, true));
        assert!(p.key(LockKey::Caps, false));
    }

    #[test]
    fn flapping_inside_the_delay_is_dropped() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut s = Settle::new(ms(2000));
        s.set(false, t);
        assert_eq!(s.deadline(), None, "first value is the baseline");
        s.set(true, t + ms(100));
        s.set(false, t + ms(400));
        s.set(true, t + ms(900));
        assert_eq!(s.poll(t + ms(2800)), None);
        assert_eq!(s.deadline(), Some(t + ms(2900)), "a new value restarts the wait");
        s.set(true, t + ms(1500));
        assert_eq!(s.poll(t + ms(2900)), Some(true));
        s.set(false, t + ms(3000));
        s.set(true, t + ms(3500));
        assert_eq!(s.deadline(), None);
        assert_eq!(s.poll(t + ms(9000)), None);
    }

    #[test]
    fn plugging_in_and_crossing_low_marks_open_cards() {
        let p = |plugged, percent| Power { plugged: Some(plugged), percent: Some(percent) };
        assert_eq!(Power::default().change(p(true, 80)), None, "startup");
        assert_eq!(p(false, 80).change(p(true, 80)), Some(Notice::Charging { percent: 80 }));
        assert_eq!(p(true, 80).change(p(false, 80)), None);
        assert_eq!(p(false, 21).change(p(false, 20)), Some(Notice::LowBattery { percent: 20 }));
        assert_eq!(p(false, 20).change(p(false, 19)), None);
        assert_eq!(p(false, 11).change(p(false, 10)), Some(Notice::LowBattery { percent: 10 }));
        assert_eq!(p(true, 21).change(p(true, 20)), None, "charging");
    }
}
