use std::collections::HashMap;
use std::time::Instant;

use notchee_core::content::{Button, ContentLayout, HudLayout, MAX_SHORTCUTS, Rect};
use notchee_core::island::Metrics;
use notchee_core::media::{Controls, NowPlaying, Status, Timeline};
use notchee_core::menu::{self, MenuLayout};
use notchee_core::mixer::AppVolume;
use notchee_core::notice::{LockKey, Notice};
use notchee_core::t;
use notchee_core::volume::Volume;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{DeleteObject, HMONITOR, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

mod clipboard;
mod glow;
mod hud;
mod media;
mod mixer;
mod pages;
mod pill;
mod popup;
mod shelf;
mod system;
mod timer;
mod usage;

use notchee_win::icon;

use crate::scene::menu::Line;

#[cfg(feature = "dev")]
pub const PIXEL_FORMAT: D2D1_PIXEL_FORMAT =
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };

// titles arrive in any language, so text formats use a neutral locale rather than the ui language.
const LOCALE: PCWSTR = w!("en-us");

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

/// on Optimus laptops drawing on another adapter copies every frame between GPUs, a classic stutter.
fn adapter_for(monitor: HMONITOR) -> Option<IDXGIAdapter1> {
    // SAFETY: dxgi enumeration on a fresh factory takes plain indices.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        for i in 0.. {
            let adapter = factory.EnumAdapters1(i).ok()?;
            for j in 0.. {
                let Ok(output) = adapter.EnumOutputs(j) else { break };
                if output.GetDesc().is_ok_and(|d| d.Monitor == monitor) {
                    return Some(adapter);
                }
            }
        }
        None
    }
}

#[cfg(feature = "dev")]
pub fn adapter_name(device: &ID3D11Device) -> String {
    // SAFETY: device is a live d3d device and the description is cut at its nul.
    unsafe {
        let Ok(dxgi) = device.cast::<IDXGIDevice>() else {
            return String::new();
        };
        let Ok(desc) = dxgi.GetAdapter().and_then(|a| a.GetDesc()) else {
            return String::new();
        };
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        String::from_utf16_lossy(&desc.Description[..end])
    }
}

pub fn create_d3d(monitor: Option<HMONITOR>) -> Result<ID3D11Device> {
    let adapter: Option<IDXGIAdapter> = monitor.and_then(adapter_for).and_then(|a| a.cast().ok());
    let mut device = None;
    let attempts =
        [(adapter.as_ref(), D3D_DRIVER_TYPE_UNKNOWN), (None, D3D_DRIVER_TYPE_HARDWARE), (None, D3D_DRIVER_TYPE_WARP)];
    for (adapter, driver) in attempts {
        if driver == D3D_DRIVER_TYPE_UNKNOWN && adapter.is_none() {
            continue;
        }
        // driver background threads don't help sparse drawing and only cost memory.
        // SAFETY: device is an out-parameter local and the adapter, when given, is live.
        let r = unsafe {
            D3D11CreateDevice(
                adapter,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        };
        if r.is_ok() && device.is_some() {
            break;
        }
    }
    device.ok_or_else(|| Error::from(E_FAIL))
}

#[cfg(feature = "dev")]
pub fn create_warp() -> Result<ID3D11Device> {
    let mut device = None;
    // SAFETY: device is an out-parameter local.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| Error::from(E_FAIL))
}

fn font_family(dwrite: &IDWriteFactory, preferred: PCWSTR, fallback: PCWSTR) -> PCWSTR {
    // SAFETY: coll and the out-parameters are locals and the family names are static wide strings.
    unsafe {
        let mut coll = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_ok()
            && let Some(coll) = coll
        {
            let (mut idx, mut exists) = (0u32, BOOL(0));
            if coll.FindFamilyName(preferred, &mut idx, &mut exists).is_ok() && exists.as_bool() {
                return preferred;
            }
        }
        fallback
    }
}

fn text_layout(dwrite: &IDWriteFactory, format: &IDWriteTextFormat, text: &str) -> Result<IDWriteTextLayout> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
    unsafe { dwrite.CreateTextLayout(&wide, format, 300.0, 40.0) }
}

const CARD_ALPHA: u8 = 22;

struct Brushes {
    body: ID2D1SolidColorBrush,
    title: ID2D1SolidColorBrush,
    subtitle: ID2D1SolidColorBrush,
    track: ID2D1SolidColorBrush,
    fill: ID2D1SolidColorBrush,
    accent: ID2D1SolidColorBrush,
    card: ID2D1SolidColorBrush,
    cover: ID2D1LinearGradientBrush,
}

