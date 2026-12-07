//! the live pill's cover, the usage left beside an AI tool's ring and the song-change banner.

use super::*;

impl Painter {
    pub fn banner_text_width(&self) -> f32 {
        let (title, artist) = &self.banner;
        let width = |text: &str, format: &IDWriteTextFormat| -> f32 {
            let mut m = DWRITE_TEXT_METRICS::default();
            // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
            match unsafe { text_layout(&self.dwrite, format, text).and_then(|l| l.GetMetrics(&mut m)) } {
                Ok(()) => m.width,
                Err(_) => 0.0,
            }
        };
        let title = width(title, &self.card_format);
        if artist.is_empty() { title } else { title + 6.0 + width(artist, &self.subtitle_format) }
    }

    pub fn draw_banner(&self, dc: &ID2D1DeviceContext, r: Rect, base: Matrix3x2) {
        let (title, artist) = &self.banner;
        let layout = |text: &str, format: &IDWriteTextFormat, width: f32| -> Option<IDWriteTextLayout> {
            let wide: Vec<u16> = text.encode_utf16().collect();
            // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
            let l = unsafe { self.dwrite.CreateTextLayout(&wide, format, width, r.height()) }.ok()?;
            // SAFETY: l is the layout created just above.
            unsafe { l.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER) }.ok()?;
            Some(l)
        };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            let Some(t) = layout(title, &self.card_format, r.width()) else {
                return;
            };
            dc.DrawTextLayout(Vector2 { X: r.left, Y: r.top }, &t, &self.brushes.title, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            let mut m = DWRITE_TEXT_METRICS::default();
            let used = if t.GetMetrics(&mut m).is_ok() { m.width } else { r.width() };
            let x = r.left + used + 6.0;
            if artist.is_empty() || r.right - x < 24.0 {
                return;
            }
            if let Some(a) = layout(artist, &self.subtitle_format, r.right - x) {
                dc.DrawTextLayout(Vector2 { X: x, Y: r.top }, &a, &self.brushes.subtitle, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
    }

    /// against the ring: right-aligned when the ring is to its right.
    pub fn draw_percent(&self, dc: &ID2D1DeviceContext, r: Rect, left: u8, trailing: bool, base: Matrix3x2) {
        let wide: Vec<u16> = left.to_string().encode_utf16().collect();
        let align = if trailing { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING };
        // SAFETY: directwrite and direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            let Ok(l) = self.dwrite.CreateTextLayout(&wide, &self.percent_format, r.width(), r.height()) else {
                return;
            };
            if l.SetTextAlignment(align).is_err() {
                return;
            }
            dc.SetTransform(&base);
            dc.DrawTextLayout(Vector2 { X: r.left, Y: r.top }, &l, &self.brushes.title, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    pub fn draw_pill_cover(&self, dc: &ID2D1DeviceContext, r: Rect, radius: f32, base: Matrix3x2) {
        let Some(media) = &self.media else { return };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe { dc.SetTransform(&base) };
        self.draw_cover(dc, media, r, radius);
    }
}
