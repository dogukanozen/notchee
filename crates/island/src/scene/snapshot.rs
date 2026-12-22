//! `--snapshot <dir>`: draws what the island paints into its surfaces (header, Media page, side pages, HUD,
//! cards, live pill) to PNGs with the same calls the scene makes. Shapes the compositor draws (body, sliders,
//! dots, sound bars, button backdrops) are not in them.

use notchee_core::usage::{Span, Tool};
use std::mem::ManuallyDrop;
use std::path::Path;
use std::time::Instant;

use notchee_core::content::{PERCENT_GAP, PERCENT_WIDTH, PILL_COVER_RADIUS, Part, PillPlan, Rect};
use notchee_core::island::Metrics;
use notchee_core::media::{Controls, NowPlaying, Status, Timeline};
use notchee_core::settings::PageSettings;
use notchee_core::tools::Page;
use notchee_core::volume::Volume;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::core::*;
use windows_numerics::Matrix3x2;

use crate::scene::paint::{PIXEL_FORMAT, Painter, create_d3d};

const GAP: usize = 6;
const SCALE: f32 = 2.0;

struct Frame {
    w: usize,
    h: usize,
    rgb: Vec<u8>,
}

impl Frame {
    /// keeps the top rows, for surfaces shorter than the canvas.
    fn crop(mut self, height: f32) -> Self {
        let rows = ((height * SCALE).ceil() as usize).min(self.h);
        self.rgb.truncate(self.w * rows * 3);
        self.h = rows;
        self
    }
}

/// an offscreen canvas the size of the island's, drawn the way `compose::draw` draws a surface.
struct Canvas {
    painter: Painter,
    target: ID2D1Bitmap1,
    readback: ID2D1Bitmap1,
    w: usize,
    h: usize,
}

impl Canvas {
    fn new(m: &Metrics) -> Result<Self> {
        let d3d = create_d3d(None)?;
        let painter = Painter::new(&d3d.cast::<IDXGIDevice>()?, "Notchee", "")?;
        let (cw, ch) = m.canvas_size();
        let (w, h) = ((cw * SCALE).ceil() as u32, (ch * SCALE).ceil() as u32);
        let dpi = 96.0 * SCALE;
        let props = |options| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: PIXEL_FORMAT,
            dpiX: dpi,
            dpiY: dpi,
            bitmapOptions: options,
            colorContext: ManuallyDrop::new(None),
        };
        let size = D2D_SIZE_U { width: w, height: h };
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            let target = painter.dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))?;
            let readback = painter.dc.CreateBitmap(
                size,
                None,
                0,
                &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW),
            )?;
            painter.dc.SetTarget(&target);
            painter.dc.SetDpi(dpi, dpi);
            Ok(Self { painter, target, readback, w: w as usize, h: h as usize })
        }
    }

    /// draws on a transparent canvas and lays the result over the body color, as the compositor does.
    fn draw(&mut self, paint: impl FnOnce(&Painter, &ID2D1DeviceContext, Matrix3x2)) -> Result<Frame> {
        let dc = self.painter.dc.clone();
        // SAFETY: direct2d calls on the painter's live interfaces, with arguments that outlive the call.
        unsafe {
            dc.BeginDraw();
            dc.SetTransform(&Matrix3x2::identity());
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            paint(&self.painter, &dc, Matrix3x2::identity());
            dc.SetTransform(&Matrix3x2::identity());
            dc.EndDraw(None, None)?;
        }
        self.read()
    }

    fn read(&mut self) -> Result<Frame> {
        let body = self.painter.palette().body;
        let back = [body.r, body.g, body.b];
        let mut rgb = vec![0u8; self.w * self.h * 3];
        // SAFETY: each row read lies inside the mapped bitmap of self.h rows at map.pitch, unmapped after reading.
        unsafe {
            self.readback.CopyFromBitmap(None, &self.target, None)?;
            let map = self.readback.Map(D2D1_MAP_OPTIONS_READ)?;
            for y in 0..self.h {
                let row = std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize), self.w * 4);
                for x in 0..self.w {
                    let [b, g, r, a] = [row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]];
                    let inv = 255 - a as u32;
                    let o = (y * self.w + x) * 3;
                    for (i, c) in [r, g, b].into_iter().enumerate() {
                        rgb[o + i] = (c as u32 + back[i] as u32 * inv / 255).min(255) as u8;
                    }
                }
            }
            self.readback.Unmap()?;
        }
        Ok(Frame { w: self.w, h: self.h, rgb })
    }
}

