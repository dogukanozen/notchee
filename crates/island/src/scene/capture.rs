//! the dots inside the closed island while an app uses the microphone (orange) or camera (green); with both in use
//! the two stand side by side.

use notchee_core::capture::Dot;
use notchee_core::content::{MIC_DOT, Part};
use notchee_core::settings::PillSettings;

use super::*;

const MIC: Color = Color::rgb(0xFF, 0x9F, 0x0A);
const CAMERA: Color = Color::rgb(0x30, 0xD1, 0x58);
const FADE: Duration = Duration::from_millis(180);
/// how far each dot moves off the slot's middle when both show; they spill into the pill's space, so it keeps its width.
const PAIR: f32 = MIC_DOT * 0.5 + 2.0;

pub(super) struct CapturePart {
    pub(super) dot: Dot,
}

impl CapturePart {
    /// one dot per colour, each faded by its property; both fade out while a HUD or card shows and as the island opens.
    /// It sits in the middle of the line and the locked line, and where the pill's plan puts it while the pill shows
    /// (beside the bars while the song name shows); left out of the pill, it never shows.
    pub(super) fn build(kit: &Kit, stage: &VisualCollection, pill: &PillSettings) -> Result<Self> {
        if !pill.shows(Part::Mic) {
            return Ok(Self { dot: Dot::Off });
        }
        let (m, cw, ch, compositor) = (kit.m, kit.cw, kit.ch, kit.compositor);
        let (lh, alpha, radius) = (m.live.1, &kit.alpha, MIC_DOT * 0.5);
        let mid = cw * 0.5;
        let x = format!("{mid} + p.Live * ({} + {radius} - {mid})", super::pill::part_x(kit, pill, Part::Mic));
        let fade = format!("(1 - p.HudOn) * (1 - {alpha})");
        for (prop, color, side) in [("Mic", MIC, -PAIR), ("Cam", CAMERA, PAIR)] {
            let g = compositor.CreateEllipseGeometry()?;
            g.SetRadius(Vector2 { X: radius, Y: radius })?;
            let center = format!("Vector2({x} + p.CapturePair * {side}, Min(p.Height, {lh}) * 0.5)");
            kit.bind(&g.cast()?, "Center", &center)?;
            let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
            shape.SetFillBrush(&compositor.CreateColorBrushWithColor(crate::scene::theme::composition(color))?)?;
            let v = compositor.CreateShapeVisual()?;
            v.SetSize(Vector2 { X: cw, Y: ch })?;
            v.Shapes()?.Append(&shape)?;
            kit.bind(&v.cast()?, "Opacity", &format!("p.{prop} * {fade}"))?;
            stage.InsertAtTop(&v)?;
        }
        Ok(Self { dot: Dot::Off })
    }
}

impl Scene {
    pub fn capture_dot(&mut self, dot: Dot) {
        if dot == self.capture.dot {
            return;
        }
        self.capture.dot = dot;
        self.replan(Instant::now());
        let both = dot == Dot::Both;
        for (prop, on) in [("Mic", both || dot == Dot::Mic), ("Cam", both || dot == Dot::Camera), ("CapturePair", both)]
        {
            let r = self.compositor.CreateScalarKeyFrameAnimation().and_then(|a| {
                a.InsertKeyFrame(1.0, if on { 1.0 } else { 0.0 })?;
                a.SetDuration(TimeSpan::from(FADE))?;
                self.props.StartAnimation(&HSTRING::from(prop), &a)
            });
            if let Err(e) = r {
                notchee_win::report!("[Render] capture dot fade failed: {e}");
            }
        }
    }
}
