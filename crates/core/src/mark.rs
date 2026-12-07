//! the Notchee mark as the tray draws it: the screen's top edge dipping into the notch. locking flattens the dip.

use std::f32::consts::{FRAC_PI_2, PI};

/// the mark is laid out on a square of this many units.
pub const SIZE: f32 = 24.0;
/// stroke width in units.
pub const STROKE: f32 = 2.2;
/// the stroke never gets thinner than this many pixels, so it holds at 16.
pub const MIN_STROKE_PX: f32 = 1.5;
/// how long the dip takes to flatten or come back.
pub const MORPH_MS: f32 = 220.0;

const LEFT: f32 = 2.5;
const RIGHT: f32 = 21.5;
const WALL_LEFT: f32 = 8.5;
const WALL_RIGHT: f32 = 15.5;
const DEPTH: f32 = 6.5;
const RADIUS: f32 = 2.5;
const FILLET: f32 = 0.9;
const CURVE_STEPS: usize = 8;

/// the stroke's centre line in units; `dip` is 1 for the open notch and 0 for a flat line, which sits at the
/// vertical centre like the open mark does.
pub fn line(dip: f32) -> Vec<(f32, f32)> {
    let d = ease(dip.clamp(0.0, 1.0));
    let depth = DEPTH * d;
    let top = (SIZE - depth) * 0.5;
    let bottom = top + depth;
    let (r, f) = (RADIUS.min(depth * 0.5), FILLET * d);
    let mut p = vec![(LEFT, top)];
    quad(&mut p, (WALL_LEFT - f, top), (WALL_LEFT, top), (WALL_LEFT, top + f));
    arc(&mut p, (WALL_LEFT + r, bottom - r), r, PI, FRAC_PI_2);
    arc(&mut p, (WALL_RIGHT - r, bottom - r), r, FRAC_PI_2, 0.0);
    quad(&mut p, (WALL_RIGHT, top + f), (WALL_RIGHT, top), (WALL_RIGHT + f, top));
    p.push((RIGHT, top));
    p
}

/// whether the point lies under a round-capped stroke along `line`; all in units.
pub fn covers(line: &[(f32, f32)], stroke: f32, x: f32, y: f32) -> bool {
    let reach = (stroke * 0.5).powi(2);
    line.windows(2).any(|s| distance_sq(s[0], s[1], (x, y)) <= reach)
}

/// moves `dip` toward the lock state by the time that passed; turning back mid-way continues from where it is.
pub fn step(dip: f32, locked: bool, elapsed_ms: f32) -> f32 {
    let (target, delta) = (if locked { 0.0 } else { 1.0 }, elapsed_ms.max(0.0) / MORPH_MS);
    if dip < target { (dip + delta).min(target) } else { (dip - delta).max(target) }
}

pub fn settled(dip: f32, locked: bool) -> bool {
    dip == if locked { 0.0 } else { 1.0 }
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn quad(p: &mut Vec<(f32, f32)>, a: (f32, f32), c: (f32, f32), b: (f32, f32)) {
    for i in 0..=CURVE_STEPS {
        let t = i as f32 / CURVE_STEPS as f32;
        let u = 1.0 - t;
        p.push((u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0, u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1));
    }
}

fn arc(p: &mut Vec<(f32, f32)>, centre: (f32, f32), r: f32, from: f32, to: f32) {
    for i in 0..=CURVE_STEPS {
        let a = from + (to - from) * i as f32 / CURVE_STEPS as f32;
        p.push((centre.0 + r * a.cos(), centre.1 + r * a.sin()));
    }
}

fn distance_sq(a: (f32, f32), b: (f32, f32), q: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((q.0 - a.0) * dx + (q.1 - a.1) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a.0 + t * dx - q.0, a.1 + t * dy - q.1);
    x * x + y * y
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(line: &[(f32, f32)]) -> (f32, f32) {
        line.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)))
    }

    #[test]
    fn locked_mark_is_one_flat_line_at_the_centre() {
        let (lo, hi) = span(&line(0.0));
        assert!((lo - SIZE * 0.5).abs() < 1e-4 && (hi - SIZE * 0.5).abs() < 1e-4);
    }

    #[test]
    fn open_mark_dips_by_the_notch_and_stays_centred() {
        let (lo, hi) = span(&line(1.0));
        assert!((hi - lo - DEPTH).abs() < 1e-3);
        assert!(((lo + hi) * 0.5 - SIZE * 0.5).abs() < 1e-3);
    }

    #[test]
    fn stroke_stays_inside_the_square() {
        for dip in [0.0, 0.3, 1.0] {
            for &(x, y) in &line(dip) {
                let half = STROKE * 0.5;
                assert!(x - half >= 0.0 && x + half <= SIZE && y - half >= 0.0 && y + half <= SIZE);
            }
        }
    }

    #[test]
    fn mark_is_symmetric() {
        let l = line(1.0);
        for (a, b) in l.iter().zip(l.iter().rev()) {
            assert!((a.0 + b.0 - SIZE).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3);
        }
    }

    #[test]
    fn covers_the_notch_floor_but_not_the_notch_inside() {
        let l = line(1.0);
        let (_, bottom) = span(&l);
        assert!(covers(&l, STROKE, 12.0, bottom));
        assert!(!covers(&l, STROKE, 12.0, bottom - DEPTH * 0.5));
        assert!(covers(&line(0.0), STROKE, 12.0, SIZE * 0.5));
    }

    #[test]
    fn step_reaches_the_target_in_one_morph_and_turns_back_without_a_jump() {
        let half = step(1.0, true, MORPH_MS * 0.5);
        assert!((half - 0.5).abs() < 1e-6);
        assert_eq!(step(half, false, MORPH_MS * 0.1), 0.6);
        assert!(settled(step(1.0, true, MORPH_MS), true));
        assert!(settled(step(0.0, false, MORPH_MS * 2.0), false));
    }
}