pub fn run(dir: &Path) -> Result<()> {
    // app icons come from the shell, so this thread must be STA like the window thread.
    // SAFETY: initialises com for this thread before any shell call.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    std::fs::create_dir_all(dir).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    write(&dir.join("media@2x.png"), &media_sheet()?)?;
    write(&dir.join("pages-dark@2x.png"), &page_sheet(false)?)?;
    write(&dir.join("pages-light@2x.png"), &page_sheet(true)?)?;
    write(&dir.join("cards@2x.png"), &card_sheet()?)?;
    write(&dir.join("mixer@2x.png"), &mixer_sheet()?)?;
    println!("output: {}", dir.display());
    Ok(())
}

fn playing() -> NowPlaying {
    NowPlaying {
        source: "snapshot".into(),
        app: "Chrome".into(),
        title: "Blinding Lights".into(),
        artist: "The Weeknd".into(),
        status: Status::Playing,
        timeline: Some(Timeline { duration: 200.0, position: 70.0, rate: 1.0, at: Instant::now() }),
        controls: Controls { play: true, pause: true, next: true, prev: true, seek: true },
        cover: None,
        sources: 3,
        index: 1,
    }
}

/// the Media page as its surfaces stack: header, content, track row, elapsed time and shortcut icons.
fn media_page(p: &Painter, dc: &ID2D1DeviceContext, m: &Metrics, base: Matrix3x2, np: Option<&NowPlaying>) {
    let pages = PageSettings::default().resolve();
    p.draw_header(dc, m, base, Page::Media, &pages, None);
    p.draw_content(dc, m, base);
    p.draw_track(dc, m, base);
    let l = p.layout(m);
    if let Some(tl) = np.and_then(|n| n.timeline) {
        let r = l.elapsed;
        let area = Rect { left: 0.0, top: 0.0, right: r.width(), bottom: r.height() };
        p.draw_elapsed(dc, area, &tl.elapsed_text(tl.position), Matrix3x2::translation(r.left, r.top) * base);
    }
    for (i, r) in l.shortcuts().iter().enumerate() {
        let area = Rect { left: 0.0, top: 0.0, right: r.width(), bottom: r.height() };
        p.draw_shortcut(dc, i, area, Matrix3x2::translation(r.left, r.top) * base);
    }
}

