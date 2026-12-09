//! encoding a 4K image takes hundreds of ms, so codec work runs on a short-lived thread.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;

use notchee_core::clipboard::{Image, MAX_PIXELS, Thumb};
use notchee_win::window::post;
use windows::Win32::Foundation::{E_FAIL, HGLOBAL, HWND};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::*;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::core::*;

pub const WM_APP_IMAGE: u32 = crate::app::ids::message("image");

pub enum Job {
    Encoded(Vec<u8>),
    Dib(Vec<u8>),
}

static READY: Mutex<Vec<Image>> = Mutex::new(Vec::new());

pub fn submit(hwnd: HWND, job: Job) {
    let raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("clipboard-image".into()).spawn(move || {
        // SAFETY: initialises com once for this fresh thread before any wic call.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let image = match job {
            Job::Encoded(bytes) => decode(bytes),
            Job::Dib(dib) => from_dib(&dib),
        };
        if let Some(image) = image {
            READY.lock().unwrap().push(image);
            post(HWND(raw as _), WM_APP_IMAGE, 0);
        }
    });
}

pub fn take() -> Vec<Image> {
    std::mem::take(&mut READY.lock().unwrap())
}

const THUMB: (u32, u32) = (192, 96);

pub fn hash(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: the calling thread has com initialized.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn frame(wic: &IWICImagingFactory, bytes: &[u8]) -> Result<IWICBitmapFrameDecode> {
    // SAFETY: bytes outlives the stream that reads it and the decoder built on it.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?.GetFrame(0)
    }
}

fn pixels(wic: &IWICImagingFactory, source: &IWICBitmapSource, format: &GUID) -> Result<(u32, u32, Vec<u8>)> {
    // SAFETY: buf holds exactly w * h pixels of four bytes at the stride passed.
    unsafe {
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(source, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h)?;
        let mut buf = vec![0u8; w as usize * h as usize * 4];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut buf)?;
        Ok((w, h, buf))
    }
}

pub fn decode(bytes: Vec<u8>) -> Option<Image> {
    let r = (|| -> Result<Option<Image>> {
        let wic = factory()?;
        let png = if bytes.starts_with(b"\x89PNG") {
            bytes
        } else {
            // SAFETY: wic is a live factory on a com thread.
            let conv = unsafe { wic.CreateFormatConverter()? };
            // SAFETY: the frame and the format guid outlive the call.
            unsafe {
                conv.Initialize(
                    &frame(&wic, &bytes)?,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )?;
            }
            encode_png(&wic, &conv.cast()?, GUID_WICPixelFormat32bppBGRA)?
        };
        let frame = frame(&wic, &png)?;
        let (mut w, mut h) = (0, 0);
        // SAFETY: w and h are locals the call fills.
        unsafe { frame.GetSize(&mut w, &mut h)? };
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
            return Ok(None);
        }
        let k = (THUMB.0 as f32 / w as f32).min(THUMB.1 as f32 / h as f32).min(1.0);
        let (tw, th) = (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1));
        let (_, _, full) = pixels(&wic, &frame.cast()?, &GUID_WICPixelFormat32bppBGRA)?;
        // SAFETY: wic is a live factory on a com thread.
        let scaler = unsafe { wic.CreateBitmapScaler()? };
        // SAFETY: frame is a live decoded frame and the size is plain data.
        unsafe { scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeFant)? };
        let (tw, th, bgra) = pixels(&wic, &scaler.cast()?, &GUID_WICPixelFormat32bppPBGRA)?;
        Ok(Some(Image {
            hash: hash(&full),
            png_hash: hash(&png),
            width: w,
            height: h,
            png,
            thumb: Thumb { width: tw, height: th, bgra },
        }))
    })();
    r.inspect_err(|e| notchee_win::report!("[Clipboard] image decode failed: {e}")).ok().flatten()
}