pub struct Painter {
    factory: ID2D1Factory1,
    pub device: ID2D1Device,
    pub dc: ID2D1DeviceContext,
    dwrite: IDWriteFactory,
    title_format: IDWriteTextFormat,
    subtitle_format: IDWriteTextFormat,
    icon_format: IDWriteTextFormat,
    side_format: IDWriteTextFormat,
    number_format: IDWriteTextFormat,
    card_format: IDWriteTextFormat,
    percent_format: IDWriteTextFormat,
    title: IDWriteTextLayout,
    subtitle: IDWriteTextLayout,
    brushes: Brushes,
    palette: notchee_core::theme::Palette,
    media: Option<MediaView>,
    icons: HashMap<String, Option<ID2D1Bitmap1>>,
    files: HashMap<std::sync::Arc<str>, Option<ID2D1Bitmap1>>,
    clips: HashMap<u64, Option<ID2D1Bitmap1>>,
    usage: Vec<(notchee_core::usage::Tool, notchee_core::usage::Usage)>,
    usage_shown: notchee_core::settings::UsageSettings,
    volume: Option<Volume>,
    brightness: Option<u8>,
    shortcuts: Vec<String>,
    pinned: bool,
    page_bars: bool,
    progress: bool,
    scene_ring: bool,
    mixer: bool,
    mixer_open: bool,
    brightness_slider: bool,
    strip_bright: bool,
    banner: (String, String),
}

struct MediaView {
    present: bool,
    playing: bool,
    timeline: Option<Timeline>,
    controls: Controls,
    cover: Option<ID2D1Bitmap1>,
    badge: Option<ID2D1Bitmap1>,
}

const GLYPH_PREV: &str = "\u{F8AC}";
const GLYPH_NEXT: &str = "\u{F8AD}";
const GLYPH_PLAY: &str = "\u{F5B0}";
const GLYPH_PAUSE: &str = "\u{F8AE}";
const GLYPH_MUSIC: &str = "\u{E8D6}";
const GLYPH_APP: &str = "\u{E71D}";
const GLYPH_PIN: &str = "\u{E718}";
const GLYPH_SETTINGS: &str = "\u{E713}";
const GLYPH_CLOSE: &str = "\u{E711}";
const GLYPH_FILE: &str = "\u{E7C3}";
const GLYPH_CHECK: &str = "\u{E73E}";
const GLYPH_BRIGHTNESS: &str = "\u{E706}";
const GLYPH_MIXER: &str = "\u{E9E9}";

pub fn volume_glyph(v: Option<Volume>) -> &'static str {
    match v {
        Some(v) if v.is_silent() => "\u{E74F}",
        Some(v) if v.level < 0.34 => "\u{E993}",
        Some(v) if v.level < 0.67 => "\u{E994}",
        _ => "\u{E995}",
    }
}

fn wic() -> Result<IWICImagingFactory> {
    // SAFETY: com is initialized on the painting thread before the factory is created.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

fn to_d2d(dc: &ID2D1DeviceContext, wic: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<ID2D1Bitmap1> {
    // SAFETY: wic and source are live and the converter is used only within this call.
    unsafe {
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            source,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeMedianCut,
        )?;
        dc.CreateBitmapFromWicBitmap(&converter, None)
    }
}

fn decode_cover(dc: &ID2D1DeviceContext, bytes: &[u8]) -> Result<ID2D1Bitmap1> {
    let wic = wic()?;
    // SAFETY: bytes outlives the stream that reads it and the decoder built on it.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
        to_d2d(dc, &wic, &decoder.GetFrame(0)?.cast()?)
    }
}

fn load_icon(dc: &ID2D1DeviceContext, app: &str) -> Option<ID2D1Bitmap1> {
    to_bitmap(dc, icon::app_icon(app, 64)?, app)
}

fn to_bitmap(dc: &ID2D1DeviceContext, hbmp: windows::Win32::Graphics::Gdi::HBITMAP, app: &str) -> Option<ID2D1Bitmap1> {
    // SAFETY: hbmp is a bitmap this function owns until it deletes it below.
    let bmp = wic().and_then(|wic| unsafe {
        let src = wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
        to_d2d(dc, &wic, &src.cast()?)
    });
    // SAFETY: hbmp is owned here and deleted once after the copy.
    unsafe {
        let _ = DeleteObject(hbmp.into());
    }
    bmp.inspect_err(|e| {
        notchee_win::report!("[Render] icon conversion failed ({}): {e}", crate::features::shortcut::shown(app))
    })
    .ok()
}

