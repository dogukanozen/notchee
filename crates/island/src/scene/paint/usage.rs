//! the Usage page: a card per AI tool with a ring for each of its windows.

use notchee_core::settings::UsageSettings;
use notchee_core::tools::ToolLayout;
use notchee_core::usage::{Card, Span, Tool, Usage};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use super::*;

/// a unix time on the local clock.
pub(super) fn local_time(unix: u64) -> Option<SYSTEMTIME> {
    let ticks = (unix + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (Default::default(), Default::default());
    // SAFETY: the file time and both system times are locals the calls read and fill.
    let ok = unsafe {
        FileTimeToSystemTime(&ft, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok()
    };
    ok.then_some(local)
}

/// a unix time as the local clock, e.g. `12:49`.
pub(super) fn clock(unix: u64) -> String {
    local_time(unix).map_or(String::new(), |t| format!("{:02}:{:02}", t.wHour, t.wMinute))
}

/// when a window starts over: the time today, the day over the time within a week, else the date.
fn reset_text(at: u64, now: u64) -> String {
    let (Some(at_local), Some(today)) = (local_time(at), local_time(now)) else {
        return String::new();
    };
    if (at_local.wYear, at_local.wMonth, at_local.wDay) == (today.wYear, today.wMonth, today.wDay) {
        return clock(at);
    }
    if at.saturating_sub(now) >= 7 * 86_400 {
        return notchee_win::locale::short_date(notchee_core::i18n::current().tag(), &at_local).unwrap_or_default();
    }
    let day = match at_local.wDayOfWeek {
        0 => t!("usage.sunday"),
        1 => t!("usage.monday"),
        2 => t!("usage.tuesday"),
        3 => t!("usage.wednesday"),
        4 => t!("usage.thursday"),
        5 => t!("usage.friday"),
        _ => t!("usage.saturday"),
    };
    format!("{day}\n{}", clock(at))
}

/// when a window starts over on one line: the time today, else `Day HH:MM`.
fn reset_compact(at: u64, now: u64) -> String {
    reset_text(at, now).replace('\n', " ")
}

impl Painter {
    pub fn set_usage(&mut self, usage: Vec<(Tool, Usage)>) {
        self.usage = usage;
    }

    /// whether the tools read as spent or left changed.
    pub fn set_usage_shown(&mut self, s: UsageSettings) -> bool {
        std::mem::replace(&mut self.usage_shown, s) != self.usage_shown
    }

    /// what a ring and its number show for a window of `tool` with `left` percent left.
    pub fn usage_shown(&self, tool: Tool, left: u8) -> u8 {
        self.usage_shown.shown(tool, left)
    }

    pub(super) fn draw_usage(&self, dc: &ID2D1DeviceContext, l: &ToolLayout) {
        let b = &self.brushes;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if self.usage.is_empty() {
            self.tool_text(dc, &t!("usage.empty"), l.message, 13.0, true, true);
            return;
        }
        let rings: Vec<usize> = self.usage.iter().map(|(tool, _)| tool.spans().len()).collect();
        for (card, (tool, usage)) in Card::row(l.ai, &rings).iter().zip(&self.usage) {
            self.round_fill(dc, card.card, 18.0, &b.card);
            self.tool_text(dc, tool.name(), card.title, 13.0, true, false);
            // SAFETY: a brush from the live device context in the tool's colour.
            let Ok(brush) = (unsafe { dc.CreateSolidColorBrush(&crate::scene::theme::d2d(tool.color()), None) }) else {
                continue;
            };
            let compact = !card.groups.is_empty();
            if compact {
                for (col, label) in card.columns.iter().zip([t!("usage.five_hour"), t!("usage.weekly")]) {
                    self.tool_text(dc, &label, *col, 10.0, true, true);
                }
                for (grp, label) in card.groups.iter().zip([t!("usage.gemini"), t!("usage.other_models")]) {
                    self.tool_text(dc, &label, *grp, 10.5, true, true);
                }
            }
            let narrow = card.gauges.first().is_some_and(|g| g.ring.width() < Card::RING);
            let (stroke, ring_font, value_font) = match (compact, narrow) {
                (true, _) => (Card::SMALL_STROKE, 9.5, 10.0),
                (false, true) => (Card::NARROW_STROKE, 10.5, 11.0),
                (false, false) => (Card::STROKE, 12.0, 12.0),
            };
            for (g, &span) in card.gauges.iter().zip(tool.spans()) {
                let left = usage.left(span, now);
                let shown = left.map(|l| self.usage_shown(*tool, l));
                self.ring_in(dc, g.ring, stroke, shown.map_or(0.0, |s| f32::from(s) / 100.0), &brush);
                self.strong_text(dc, &shown.map_or("—".into(), notchee_core::i18n::percent), g.ring, ring_font);
                if !compact {
                    let caption = match span {
                        Span::FiveHour | Span::GeminiFiveHour | Span::OtherFiveHour => t!("usage.five_hour"),
                        Span::Weekly | Span::GeminiWeekly | Span::OtherWeekly => t!("usage.weekly"),
                        Span::CursorMonthly => t!("usage.cursor"),
                        Span::OtherMonthly => t!("usage.other"),
                    };
                    self.tool_text(dc, &caption, g.caption, value_font, true, true);
                }
                let value = match usage.window(span).and_then(|w| w.resets_at) {
                    Some(at) if usage.running(span, now) => {
                        if compact {
                            reset_compact(at, now)
                        } else {
                            reset_text(at, now)
                        }
                    }
                    // one that runs without saying when it starts over isn't idle.
                    _ if left.is_some() && !usage.running(span, now) => t!("usage.idle"),
                    _ => "—".into(),
                };
                // one line sits where a two-line value starts.
                let r = if !compact && !value.contains('\n') {
                    Rect { bottom: g.value.top + 16.0, ..g.value }
                } else {
                    g.value
                };
                self.tool_text(dc, &value, r, value_font, true, false);
            }
        }
    }
}
