//! the countdown page.

use notchee_core::tools::{ClockPart, Hit, PRESETS, ToolLayout};

use super::*;

impl Painter {
    pub(super) fn draw_timer(
        &self,
        dc: &ID2D1DeviceContext,
        l: &ToolLayout,
        state: &crate::features::tools::State,
        hover: Option<Hit>,
    ) {
        let b = &self.brushes;
        let now = Instant::now();
        let set = state.entry.is_none() && !state.timer.finished();
        // in the scene only the rail is painted; the arc over it is a compositor shape.
        let share = if set && !self.scene_ring { state.timer.share(now) } else { 0.0 };
        self.ring(dc, l.ring, crate::scene::TIMER_RING_STROKE, share);
        if let Some(entry) = &state.entry {
            let (text, typed) = entry.text();
            self.draw_clock(dc, &text, Some(typed), l);
        } else if state.timer.finished() {
            self.tool_text(dc, &t!("timer.done"), l.clock, 18.0, true, false);
        } else {
            if let Some(Hit::Clock(part)) = hover {
                self.tool_fill(
                    dc,
                    match part {
                        ClockPart::Minutes => l.minutes,
                        ClockPart::Seconds => l.seconds,
                    },
                    &b.track,
                );
            }
            let seconds = state.timer.seconds(now);
            self.draw_clock(dc, &format!("{:02}:{:02}", seconds / 60, seconds % 60), None, l);
        }
        for (minutes, r) in PRESETS.into_iter().zip(l.presets) {
            let label = t!("timer.minutes", count = minutes);
            if state.entry.is_none() && state.timer.duration().as_secs() == u64::from(minutes) * 60 {
                self.pill(dc, r, &b.title);
                self.text_in(dc, &label, r, 12.0, true, &b.body);
            } else {
                self.pill(dc, r, if hover == Some(Hit::Preset(minutes)) { &b.track } else { &b.card });
                self.tool_text(dc, &label, r, 12.0, true, true);
            }
        }
        let hint = if state.entry.is_some() {
            t!("timer.entry_hint")
        } else if !state.timer.running() && !state.timer.finished() {
            t!("timer.hint")
        } else {
            String::new()
        };
        self.tool_text(dc, &hint, l.hint, 11.0, true, true);
        let toggle = if state.timer.running() { GLYPH_PAUSE } else { GLYPH_PLAY };
        self.pill(dc, l.toggle, if hover == Some(Hit::ToggleTimer) { &b.subtitle } else { &b.fill });
        self.draw_glyph_in(dc, toggle, &self.side_format, l.toggle, &b.body);
        self.pill(dc, l.reset, if hover == Some(Hit::ResetTimer) { &b.track } else { &b.card });
        self.draw_glyph(dc, "\u{E777}", l.reset, &b.title);
    }

    pub(super) fn draw_clock(
        &self,
        dc: &ID2D1DeviceContext,
        text: &str,
        typed: Option<usize>,
        l: &notchee_core::tools::ToolLayout,
    ) {
        let bright = typed.unwrap_or(5);
        let colon = Rect { left: l.minutes.right, right: l.seconds.left, ..l.minutes };
        self.clock_part(dc, &text[..2], bright.saturating_sub(3), l.minutes, false);
        self.clock_part(dc, ":", usize::from(bright >= 3), colon, false);
        self.clock_part(dc, &text[3..], bright.min(2), l.seconds, typed.is_some());
    }

    pub(super) fn clock_part(&self, dc: &ID2D1DeviceContext, text: &str, typed: usize, r: Rect, caret: bool) {
        let Some(f) = self.tool_format(32.0, true) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let len = wide.len() as u32;
        // SAFETY: the text ranges stay within the utf-16 text the layout was built from.
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&wide, &f, r.right - r.left, r.bottom - r.top) else {
                return;
            };
            let range = |start: u32, length: u32| DWRITE_TEXT_RANGE { startPosition: start, length };
            if typed > 0 {
                let _ = layout.SetDrawingEffect(&self.brushes.title, range(len - typed as u32, typed as u32));
            }
            if caret {
                let _ = layout.SetUnderline(true, range(len - 1, 1));
            }
            dc.DrawTextLayout(
                Vector2 { X: r.left, Y: r.top },
                &layout,
                &self.brushes.subtitle,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }
}
