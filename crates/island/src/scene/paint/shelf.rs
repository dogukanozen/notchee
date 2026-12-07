//! the dropped files page.

use notchee_core::tools::{Hit, ToolLayout};

use super::*;

impl Painter {
    pub(super) fn draw_shelf(
        &self,
        dc: &ID2D1DeviceContext,
        l: &ToolLayout,
        state: &crate::features::tools::State,
        hover: Option<Hit>,
    ) {
        let b = &self.brushes;
        use notchee_core::tools::{FILE_ICON, FILE_LABEL_TOP};
        let items = state.shelf.items();
        if state.dropping.is_some() {
            self.dashed(dc, Rect { top: 32.0, bottom: l.footer.top - 4.0, ..l.footer });
        }
        if items.is_empty() {
            self.tool_text(dc, &t!("shelf.empty"), l.message, 13.0, true, true);
        }
        for (i, (file, tile)) in items.iter().zip(l.files).enumerate() {
            let selected = state.selected.as_ref() == Some(&file.path);
            let mut label = Rect {
                left: tile.left + 2.0,
                right: tile.right - 2.0,
                top: tile.top + FILE_LABEL_TOP,
                bottom: tile.bottom,
            };
            let name = self.label_layout(file.name(), &label, if selected { 6 } else { 2 });
            let mut extent = tile;
            if let Some((_, height)) = &name {
                extent.bottom = extent.bottom.max(label.top + height + 6.0);
            }
            let note = if file.missing {
                Some((t!("shelf.not_found"), false))
            } else if state.copied_file.as_ref() == Some(&file.path) {
                Some((if state.copied_path { t!("shelf.path_copied") } else { t!("common.copied") }, true))
            } else {
                None
            };
            if note.is_some() {
                extent.bottom += 16.0;
            }
            if selected || (!file.missing && hover == Some(Hit::File(i))) {
                self.tool_fill(dc, extent, &b.track);
            }
            let room = Rect {
                left: (tile.left + tile.right - FILE_ICON) * 0.5,
                right: (tile.left + tile.right + FILE_ICON) * 0.5,
                top: tile.top + 8.0,
                bottom: tile.top + 8.0 + FILE_ICON,
            };
            match self.files.get(&file.path).cloned().flatten() {
                Some(bmp) => self.draw_fitted(dc, &bmp, room, if file.missing { 0.4 } else { 1.0 }),
                None => self.draw_glyph(dc, GLYPH_FILE, room, &b.subtitle),
            }
            if let Some((layout, height)) = name {
                // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
                unsafe {
                    dc.DrawTextLayout(
                        Vector2 { X: label.left, Y: label.top },
                        &layout,
                        if file.missing { &b.subtitle } else { &b.title },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
                label.top += height;
            }
            if let Some((text, bright)) = note {
                label.bottom = label.top + 16.0;
                self.tool_text(dc, &text, label, 10.0, true, !bright);
            }
            if hover == Some(Hit::File(i)) || hover == Some(Hit::RemoveFile(i)) {
                let x = l.removes[i];
                let on = hover == Some(Hit::RemoveFile(i));
                // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
                unsafe {
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: (x.left + x.right) * 0.5, Y: (x.top + x.bottom) * 0.5 },
                            radiusX: x.width() * 0.5,
                            radiusY: x.height() * 0.5,
                        },
                        if on { &b.subtitle } else { &b.body },
                    );
                }
                self.draw_small_glyph(dc, GLYPH_CLOSE, x, if on { &b.body } else { &b.title });
            }
        }
        let footer = if state.copy_failed {
            t!("clipboard.busy")
        } else if items.is_empty() {
            t!("shelf.capacity", count = notchee_core::shelf::LIMIT)
        } else {
            t!("shelf.footer", count = items.len(), max = notchee_core::shelf::LIMIT)
        };
        self.tool_text(dc, &footer, l.footer, 11.0, true, hover != Some(Hit::ClearShelf));
    }
}
