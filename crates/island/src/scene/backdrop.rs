use notchee_core::content::Rect;
use notchee_core::theme::luma;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

pub const TIMER_BACKDROP: usize = crate::app::ids::timer("backdrop");
pub const INTERVAL_MS: u32 = 250;

/// `strips` come from `Backdrop::strips`, in DIPs relative to the window.
pub fn sample(hwnd: HWND, strips: &[Rect], scale: f32) -> Option<f32> {
    let mut window = RECT::default();
    // SAFETY: window is a local the call fills.
    unsafe { GetWindowRect(hwnd, &mut window).ok()? };
    let px = |v: f32| (v * scale).round() as i32;
    let strips: Vec<_> = strips
        .iter()
        .map(|r| {
            let (x, y) = (window.left + px(r.left), window.top + px(r.top));
            (x, y, (px(r.right) - px(r.left)).max(1), (px(r.bottom) - px(r.top)).max(1))
        })
        .collect();
    let (w, h) = (strips.iter().map(|s| s.2).sum::<i32>(), strips.iter().map(|s| s.3).max()?);
    // SAFETY: the dib holds w * h pixels, which the strips fill side by side; every gdi object is released on all paths.
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let result = match CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(dib) => {
                let old = SelectObject(mem, dib.into());
                let mut ok = true;
                let mut at = 0;
                for &(x, y, sw, sh) in &strips {
                    ok &= BitBlt(mem, at, 0, sw, sh, Some(screen), x, y, SRCCOPY).is_ok();
                    at += sw;
                }
                let _ = GdiFlush();
                let pixels = std::slice::from_raw_parts(bits as *const [u8; 4], (w * h) as usize);
                let mut sum = 0.0;
                let mut n = 0;
                let mut at = 0;
                for &(_, _, sw, sh) in &strips {
                    for row in 0..sh {
                        for col in 0..sw {
                            let p = pixels[(row * w + at + col) as usize];
                            sum += luma(p[2], p[1], p[0]);
                            n += 1;
                        }
                    }
                    at += sw;
                }
                SelectObject(mem, old);
                let _ = DeleteObject(dib.into());
                (ok && n > 0).then_some(sum / n as f32)
            }
            Err(_) => None,
        };
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        result
    }
}
