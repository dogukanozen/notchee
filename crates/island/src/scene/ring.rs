//! rings drawn as compositor shapes: the timer's in the closed pill and on its page, and the AI tools' in the pill.
//! The compositor runs a timer's down, so a running timer costs nothing per second.

use notchee_core::content::Part;
use notchee_core::tools::TimerRing;

use super::*;

/// what an arc was last given; a running arc keeps its deadline, a still one its share.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shown {
    Off,
    Running(Instant),
    Still(f32),
}

/// a circle trimmed to the share left; only a start, pause, reset, end or switch reaches the compositor.
pub(super) struct Arc {
    geometry: CompositionEllipseGeometry,
    shown: Shown,
    /// shortens in steps this long (DIPs) instead of every frame; DWM redraws the shape on every change.
    step: Option<f32>,
    radius: f32,
}

impl Arc {
    /// a round-capped stroke starting at the top, like the painted rings.
    pub(super) fn build(
        compositor: &Compositor,
        center: Vector2,
        radius: f32,
        stroke: f32,
        color: Color,
        step: Option<f32>,
    ) -> Result<(Self, CompositionSpriteShape)> {
        let geometry = compositor.CreateEllipseGeometry()?;
        geometry.SetCenter(center)?;
        geometry.SetRadius(Vector2 { X: radius, Y: radius })?;
        geometry.SetTrimEnd(0.0)?;
        let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
        shape.SetStrokeBrush(&compositor.CreateColorBrushWithColor(crate::scene::theme::composition(color))?)?;
        shape.SetStrokeThickness(stroke)?;
        shape.SetStrokeStartCap(CompositionStrokeCap::Round)?;
        shape.SetStrokeEndCap(CompositionStrokeCap::Round)?;
        // the ellipse's path starts at three o'clock.
        shape.SetCenterPoint(center)?;
        shape.SetRotationAngleInDegrees(-90.0)?;
        Ok((Self { geometry, shown: Shown::Off, step, radius }, shape))
    }

    pub(super) fn off(&self) -> bool {
        self.shown == Shown::Off
    }

    /// `None` empties the arc; false when nothing changed.
    pub(super) fn show(&mut self, compositor: &Compositor, ring: Option<TimerRing>, now: Instant) -> Result<bool> {
        let shown = match ring {
            None => Shown::Off,
            Some(TimerRing { empties_in: Some(left), .. }) if !left.is_zero() => Shown::Running(now + left),
            Some(TimerRing { share, .. }) => Shown::Still(share),
        };
        if shown == self.shown {
            return Ok(false);
        }
        self.shown = shown;
        let share = ring.map_or(0.0, |r| r.share.clamp(0.0, 1.0));
        self.geometry.StopAnimation(h!("TrimEnd"))?;
        self.geometry.SetTrimEnd(share)?;
        if let Shown::Running(end) = shown {
            let ease: CompositionEasingFunction = match self.step {
                Some(step) => {
                    let steps = (share * std::f32::consts::TAU * self.radius / step).ceil().max(1.0);
                    compositor.CreateStepEasingFunctionWithStepCount(steps as i32)?.cast()?
                }
                None => compositor.CreateLinearEasingFunction()?.cast()?,
            };
            let a = compositor.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrameWithEasingFunction(0.0, share, &ease)?;
            a.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease)?;
            a.SetDuration(TimeSpan::from(end - now))?;
            self.geometry.StartAnimation(h!("TrimEnd"), &a)?;
        }
        Ok(true)
    }
}

impl Scene {
    /// the pill's timer ring, called whenever the tools change; it shows while the timer runs or is paused.
    pub(super) fn sync_ring(&mut self) {
        let now = Instant::now();
        let ring = crate::features::tools::state().timer.ring(now).filter(|_| self.pill.settings.shows(Part::Timer));
        match self.pill.timer.show(&self.compositor, ring, now) {
            Ok(false) => return,
            Ok(true) => {}
            Err(e) => notchee_win::report!("[Render] timer ring failed: {e}"),
        }
        self.replan(now);
    }

    /// the page's ring runs down only while the page is in view; hidden, it holds still so DWM has nothing to
    /// animate.
    pub(super) fn sync_page_ring(&mut self, in_view: bool) {
        let now = Instant::now();
        let state = crate::features::tools::state();
        let ring = (state.entry.is_none() && !state.timer.finished()).then(|| {
            let ring = state.timer.arc(now);
            if in_view { ring } else { TimerRing { empties_in: None, ..ring } }
        });
        if let Err(e) = self.tools.timer_arc.show(&self.compositor, ring, now) {
            notchee_win::report!("[Render] timer page ring failed: {e}");
        }
    }
}
