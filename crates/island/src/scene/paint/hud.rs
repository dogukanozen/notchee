//! the volume and brightness HUD and the cards on the closed island.

use super::*;
use notchee_core::agent::Turn;
use notchee_core::theme::Color;
use notchee_core::usage::{Span, Tool};

use super::usage::clock;

/// a usage card shows when its window starts over once this little is left.
const USAGE_CLOCK_BELOW: u8 = 20;
const USAGE_RING: f32 = 2.5;

/// the tick and the exclamation mark of a Claude Code card.
const MARK_STROKE: f32 = 2.4;

enum Icon {
    Glyph(&'static str),
    Ring(Color, f32),
    Mark(Turn, Color),
}

impl Painter {
    pub fn draw_hud(&self, dc: &ID2D1DeviceContext, m: &Metrics, base: Matrix3x2, bright: bool) {
        let b = &self.brushes;
        let l = HudLayout::new(m);
        let (glyph, percent) = if bright {
            (GLYPH_BRIGHTNESS, self.brightness.map(u32::from))
        } else {
            (volume_glyph(self.volume), self.volume.map(|v| v.percent()))
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            self.draw_glyph(dc, glyph, l.icon, &b.title);
            let r = l.bar;
            let rail = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                radiusX: r.height() * 0.5,
                radiusY: r.height() * 0.5,
            };
            dc.FillRoundedRectangle(&rail, &b.track);
            let text: Vec<u16> = percent.map_or(String::new(), |p| p.to_string()).encode_utf16().collect();
            let t = l.text;
            dc.DrawText(
                &text,
                &self.number_format,
                &D2D_RECT_F { left: t.left, top: t.top, right: t.right, bottom: t.bottom },
                &b.subtitle,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub fn draw_card(&self, dc: &ID2D1DeviceContext, m: &Metrics, base: Matrix3x2, notice: &Notice) {
        let (icon, title, value) = match notice {
            Notice::Charging { percent } => {
                (Icon::Glyph("\u{E83E}"), t!("card.charging"), notchee_core::i18n::percent(percent))
            }
            Notice::LowBattery { percent } => {
                (Icon::Glyph("\u{E851}"), t!("card.low_battery"), notchee_core::i18n::percent(percent))
            }
            Notice::Device { name, connected } => (
                Icon::Glyph("\u{E702}"),
                name.clone(),
                if *connected { t!("card.connected") } else { t!("card.disconnected") },
            ),
            Notice::Lock { key, on } => (
                Icon::Glyph("\u{E765}"),
                match key {
                    LockKey::Caps => t!("key.caps_lock"),
                    LockKey::Num => t!("key.num_lock"),
                },
                if *on { t!("state.on") } else { t!("state.off") },
            ),
            Notice::Capture { camera, app } => (
                Icon::Glyph(if *camera { "\u{E714}" } else { "\u{E720}" }),
                app.clone(),
                if *camera { t!("card.camera") } else { t!("card.microphone") },
            ),
            Notice::Usage { tool, span, remaining, resets_at } => {
                let shown = self.usage_shown(*tool, *remaining);
                (
                    Icon::Ring(tool.color(), f32::from(shown) / 100.0),
                    match span {
                        Span::FiveHour | Span::GeminiFiveHour => format!("{} · {}", tool.name(), t!("card.five_hour")),
                        Span::Weekly | Span::GeminiWeekly => format!("{} · {}", tool.name(), t!("card.weekly")),
                        Span::CursorMonthly => format!("{} · {}", tool.name(), t!("usage.cursor")),
                        Span::OtherMonthly => format!("{} · {}", tool.name(), t!("card.other")),
                        Span::OtherFiveHour | Span::OtherWeekly => {
                            format!("{} · {}", tool.name(), t!("card.other_models"))
                        }
                    },
                    match resets_at.filter(|_| span.is_five_hour() && *remaining <= USAGE_CLOCK_BELOW) {
                        Some(at) => format!("{} · {}", notchee_core::i18n::percent(shown), clock(at)),
                        None => notchee_core::i18n::percent(shown),
                    },
                )
            }
            Notice::UsageRenewed { tool } => (
                Icon::Ring(tool.color(), f32::from(self.usage_shown(*tool, 100)) / 100.0),
                tool.name().to_owned(),
                t!("card.renewed"),
            ),
            Notice::Agent { turn, name } => (Icon::Mark(*turn, Tool::Claude.color()), name.clone(), String::new()),
            Notice::Update { version } => (Icon::Glyph("\u{E896}"), t!("card.update"), version.clone()),
            Notice::Volume | Notice::Brightness => return,
        };
        let b = &self.brushes;
        let l = HudLayout::new(m);
        let mut metrics = DWRITE_TEXT_METRICS::default();
        let measured =
            // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
            unsafe { text_layout(&self.dwrite, &self.number_format, &value).and_then(|t| t.GetMetrics(&mut metrics)) }
                .map_or(0.0, |_| metrics.width.ceil());
        let least = if matches!(notice, Notice::Device { .. } | Notice::Lock { .. } | Notice::Capture { .. }) {
            62.0
        } else {
            36.0
        };
        let value_width = measured.max(least).min((l.text.right - l.icon.right) * 0.5);
        let rect = |left: f32, right: f32| D2D_RECT_F { left, top: 0.0, right, bottom: m.hud.1 };
        let text = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            match icon {
                Icon::Glyph(glyph) => self.draw_glyph(dc, glyph, l.icon, &b.title),
                Icon::Ring(color, share) => {
                    if let Ok(brush) = dc.CreateSolidColorBrush(&crate::scene::theme::d2d(color), None) {
                        let i = l.icon;
                        let r =
                            Rect { left: i.left + 2.0, top: i.top + 2.0, right: i.right - 2.0, bottom: i.bottom - 2.0 };
                        self.ring_in(dc, r, USAGE_RING, share, &brush);
                    }
                }
                Icon::Mark(turn, color) => {
                    if let Ok(brush) = dc.CreateSolidColorBrush(&crate::scene::theme::d2d(color), None) {
                        self.mark_in(dc, l.icon, turn, &brush);
                    }
                }
            }
            let title_right = if value.is_empty() { l.text.right } else { l.text.right - value_width - 6.0 };
            dc.DrawText(
                &text(&title),
                &self.card_format,
                &rect(l.icon.right + 8.0, title_right),
                &b.title,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            if value.is_empty() {
                return;
            }
            dc.DrawText(
                &text(&value),
                &self.number_format,
                &rect(l.text.right - value_width, l.text.right),
                &b.subtitle,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

impl Painter {
    /// a tick when Claude is done, an exclamation mark while it waits on the user; round caps and joins.
    fn mark_in(&self, dc: &ID2D1DeviceContext, r: Rect, turn: Turn, brush: &ID2D1SolidColorBrush) {
        let side = r.width().min(r.height());
        let (x0, y0) = ((r.left + r.right - side) * 0.5, (r.top + r.bottom - side) * 0.5);
        let at = |x: f32, y: f32| Vector2 { X: x0 + side * x, Y: y0 + side * y };
        let props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            ..Default::default()
        };
        // SAFETY: direct2d calls on the painter's live interfaces; the geometry and its sink are local and closed before drawing.
        unsafe {
            let Ok(style) = self.factory.CreateStrokeStyle(&props, None) else { return };
            match turn {
                Turn::Done => {
                    let Ok(geom) = self.factory.CreatePathGeometry() else { return };
                    let Ok(sink) = geom.Open() else { return };
                    sink.BeginFigure(at(0.2, 0.54), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLines(&[at(0.42, 0.75), at(0.82, 0.3)]);
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    if sink.Close().is_ok() {
                        dc.DrawGeometry(&geom, brush, MARK_STROKE, &style);
                    }
                }
                Turn::Asks => {
                    dc.DrawLine(at(0.5, 0.2), at(0.5, 0.56), brush, MARK_STROKE, &style);
                    let dot = MARK_STROKE * 0.7;
                    dc.FillEllipse(&D2D1_ELLIPSE { point: at(0.5, 0.8), radiusX: dot, radiusY: dot }, brush);
                }
            }
        }
    }
}
