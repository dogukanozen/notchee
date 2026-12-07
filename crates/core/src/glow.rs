//! the light along the screen's top edge that some cards bring: which cards, and the curves the compositor plays.

use std::time::{Duration, Instant};

use crate::agent::Turn;
use crate::notice::Notice;
use crate::settings::GlowStyle;
use crate::spring::SAMPLE_STEP;
use crate::theme::Color;
use crate::usage::Tool;

/// how a card asks for the light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// the card's name in `[notices] glow`.
    pub id: &'static str,
    /// a card that waits on the user pulses twice.
    pub twice: bool,
    pub color: Color,
}

impl Call {
    pub const IDS: [&str; 2] = ["claude_done", "claude_asks"];

    pub fn of(n: &Notice) -> Option<Self> {
        match n {
            Notice::Agent { turn, .. } => Some(Self {
                id: if *turn == Turn::Done { Self::IDS[0] } else { Self::IDS[1] },
                twice: *turn == Turn::Asks,
                color: Tool::Claude.color(),
            }),
            _ => None,
        }
    }
}

/// which way the light grows while it comes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spread {
    None,
    /// out from the middle to both edges.
    Width,
    /// down from the top edge.
    Height,
}

/// the light's height below the top edge, in DIP.
pub fn height(style: GlowStyle) -> f32 {
    match style {
        GlowStyle::Line => 22.0,
        GlowStyle::Curtain => 44.0,
        GlowStyle::Centered => 72.0,
    }
}

pub fn spread(style: GlowStyle) -> Spread {
    match style {
        GlowStyle::Line => Spread::Width,
        GlowStyle::Curtain => Spread::None,
        GlowStyle::Centered => Spread::Height,
    }
}

/// a point the curve passes through: seconds from the start, value.
type Knot = (f32, f32);

const RISE: f32 = 0.26;
const ONCE: [Knot; 3] = [(RISE, 1.0), (1.17, 1.0), (2.6, 0.0)];
const TWICE: [Knot; 5] = [(RISE, 1.0), (0.87, 0.2), (1.28, 1.0), (2.03, 1.0), (2.9, 0.0)];

/// the scale a spreading light starts from, and how long it takes to reach full size.
fn grow(style: GlowStyle) -> (f32, f32) {
    match spread(style) {
        Spread::Width => (0.0, 0.57),
        Spread::Height => (0.4, 0.31),
        Spread::None => (1.0, 0.0),
    }
}

/// the paths to play, sampled every `SAMPLE_STEP`; `spread` is the scale along `spread(style)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Curves {
    pub opacity: Vec<f32>,
    pub spread: Vec<f32>,
}

impl Curves {
    /// from the light as it is now; `still` (Windows' animations are off) fades once without moving.
    pub fn new(style: GlowStyle, twice: bool, still: bool, from: (f32, f32)) -> Self {
        let knots: &[Knot] = if twice && !still { &TWICE } else { &ONCE };
        let opacity = sample(from.0, knots, smooth);
        let (base, took) = grow(style);
        let spread = if still || took == 0.0 {
            vec![1.0]
        } else {
            sample(if from.0 > 0.0 { from.1 } else { base }, &[(took, 1.0)], ease_out)
        };
        Self { opacity, spread }
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f32((self.opacity.len() - 1) as f32 * SAMPLE_STEP)
    }

    fn at(samples: &[f32], since: Duration) -> f32 {
        let i = (since.as_secs_f32() / SAMPLE_STEP).round() as usize;
        samples.get(i).or(samples.last()).copied().unwrap_or(0.0)
    }
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn sample(from: f32, knots: &[Knot], ease: fn(f32) -> f32) -> Vec<f32> {
    let end = knots.last().map_or(0.0, |k| k.0);
    let n = (end / SAMPLE_STEP).ceil() as usize;
    (0..=n)
        .map(|i| {
            let t = (i as f32 * SAMPLE_STEP).min(end);
            let mut prev = (0.0, from);
            for &k in knots {
                if t <= k.0 {
                    let span = k.0 - prev.0;
                    let f = if span > 0.0 { ease((t - prev.0) / span) } else { 1.0 };
                    return prev.1 + (k.1 - prev.1) * f;
                }
                prev = k;
            }
            prev.1
        })
        .collect()
}

/// the light playing now, so a new card carries on from where it is instead of starting dark.
#[derive(Default)]
pub struct Glow {
    playing: Option<(Instant, Curves)>,
}

impl Glow {
    pub fn fire(&mut self, style: GlowStyle, twice: bool, still: bool, now: Instant) -> &Curves {
        let from = self.at(now);
        let (_, curves) = self.playing.insert((now, Curves::new(style, twice, still, from)));
        curves
    }

