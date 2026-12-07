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

fn png(p: icon::Pixels) -> Option<String> {
    let mut rgba = p.rgba;
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, p.width, p.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().ok()?.write_image_data(&rgba).ok()?;
    }
    Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
}
