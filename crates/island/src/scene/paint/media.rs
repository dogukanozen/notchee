//! the Media page: player, track row, elapsed time and app shortcuts.

use super::*;

const PLAY_DISC: f32 = 38.0;

impl Painter {
    pub fn set_media(&mut self, np: Option<&NowPlaying>) -> Result<()> {
        let (title, artist) = np.map_or((t!("media.nothing_playing"), ""), |n| (n.title.clone(), n.artist.as_str()));
        let title = title.as_str();
        self.set_title(title)?;
        self.set_subtitle(artist)?;
        let cover = np.and_then(|n| n.cover.as_deref()).and_then(|b| match decode_cover(&self.dc, b) {
            Ok(bmp) => Some(bmp),
            Err(e) => {
                notchee_win::report!("[Render] cover decode failed: {e}");
                None
            }
        });
        let badge = np.and_then(|n| self.icon(&n.app));
        if let Some(n) = np {
            self.banner = (n.title.clone(), n.artist.clone());
        }
        self.media = Some(MediaView {
            present: np.is_some(),
            playing: np.is_some_and(|n| n.status == Status::Playing),
            timeline: np.and_then(|n| n.timeline),
            controls: np.map(|n| n.controls).unwrap_or_default(),
            cover,
            badge,
        });
        Ok(())
    }

    pub(super) fn icon(&mut self, app: &str) -> Option<ID2D1Bitmap1> {
        if !self.icons.contains_key(app) {
            let icon = load_icon(&self.dc, app);
            self.icons.insert(app.to_owned(), icon);
        }
        self.icons[app].clone()
    }

    pub fn set_shortcuts(&mut self, apps: &[String]) {
        self.shortcuts = apps.iter().take(MAX_SHORTCUTS).cloned().collect();
        for app in self.shortcuts.clone() {
            self.icon(&app);
        }
    }

    pub fn shortcuts(&self) -> &[String] {
        &self.shortcuts
    }

