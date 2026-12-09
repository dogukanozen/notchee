//! the light along the screen's top edge; drawn narrow and stretched across the screen, since it only changes
//! downward (and, round the island, smoothly across).

use super::*;
use notchee_core::settings::GlowStyle;
use notchee_core::theme::Color;

/// a gradient's stops as position and alpha of one colour.
type Stops<'a> = &'a [(f32, f32)];

const LINE: f32 = 3.0;
const LINE_HAZE: Stops = &[(0.0, 0.55), (0.14, 0.45), (0.45, 0.18), (1.0, 0.0)];
const CURTAIN: Stops = &[(0.0, 0.62), (0.38, 0.22), (0.7, 0.06), (1.0, 0.0)];
const BLOOM: Stops = &[(0.0, 0.7), (0.4, 0.26), (0.7, 0.07), (1.0, 0.0)];
/// the bloom's reach either side of the island, as a share of the screen's width.
const BLOOM_REACH: f32 = 0.48;
const EDGE: f32 = 2.0;
const EDGE_ACROSS: Stops = &[(0.0, 0.25), (0.5, 1.0), (1.0, 0.25)];

impl Painter {
    pub fn draw_glow(&self, dc: &ID2D1DeviceContext, base: Matrix3x2, style: GlowStyle, size: Vector2, c: Color) {
        let (w, h) = (size.X, size.Y);
        let rect = |bottom: f32| D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            let linear = |stops: Stops, end: Vector2| -> Result<ID2D1LinearGradientBrush> {
                let props =
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: 0.0, Y: 0.0 }, endPoint: end };
                dc.CreateLinearGradientBrush(&props, None, &gradient(dc, stops, c)?)
            };
            let r = match style {
                GlowStyle::Line => linear(LINE_HAZE, Vector2 { X: 0.0, Y: h }).and_then(|haze| {
                    dc.FillRectangle(&rect(h), &haze);
                    let line = dc.CreateSolidColorBrush(&crate::scene::theme::d2d(c.alpha(255)), None)?;
                    dc.FillRectangle(&rect(LINE), &line);
                    Ok(())
                }),
                GlowStyle::Curtain => linear(CURTAIN, Vector2 { X: 0.0, Y: h }).map(|b| dc.FillRectangle(&rect(h), &b)),
                GlowStyle::Centered => gradient(dc, BLOOM, c).and_then(|stops| {
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: Vector2 { X: w * 0.5, Y: 0.0 },
                        gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
                        radiusX: w * BLOOM_REACH,
                        radiusY: h,
                    };
                    let bloom = dc.CreateRadialGradientBrush(&props, None, &stops)?;
                    dc.FillRectangle(&rect(h), &bloom);
                    let edge = linear(EDGE_ACROSS, Vector2 { X: w, Y: 0.0 })?;
                    dc.FillRectangle(&rect(EDGE), &edge);
                    Ok(())
                }),
            };
            if let Err(e) = r {
                notchee_win::report!("[Render] top edge light draw failed: {e}");
            }
        }
    }
}

/// # Safety
/// `dc` is a live device context.
unsafe fn gradient(dc: &ID2D1DeviceContext, stops: Stops, c: Color) -> Result<ID2D1GradientStopCollection1> {
    let stops: Vec<D2D1_GRADIENT_STOP> =
        stops.iter().map(|&(position, a)| D2D1_GRADIENT_STOP { position, color: rgba(c.r, c.g, c.b, a) }).collect();
    // SAFETY: the caller keeps dc alive and stops outlives the call.
    unsafe {
        dc.CreateGradientStopCollection(
            &stops,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_BUFFER_PRECISION_8BPC_UNORM,
            D2D1_EXTEND_MODE_CLAMP,
            D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
        )
    }
}
