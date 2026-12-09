//! the header and the side pages: shelf, clipboard, timer, system and usage.

use super::*;

impl Painter {
    pub fn set_shelf(&mut self, items: &[notchee_core::shelf::Item]) {
        self.files.retain(|path, _| items.iter().any(|i| i.path == *path));
        for i in items {
            if !self.files.contains_key(&i.path) {
                let icon = icon::file_icon(&i.path, 96).and_then(|h| to_bitmap(&self.dc, h, &i.path));
                self.files.insert(i.path.clone(), icon);
            }
        }
    }

    pub fn set_clips(&mut self, items: &[notchee_core::clipboard::Clip]) {
        use notchee_core::clipboard::Clip;
        let images: Vec<_> = items
            .iter()
            .filter_map(|c| match c {
                Clip::Image(i) => Some(i),
                Clip::Text(_) => None,
            })
            .collect();
        self.clips.retain(|hash, _| images.iter().any(|i| i.hash == *hash));
        for image in images {
            if !self.clips.contains_key(&image.hash) {
                let t = &image.thumb;
                // SAFETY: t.bgra holds height rows of width 32-bit pixels at the pitch passed.
                let bmp = unsafe {
                    self.dc.CreateBitmap(
                        D2D_SIZE_U { width: t.width, height: t.height },
                        Some(t.bgra.as_ptr().cast()),
                        t.width * 4,
                        &D2D1_BITMAP_PROPERTIES1 {
                            pixelFormat: D2D1_PIXEL_FORMAT {
                                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                            },
                            dpiX: 96.0,
                            dpiY: 96.0,
                            ..Default::default()
                        },
                    )
                };
                self.clips.insert(
                    image.hash,
                    bmp.inspect_err(|e| notchee_win::report!("[Render] thumbnail setup failed: {e}")).ok(),
                );
            }
        }
    }

    pub(super) fn tool_format(&self, size: f32, center: bool) -> Option<IDWriteTextFormat> {
        self.text_format(size, center, DWRITE_FONT_WEIGHT_NORMAL)
    }