impl Painter {
    pub fn new(dxgi_device: &IDXGIDevice, title: &str, subtitle: &str) -> Result<Self> {
        // SAFETY: factories and the device context are created on the painting thread from a live dxgi device.
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(dxgi_device)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let family = font_family(&dwrite, w!("Segoe UI Variable Text"), w!("Segoe UI"));
            let format = |weight, size| {
                dwrite.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    LOCALE,
                )
            };
            let title_format = format(DWRITE_FONT_WEIGHT_SEMI_BOLD, 15.0)?;
            let subtitle_format = format(DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
            for f in [&title_format, &subtitle_format] {
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                f.SetTrimming(&trimming, &dwrite.CreateEllipsisTrimmingSign(f)?)?;
            }
            let icons = font_family(&dwrite, w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"));
            let glyphs = |size| -> Result<IDWriteTextFormat> {
                let f = dwrite.CreateTextFormat(
                    icons,
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    LOCALE,
                )?;
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            };
            let icon_format = glyphs(15.0)?;
            let side_format = glyphs(18.0)?;
            let number_format = format(DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.0)?;
            number_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            number_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let percent_format = format(DWRITE_FONT_WEIGHT_NORMAL, 12.0)?;
            percent_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            percent_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let card_format = format(DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.0)?;
            card_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            card_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            card_format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                },
                &dwrite.CreateEllipsisTrimmingSign(&card_format)?,
            )?;

