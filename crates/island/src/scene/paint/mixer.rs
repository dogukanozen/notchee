//! the mixer popup: icons, names and percents; the sliders and the body are compositor shapes.

use notchee_core::mixer::PopupLayout;

use super::*;

impl Painter {
    /// call before drawing rows that came into view, since icons load on first use.
    pub fn load_icons(&mut self, apps: &[AppVolume]) {
        for a in apps {
            self.icon(&a.app);
        }
    }

    /// `apps` are the rows in view, top first.
    pub fn draw_mixer(
        &self,
        dc: &ID2D1DeviceContext,
        l: &PopupLayout,
        apps: &[AppVolume],
        scroll: Option<(Rect, Rect)>,
        base: Matrix3x2,
    ) {
        let b = &self.brushes;
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe { dc.SetTransform(&base) };
        if apps.is_empty() {
            let r = l.row(0);
            let area = Rect {
                left: r.icon.left,
                top: r.icon.top - 10.0,
                right: r.percent.right,
                bottom: r.icon.bottom + 10.0,
            };
            self.tool_text(dc, &t!("media.mixer.empty"), area, 12.0, true, true);
            return;
        }
        if let Some((track, thumb)) = scroll {
            self.pill(dc, track, &b.track);
            self.pill(dc, thumb, &b.subtitle);
        }
        for (i, a) in apps.iter().enumerate() {
            let r = l.row(i);
            match self.icons.get(&a.app).cloned().flatten() {
                Some(icon) => {
                    let rect =
                        D2D_RECT_F { left: r.icon.left, top: r.icon.top, right: r.icon.right, bottom: r.icon.bottom };
                    let opacity = if a.volume.muted { 0.4 } else { 1.0 };
                    // SAFETY: direct2d call on the painter's live context with a bitmap it created.
                    unsafe {
                        dc.DrawBitmap(
                            &icon,
                            Some(&rect),
                            opacity,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        )
                    };
                }
                None => self.draw_glyph(dc, GLYPH_APP, r.icon, &b.subtitle),
            }
            if a.volume.muted {
                let (cx, cy) = (r.icon.right - 3.0, r.icon.bottom - 3.0);
                let badge = Rect { left: cx - 8.0, top: cy - 8.0, right: cx + 8.0, bottom: cy + 8.0 };
                self.pill(dc, badge, &b.body);
                self.draw_small_glyph(dc, volume_glyph(Some(a.volume)), badge, &b.title);
            }
            self.tool_text(dc, &a.name, r.name, 13.0, false, false);
            self.text_right(dc, &notchee_core::i18n::percent(a.volume.percent()), r.percent);
        }
    }

    fn text_right(&self, dc: &ID2D1DeviceContext, text: &str, r: Rect) {
        let Some(f) = self.tool_format(11.0, false) else {
            return;
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
            dc.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                &f,
                &D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                &self.brushes.subtitle,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}