fn media_sheet() -> Result<Frame> {
    let mut apps = crate::app::settings::current().shortcuts.apps;
    if apps.is_empty() {
        apps = [
            "Microsoft.Windows.Explorer",
            "Chrome",
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
            "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        ]
        .map(String::from)
        .to_vec();
    }
    let np = playing();
    let m = Metrics::default();
    let mut frames = Vec::new();
    for n in [apps.len().min(3), apps.len()] {
        let mut c = Canvas::new(&m)?;
        c.painter.set_shortcuts(&apps[..n]);
        c.painter.set_volume(Some(Volume { level: 0.6, muted: false }));
        c.painter.set_media(Some(&np))?;
        c.painter.set_pinned(n == apps.len());
        c.painter.set_brightness((n == apps.len()).then_some(70));
        c.painter.set_page_bars(n == apps.len());
        frames.push(c.draw(|p, dc, base| media_page(p, dc, &m, base, Some(&np)))?);
    }
    let mut c = Canvas::new(&m)?;
    c.painter.set_media(None)?;
    frames.push(c.draw(|p, dc, base| media_page(p, dc, &m, base, None))?);

    // the live pill's surfaces: the cover, the banner beside it, then the usage left both ways round a ring.
    let mut c = Canvas::new(&m)?;
    c.painter.set_media(Some(&np))?;
    let (item, (_, text_width)) = (Part::item(&m), PillPlan::banner_text(&m));
    frames.push(
        c.draw(|p, dc, base| {
            p.draw_pill_cover(dc, Rect { left: 0.0, top: 0.0, right: item, bottom: item }, PILL_COVER_RADIUS, base);
            let area = Rect { left: 0.0, top: 0.0, right: text_width, bottom: m.live.1 };
            p.draw_banner(dc, area, Matrix3x2::translation(item + 8.0, 0.0) * base);
            let mut x = item + 8.0 + text_width + 8.0;
            for (left, trailing) in [(62, false), (100, false), (8, true), (100, true)] {
                let r = Rect {
                    left: 0.0,
                    top: (m.live.1 - item) * 0.5,
                    right: PERCENT_WIDTH,
                    bottom: (m.live.1 + item) * 0.5,
                };
                p.draw_percent(dc, r, left, trailing, Matrix3x2::translation(x, 0.0) * base);
                x += PERCENT_WIDTH + PERCENT_GAP + 4.0;
            }
        })?
        .crop(m.live.1.max(item)),
    );
    Ok(stack(&frames))
}

/// the Media page with the mixer button lit, then the popup with more apps than rows fit, one app muted, and
/// with no app. The popup's body and sliders are compositor shapes.
fn mixer_sheet() -> Result<Frame> {
    use notchee_core::mixer::{AppVolume, PopupLayout, ROWS};
    let app = |app: &str, name: &str, level: f32, muted: bool| AppVolume {
        app: app.into(),
        name: name.into(),
        volume: Volume { level, muted },
        active: true,
    };
    let apps = [
        app("chrome.exe", "Google Chrome", 0.65, false),
        app("Spotify.exe", "Spotify", 0.1, false),
        app("Discord.exe", "Discord", 1.0, false),
        app("claude.exe", "Claude", 1.0, true),
        app("explorer.exe", "Windows Explorer", 0.4, false),
        app("msedgewebview2.exe", "Microsoft Edge WebView2", 1.0, false),
        app("RtkUWP.exe", "Realtek Audio Console", 1.0, false),
    ];
    let np = playing();
    let m = Metrics::default();
    let mut c = Canvas::new(&m)?;
    c.painter.set_volume(Some(Volume { level: 0.6, muted: false }));
    c.painter.set_media(Some(&np))?;
    c.painter.set_brightness(Some(70));
    c.painter.set_mixer(true);
    c.painter.set_mixer_open(true);
    let mut frames = vec![c.draw(|p, dc, base| media_page(p, dc, &m, base, Some(&np)))?];
    for shown in [&apps[..], &apps[1..2], &apps[..0]] {
        let l = PopupLayout::new(shown.len());
        let rows = &shown[..shown.len().min(ROWS)];
        // a canvas tall enough for the popup.
        let mut c = Canvas::new(&Metrics { expanded: (m.expanded.0, l.height), ..m })?;
        c.painter.load_icons(rows);
        frames
            .push(c.draw(|p, dc, base| p.draw_mixer(dc, &l, rows, l.scrollbar(0, shown.len()), base))?.crop(l.height));
    }
    Ok(stack(&frames))
}

fn page_sheet(light: bool) -> Result<Frame> {
    use notchee_core::settings::Theme;
    use notchee_core::tools::{ClockPart, Entry, Hit};
    let m = Metrics::default();
    let mut c = Canvas::new(&m)?;
    c.painter.set_palette(notchee_core::theme::Palette::resolve(if light { Theme::Light } else { Theme::Dark }, false));
    c.painter.set_media(None)?;
    c.painter.set_shortcuts(&crate::app::settings::current().shortcuts.apps);
    c.painter.set_volume(Some(Volume { level: 0.45, muted: false }));
    let mut state = crate::features::tools::State::default();
    state.pages = PageSettings { hidden: Vec::new(), ..PageSettings::default() }.resolve();
    for text in [
        "sample@example.com",
        "https://example.com/proje",
        "cargo test -p notchee-core",
        "Meeting notes — second line\nNext step",
    ] {
        state.history.push(text.into());
    }
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    if let Some(image) = std::fs::read(format!("{windows}\\Web\\Wallpaper\\Windows\\img0.jpg"))
        .ok()
        .and_then(crate::features::clipboard::image::decode)
    {
        state.history.push_image(image);
        state.history.push("sample@example.com".into());
    }
    c.painter.set_clips(state.history.items());
    state.shelf.add(
        [
            "Web\\Wallpaper\\Windows\\img0.jpg",
            "System32\\drivers\\etc",
            "missing-file.pdf",
            "long-named-presentation-file-2026-final-version.pptx",
            "win.ini",
        ]
        .map(|f| format!("{windows}\\{f}")),
    );
    state.shelf.check(|p| !p.ends_with(".pdf"));
    state.selected = state.shelf.items().get(3).map(|f| f.path.clone());
    state.copied_file = state.selected.clone();
    c.painter.set_shelf(state.shelf.items());

    let mut frames = Vec::new();
    let mut page = |c: &mut Canvas, page: Page, state: &crate::features::tools::State, hover: Option<Hit>| {
        c.draw(|p, dc, base| {
            p.draw_header(dc, &m, base, page, &state.pages, hover);
            p.draw_tools(dc, &m, base, &crate::features::tools::View { page, state, hover });
        })
        .map(|f| frames.push(f))
    };
    page(&mut c, Page::Shelf, &state, Some(Hit::File(0)))?;
    state.selected = None;
    state.copied_file = None;
    state.dropping = Some(Page::Media);
    page(&mut c, Page::Shelf, &state, Some(Hit::RemoveFile(1)))?;
    state.dropping = None;
    page(&mut c, Page::Clipboard, &state, None)?;
    page(&mut c, Page::Timer, &state, None)?;
    page(&mut c, Page::Timer, &state, Some(Hit::Clock(ClockPart::Minutes)))?;
    let mut entry = Entry::default();
    entry.push('3');
    entry.push('0');
    state.entry = Some(entry);
    page(&mut c, Page::Timer, &state, None)?;
    state.entry = None;
    let memory =
        |gb: f64| notchee_core::system::Memory { used: (gb * (1u64 << 30) as f64) as u64, total: 16_861_143_040 };
    let (mut idle, mut kernel) = (0, 0);
    for i in 0..=notchee_core::system::SAMPLES {
        if i == 3 {
            page(&mut c, Page::System, &state, None)?;
        }
        let busy = 0.22 + 0.12 * (i as f64 * 0.7).sin() + if i % 17 == 9 { 0.35 } else { 0.0 };
        kernel += 1000;
        idle += ((1.0 - busy) * 1000.0) as u64;
        let times = notchee_core::system::CpuTimes { idle, kernel, user: 0 };
        state.usage.sample(Some(times), Some(memory(8.2 + i as f64 * 0.004)));
    }
    page(&mut c, Page::System, &state, None)?;
    page(&mut c, Page::Usage, &state, None)?;
    let mut usage = usage_sample();
    c.painter.set_usage(usage.clone());
    page(&mut c, Page::Usage, &state, None)?;
    usage.push(grok_sample());
    c.painter.set_usage(usage);
    page(&mut c, Page::Usage, &state, None)?;
    Ok(stack(&frames))
}

/// Claude busy, Codex idle in its five-hour window, Antigravity with both Gemini and other models active.
fn usage_sample() -> Vec<(Tool, notchee_core::usage::Usage)> {
    use notchee_core::usage::{Usage, Window, Windows};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let w = |used: f32, secs: u64| Some(Window { used, resets_at: Some(now + secs) });
    vec![
        (Tool::Claude, Usage { five_hour: w(38.0, 7_200), weekly: w(17.0, 200_000), ..Usage::default() }),
        (Tool::Codex, Usage { five_hour: None, weekly: w(10.0, 400_000), ..Usage::default() }),
        (
            Tool::Antigravity,
            Usage {
                gemini: Windows { five_hour: w(3.0, 7_200), weekly: w(72.0, 220_000) },
                other: Windows { five_hour: None, weekly: w(21.0, 225_000) },
                ..Usage::default()
            },
        ),
    ]
}

/// the fourth tool, which narrows the others' cards; its month ends more than a week away.
fn grok_sample() -> (Tool, notchee_core::usage::Usage) {
    use notchee_core::usage::{Monthly, Usage, Window};
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let w = |used: f32| Some(Window { used, resets_at: Some(now + 1_900_000) });
    (Tool::Grok, Usage { monthly: Monthly { cursor: w(0.3), other: w(46.0) }, ..Usage::default() })
}

fn card_sheet() -> Result<Frame> {
    use notchee_core::notice::{LockKey, Notice};
    let m = Metrics::default();
    let mut c = Canvas::new(&m)?;
    c.painter.set_volume(Some(Volume { level: 0.45, muted: false }));
    c.painter.set_brightness(Some(70));
    let device = |connected| Notice::Device { name: "Galaxy Buds3 (4E51)".into(), connected };
    let mut frames = Vec::new();
    for n in [
        Notice::Volume,
        Notice::Brightness,
        Notice::Charging { percent: 80 },
        Notice::LowBattery { percent: 20 },
        device(true),
        device(false),
        Notice::Lock { key: LockKey::Caps, on: true },
        Notice::Lock { key: LockKey::Num, on: false },
        Notice::Capture { camera: false, app: "Microsoft Teams".into() },
        Notice::Capture { camera: true, app: "Discord".into() },
        Notice::Usage { tool: Tool::Claude, span: Span::FiveHour, remaining: 60, resets_at: Some(1_793_180_999) },
        Notice::Usage { tool: Tool::Codex, span: Span::FiveHour, remaining: 10, resets_at: Some(1_793_180_999) },
        Notice::Usage { tool: Tool::Claude, span: Span::Weekly, remaining: 20, resets_at: Some(1_793_476_800) },
        Notice::UsageRenewed { tool: Tool::Codex },
        Notice::Usage {
            tool: Tool::Antigravity,
            span: Span::GeminiFiveHour,
            remaining: 10,
            resets_at: Some(1_793_180_999),
        },
        Notice::Usage {
            tool: Tool::Antigravity,
            span: Span::OtherFiveHour,
            remaining: 10,
            resets_at: Some(1_793_180_999),
        },
        Notice::Usage { tool: Tool::Grok, span: Span::CursorMonthly, remaining: 20, resets_at: Some(1_798_363_986) },
        Notice::Usage { tool: Tool::Grok, span: Span::OtherMonthly, remaining: 10, resets_at: Some(1_798_363_986) },
        Notice::Agent { turn: notchee_core::agent::Turn::Done, name: "Notchee'de Claude Code bildirimi".into() },
        Notice::Agent { turn: notchee_core::agent::Turn::Asks, name: "notchee".into() },
        Notice::Update { version: "0.2.0".into() },
    ] {
        let f = c.draw(|p, dc, base| match &n {
            Notice::Volume => p.draw_hud(dc, &m, base, false),
            Notice::Brightness => p.draw_hud(dc, &m, base, true),
            n => p.draw_card(dc, &m, base, n),
        })?;
        frames.push(f.crop(m.hud.1));
    }
    Ok(stack(&frames))
}

fn stack(frames: &[Frame]) -> Frame {
    let w = frames[0].w;
    let h: usize = frames.iter().map(|f| f.h + GAP).sum::<usize>() - GAP;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for (i, f) in frames.iter().enumerate() {
        if i > 0 {
            rgb.extend(std::iter::repeat_n(0xFF, w * GAP * 3));
        }
        rgb.extend_from_slice(&f.rgb);
    }
    Frame { w, h, rgb }
}

fn write(path: &Path, f: &Frame) -> Result<()> {
    std::fs::write(path, png(f)).map_err(|e| Error::new(E_FAIL, e.to_string()))
}

fn png(f: &Frame) -> Vec<u8> {
    let mut raw = Vec::with_capacity((f.w * 3 + 1) * f.h);
    for row in f.rgb.chunks(f.w * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push((i == blocks.len() - 1) as u8);
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(f.w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(f.h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = !0u32;
    for &byte in &out[start..] {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}
