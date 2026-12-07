//! the scene is built once and DWM plays the animations, so frames cost this process nothing.

pub mod backdrop;
#[cfg(feature = "dev")]
mod bench;
mod capture;
mod compose;
mod gauges;
mod glow;
mod hud;
mod input;
mod media;
pub mod menu;
mod mixer;
mod mode;
mod pages;
pub mod paint;
mod pill;
mod ring;
#[cfg(feature = "dev")]
pub mod snapshot;
pub mod theme;

#[cfg(feature = "dev")]
pub use bench::bench_content;
use capture::CapturePart;
use compose::{Kit, bar_glides};
pub(crate) use compose::{bind_expression, draw, keyframes};
use gauges::GaugesPart;
use glow::GlowPart;
use hud::HudPart;
use input::InputPart;
use media::PlayerPart;
use mixer::MixerPart;
use mode::IslandPart;
use pages::ToolsPart;
use pill::PillPart;

use std::time::Instant;

use std::time::Duration;

use notchee_core::button::{BACKDROP_SPRING, ButtonPointer, ButtonState};
use notchee_core::content::{
    BAR_HOVER_SPRING, BAR_HOVER_THICKNESS, Button, ContentLayout, DOT, DOT_ACTIVE, DOT_DIM, DOT_GAP, EDGE_KICK,
    EDGE_SPRING, Hit, HudLayout, KNOB_RADIUS, MAX_SHORTCUTS, MAX_SOURCE_DOTS, Rect, SOURCE_SPRING, STRIP_SPRING,
    TRACK_FADE, TRACK_SHIFT,
};
use notchee_core::island::{CONTENT_FADE, HoverIntent, Island, Metrics, Mode, Presence, SHAKE_KICK, SHAKE_SPRING};
use notchee_core::media::{Banner, NowPlaying, Status};
use notchee_core::meter::{BAR_GAP, BAR_MIN, BAR_WIDTH, BARS, Live};
use notchee_core::mixer::AppVolume;
use notchee_core::notice::{Notice, Notices};
use notchee_core::settings::{NoticeSettings, Settings};
use notchee_core::spring::{Motion, SAMPLE_STEP, Spring, SpringParams};
use notchee_core::theme::{Backdrop, Color};
use notchee_core::tools::{ClockPart, Hit as ToolHit, PAGE_SPRING, Page, Pages, ToolLayout};
use notchee_core::volume::Volume;
use notchee_core::wheel::{self, BRIGHTNESS_STEP, Notches, SOURCE_INTERVAL, Swipe, Throttle, VOLUME_STEP};
use windows::Foundation::{Size, TimeSpan};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::System::WinRT::Composition::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG, SM_CYDRAG, SW_HIDE, ShowWindow};
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2, Vector3, Vector4};

use crate::app::shell::{Layout, post_region, process_cpu_ms};
use crate::features::media::Command;
use crate::scene::paint::{Painter, create_d3d, volume_glyph};

