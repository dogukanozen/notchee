//! the CPU and memory use page.

use notchee_core::tools::{Hit, ToolLayout};

use super::*;

impl Painter {
    pub(super) fn draw_system(
        &self,
        dc: &ID2D1DeviceContext,
        l: &ToolLayout,
        state: &crate::features::tools::State,
        _hover: Option<Hit>,
    ) {
        let b = &self.brushes;
        let usage = &state.usage;
        let (used, total) = usage.ram_text();
        for (i, row) in l.usage.iter().enumerate() {
            let (label, values, value, detail) = if i == 0 {
                (t!("system.cpu"), usage.cpu(), usage.cpu_text(), usage.cpu_average_text())
            } else {
                (t!("system.ram"), usage.ram(), usage.ram_percent_text(), format!("{used}{total}"))
            };
            self.round_fill(dc, row.card, 18.0, &b.card);
            self.ring(dc, row.ring, 7.0, values.back().copied().unwrap_or(0.0));
            self.strong_text(dc, &value, row.ring, 15.0);
            self.tool_text(dc, &label, row.label, 13.0, false, false);
            self.tool_text(dc, &detail, row.detail, 12.0, false, true);
            let points = notchee_core::system::line(row.graph, values);
            self.area(dc, &points, row.graph.bottom);
            self.polyline(dc, &points);
        }
    }

    pub(super) fn strong_text(&self, dc: &ID2D1DeviceContext, text: &str, r: Rect, size: f32) {
        let Some(f) = self.text_format(size, true, DWRITE_FONT_WEIGHT_SEMI_BOLD) else {
            return;
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                &f,
                &D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                &self.brushes.title,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn area(&self, dc: &ID2D1DeviceContext, points: &[(f32, f32)], bottom: f32) {
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        let at = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
        // SAFETY: the geometry and its sink are local and closed before drawing.
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };
            sink.BeginFigure(at((first.0, bottom)), D2D1_FIGURE_BEGIN_FILLED);
            for p in points {
                sink.AddLine(at(*p));
            }
            sink.AddLine(at((last.0, bottom)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                dc.FillGeometry(&geom, &self.brushes.card, None);
            }
        }
    }

    pub(super) fn polyline(&self, dc: &ID2D1DeviceContext, points: &[(f32, f32)]) {
        let [first, rest @ ..] = points else {
            return;
        };
        let at = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
        // SAFETY: the geometry and its sink are local and closed before drawing.
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };
            sink.BeginFigure(at(*first), D2D1_FIGURE_BEGIN_HOLLOW);
            for p in rest {
                sink.AddLine(at(*p));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let props = D2D1_STROKE_STYLE_PROPERTIES1 {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            if sink.Close().is_ok()
                && let Ok(style) = self.factory.CreateStrokeStyle(&props, None)
            {
                dc.DrawGeometry(&geom, &self.brushes.title, 1.5, &style);
            }
        }
    }
}