/// DIB alpha is unreliable, so 24-bit is stored.
pub fn from_dib(dib: &[u8]) -> Option<Image> {
    let word = |at: usize| dib.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let size = word(0)? as usize;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let compression = word(16)?;
    let used = word(32)? as usize;
    let masks = if compression == 3 && size == 40 { 12 } else { 0 };
    let palette = 4 * if used > 0 {
        used
    } else if bits <= 8 {
        1 << bits
    } else {
        0
    };
    let offset = 14 + size + masks + palette;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend(b"BM");
    bmp.extend(((14 + dib.len()) as u32).to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend((offset as u32).to_le_bytes());
    bmp.extend(dib);
    let png = (|| -> Result<Vec<u8>> {
        let wic = factory()?;
        // SAFETY: wic is a live factory on a com thread.
        let conv = unsafe { wic.CreateFormatConverter()? };
        // SAFETY: the frame and the format guid outlive the call.
        unsafe {
            conv.Initialize(
                &frame(&wic, &bmp)?,
                &GUID_WICPixelFormat24bppBGR,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?
        };
        encode_png(&wic, &conv.cast()?, GUID_WICPixelFormat24bppBGR)
    })();
    decode(png.inspect_err(|e| notchee_win::report!("[Clipboard] image to PNG conversion failed: {e}")).ok()?)
}

fn encode_png(wic: &IWICImagingFactory, source: &IWICBitmapSource, mut format: GUID) -> Result<Vec<u8>> {
    // SAFETY: the stream owns its memory and the copy reads only the len bytes the encoder wrote, while it is locked.
    unsafe {
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or_else(|| Error::from(E_FAIL))?;
        frame.Initialize(options.as_ref())?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        frame.SetSize(w, h)?;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut len = 0u64;
        stream.Seek(0, STREAM_SEEK_CUR, Some(&mut len))?;
        let memory = GetHGlobalFromStream(&stream)?;
        let ptr = GlobalLock(memory);
        if ptr.is_null() {
            return Err(Error::from_thread());
        }
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), len as usize).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(bytes)
    }
}

pub fn to_dib(png: &[u8]) -> Option<Vec<u8>> {
    let r = (|| -> Result<Vec<u8>> {
        let wic = factory()?;
        let (w, h, bgra) = pixels(&wic, &frame(&wic, png)?.cast()?, &GUID_WICPixelFormat32bppBGRA)?;
        let mut dib = Vec::with_capacity(40 + bgra.len());
        for v in [40u32, w, h] {
            dib.extend(v.to_le_bytes());
        }
        dib.extend(1u16.to_le_bytes());
        dib.extend(32u16.to_le_bytes());
        dib.extend(0u32.to_le_bytes());
        dib.extend((bgra.len() as u32).to_le_bytes());
        dib.extend([0; 16]);
        for row in bgra.chunks_exact(w as usize * 4).rev() {
            dib.extend(row);
        }
        Ok(dib)
    })();
    r.inspect_err(|e| notchee_win::report!("[Clipboard] image clipboard preparation failed: {e}")).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dib_round_trips_through_png() {
        // SAFETY: initialises com for the test thread before any wic call.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let (w, h) = (3u32, 2u32);
        let mut dib = Vec::new();
        for v in [40u32, w, h] {
            dib.extend(v.to_le_bytes());
        }
        dib.extend(1u16.to_le_bytes());
        dib.extend(32u16.to_le_bytes());
        dib.extend([0; 24]);
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| [i as u8 * 10, 20, 30, 255]).collect();
        dib.extend(&pixels);
        let image = from_dib(&dib).expect("decoded");
        assert_eq!((image.width, image.height), (w, h));
        assert_eq!(image.png[1..4], *b"PNG");
        assert_eq!(image.png_hash, hash(&image.png));
        let top_down: Vec<u8> = pixels.chunks_exact(w as usize * 4).rev().flatten().copied().collect();
        assert_eq!(image.hash, hash(&top_down), "identity is the pixels, not the encoding");
        assert_eq!((image.thumb.width, image.thumb.height), (w, h), "small images are not scaled up");
        let back = to_dib(&image.png).expect("encoded");
        assert_eq!(u32::from_le_bytes(back[4..8].try_into().unwrap()), w);
        assert_eq!(back[40..], pixels[..], "bottom-up rows come back unchanged");
    }
}