pub const TIMER_HOVER: usize = crate::app::ids::timer("scene.hover");
pub const TIMER_SETTLE: usize = crate::app::ids::timer("scene.settle");
pub const TIMER_HUD: usize = crate::app::ids::timer("scene.hud");
pub const TIMER_PRESENCE: usize = crate::app::ids::timer("scene.presence");
const TIMER_ELAPSED: usize = crate::app::ids::timer("scene.elapsed");
const TIMER_LIVE: usize = crate::app::ids::timer("scene.live");
const TIMER_BANNER: usize = crate::app::ids::timer("scene.banner");
const TIMER_TICK: usize = crate::app::ids::timer("scene.tick");
const TIMER_USAGE: usize = crate::app::ids::timer("scene.usage");
const TIMER_MIXER: usize = crate::app::ids::timer("scene.mixer");
const TIMER_PILL: usize = crate::app::ids::timer("scene.pill");
const TIMER_GLOW: usize = crate::app::ids::timer("scene.glow");
/// every timer the scene arms; the shell routes them back into `Scene::timer`.
pub const TIMERS: [usize; 12] = [
    TIMER_HOVER,
    TIMER_SETTLE,
    TIMER_HUD,
    TIMER_PRESENCE,
    TIMER_ELAPSED,
    TIMER_LIVE,
    TIMER_BANNER,
    TIMER_TICK,
    TIMER_USAGE,
    TIMER_MIXER,
    TIMER_PILL,
    TIMER_GLOW,
];
/// a bit longer than `meter::INTERVAL` so a late read doesn't stall the bars.
const BAR_GLIDE: Duration = Duration::from_millis(40);
const BAR_STEP: f32 = 0.02;
/// two properties instead of five so each read starts two animations, not five.
const BAR_EXPR: [&str; BARS] = ["p.Bars.X", "p.Bars.Y", "p.Bars.Z", "p.Bars.W", "p.Bar4"];
const BAR_REST: Duration = Duration::from_millis(160);
const PILL_FADE_IN: Duration = Duration::from_millis(180);
const PILL_FADE_OUT: Duration = Duration::from_millis(100);

const STEP: f32 = SAMPLE_STEP;
const BACKDROP_FADE: Duration = Duration::from_millis(220);
const VOLUME_SPRING: SpringParams = SpringParams::new(0.22, 1.0);
const PIN: usize = 3;
const SETTINGS: usize = 4;
const SPEAKER: usize = 5;
const SUN: usize = 6;
const MIXER: usize = 7;
const TRACK_SLOTS: usize = 3;
pub(crate) const TIMER_RING_STROKE: f32 = 7.0;

struct ButtonMotion {
    motion: Motion,
    state: ButtonState,
}

impl ButtonMotion {
    pub(super) fn rest(value: f32) -> Self {
        Self { motion: Motion::new(Spring::new(value, BACKDROP_SPRING, 0.001)), state: ButtonState::Rest }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gauge {
    Volume,
    Brightness,
}

impl Gauge {
    pub(super) fn prop(self) -> &'static HSTRING {
        match self {
            Self::Volume => h!("Volume"),
            Self::Brightness => h!("Brightness"),
        }
    }

    pub(super) fn notice(self) -> Notice {
        match self {
            Self::Volume => Notice::Volume,
            Self::Brightness => Notice::Brightness,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wheel {
    Gauge(Gauge),
    Source,
    Mix(usize),
    MixList,
    Clipboard,
    Clock(ClockPart),
}

/// wheel steps build on the last written value, not the delayed notification, so the fill doesn't jump back.
const WHEEL_HOLD: Duration = Duration::from_millis(400);

const BARS_HOVER: [&str; 3] = ["SeekHover", "VolumeHover", "BrightnessHover"];

struct BarHover {
    motion: Motion,
    on: bool,
}

impl BarHover {
    pub(super) fn new() -> Self {
        Self { motion: Motion::new(Spring::new(0.0, BAR_HOVER_SPRING, 0.001)), on: false }
    }
}

struct Measure {
    mode: Mode,
    started: Instant,
    cpu_ms: f64,
}

pub struct Scene {
    hwnd: HWND,
    layout: Layout,
    compositor: Compositor,
    _target: DesktopWindowTarget,
    props: CompositionPropertySet,
    graphics: CompositionGraphicsDevice,
    painter: Painter,
    body_brush: CompositionColorBrush,
    body: Color,
    backdrop: Backdrop,
    island: IslandPart,
    hud: HudPart,
    pill: PillPart,
    player: PlayerPart,
    gauges: GaugesPart,
    mixer: MixerPart,
    tools: ToolsPart,
    input: InputPart,
    capture: CapturePart,
    glow: GlowPart,
}

impl Scene {
    pub fn new(hwnd: HWND, metrics: Metrics, layout: Layout, locked: bool, hidden: bool) -> Result<Self> {
        let compositor = Compositor::new()?;
        // SAFETY: hwnd is the island window created on this thread.
        let target = unsafe { compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)? };

        // SAFETY: hwnd is the island window, so its monitor lookup is valid.
        let d3d = unsafe { create_d3d(Some(MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY)))? };
        let mut painter = Painter::new(&d3d.cast::<IDXGIDevice>()?, "Notchee", "")?;
        let current = crate::app::settings::current();
        crate::features::tools::set_pages(current.pages.resolve());
        let pages = crate::features::tools::state().pages;
        painter.set_shortcuts(&current.shortcuts.apps);
        painter.set_page_bars(current.media.bars);
        painter.set_progress(current.media.progress);
        painter.set_scene_ring();
        painter.set_mixer(current.volume.mixer);
        crate::app::shell::set_pill(None);
        crate::features::audio::meter(false);
        crate::features::audio::set_spectrum(current.media.spectrum);
        crate::features::audio::set_sensitivity(current.media.sensitivity());
        let palette = painter.palette();
        // SAFETY: the compositor and the painter's device are live.
        let graphics = unsafe { compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&painter.device)? };

        let s = layout.scale();
        let m = Metrics { top: (metrics.top * s).round() / s, ..metrics };
        let (cw, ch) = m.canvas_size();

        let root = compositor.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: layout.width as f32, Y: layout.height as f32 })?;
        root.SetScale(Vector3 { X: s, Y: s, Z: 1.0 })?;
        target.SetRoot(&root)?;

