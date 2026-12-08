//! turning deadlines into the whole-millisecond delays that platform timers take.

use std::time::{Duration, Instant};

/// rounds up so a timer never fires before its deadline, and is at least 1 because 0 would not fire at all.
pub fn timer_ms(delay: Duration) -> u32 {
    let ms = delay.as_nanos().div_ceil(1_000_000);
    ms.clamp(1, u32::MAX as u128) as u32
}

/// the delay until `deadline`; one already past fires as soon as possible.
pub fn ms_until(deadline: Instant, now: Instant) -> u32 {
    timer_ms(deadline.saturating_duration_since(now))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_up_to_whole_milliseconds() {
        assert_eq!(timer_ms(Duration::from_millis(5)), 5);
        assert_eq!(timer_ms(Duration::from_micros(5_001)), 6);
        assert_eq!(timer_ms(Duration::from_nanos(1)), 1);
    }

    #[test]
    fn never_zero_and_never_wraps() {
        assert_eq!(timer_ms(Duration::ZERO), 1);
        assert_eq!(timer_ms(Duration::from_secs(u64::MAX)), u32::MAX);
        // just past u32::MAX milliseconds must not wrap to a short delay.
        assert_eq!(timer_ms(Duration::from_millis(u32::MAX as u64 + 5)), u32::MAX);
    }

    #[test]
    fn past_deadlines_fire_soon() {
        let now = Instant::now();
        assert_eq!(ms_until(now, now + Duration::from_secs(3)), 1);
        assert_eq!(ms_until(now + Duration::from_millis(250), now), 250);
    }
}
