use std::thread;

use base64::Engine;
use notchee_win::{apps, icon};
use serde::Serialize;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

#[derive(Serialize)]
pub struct App {
    pub id: String,
    pub name: String,
}

/// own STA thread since Tauri's thread may have initialized COM differently.
pub fn list() -> Vec<App> {
    thread::spawn(|| {
        // SAFETY: this fresh thread initialises com once before any shell call.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        apps::list().into_iter().map(|a| App { id: a.id, name: a.name }).collect()
    })
    .join()
    .unwrap_or_default()
}

#[derive(Serialize)]
pub struct Icon {
    pub id: String,
    pub png: Option<String>,
}

/// spread over threads since hundreds of icons take seconds on one.
pub fn icons(ids: Vec<String>, px: i32) -> Vec<Icon> {
    let n = ids.len().clamp(1, 4);
    let mut parts = vec![Vec::new(); n];
    for (i, id) in ids.into_iter().enumerate() {
        parts[i % n].push(id);
    }
    let workers: Vec<_> = parts
        .into_iter()
        .map(|part| {
            thread::spawn(move || {
                // SAFETY: this fresh thread initialises com once before any shell call.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                part.into_iter()
                    .map(|id| {
                        let png = icon::app_icon(&id, px).and_then(icon::pixels).and_then(png);
                        Icon { id, png }
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
}

/// shell icons come premultiplied; PNG wants straight alpha.
fn unpremultiply(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

fn png(p: icon::Pixels) -> Option<String> {
    let mut rgba = p.rgba;
    unpremultiply(&mut rgba);
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, p.width, p.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().ok()?.write_image_data(&rgba).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_alpha_is_restored_and_opaque_or_clear_pixels_stay() {
        let mut rgba = [64, 32, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0, 200, 200, 200, 100];
        unpremultiply(&mut rgba);
        assert_eq!(&rgba[..4], &[128, 64, 0, 128]);
        assert_eq!(&rgba[4..8], &[10, 20, 30, 255]);
        assert_eq!(&rgba[8..12], &[0, 0, 0, 0]);
        assert_eq!(&rgba[12..], &[255, 255, 255, 100], "a bad premultiplied value is clamped, not wrapped");
    }

    #[test]
    fn icons_become_png_data_urls() {
        let url = png(icon::Pixels { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 0, 0, 0] }).unwrap();
        let data = url.strip_prefix("data:image/png;base64,").expect("a PNG data URL");
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn pixels_that_do_not_match_the_size_give_no_icon() {
        assert_eq!(png(icon::Pixels { width: 4, height: 4, rgba: vec![0; 8] }), None);
    }
}