    pub(super) fn text_format(&self, size: f32, center: bool, weight: DWRITE_FONT_WEIGHT) -> Option<IDWriteTextFormat> {
        // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
        unsafe {
            let f = self
                .dwrite
                .CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    LOCALE,
                )
                .ok()?;
            let _ =
                f.SetTextAlignment(if center { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING });
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            Some(f)
        }
    }

    pub(super) fn tool_text(
        &self,
        dc: &ID2D1DeviceContext,
        text: &str,
        r: Rect,
        size: f32,
        center: bool,
        secondary: bool,
    ) {
        let b = &self.brushes;
        self.text_in(dc, text, r, size, center, if secondary { &b.subtitle } else { &b.title });
    }

    pub(super) fn text_in(
        &self,
        dc: &ID2D1DeviceContext,
        text: &str,
        r: Rect,
        size: f32,
        center: bool,
        brush: &ID2D1SolidColorBrush,
    ) {
        let Some(f) = self.tool_format(size, center) else {
            return;
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                &f,
                &D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub(super) fn label_layout(&self, text: &str, r: &Rect, lines: u32) -> Option<(IDWriteTextLayout, f32)> {
        const LINE: f32 = 14.0;
        let f = self.tool_format(11.0, true)?;
        // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
        unsafe {
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
            let _ = f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, LINE, LINE * 0.8);
            if let Ok(sign) = self.dwrite.CreateEllipsisTrimmingSign(&f) {
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                let _ = f.SetTrimming(&trimming, &sign);
            }
            let wide: Vec<u16> = text.encode_utf16().collect();
            let layout = self.dwrite.CreateTextLayout(&wide, &f, r.right - r.left, LINE * lines as f32).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            Some((layout, m.height.min(LINE * lines as f32)))
        }
    }

    pub(super) fn draw_fitted(&self, dc: &ID2D1DeviceContext, bmp: &ID2D1Bitmap1, r: Rect, opacity: f32) {
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            let size = bmp.GetSize();
            let k = (r.width() / size.width.max(1.0)).min(r.height() / size.height.max(1.0));
            let (w, h) = (size.width * k, size.height * k);
            let (x, y) = ((r.left + r.right - w) * 0.5, (r.top + r.bottom - h) * 0.5);
            dc.DrawBitmap(
                bmp,
                Some(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }),
                opacity,
                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                None,
                None,
            );
        }
    }

    pub(super) fn dashed(&self, dc: &ID2D1DeviceContext, r: Rect) {
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            let props = D2D1_STROKE_STYLE_PROPERTIES1 {
                dashStyle: D2D1_DASH_STYLE_DASH,
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            };
            let Ok(style) = self.factory.CreateStrokeStyle(&props, None) else {
                return;
            };
            dc.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                    radiusX: 10.0,
                    radiusY: 10.0,
                },
                &self.brushes.subtitle,
                1.5,
                &style,
            );
        }
    }

    pub fn draw_header(
        &self,
        dc: &ID2D1DeviceContext,
        m: &Metrics,
        base: Matrix3x2,
        page: notchee_core::tools::Page,
        pages: &notchee_core::tools::Pages,
        hover: Option<notchee_core::tools::Hit>,
    ) {
        use notchee_core::tools::{Hit, Page};
        let l = ContentLayout::new(m, 0);
        let t = notchee_core::tools::ToolLayout::new(m);
        let b = &self.brushes;
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
        }
        self.draw_glyph(dc, GLYPH_PIN, l.pin, if self.pinned { &b.title } else { &b.subtitle });
        self.draw_glyph(dc, GLYPH_SETTINGS, l.settings, &b.subtitle);
        for (p, r) in t.tabs(pages) {
            let glyph = match p {
                Page::Shelf => "\u{E8B7}",
                Page::Clipboard => "\u{E77F}",
                Page::Media => "\u{EC4F}",
                Page::Timer => "\u{E916}",
                Page::System => "\u{E950}",
                Page::Usage => "\u{EC4A}",
            };
            let brush = if p == page {
                self.pill(dc, r, &b.track);
                &b.title
            } else if hover == Some(Hit::Tab(p)) {
                &b.title
            } else {
                &b.subtitle
            };
            self.draw_glyph(dc, glyph, r, brush);
        }
    }

    pub fn draw_tools(
        &self,
        dc: &ID2D1DeviceContext,
        m: &Metrics,
        base: Matrix3x2,
        view: &crate::features::tools::View<'_>,
    ) {
        use notchee_core::tools::{Page, ToolLayout};
        let crate::features::tools::View { page, state, hover } = *view;
        let l = ToolLayout::new(m);
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
        }
        match page {
            Page::Shelf => self.draw_shelf(dc, &l, state, hover),
            Page::Clipboard => self.draw_clipboard(dc, &l, state, hover),
            Page::Timer => self.draw_timer(dc, &l, state, hover),
            Page::System => self.draw_system(dc, &l, state, hover),
            Page::Usage => self.draw_usage(dc, &l),
            Page::Media => {}
        }
    }

    pub(super) fn tool_fill(&self, dc: &ID2D1DeviceContext, r: Rect, brush: &ID2D1SolidColorBrush) {
        self.round_fill(dc, r, 6.0, brush);
    }

    pub(super) fn round_fill(&self, dc: &ID2D1DeviceContext, r: Rect, radius: f32, brush: &ID2D1SolidColorBrush) {
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
            );
        }
    }

    pub(super) fn pill(&self, dc: &ID2D1DeviceContext, r: Rect, brush: &ID2D1SolidColorBrush) {
        self.round_fill(dc, r, r.width().min(r.height()) * 0.5, brush);
    }

    /// a disc in the accent, graded left to right like the slider fills.
    pub(super) fn accent_disc(&self, dc: &ID2D1DeviceContext, r: Rect) {
        let (from, to) = (self.palette.accent, self.palette.accent_end);
        if from == to {
            return self.pill(dc, r, &self.brushes.accent);
        }
        let d2d = crate::scene::theme::d2d;
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: d2d(from) },
            D2D1_GRADIENT_STOP { position: 1.0, color: d2d(to) },
        ];
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            let Ok(stops) = dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            ) else {
                return;
            };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 { X: r.left, Y: r.top },
                endPoint: Vector2 { X: r.right, Y: r.top },
            };
            let Ok(brush) = dc.CreateLinearGradientBrush(&props, None, &stops) else {
                return;
            };
            let (rx, ry) = (r.width() * 0.5, r.height() * 0.5);
            let circle = D2D1_ELLIPSE { point: Vector2 { X: r.left + rx, Y: r.top + ry }, radiusX: rx, radiusY: ry };
            dc.FillEllipse(&circle, &brush);
        }
    }

    /// a track circle with the share drawn over it from the top, clockwise.
    pub(super) fn ring(&self, dc: &ID2D1DeviceContext, r: Rect, stroke: f32, share: f32) {
        self.ring_in(dc, r, stroke, share, &self.brushes.accent);
    }

    pub(super) fn ring_in(
        &self,
        dc: &ID2D1DeviceContext,
        r: Rect,
        stroke: f32,
        share: f32,
        brush: &ID2D1SolidColorBrush,
    ) {
        use notchee_core::ring::Ring;
        let ring = Ring::new(r, stroke);
        let b = &self.brushes;
        let at = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
        let circle = D2D1_ELLIPSE { point: at((ring.cx, ring.cy)), radiusX: ring.radius, radiusY: ring.radius };
        // SAFETY: direct2d calls on the painter's live interfaces; the geometry and its sink are local and closed before drawing.
        unsafe {
            dc.DrawEllipse(&circle, &b.track, stroke, None);
            if Ring::full(share) {
                dc.DrawEllipse(&circle, brush, stroke, None);
                return;
            }
            if share <= 0.0 {
                return;
            }
            let Ok(geom) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };
            sink.BeginFigure(at(ring.point(0.0)), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(ring.point(share)),
                size: D2D_SIZE_F { width: ring.radius, height: ring.radius },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if Ring::large(share) { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let props = D2D1_STROKE_STYLE_PROPERTIES1 {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                ..Default::default()
            };
            if sink.Close().is_ok()
                && let Ok(style) = self.factory.CreateStrokeStyle(&props, None)
            {
                dc.DrawGeometry(&geom, brush, stroke, &style);
            }
        }
    }

    pub(super) fn tool_button(
        &self,
        dc: &ID2D1DeviceContext,
        r: Rect,
        hit: notchee_core::tools::Hit,
        hover: Option<notchee_core::tools::Hit>,
    ) {
        let b = &self.brushes;
        self.tool_fill(dc, r, if hover == Some(hit) { &b.subtitle } else { &b.track });
    }
}
