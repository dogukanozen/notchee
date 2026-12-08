//! SwiftUI-style spring; velocity carries over when the target changes mid-flight.

use std::time::{Duration, Instant};

const MAX_SUBSTEP: f32 = 1.0 / 1000.0;
const MAX_FRAME_DT: f32 = 1.0 / 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringParams {
    /// oscillation period in seconds.
    pub response: f32,
    /// 1.0 settles fastest without bounce; below 1.0 bounces.
    pub damping_fraction: f32,
}

impl SpringParams {
    pub const fn new(response: f32, damping_fraction: f32) -> Self {
        Self { response, damping_fraction }
    }

    fn stiffness(&self) -> f32 {
        let w = std::f32::consts::TAU / self.response;
        w * w
    }

    fn damping(&self) -> f32 {
        4.0 * std::f32::consts::PI * self.damping_fraction / self.response
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    params: SpringParams,
    epsilon: f32,
}

impl Spring {
    pub fn new(value: f32, params: SpringParams, epsilon: f32) -> Self {
        Self { value, velocity: 0.0, target: value, params, epsilon }
    }

    pub fn animate_to(&mut self, target: f32, params: SpringParams) {
        self.target = target;
        self.params = params;
    }

    pub fn params(&self) -> SpringParams {
        self.params
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < self.epsilon && self.velocity.abs() < self.epsilon * 10.0
    }

    pub fn step(&mut self, dt: f32) {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }
        let dt = dt.clamp(0.0, MAX_FRAME_DT);
        let n = (dt / MAX_SUBSTEP).ceil().max(1.0);
        let h = dt / n;
        let k = self.params.stiffness();
        let c = self.params.damping();
        for _ in 0..n as u32 {
            let a = -k * (self.value - self.target) - c * self.velocity;
            self.velocity += a * h;
            self.value += self.velocity * h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    /// moves `seconds` forward in `SAMPLE_STEP` slices, stopping once settled.
    pub fn advance(&mut self, seconds: f32) {
        let mut left = seconds;
        while left > 0.0 && !self.is_settled() {
            let dt = left.min(SAMPLE_STEP);
            self.step(dt);
            left -= dt;
        }
    }

    /// the remaining path sampled every `SAMPLE_STEP`, starting with the current value.
    pub fn trajectory(&self) -> Vec<f32> {
        let mut sim = *self;
        let mut samples = vec![sim.value];
        while !sim.is_settled() {
            sim.step(SAMPLE_STEP);
            samples.push(sim.value);
        }
        samples
    }
}

/// interval of the keyframes a platform plays for a spring.
pub const SAMPLE_STEP: f32 = 1.0 / 120.0;

/// how long a path of `samples` keyframes plays; a single sample still lasts one step.
pub fn path_duration(samples: usize) -> Duration {
    Duration::from_secs_f32((samples.max(2) - 1) as f32 * SAMPLE_STEP)
}

/// a straight path from `from` to `to` over `duration`, sampled every `SAMPLE_STEP`, both ends included.
pub fn ramp(from: f32, to: f32, duration: Duration) -> Vec<f32> {
    let frames = ((duration.as_secs_f32() / SAMPLE_STEP) as usize).max(1);
    (0..=frames).map(|k| from + (to - from) * k as f32 / frames as f32).collect()
}

/// a spring whose animation plays elsewhere, e.g. in the compositor; it is brought up to date only when touched.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub spring: Spring,
    at: Instant,
}

impl Motion {
    pub fn new(spring: Spring) -> Self {
        Self { spring, at: Instant::now() }
    }

    /// advances to `now` and returns the spring as it is at that moment.
    pub fn catch_up(&mut self, now: Instant) -> &mut Spring {
        self.spring.advance(now.saturating_duration_since(self.at).as_secs_f32());
        self.at = now;
        &mut self.spring
    }

    /// retargets from where the spring is now and returns the path to play.
    pub fn steer(&mut self, target: f32, params: SpringParams, now: Instant) -> Vec<f32> {
        self.catch_up(now).animate_to(target, params);
        self.spring.trajectory()
    }

    /// pushes the spring with `velocity` and returns the path to play.
    pub fn kick(&mut self, velocity: f32, now: Instant) -> Vec<f32> {
        self.catch_up(now).velocity = velocity;
        self.spring.trajectory()
    }

