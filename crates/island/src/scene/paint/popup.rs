//! the tray menu.

use super::*;

impl Painter {
    pub(super) fn menu_formats(&self) -> Result<(IDWriteTextFormat, IDWriteTextFormat, IDWriteTextFormat)> {
        let text = font_family(&self.dwrite, w!("Segoe UI Variable Text"), w!("Segoe UI"));
        let icons = font_family(&self.dwrite, w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"));
        let format = |family: PCWSTR, size: f32, align| -> Result<IDWriteTextFormat> {
            // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
            unsafe {
                let f = self.dwrite.CreateTextFormat(
                    family,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    LOCALE,
                )?;
                f.SetTextAlignment(align)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                Ok(f)
            }
        };
        Ok((
            format(text, 12.0, DWRITE_TEXT_ALIGNMENT_LEADING)?,
            format(text, 11.0, DWRITE_TEXT_ALIGNMENT_TRAILING)?,
            format(icons, 11.0, DWRITE_TEXT_ALIGNMENT_CENTER)?,
        ))
    }

    pub fn measure_menu(&self, lines: &[Line]) -> Result<f32> {
        let (label, accel, _) = self.menu_formats()?;
        let width = |format: &IDWriteTextFormat, text: &str| -> Result<f32> {
            let mut m = DWRITE_TEXT_METRICS::default();
            // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
            unsafe { text_layout(&self.dwrite, format, text)?.GetMetrics(&mut m)? };
            Ok(m.widthIncludingTrailingWhitespace)
        };
        let mut widest = 0.0f32;
        for line in lines {
            if let Line::Item { label: text, accel: key, .. } = line {
                let key = match key {
                    Some(k) => menu::ACCEL_GAP + width(&accel, k)?,
                    None => 0.0,
                };
                widest = widest.max(width(&label, text)? + key);
            }
        }
        Ok(widest)
    }

    pub fn draw_menu(&self, dc: &ID2D1DeviceContext, lines: &[Line], l: &MenuLayout, base: Matrix3x2) -> Result<()> {
        let (label, accel, check) = self.menu_formats()?;
        let b = &self.brushes;
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            for (line, (_, r)) in lines.iter().zip(l.rows()) {
                match line {
                    Line::Separator => {
                        let y = (r.top + r.bottom) * 0.5;
                        let rule =
                            D2D_RECT_F { left: r.left + 8.0, top: y - 0.5, right: r.right - 8.0, bottom: y + 0.5 };
                        dc.FillRectangle(&rule, &b.track);
                    }
                    Line::Item { label: text, accel: key, checked } => {
                        if *checked {
                            let c = menu::CHECK;
                            let area = D2D_RECT_F {
                                left: r.left + c.left,
                                top: r.top,
                                right: r.left + c.right,
                                bottom: r.bottom,
                            };
                            let wide: Vec<u16> = GLYPH_CHECK.encode_utf16().collect();
                            dc.DrawText(
                                &wide,
                                &check,
                                &area,
                                &b.title,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        let area = D2D_RECT_F {
                            left: r.left + menu::TEXT_LEFT,
                            top: r.top,
                            right: r.right - menu::TEXT_RIGHT,
                            bottom: r.bottom,
                        };
                        let wide: Vec<u16> = text.encode_utf16().collect();
                        dc.DrawText(
                            &wide,
                            &label,
                            &area,
                            &b.title,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if let Some(key) = key {
                            let wide: Vec<u16> = key.encode_utf16().collect();
                            dc.DrawText(
                                &wide,
                                &accel,
                                &area,
                                &b.subtitle,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
