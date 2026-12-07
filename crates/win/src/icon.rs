//! some sources give only an exe name, e.g. Spotify, which is resolved from the running process.

use windows::Win32::Foundation::{CloseHandle, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::Shell::*;
use windows::core::*;

/// call on a COM-initialized thread and cache the result.
pub fn app_icon(app: &str, px: i32) -> Option<HBITMAP> {
    let item: IShellItem =
        // SAFETY: the folder id and the name string outlive the call.
        unsafe { SHCreateItemInKnownFolder(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, &HSTRING::from(app)) }.ok().or_else(
            // SAFETY: the path string outlives the call.
            || exe_path(app).and_then(|p| unsafe { SHCreateItemFromParsingName(&HSTRING::from(p), None) }.ok()),
        )?;
    let factory: IShellItemImageFactory = item.cast().ok()?;
    // SAFETY: factory is a live shell interface and the size is plain data.
    unsafe { factory.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()
}

pub fn file_icon(path: &str, px: i32) -> Option<HBITMAP> {
    // SAFETY: the path string outlives the call.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    let factory: IShellItemImageFactory = item.cast().ok()?;
    // SAFETY: factory is a live shell interface and the size is plain data.
    unsafe { factory.GetImage(SIZE { cx: px, cy: px }, SIIGBF_BIGGERSIZEOK) }.ok()
}

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn pixels(bmp: HBITMAP) -> Option<Pixels> {
    // SAFETY: bm and info are sized for their calls and rgba holds h rows of w 32-bit pixels, what GetDIBits writes.
    unsafe {
        let mut bm = BITMAP::default();
        GetObjectW(bmp.into(), size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut rgba = vec![0u8; (w * h * 4).max(0) as usize];
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bmp, 0, h as u32, Some(rgba.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bmp.into());
        if lines == 0 {
            return None;
        }
        // legacy icons without alpha arrive with an empty channel, so they're treated as opaque.
        let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        Some(Pixels { width: w as u32, height: h as u32, rgba })
    }
}

fn exe_path(app: &str) -> Option<String> {
    if !app.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    // SAFETY: entry carries its dwSize and the snapshot handle is closed once on every path after it opens.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(app)
                && let Some(path) = crate::process::path(entry.th32ProcessID)
            {
                found = Some(path);
                break;
            }
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bitmap(bgra: &[u8; 8]) -> HBITMAP {
        // SAFETY: bgra holds the two 32-bit pixels of a 2x1 bitmap.
        unsafe { CreateBitmap(2, 1, 1, 32, Some(bgra.as_ptr().cast())) }
    }

    #[test]
    fn pixels_come_out_as_rgba() {
        let p = pixels(bitmap(&[1, 2, 3, 128, 10, 20, 30, 255])).unwrap();
        assert_eq!((p.width, p.height), (2, 1));
        assert_eq!(p.rgba, [3, 2, 1, 128, 30, 20, 10, 255]);
    }

    #[test]
    fn an_icon_without_alpha_is_opaque() {
        let p = pixels(bitmap(&[1, 2, 3, 0, 10, 20, 30, 0])).unwrap();
        assert_eq!(p.rgba, [3, 2, 1, 255, 30, 20, 10, 255]);
    }
}