            let brush = |c: D2D1_COLOR_F| dc.CreateSolidColorBrush(&c, None);
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: rgba(255, 94, 98, 1.0) },
                D2D1_GRADIENT_STOP { position: 1.0, color: rgba(140, 82, 255, 1.0) },
            ];
            let stops = dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
            )?;
            let cover = dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: 0.0, Y: 0.0 },
                    endPoint: Vector2 { X: 52.0, Y: 52.0 },
                },
                None,
                &stops,
            )?;
            let palette = crate::scene::theme::current();
            let brushes = Brushes {
                body: brush(crate::scene::theme::d2d(palette.body.alpha(255)))?,
                title: brush(crate::scene::theme::d2d(palette.ink.alpha(255)))?,
                subtitle: brush(crate::scene::theme::d2d(palette.ink.alpha(140)))?,
                track: brush(crate::scene::theme::d2d(palette.ink.alpha(46)))?,
                fill: brush(crate::scene::theme::d2d(palette.accent_mid().alpha(235)))?,
                accent: brush(crate::scene::theme::d2d(palette.accent_mid()))?,
                card: brush(crate::scene::theme::d2d(palette.ink.alpha(CARD_ALPHA)))?,
                cover,
            };

            Ok(Self {
                title: text_layout(&dwrite, &title_format, title)?,
                subtitle: text_layout(&dwrite, &subtitle_format, subtitle)?,
                factory,
                device,
                dc,
                dwrite,
                title_format,
                subtitle_format,
                icon_format,
                side_format,
                number_format,
                card_format,
                percent_format,
                brushes,
                palette,
                media: None,
                icons: HashMap::new(),
                files: HashMap::new(),
                clips: HashMap::new(),
                usage: Vec::new(),
                usage_shown: Default::default(),
                volume: None,
                brightness: None,
                shortcuts: Vec::new(),
                pinned: false,
                page_bars: false,
                progress: true,
                scene_ring: false,
                mixer: false,
                mixer_open: false,
                brightness_slider: true,
                strip_bright: false,
                banner: (String::new(), String::new()),
            })
        }
    }

    pub fn set_page_bars(&mut self, on: bool) {
        self.page_bars = on;
    }

    pub fn page_bars(&self) -> bool {
        self.page_bars
    }

    /// the scene draws the timer page's arc itself; the snapshot leaves it to the painter.
    pub fn set_scene_ring(&mut self) {
        self.scene_ring = true;
    }

    pub fn set_progress(&mut self, on: bool) {
        self.progress = on;
    }

    pub fn progress(&self) -> bool {
        self.progress
    }

    pub fn set_mixer(&mut self, on: bool) {
        self.mixer = on;
    }

    pub fn mixer(&self) -> bool {
        self.mixer
    }

    pub fn set_mixer_open(&mut self, on: bool) {
        self.mixer_open = on;
    }

    pub fn set_brightness_slider(&mut self, on: bool) {
        self.brightness_slider = on;
    }

    pub fn set_strip_bright(&mut self, on: bool) {
        self.strip_bright = on;
    }

    pub fn layout(&self, m: &Metrics) -> ContentLayout {
        ContentLayout::new(m, self.shortcuts.len())
            .with_bars(self.page_bars)
            .with_mixer(self.mixer, self.has_brightness())
    }

    pub fn palette(&self) -> notchee_core::theme::Palette {
        self.palette
    }

    #[cfg(feature = "dev")]
    pub fn set_palette(&mut self, p: notchee_core::theme::Palette) {
        self.palette = p;
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            self.brushes.body.SetColor(&crate::scene::theme::d2d(p.body));
            self.brushes.title.SetColor(&crate::scene::theme::d2d(p.ink));
            self.brushes.subtitle.SetColor(&crate::scene::theme::d2d(p.ink.alpha(140)));
            self.brushes.track.SetColor(&crate::scene::theme::d2d(p.ink.alpha(46)));
            self.brushes.fill.SetColor(&crate::scene::theme::d2d(p.accent_mid().alpha(235)));
            self.brushes.accent.SetColor(&crate::scene::theme::d2d(p.accent_mid()));
            self.brushes.card.SetColor(&crate::scene::theme::d2d(p.ink.alpha(CARD_ALPHA)));
        }
    }

    pub fn set_body(&mut self, c: notchee_core::theme::Color) {
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            self.brushes.body.SetColor(&crate::scene::theme::d2d(c));
        }
    }

    pub fn set_subtitle(&mut self, text: &str) -> Result<()> {
        self.subtitle = text_layout(&self.dwrite, &self.subtitle_format, text)?;
        Ok(())
    }

    pub fn set_title(&mut self, text: &str) -> Result<()> {
        self.title = text_layout(&self.dwrite, &self.title_format, text)?;
        Ok(())
    }

    pub fn set_volume(&mut self, v: Option<Volume>) {
        self.volume = v;
    }

    pub fn set_brightness(&mut self, b: Option<u8>) {
        self.brightness = b;
    }

    pub fn set_pinned(&mut self, on: bool) {
        self.pinned = on;
    }

    pub(super) fn draw_glyph(&self, dc: &ID2D1DeviceContext, glyph: &str, rect: Rect, brush: &ID2D1SolidColorBrush) {
        self.draw_glyph_in(dc, glyph, &self.icon_format, rect, brush);
    }

    pub(super) fn draw_glyph_in(
        &self,
        dc: &ID2D1DeviceContext,
        glyph: &str,
        format: &IDWriteTextFormat,
        rect: Rect,
        brush: &ID2D1SolidColorBrush,
    ) {
        let wide: Vec<u16> = glyph.encode_utf16().collect();
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.DrawText(
                &wide,
                format,
                &D2D_RECT_F { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    pub(super) fn draw_small_glyph(
        &self,
        dc: &ID2D1DeviceContext,
        glyph: &str,
        rect: Rect,
        brush: &ID2D1SolidColorBrush,
    ) {
        let family = font_family(&self.dwrite, w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"));
        // SAFETY: directwrite calls on the painter's live factory, with arguments that outlive the call.
        unsafe {
            let Ok(f) = self.dwrite.CreateTextFormat(
                family,
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                8.0,
                LOCALE,
            ) else {
                return;
            };
            let _ = f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            dc.DrawText(
                &glyph.encode_utf16().collect::<Vec<_>>(),
                &f,
                &D2D_RECT_F { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// a 1-unit vertical strip tucks under the body to hide the seam.
    pub fn draw_ear(&self, dc: &ID2D1DeviceContext, e: f32, right: bool, base: Matrix3x2) -> Result<()> {
        let geom = self.ear_geometry(e, right)?;
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.SetTransform(&base);
            dc.FillGeometry(&geom, &self.brushes.body, None);
        }
        Ok(())
    }

    /// the concave piece joining the body to the screen edge, in DIPs.
    pub fn ear_geometry(&self, e: f32, right: bool) -> Result<ID2D1PathGeometry1> {
        // SAFETY: the geometry and its sink are local and closed before returning.
        unsafe {
            let geom = self.factory.CreatePathGeometry()?;
            let sink = geom.Open()?;
            let arc = |to: Vector2| D2D1_ARC_SEGMENT {
                point: to,
                size: D2D_SIZE_F { width: e, height: e },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            let p = |x: f32, y: f32| Vector2 { X: x, Y: y };
            sink.BeginFigure(p(0.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(p(e + 1.0, 0.0));
            if right {
                sink.AddArc(&arc(p(1.0, e)));
                sink.AddLine(p(0.0, e));
            } else {
                sink.AddLine(p(e + 1.0, e));
                sink.AddLine(p(e, e));
                sink.AddArc(&arc(p(0.0, 0.0)));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(geom)
        }
    }
}