    /// puts the spring at rest on `value`, for a change that is shown without animating.
    pub fn jump(&mut self, value: f32, now: Instant) {
        self.spring = Spring::new(value, self.spring.params, self.spring.epsilon);
        self.at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Spring, seconds: f32) -> (f32, u32) {
        let mut peak = s.value;
        let mut frames = 0;
        let mut t = 0.0;
        while t < seconds && !s.is_settled() {
            s.step(1.0 / 120.0);
            peak = peak.max(s.value);
            frames += 1;
            t += 1.0 / 120.0;
        }
        (peak, frames)
    }

    #[test]
    fn settles_on_target() {
        let mut s = Spring::new(0.0, SpringParams::new(0.4, 0.8), 0.01);
        s.animate_to(100.0, SpringParams::new(0.4, 0.8));
        let (_, frames) = run(&mut s, 5.0);
        assert!(s.is_settled());
        assert_eq!(s.value, 100.0);
        assert!(frames < 240, "must not take longer than 1 second: {frames} frames");
    }

    #[test]
    fn underdamped_overshoots_critically_damped_does_not() {
        let mut bouncy = Spring::new(0.0, SpringParams::new(0.4, 0.6), 0.01);
        bouncy.animate_to(100.0, SpringParams::new(0.4, 0.6));
        assert!(run(&mut bouncy, 5.0).0 > 100.5);

        let mut crit = Spring::new(0.0, SpringParams::new(0.4, 1.0), 0.01);
        crit.animate_to(100.0, SpringParams::new(0.4, 1.0));
        assert!(run(&mut crit, 5.0).0 <= 100.0 + 1e-3);
    }

    #[test]
    fn retarget_keeps_velocity() {
        let p = SpringParams::new(0.4, 0.8);
        let mut s = Spring::new(0.0, p, 0.01);
        s.animate_to(100.0, p);
        for _ in 0..10 {
            s.step(1.0 / 120.0);
        }
        let (v, x) = (s.velocity, s.value);
        s.animate_to(0.0, p);
        assert_eq!((s.velocity, s.value), (v, x));
        s.step(1.0 / 120.0);
        assert!(s.value > x, "reversing must not zero the velocity at once");
    }

    #[test]
    fn motion_continues_from_where_the_played_path_is() {
        let p = SpringParams::new(0.3, 1.0);
        let t0 = Instant::now();
        let mut m = Motion::new(Spring::new(0.0, p, 0.001));
        m.jump(0.0, t0);
        let path = m.steer(1.0, p, t0);
        assert_eq!(path[0], 0.0);
        assert_eq!(*path.last().unwrap(), 1.0);
        let later = m.steer(0.0, p, t0 + Duration::from_secs_f32(SAMPLE_STEP * 10.0));
        assert!((later[0] - path[10]).abs() < 1e-4, "{} vs {}", later[0], path[10]);
        assert!(m.spring.velocity > 0.0, "reversing keeps the velocity");
    }

    #[test]
    fn ramp_runs_end_to_end_in_even_steps() {
        let r = ramp(1.0, 0.0, Duration::from_millis(120));
        assert_eq!(r.len(), 15, "0.12 s is 14 whole steps plus the start");
        assert_eq!((r[0], *r.last().unwrap()), (1.0, 0.0));
        let gaps: Vec<f32> = r.windows(2).map(|w| w[0] - w[1]).collect();
        assert!(gaps.iter().all(|g| (g - gaps[0]).abs() < 1e-6));
    }

    #[test]
    fn ramp_shorter_than_a_step_still_moves() {
        assert_eq!(ramp(0.0, 1.0, Duration::ZERO), vec![0.0, 1.0]);
    }

    #[test]
    fn path_duration_counts_gaps_not_samples() {
        assert_eq!(path_duration(0), path_duration(2));
        assert_eq!(path_duration(1), path_duration(2));
        assert!((path_duration(121).as_secs_f32() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn huge_dt_is_stable() {
        let p = SpringParams::new(0.3, 0.7);
        let mut s = Spring::new(0.0, p, 0.01);
        s.animate_to(100.0, p);
        s.step(2.0);
        assert!(s.value.is_finite() && s.value.abs() < 1000.0);
    }
}