        let props = compositor.CreatePropertySet()?;
        let mirror = Island::new(m).born_locked(locked);
        let presence = Presence::new(hidden);
        props.InsertScalar(h!("Squeeze"), if hidden { 1.0 } else { 0.0 })?;
        props.InsertScalar(h!("Lift"), if hidden { 1.0 } else { 0.0 })?;
        props.InsertScalar(h!("Shake"), 0.0)?;
        props.InsertScalar(h!("Page"), pages.position(crate::features::tools::state().page))?;
        props.InsertScalar(h!("Width"), mirror.size().0)?;
        props.InsertScalar(h!("Height"), m.collapsed.1)?;
        props.InsertScalar(h!("Radius"), m.collapsed_radius)?;
        props.InsertScalar(h!("Progress"), 0.0)?;
        props.InsertScalar(h!("Source"), 0.0)?;
        props.InsertScalar(h!("Sources"), 0.0)?;
        props.InsertScalar(h!("Edge"), 0.0)?;
        props.InsertScalar(h!("Volume"), 0.0)?;
        props.InsertScalar(h!("Brightness"), 0.0)?;
        props.InsertScalar(h!("BrightOn"), 0.0)?;
        props.InsertScalar(h!("Strip"), 0.0)?;
        props.InsertScalar(h!("Mixer"), 0.0)?;
        props.InsertScalar(h!("BannerWidth"), m.banner.0)?;
        props.InsertScalar(h!("HudOn"), 0.0)?;
        props.InsertScalar(h!("HudBright"), 0.0)?;
        props.InsertScalar(h!("Card"), 0.0)?;
        for bar in BARS_HOVER {
            props.InsertScalar(&HSTRING::from(bar), 0.0)?;
        }
        props.InsertVector4(h!("Bars"), Vector4::default())?;
        props.InsertScalar(h!("Bar4"), 0.0)?;
        props.InsertScalar(h!("BarsOn"), 0.0)?;
        props.InsertScalar(h!("Live"), 0.0)?;
        props.InsertScalar(h!("Mic"), 0.0)?;
        props.InsertScalar(h!("Cam"), 0.0)?;
        props.InsertScalar(h!("CapturePair"), 0.0)?;

