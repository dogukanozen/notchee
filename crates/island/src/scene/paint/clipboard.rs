//! the recent text and images page.

use notchee_core::tools::{Hit, ToolLayout};

use super::*;

impl Painter {
    pub(super) fn draw_clipboard(
        &self,
        dc: &ID2D1DeviceContext,
        l: &ToolLayout,
        state: &crate::features::tools::State,
        hover: Option<Hit>,
    ) {
        use notchee_core::clipboard::Clip;
        let items = state.history.items();
        if items.is_empty() {
            self.tool_text(dc, &t!("clipboard.empty"), l.message, 13.0, true, true);
        }
        let visible = &items[state.start.min(items.len())..];
        let rows = l.clip_rows(&visible.iter().map(Clip::span).collect::<Vec<_>>());
        for (row, (clip, r)) in visible.iter().zip(&rows).enumerate() {
            let i = state.start + row;
            let hovered = hover == Some(Hit::Copy(i));
            self.tool_button(dc, *r, Hit::Copy(i), hover);
            let mut label = *r;
            label.left += 10.0;
            label.right -= 94.0;
            match clip {
                Clip::Text(text) => {
                    let preview =
                        text.chars().take(160).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
                    self.tool_text(dc, &preview, label, 12.0, false, false);
                }
                Clip::Image(image) => {
                    let room =
                        Rect { left: r.left + 6.0, right: r.left + 102.0, top: r.top + 5.0, bottom: r.bottom - 5.0 };
                    if let Some(bmp) = self.clips.get(&image.hash).cloned().flatten() {
                        // SAFETY: bmp is a live direct2d bitmap.
                        let size = unsafe { bmp.GetSize() };
                        let k = (room.width() / size.width.max(1.0)).min(room.height() / size.height.max(1.0));
                        let fitted = Rect { right: room.left + size.width * k, ..room };
                        self.draw_fitted(dc, &bmp, fitted, 1.0);
                        label.left = fitted.right + 10.0;
                    }
                    self.tool_text(
                        dc,
                        &t!("clipboard.image", width = image.width, height = image.height),
                        label,
                        12.0,
                        false,
                        false,
                    );
                }
            }
            let mut copy = *r;
            copy.left = copy.right - 90.0;
            copy.right -= 8.0;
            self.tool_text(
                dc,
                &if state.copied.as_ref().is_some_and(|c| c.same(clip)) {
                    t!("common.copied")
                } else {
                    t!("common.copy")
                },
                copy,
                11.0,
                true,
                !hovered,
            );
        }
        let footer = if state.copy_failed {
            t!("clipboard.busy")
        } else if items.is_empty() {
            t!("clipboard.capacity", count = notchee_core::clipboard::LIMIT)
        } else {
            t!("clipboard.footer", from = state.start + 1, to = state.start + rows.len(), count = items.len())
        };
        self.tool_text(dc, &footer, l.footer, 11.0, true, hover != Some(Hit::ClearHistory));
    }
}
