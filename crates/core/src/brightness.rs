//! the notification doesn't say who changed it, so our own writes are told apart by timing.
use std::time::{Duration, Instant};

pub fn level(percent: u8) -> f32 {
    f32::from(percent.min(100)) / 100.0
}

pub fn percent(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u8
}

const ECHO: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Echo {
    until: Option<Instant>,
}

impl Echo {
    pub fn wrote(&mut self, now: Instant) {
        self.until = Some(now + ECHO);
    }

    pub fn external(&self, now: Instant) -> bool {
        self.until.is_none_or(|until| now >= until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_and_percent_round_trip() {
        assert_eq!(level(44), 0.44);
        assert_eq!(level(250), 1.0);
        assert_eq!(percent(0.444), 44);
        assert_eq!(percent(-1.0), 0);
        assert_eq!(percent(level(73)), 73);
    }

    #[test]
    fn notifications_right_after_our_write_are_ours() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut e = Echo::default();
        assert!(e.external(t), "nothing written yet");
        e.wrote(t);
        assert!(!e.external(t + ms(200)));
        e.wrote(t + ms(500));
        assert!(!e.external(t + ms(1400)), "each write restarts the window");
        assert!(e.external(t + ms(1500)));
    }
}