        let (c, x) = (m.collapsed.1, m.expanded.1);
        let (f0, f1) = CONTENT_FADE;
        let t = format!("Clamp(((p.Height - {c}) / ({x} - {c}) - {f0}) / ({f1} - {f0}), 0, 1)");
        let kit = Kit {
            compositor: &compositor,
            props: &props,
            graphics: &graphics,
            painter: &painter,
            m,
            s,
            cw,
            ch,
            palette,
            width: format!("(p.Width + ({} - p.Width) * p.Squeeze)", m.squeezed),
            alpha: format!("({t} * {t} * (3 - 2 * {t}))"),
            bar_brush: compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.accent_mid()))?,
        };
        let (width, alpha) = (&kit.width, &kit.alpha);
        let stage = kit.container()?;
        let top = m.top;
        kit.bind(&stage.cast()?, "Offset", &format!("Vector3(p.Shake, {top} - p.Lift * (p.Height + {top} + 2), 0)"))?;
        root.Children()?.InsertAtTop(&stage)?;
        let children = stage.Children()?;
        // on the notch the body extends up by Radius so the top corners fall off-screen.
        let rise = if top > 0.0 { "0" } else { "p.Radius" };
        let body_geometry = || -> Result<CompositionRoundedRectangleGeometry> {
            let g = compositor.CreateRoundedRectangleGeometry()?;
            let o: CompositionObject = g.cast()?;
            kit.bind(&o, "Size", &format!("Vector2({width}, p.Height + {rise})"))?;
            kit.bind(&o, "Offset", &format!("Vector2(({cw} - {width}) * 0.5, -{rise})"))?;
            kit.bind(&o, "CornerRadius", "Vector2(p.Radius, p.Radius)")?;
            Ok(g)
        };

        let body = compositor.CreateShapeVisual()?;
        body.SetSize(Vector2 { X: cw, Y: ch })?;
        let shape = compositor.CreateSpriteShapeWithGeometry(&body_geometry()?)?;
        let body_brush = compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.body))?;
        shape.SetFillBrush(&body_brush)?;
        if let Some(edge) = palette.edge {
            shape.SetStrokeBrush(&crate::scene::theme::edge(&compositor, edge)?)?;
            shape.SetStrokeThickness(1.0)?;
        }
        body.Shapes()?.Append(&shape)?;
        if palette.sheen {
            let sheen = compositor.CreateSpriteShapeWithGeometry(&body_geometry()?)?;
            sheen.SetFillBrush(&crate::scene::theme::sheen(&compositor)?)?;
            body.Shapes()?.Append(&sheen)?;
        }
        // glass: the blurred backdrop under the body's translucent tint, cut to the body's shape.
        let host = if palette.glass { Some(compositor.CreateHostBackdropBrush()?) } else { None };
        if let Some(host) = &host {
            let glass = compositor.CreateSpriteVisual()?;
            glass.SetSize(Vector2 { X: cw, Y: ch })?;
            glass.SetBrush(host)?;
            glass.SetClip(&compositor.CreateGeometricClipWithGeometry(&body_geometry()?)?)?;
            children.InsertAtTop(&glass)?;
        }
        children.InsertAtTop(&body)?;

        let e = m.ear;
        let k = format!("(Min({e}, p.Height * 0.5) / {e})");
        for right in [false, true].into_iter().filter(|_| e > 0.0) {
            let surf = kit.surface(e + 1.0, e)?;
            draw(&surf, s, |dc, base| painter.draw_ear(dc, e, right, base))?;
            let mask = compositor.CreateSurfaceBrushWithSurface(&surf)?;
            mask.SetStretch(CompositionStretch::Fill)?;
            let x = if right {
                format!("({cw} + {width}) * 0.5 - {k}")
            } else {
                format!("({cw} - {width}) * 0.5 - {k} * {e}")
            };
            let place = |ear: &SpriteVisual| -> Result<()> {
                ear.SetSize(Vector2 { X: e + 1.0, Y: e })?;
                let o: CompositionObject = ear.cast()?;
                kit.bind(&o, "Offset", &format!("Vector3({x}, 0, 0)"))?;
                kit.bind(&o, "Scale", &format!("Vector3({k}, {k}, 1)"))?;
                children.InsertAtTop(ear)
            };
            // a mask brush refuses the backdrop as its source, so glass is cut with the ear's own path.
            if let Some(host) = &host {
                let glass = compositor.CreateSpriteVisual()?;
                glass.SetBrush(host)?;
                let path = crate::scene::theme::path(&compositor, &painter.ear_geometry(e, right)?.cast()?)?;
                glass.SetClip(&compositor.CreateGeometricClipWithGeometry(&path)?)?;
                place(&glass)?;
            }
            let ear = compositor.CreateSpriteVisual()?;
            let brush = compositor.CreateMaskBrush()?;
            brush.SetSource(&body_brush)?;
            brush.SetMask(&mask)?;
            ear.SetBrush(&brush)?;
            place(&ear)?;
        }

        let clip = compositor.CreateGeometricClipWithGeometry(&body_geometry()?)?;
        let holder = kit.container()?;
        holder.SetClip(&clip)?;
        let group = kit.container()?;
        group.SetCenterPoint(Vector3 { X: cw * 0.5, Y: 0.0, Z: 0.0 })?;
        let o: CompositionObject = group.cast()?;
        kit.bind(&o, "Opacity", alpha)?;
        kit.bind(&o, "Scale", &format!("Vector3(0.9 + 0.1 * {alpha}, 0.9 + 0.1 * {alpha}, 1)"))?;

        let header_group = kit.container()?;
        kit.bind(&header_group.cast()?, "Opacity", alpha)?;
        let header = kit.surface(cw, ch)?;
        header_group.Children()?.InsertAtTop(&kit.sprite(&header)?)?;
        kit.bind(&group.cast()?, "Offset", &format!("Vector3(-p.Page * {}, 0, 0)", m.expanded.0))?;
        let content = kit.surface(cw, ch)?;
        group.Children()?.InsertAtTop(&kit.sprite(&content)?)?;

        // parts add their visuals in paint order: each one is drawn above the ones before it.
        let player = PlayerPart::build(&kit, &group, &header_group, content)?;
        let gauges = GaugesPart::build(&kit, &group)?;
        let mixer = MixerPart::build(&kit, &group)?;
        let input = InputPart::build(&kit, &group)?;
        holder.Children()?.InsertAtTop(&group)?;
        let pill = PillPart::build(&kit, &holder, &current.pill)?;
        let tools = ToolsPart::build(&kit, &holder, header, pages)?;
        holder.Children()?.InsertAtTop(&header_group)?;
        let hud = HudPart::build(&kit, &holder)?;
        children.InsertAtTop(&holder)?;
        let capture = CapturePart::build(&kit, &children, &current.pill)?;

        let mut scene = Self {
            hwnd,
            layout,
            compositor,
            _target: target,
            props,
            graphics,
            painter,
            body_brush,
            body: palette.body,
            backdrop: Backdrop::default(),
            island: IslandPart {
                pinned: false,
                locked,
                presence,
                presence_at: Instant::now(),
                shake: Motion::new(Spring::new(0.0, SHAKE_SPRING, 0.01)),
                mirror,
                mirror_at: Instant::now(),
                hover: HoverIntent::default(),
                measure: None,
            },
            hud,
            pill,
            player,
            gauges,
            mixer,
            tools,
            input,
            capture,
            glow: GlowPart::default(),
        };
        scene.settings(crate::app::settings::current());
        scene.painter.set_volume(crate::features::audio::latest());
        scene.media(crate::features::media::latest());
        scene.volume(crate::features::audio::latest(), false);
        scene.brightness(crate::features::brightness::latest(), false);
        scene.refresh_tools();
        scene.capture_dot(crate::features::capture::dot());
        scene.usage_changed();
        crate::features::tools::arm(hwnd);
        Ok(scene)
    }

    pub fn backdrop_readable(&mut self) -> bool {
        let now = Instant::now();
        self.island.mirror.advance(now.saturating_duration_since(self.island.mirror_at).as_secs_f32());
        self.island.mirror_at = now;
        self.island.presence.advance(now.saturating_duration_since(self.island.presence_at).as_secs_f32());
        self.island.presence_at = now;
        self.island.mirror.mode() == Mode::Collapsed
            && !self.pill.banner.on()
            && !self.island.mirror.is_animating()
            && !self.island.presence.hidden()
            && !self.island.presence.is_animating()
    }

    /// the strips beside the resting body.
    pub fn backdrop_strips(&self, m: &Metrics) -> Vec<Rect> {
        Backdrop::strips(m, self.island.mirror.size().0).to_vec()
    }

    pub fn backdrop(&mut self, luma: f32) {
        if self.painter.palette().glass {
            return;
        }
        let color = self.backdrop.body(self.painter.palette().body, luma);
        self.set_body(color);
    }

    pub(super) fn set_body(&mut self, color: Color) {
        if color == self.body {
            return;
        }
        self.body = color;
        let r = self.compositor.CreateColorKeyFrameAnimation().and_then(|a| {
            a.InsertKeyFrame(1.0, crate::scene::theme::composition(color))?;
            a.SetDuration(TimeSpan::from(BACKDROP_FADE))?;
            self.body_brush.StartAnimation(h!("Color"), &a)
        });
        if let Err(e) = r {
            eprintln!("[Render] body color change failed: {e}");
        }
        self.painter.set_body(color);
        self.redraw_content();
        self.redraw_track();
    }

    pub fn settings(&mut self, s: Settings) -> bool {
        let pages = s.pages.resolve();
        crate::features::tools::set_pages(pages.clone());
        self.refresh_tools();
        self.hud.hud_enabled = s.volume.hud;
        self.hud.brightness_hud = s.brightness.hud;
        self.hud.cards = s.notices.clone();
        self.glow_settings(&s.notices);
        crate::features::audio::set_spectrum(s.media.spectrum);
        crate::features::audio::set_sensitivity(s.media.sensitivity());
        // which part sits in which zone is bound into the scene; the room beside them is only a new plan.
        let rearranged = self.pill.settings.zones() != s.pill.zones() || self.pill.settings.percent != s.pill.percent;
        let usage_shown = self.painter.set_usage_shown(s.usage.clone());
        if self.pill.settings != s.pill {
            self.pill.settings = s.pill.clone();
            self.update_live(Instant::now());
            self.usage_changed();
        } else if usage_shown {
            self.usage_changed();
        }
        self.sync_ring();
        if self.gauges.brightness_slider != s.brightness.slider {
            self.gauges.brightness_slider = s.brightness.slider;
            self.painter.set_brightness_slider(self.gauges.brightness_slider);
            self.redraw_content();
            let _ = self.props.InsertScalar(h!("BrightOn"), if self.brightness_row() { 1.0 } else { 0.0 });
        }
        if !s.appearance.adapt {
            self.backdrop = Backdrop::default();
            self.set_body(self.painter.palette().body);
        }
        // turning the lock button off must not leave the island locked.
        if s.island.lock == notchee_core::settings::MouseButton::Off {
            self.set_locked(false);
        }
        for (on, gauge) in [(self.hud.hud_enabled, Notice::Volume), (self.hud.brightness_hud, Notice::Brightness)] {
            if !on && self.hud.notices.current() == Some(&gauge) {
                let now = Instant::now();
                self.hud.notices.dismiss(&gauge, now);
                self.notices_changed(now);
            }
        }
        s.shortcuts.apps.iter().take(MAX_SHORTCUTS).ne(self.painter.shortcuts().iter())
            || self.painter.palette() != crate::scene::theme::palette(s.appearance.theme)
            || self.painter.page_bars() != s.media.bars
            || self.painter.progress() != s.media.progress
            || self.painter.mixer() != s.volume.mixer
            || self.tools.pages != pages
            || rearranged
    }

    pub fn pinned(&self) -> bool {
        self.island.pinned
    }

    pub fn set_pinned(&mut self, on: bool) {
        if on == self.island.pinned {
            return;
        }
        self.island.pinned = on;
        self.painter.set_pinned(on);
        self.redraw_content();
        if on {
            self.set_locked(false);
        }
        self.update_mode(Instant::now());
    }

    pub fn locked(&self) -> bool {
        self.island.locked
    }

    pub fn set_locked(&mut self, on: bool) {
        if on == self.island.locked {
            return;
        }
        self.island.locked = on;
        if on && self.island.pinned {
            self.island.pinned = false;
            self.painter.set_pinned(false);
            self.redraw_content();
        }
        crate::app::shell::set_locked(on);
        self.island.mirror.set_locked(on);
        let (now, before) = (Instant::now(), self.island.mirror.mode());
        self.update_mode(now);
        if self.island.mirror.mode() == before
            && let Err(e) = self.animate(before, now)
        {
            eprintln!("[Render] animation failed to start: {e}");
        }
    }

    pub(super) fn shake(&mut self) {
        let samples = self.island.shake.kick(SHAKE_KICK, Instant::now());
        let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(h!("Shake"), &a));
        if let Err(e) = r {
            eprintln!("[Render] shake failed to start: {e}");
        }
    }

    pub fn lock_click(&mut self) {
        if self.island.locked {
            self.set_locked(false);
        } else if self.island.mirror.mode() == Mode::Expanded {
            self.set_locked(true);
        }
    }

    pub fn present(&mut self, show: bool) {
        let now = Instant::now();
        self.island.presence.advance(now.saturating_duration_since(self.island.presence_at).as_secs_f32());
        self.island.presence_at = now;
        if self.island.presence.hidden() != show {
            return;
        }
        self.island.presence.set_hidden(!show);
        let values = |p: &Presence| p.channels().map(|(_, s)| s.value);
        let mut sim = self.island.presence;
        let mut samples = vec![values(&sim)];
        while sim.is_animating() {
            sim.step(STEP);
            samples.push(values(&sim));
        }
        for (i, (name, _)) in self.island.presence.channels().into_iter().enumerate() {
            let channel: Vec<f32> = samples.iter().map(|v| v[i]).collect();
            let r = self.keyframes(&channel).and_then(|a| self.props.StartAnimation(&HSTRING::from(name), &a));
            if let Err(e) = r {
                eprintln!("[Render] {name} animation failed: {e}");
            }
        }
        let duration = Duration::from_secs_f32((samples.len().max(2) - 1) as f32 * STEP);
        self.arm(TIMER_PRESENCE, (!show).then_some(now + duration), now);
        self.update_mode(now);
        self.sync_meter();
    }

    pub(super) fn wants_open(&self) -> bool {
        self.island.pinned
            || (self.island.hover.mode() == Mode::Expanded && !self.island.locked)
            || crate::features::tools::alert_visible()
            || crate::features::tools::state().entry.is_some()
            || self.mixer.popup.is_some()
    }

    pub(super) fn keyframes(&self, samples: &[f32]) -> Result<ScalarKeyFrameAnimation> {
        keyframes(&self.compositor, samples)
    }

    pub fn open_menu(&self, anchor: RECT, lines: &[crate::scene::menu::Line], keyboard: bool) -> Result<()> {
        crate::scene::menu::open(&self.compositor, &self.graphics, &self.painter, anchor, lines, keyboard)
    }

    pub fn visibility_changed(&mut self) {
        self.refresh_tools();
        let _ = self.progress(Instant::now());
        self.sync_meter();
    }
}
