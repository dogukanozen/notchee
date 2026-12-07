//! own the UTF-16 allocation until Windows accepts it; never paste or execute the text.

pub mod image;
use windows::{
    Win32::{
        Foundation::*,
        System::{DataExchange::*, Memory::*},
    },
    core::*,
};
pub fn copy(hwnd: HWND, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    set(hwnd, &[(13, wide.iter().flat_map(|c| c.to_le_bytes()).collect())])
}
pub fn copy_image(hwnd: HWND, image: &notchee_core::clipboard::Image) -> Result<()> {
    let dib = crate::features::clipboard::image::to_dib(&image.png).ok_or_else(|| Error::from(E_FAIL))?;
    // SAFETY: the format name is a static wide string.
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    set(hwnd, &[(8, dib), (png, image.png.clone())])
}
/// "Preferred DropEffect" marks it as a copy, not a move.
pub fn copy_file(hwnd: HWND, path: &str) -> Result<()> {
    let header = windows::Win32::UI::Shell::DROPFILES {
        pFiles: size_of::<windows::Win32::UI::Shell::DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let mut bytes =
        // SAFETY: header is a plain DROPFILES struct and the slice covers exactly its bytes.
        unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of_val(&header)).to_vec() };
    bytes.extend(path.encode_utf16().chain([0, 0]).flat_map(|c| c.to_le_bytes()));
    // SAFETY: the format name is a static wide string.
    let effect = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) };
    set(hwnd, &[(15, bytes), (effect, 1u32.to_le_bytes().to_vec())])
}
fn set(hwnd: HWND, items: &[(u32, Vec<u8>)]) -> Result<()> {
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            // SAFETY: the guard exists only after OpenClipboard succeeded.
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    // SAFETY: each allocation is locked before the copy, sized to the bytes copied, and freed unless Windows took it.
    unsafe {
        OpenClipboard(Some(hwnd))?;
        let _guard = Clipboard;
        EmptyClipboard()?;
        for (format, bytes) in items {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let ptr = GlobalLock(memory);
            if ptr.is_null() {
                let error = Error::from_thread();
                let _ = GlobalFree(Some(memory));
                return Err(error);
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            if let Err(e) = SetClipboardData(*format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(e);
            }
        }
        Ok(())
    }
}

pub const TIMER_RETRY: usize = crate::app::ids::timer("clipboard.retry");
thread_local! {
    static LISTENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub fn listen(hwnd: HWND, on: bool) {
    if LISTENING.replace(on) == on {
        return;
    }
    // SAFETY: hwnd is the island window and the listener belongs to its thread.
    unsafe {
        if on {
            let _ = AddClipboardFormatListener(hwnd);
        } else {
            let _ = RemoveClipboardFormatListener(hwnd);
            notchee_win::window::kill_timer(hwnd, TIMER_RETRY);
        }
    }
    if on && let Ok(Some(raw)) = read(hwnd) {
        capture(hwnd, raw);
    }
}
pub fn changed(hwnd: HWND, retry: bool) -> bool {
    notchee_win::window::kill_timer(hwnd, TIMER_RETRY);
    match read(hwnd) {
        Ok(Some(raw)) => capture(hwnd, raw),
        Err(_) if retry => {
            notchee_win::window::set_timer(hwnd, TIMER_RETRY, 80);
            false
        }
        _ => false,
    }
}
enum Raw {
    Text(String),
    Encoded(Vec<u8>),
    Dib(Vec<u8>),
}
fn capture(hwnd: HWND, raw: Raw) -> bool {
    match raw {
        Raw::Text(text) => crate::features::tools::capture(text),
        Raw::Encoded(mut bytes) => {
            if let Some(n) = notchee_core::clipboard::png_len(&bytes) {
                bytes.truncate(n);
            }
            crate::features::tools::bump_image(crate::features::clipboard::image::hash(&bytes)).unwrap_or_else(|| {
                crate::features::clipboard::image::submit(hwnd, crate::features::clipboard::image::Job::Encoded(bytes));
                false
            })
        }
        Raw::Dib(dib) => {
            crate::features::clipboard::image::submit(hwnd, crate::features::clipboard::image::Job::Dib(dib));
            false
        }
    }
}
/// Windows' exclusion flags are honored; text beside a lone-image HTML is alt text, so the image wins.
fn read(hwnd: HWND) -> Result<Option<Raw>> {
    // SAFETY: the clipboard stays open until _close drops, and every block is read only while locked and within GlobalSize.
    unsafe {
        OpenClipboard(Some(hwnd))?;
        struct Close;
        impl Drop for Close {
            fn drop(&mut self) {
                // SAFETY: the guard exists only after OpenClipboard succeeded.
                unsafe {
                    let _ = CloseClipboard();
                }
            }
        }
        let _close = Close;
        let excluded = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        if excluded != 0 && IsClipboardFormatAvailable(excluded).is_ok() {
            return Ok(None);
        }
        let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if history != 0 && IsClipboardFormatAvailable(history).is_ok() {
            let h = HGLOBAL(GetClipboardData(history)?.0);
            let p = GlobalLock(h);
            if !p.is_null() {
                let skip = GlobalSize(h) < 4 || p.cast::<u32>().read_unaligned() == 0;
                let _ = GlobalUnlock(h);
                if skip {
                    return Ok(None);
                }
            }
        }
        let png = RegisterClipboardFormatW(w!("PNG"));
        let has_png = png != 0 && IsClipboardFormatAvailable(png).is_ok();
        let has_dib = IsClipboardFormatAvailable(8).is_ok();
        let has_text = IsClipboardFormatAvailable(13).is_ok();
        let html = if has_text { html()? } else { None };
        let only_image = html.as_deref().is_some_and(notchee_core::clipboard::html_is_only_image);
        if !has_text || ((has_png || has_dib) && only_image) {
            if has_png {
                return Ok(bytes(png, notchee_core::clipboard::MAX_PNG_BYTES)?.map(Raw::Encoded));
            }
            if has_dib {
                let limit = notchee_core::clipboard::MAX_PIXELS as usize * 4 + 4096;
                return Ok(bytes(8, limit)?.map(Raw::Dib));
            }
            return Ok(None);
        }
        if let Some(data) = html.as_deref().filter(|_| only_image).and_then(notchee_core::clipboard::html_image_data) {
            return Ok(Some(Raw::Encoded(data)));
        }
        let h = HGLOBAL(GetClipboardData(13)?.0);
        let bytes = GlobalSize(h);
        if !(2..=2 * (notchee_core::clipboard::MAX_BYTES + 1)).contains(&bytes) {
            return Ok(None);
        }
        let p = GlobalLock(h);
        if p.is_null() {
            return Err(Error::from_thread());
        }
        let buffer = std::slice::from_raw_parts(p.cast::<u16>(), bytes / 2);
        let text = buffer.iter().position(|c| *c == 0).map(|n| String::from_utf16_lossy(&buffer[..n]));
        let _ = GlobalUnlock(h);
        Ok(text.filter(|t| t.len() <= notchee_core::clipboard::MAX_BYTES).map(Raw::Text))
    }
}
/// # Safety
/// the clipboard must be open on this thread.
unsafe fn html() -> Result<Option<String>> {
    // SAFETY: the caller keeps the clipboard open, as this function requires.
    unsafe {
        let html = RegisterClipboardFormatW(w!("HTML Format"));
        if html == 0 || IsClipboardFormatAvailable(html).is_err() {
            return Ok(None);
        }
        let limit = notchee_core::clipboard::MAX_PNG_BYTES / 3 * 4 + 4096;
        Ok(bytes(html, limit)?.map(|b| String::from_utf8_lossy(&b).into_owned()))
    }
}
/// `GlobalSize` may exceed the requested size; trimming is the caller's job.
///
/// # Safety
/// the clipboard must be open on this thread.
unsafe fn bytes(format: u32, limit: usize) -> Result<Option<Vec<u8>>> {
    // SAFETY: the caller keeps the clipboard open and the slice stays within GlobalSize while locked.
    unsafe {
        let h = HGLOBAL(GetClipboardData(format)?.0);
        let size = GlobalSize(h);
        if size == 0 || size > limit {
            return Ok(None);
        }
        let p = GlobalLock(h);
        if p.is_null() {
            return Err(Error::from_thread());
        }
        let out = std::slice::from_raw_parts(p.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(h);
        Ok(Some(out))
    }
}

pub struct Clipboard;

impl crate::app::feature::Feature for Clipboard {
    fn start(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        self.settings(hwnd, settings);
        crate::app::router::on(windows::Win32::UI::WindowsAndMessaging::WM_CLIPBOARDUPDATE, |hwnd, _, _| {
            if changed(hwnd, true) {
                crate::app::shell::with_scene(|s| s.refresh_tools());
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
        crate::app::router::on_timer(TIMER_RETRY, |hwnd, _| {
            if changed(hwnd, false) {
                crate::app::shell::with_scene(|s| s.refresh_tools());
            }
        });
        crate::app::router::on(crate::features::clipboard::image::WM_APP_IMAGE, |_, _, _| {
            let mut changed = false;
            for picture in crate::features::clipboard::image::take() {
                changed |= crate::features::tools::capture_image(picture);
            }
            if changed {
                crate::app::shell::with_scene(|s| s.refresh_tools());
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }

    fn settings(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        listen(hwnd, settings.pages.resolve().shows(notchee_core::tools::Page::Clipboard));
    }

    fn stop(&self, hwnd: HWND) {
        listen(hwnd, false);
    }
}