    pub fn draw_content(&self, dc: &ID2D1DeviceContext, m: &Metrics, base: Matrix3x2) {
        if let Some(media) = &self.media {
            return self.draw_media(dc, m, base, media);
        }
        let b = &self.brushes;
        let (cw, _) = m.canvas_size();
        let (ew, eh) = m.expanded;
        let x0 = (cw - ew) * 0.5 + 20.0;
        let cover = 52.0;
        let top = 18.0;
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&(Matrix3x2::translation(x0, top) * base));
            dc.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: 0.0, top: 0.0, right: cover, bottom: cover },
                    radiusX: 12.0,
                    radiusY: 12.0,
                },
                &b.cover,
            );
            dc.SetTransform(&base);

            let tx = x0 + cover + 14.0;
            dc.DrawTextLayout(Vector2 { X: tx, Y: top + 6.0 }, &self.title, &b.title, D2D1_DRAW_TEXT_OPTIONS_NONE);
            dc.DrawTextLayout(
                Vector2 { X: tx, Y: top + 28.0 },
                &self.subtitle,
                &b.subtitle,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );

            let bar_y = eh - 20.0;
            let (bl, br) = (x0, (cw + ew) * 0.5 - 20.0);
            let bar = |right: f32| D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: bl, top: bar_y, right, bottom: bar_y + 4.0 },
                radiusX: 2.0,
                radiusY: 2.0,
            };
            dc.FillRoundedRectangle(&bar(br), &b.track);
            dc.FillRoundedRectangle(&bar(bl + (br - bl) * 0.36), &b.fill);
        }
    }

    pub(super) fn draw_media(&self, dc: &ID2D1DeviceContext, m: &Metrics, base: Matrix3x2, media: &MediaView) {
        let b = &self.brushes;
        let l = self.layout(m);
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            if let Some(tl) = media.timeline.as_ref().filter(|_| self.progress) {
                self.time_text(dc, &tl.total_text(), l.total, true);
            }

            if media.present {
                let c = media.controls;
                for (button, rect) in l.buttons {
                    let (glyph, enabled) = match button {
                        Button::Prev => (GLYPH_PREV, c.prev),
                        Button::Next => (GLYPH_NEXT, c.next),
                        Button::TogglePlay if media.playing => (GLYPH_PAUSE, c.pause || c.play),
                        Button::TogglePlay => (GLYPH_PLAY, c.play || c.pause),
                    };
                    if button == Button::TogglePlay {
                        let disc = PLAY_DISC * 0.5;
                        let (cx, cy) = ((rect.left + rect.right) * 0.5, (rect.top + rect.bottom) * 0.5);
                        let r = Rect { left: cx - disc, top: cy - disc, right: cx + disc, bottom: cy + disc };
                        if enabled {
                            self.accent_disc(dc, r)
                        } else {
                            self.pill(dc, r, &b.track)
                        }
                        self.draw_glyph_in(dc, glyph, &self.side_format, r, &b.body);
                    } else {
                        self.draw_glyph_in(
                            dc,
                            glyph,
                            &self.side_format,
                            rect,
                            if enabled { &b.title } else { &b.track },
                        );
                    }
                }
            }

            let bright = self.strip_bright();
            let shown = |on: bool| if on { &b.title } else { &b.subtitle };
            self.draw_glyph(dc, volume_glyph(self.volume), l.speaker, shown(self.has_brightness() && !bright));
            let percent = match self.brightness.filter(|_| self.brightness_slider) {
                Some(level) => {
                    self.draw_glyph(dc, GLYPH_BRIGHTNESS, l.sun, shown(bright));
                    if bright { Some(u32::from(level)) } else { self.volume.map(|v| v.percent()) }
                }
                None => self.volume.map(|v| v.percent()),
            };
            if self.mixer {
                self.draw_glyph(dc, GLYPH_MIXER, l.mixer_button(), shown(self.mixer_open));
            }
            self.tool_text(dc, &percent.map_or("—".into(), notchee_core::i18n::percent), l.percent, 11.0, true, true);
            if !l.shortcuts().is_empty() {
                let d = l.divider;
                dc.FillRectangle(&D2D_RECT_F { left: d.left, top: d.top, right: d.right, bottom: d.bottom }, &b.track);
            }
        }
    }

    pub(super) fn has_brightness(&self) -> bool {
        self.brightness.is_some() && self.brightness_slider
    }

    pub(super) fn strip_bright(&self) -> bool {
        self.strip_bright && self.has_brightness()
    }

    pub fn draw_track(&self, dc: &ID2D1DeviceContext, m: &Metrics, base: Matrix3x2) {
        let Some(media) = &self.media else {
            return;
        };
        let b = &self.brushes;
        let l = self.layout(m);
        let d2d = |r: Rect| D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            self.draw_cover(dc, media, l.cover, l.cover_radius);

            if let Some(icon) = &media.badge {
                let r = l.badge;
                let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
                let ring = D2D1_ELLIPSE {
                    point: Vector2 { X: cx, Y: cy },
                    radiusX: r.width() * 0.5 + 2.0,
                    radiusY: r.height() * 0.5 + 2.0,
                };
                dc.FillEllipse(&ring, &b.body);
                dc.DrawBitmap(icon, Some(&d2d(r)), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
            }

            let title_y =
                if media.present { l.title.top } else { (l.cover.top + l.cover.bottom - l.title.height()) * 0.5 };
            for (layout, rect, y, brush) in
                [(&self.title, l.title, title_y, &b.title), (&self.subtitle, l.subtitle, l.subtitle.top, &b.subtitle)]
            {
                let _ = layout.SetMaxWidth(rect.width());
                dc.DrawTextLayout(Vector2 { X: rect.left, Y: y }, layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
    }

    /// non-square covers are center-cropped.
    pub(super) fn draw_cover(&self, dc: &ID2D1DeviceContext, media: &MediaView, r: Rect, radius: f32) {
        let b = &self.brushes;
        let rounded = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            match &media.cover {
                Some(bmp) => {
                    let size = bmp.GetSize();
                    let side = size.width.min(size.height).max(1.0);
                    let k = r.width() / side;
                    let fit = Matrix3x2::translation(-(size.width - side) * 0.5, -(size.height - side) * 0.5)
                        * Matrix3x2::scale(k, k)
                        * Matrix3x2::translation(r.left, r.top);
                    if let Ok(brush) = dc.CreateBitmapBrush(bmp, None, None) {
                        brush.SetInterpolationMode1(D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC);
                        brush.SetTransform(&fit);
                        dc.FillRoundedRectangle(&rounded, &brush);
                    }
                }
                None => {
                    dc.FillRoundedRectangle(&rounded, &b.track);
                    if r.width() >= 24.0 {
                        self.draw_glyph(dc, GLYPH_MUSIC, r, &b.subtitle);
                    }
                }
            }
        }
    }

    pub fn draw_elapsed(&self, dc: &ID2D1DeviceContext, r: Rect, text: &str, base: Matrix3x2) {
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe { dc.SetTransform(&base) };
        self.time_text(dc, text, r, false);
    }

    pub(super) fn time_text(&self, dc: &ID2D1DeviceContext, text: &str, r: Rect, trailing: bool) {
        let Some(f) = self.tool_format(11.0, false) else {
            return;
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            if trailing {
                let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
            }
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

    pub fn draw_shortcut(&self, dc: &ID2D1DeviceContext, i: usize, r: Rect, base: Matrix3x2) {
        let rect = D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            match self.icons.get(&self.shortcuts[i]).cloned().flatten() {
                Some(icon) => {
                    dc.DrawBitmap(&icon, Some(&rect), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None)
                }
                None => self.draw_glyph(dc, GLYPH_APP, r, &self.brushes.subtitle),
            }
        }
    }
}