    /// opacity and spread at `now`; dark once it played out.
    pub fn at(&self, now: Instant) -> (f32, f32) {
        match &self.playing {
            Some((start, c)) => {
                let since = now.saturating_duration_since(*start);
                (Curves::at(&c.opacity, since), Curves::at(&c.spread, since))
            }
            None => (0.0, 0.0),
        }
    }

    pub fn end(&self) -> Option<Instant> {
        self.playing.as_ref().map(|(start, c)| *start + c.duration())
    }

    pub fn stop(&mut self) {
        self.playing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::NoticeSettings;

    fn agent(turn: Turn) -> Notice {
        Notice::Agent { turn, name: "notchee".into() }
    }

    #[test]
    fn only_picked_claude_cards_glow() {
        let mut s = NoticeSettings::default();
        assert_eq!(s.glows(&agent(Turn::Done)).map(|c| (c.id, c.twice)), Some(("claude_done", false)));
        assert_eq!(s.glows(&agent(Turn::Asks)).map(|c| (c.id, c.twice)), Some(("claude_asks", true)));
        assert_eq!(s.glows(&Notice::LowBattery { percent: 9 }), None);
        s.glow = vec!["claude_asks".into()];
        assert_eq!(s.glows(&agent(Turn::Done)), None);
        s.glow.clear();
        assert_eq!(s.glows(&agent(Turn::Asks)), None);
        assert_eq!(Call::of(&agent(Turn::Done)).unwrap().color, Tool::Claude.color());
    }

    #[test]
    fn once_rises_holds_and_fades() {
        let c = Curves::new(GlowStyle::Curtain, false, false, (0.0, 0.0));
        let at = |s: f32| c.opacity[(s / SAMPLE_STEP).round() as usize];
        assert_eq!(c.opacity[0], 0.0);
        assert!((at(RISE) - 1.0).abs() < 1e-3 && (at(1.0) - 1.0).abs() < 1e-3);
        assert_eq!(*c.opacity.last().unwrap(), 0.0);
        assert!((c.duration().as_secs_f32() - 2.6).abs() < 0.02);
        assert_eq!(c.spread, vec![1.0], "the curtain doesn't spread");
        assert!(c.opacity.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1), "no jumps");
    }

    #[test]
    fn twice_dips_between_pulses_unless_animations_are_off() {
        let c = Curves::new(GlowStyle::Line, true, false, (0.0, 0.0));
        let at = |s: f32| c.opacity[(s / SAMPLE_STEP).round() as usize];
        assert!(at(0.87) < 0.25 && at(1.5) > 0.99);
        assert!((c.duration().as_secs_f32() - 2.9).abs() < 0.02);
        let still = Curves::new(GlowStyle::Line, true, true, (0.0, 0.0));
        assert_eq!(still.opacity, Curves::new(GlowStyle::Line, false, false, (0.0, 0.0)).opacity);
        assert_eq!(still.spread, vec![1.0], "nothing moves with animations off");
    }

    #[test]
    fn line_runs_out_and_centered_drops_down() {
        let line = Curves::new(GlowStyle::Line, false, false, (0.0, 0.0));
        assert_eq!(line.spread[0], 0.0);
        assert!((line.spread.last().unwrap() - 1.0).abs() < 1e-6);
        assert!(line.spread.windows(2).all(|w| w[1] >= w[0]));
        let centered = Curves::new(GlowStyle::Centered, false, false, (0.0, 0.0));
        assert_eq!(centered.spread[0], 0.4);
        assert_eq!(spread(GlowStyle::Centered), Spread::Height);
        assert!(height(GlowStyle::Line) < height(GlowStyle::Curtain));
    }

    #[test]
    fn a_new_card_carries_on_from_the_light_as_it_is() {
        let mut g = Glow::default();
        let t0 = Instant::now();
        assert_eq!(g.at(t0), (0.0, 0.0));
        g.fire(GlowStyle::Line, false, false, t0);
        let mid = t0 + Duration::from_millis(300);
        let (o, s) = g.at(mid);
        assert!(o > 0.9 && s > 0.3 && s < 1.0);
        let c = g.fire(GlowStyle::Line, true, false, mid).clone();
        assert!((c.opacity[0] - o).abs() < 1e-6 && (c.spread[0] - s).abs() < 1e-6, "no jump");
        assert_eq!(g.end(), Some(mid + c.duration()));
        let after = mid + c.duration() + Duration::from_secs(1);
        assert_eq!(g.at(after).0, 0.0);
        g.stop();
        assert_eq!(g.end(), None);
    }
}
