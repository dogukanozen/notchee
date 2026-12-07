//! the mixer: the strip's button opens a popup under the island with a slider per app that has a sound
//! session, the Windows mixer's setting; media sources and apps making sound come first. App volumes are read
//! while the popup is open, nothing is watched otherwise.

use std::sync::Once;

use notchee_core::mixer::{self as mix, PopupLayout, ROWS};
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::*;

const POLL: Duration = Duration::from_secs(1);
/// how long the pointer may be off both the popup and the island before the popup closes.
const LEAVE: Duration = Duration::from_millis(400);
/// clicking the button closes an open popup instead of reopening it.
const REOPEN_GUARD: Duration = Duration::from_millis(300);
const TIMER_CLOSE: usize = crate::app::ids::timer("mixer.close");
const TIMER_LEAVE: usize = crate::app::ids::timer("mixer.leave");
const WM_MOUSELEAVE: u32 = 0x02A3;

pub(super) struct Popup {
    hwnd: HWND,
    previous: HWND,
    _target: DesktopWindowTarget,
    props: CompositionPropertySet,
    body: CompositionRoundedRectangleGeometry,
    surface: CompositionDrawingSurface,
    bars: Vec<ShapeVisual>,
    layout: PopupLayout,
    scale: f32,
    open: Motion,
    fills: [Motion; ROWS],
    hover: [BarHover; ROWS],
    closing: bool,
    tracking: bool,
    icon_press: Option<usize>,
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: hwnd is the popup window, destroyed once with the popup.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

pub(super) struct MixerPart {
    pub(super) motion: Motion,
    pub(super) popup: Option<Popup>,
    /// the button was pressed and the popup opens once the app volumes are read.
    pub(super) opening: bool,
    pub(super) apps: Vec<AppVolume>,
    /// the app in the top row when more apps have sound sessions than rows fit.
    pub(super) first: usize,
    /// the row and its app, so a row that moves mid-drag doesn't hand the drag to another app.
    pub(super) dragging: Option<(usize, String)>,
    /// the last wheel step, ahead of the value read back.
    pub(super) held: Option<(String, u32, Instant)>,
    pub(super) dismissed: Option<Instant>,
}

impl MixerPart {
    /// the marker under the button while the popup is open.
    pub(super) fn build(kit: &Kit, group: &ContainerVisual) -> Result<Self> {
        let (m, cw, ch, palette, compositor) = (kit.m, kit.cw, kit.ch, kit.palette, kit.compositor);
        let l = kit.painter.layout(&m);
        let lit = ContentLayout::new(&m, 0).with_mixer(true, true).mixer_button();
        let mid = |r: Rect| ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let ((sx, cy), (mx, _)) = (mid(l.sun), mid(lit));
        let g = compositor.CreateEllipseGeometry()?;
        kit.bind(&g.cast()?, "Center", &format!("Vector2({sx} + {} * p.BrightOn, {cy})", mx - sx))?;
        let rad = lit.width() * 0.5;
        g.SetRadius(Vector2 { X: rad, Y: rad })?;
        let marker = compositor.CreateShapeVisual()?;
        marker.SetSize(Vector2 { X: cw, Y: ch })?;
        let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
        shape.SetFillBrush(
            &compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.ink.alpha(40)))?,
        )?;
        marker.Shapes()?.Append(&shape)?;
        kit.bind(&marker.cast()?, "Opacity", "p.Mixer")?;
        group.Children()?.InsertAtBottom(&marker)?;
        Ok(Self {
            motion: Motion::new(Spring::new(0.0, STRIP_SPRING, 0.001)),
            popup: None,
            opening: false,
            apps: Vec::new(),
            first: 0,
            dragging: None,
            held: None,
            dismissed: None,
        })
    }
}

fn point(lparam: LPARAM) -> (i32, i32) {
    ((lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32)
}

impl Scene {
    pub(super) fn toggle_mixer(&mut self) {
        if self.mixer.popup.as_ref().is_some_and(|p| !p.closing) {
            return self.close_mixer();
        }
        if self.mixer.dismissed.take().is_some_and(|t| t.elapsed() < REOPEN_GUARD) {
            return;
        }
        self.mixer.opening = true;
        crate::features::audio::refresh_apps();
    }

    pub(super) fn close_mixer(&mut self) {
        self.mixer.opening = false;
        let Some(p) = self.mixer.popup.as_mut().filter(|p| !p.closing) else { return };
        p.closing = true;
        let samples = p.open.steer(0.0, mix::CLOSE_SPRING, Instant::now());
        let r = keyframes(&self.compositor, &samples).and_then(|a| p.props.StartAnimation(h!("Open"), &a));
        if let Err(e) = r {
            eprintln!("[Render] mixer close failed: {e}");
        }
        // SAFETY: releasing capture has no preconditions; a closed previous window makes the call fail harmlessly.
        unsafe {
            let _ = ReleaseCapture();
            if notchee_win::window::foreground() == p.hwnd && !p.previous.is_invalid() {
                let _ = SetForegroundWindow(p.previous);
            }
        }
        let gone = samples.iter().position(|&v| v <= mix::GONE).unwrap_or(samples.len());
        let took = (gone as f32 * STEP * 1000.0) as u32;
        notchee_win::window::set_timer(p.hwnd, TIMER_CLOSE, took.max(1));
        self.mixer.dragging = None;
        self.lit_mixer(false);
        self.arm(TIMER_MIXER, None, Instant::now());
    }

    fn lit_mixer(&mut self, on: bool) {
        self.painter.set_mixer_open(on);
        let samples = self.mixer.motion.steer(on as u8 as f32, STRIP_SPRING, Instant::now());
        let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(h!("Mixer"), &a));
        if let Err(e) = r {
            eprintln!("[Render] mixer marker failed: {e}");
        }
        self.redraw_content();
    }

    pub(super) fn mixer_tick(&mut self) {
        if self.mixer.popup.as_ref().is_some_and(|p| !p.closing) {
            crate::features::audio::refresh_apps();
            let now = Instant::now();
            self.arm(TIMER_MIXER, Some(now + POLL), now);
        }
    }

    pub fn apps(&mut self, apps: Vec<AppVolume>) {
        let open = self.mixer.popup.as_ref().is_some_and(|p| !p.closing);
        let shown: &[AppVolume] = if open { &self.mixer.apps } else { &[] };
        let apps = mix::arrange(apps, &crate::features::media::sources(), shown);
        let changed = apps != self.mixer.apps;
        self.mixer.apps = apps;
        self.mixer.first = mix::scroll(self.mixer.first, self.mixer.apps.len(), 0);
        if std::mem::take(&mut self.mixer.opening) {
            if self.island.mirror.mode() != Mode::Expanded {
                return;
            }
            self.mixer.first = 0;
            match self.open_popup() {
                Ok(p) => self.mixer.popup = Some(p),
                Err(e) => return eprintln!("[Render] mixer failed to open: {e}"),
            }
            self.lit_mixer(true);
            self.show_rows(false);
            let now = Instant::now();
            self.arm(TIMER_MIXER, Some(now + POLL), now);
        } else if open && changed {
            self.show_rows(true);
        }
    }

    fn rows(&self) -> &[AppVolume] {
        let apps = &self.mixer.apps;
        &apps[self.mixer.first.min(apps.len())..(self.mixer.first + ROWS).min(apps.len())]
    }

    fn row(&self, i: usize) -> Option<&AppVolume> {
        self.rows().get(i)
    }

    /// the popup under the island, centered on the button; it grows with its rows from the top.
    fn open_popup(&mut self) -> Result<Popup> {
        let s = self.layout.scale();
        let m = self.island.mirror.metrics;
        let layout = PopupLayout::new(self.mixer.apps.len());
        let tallest = PopupLayout::new(ROWS);
        let mut win = RECT::default();
        // SAFETY: self.hwnd is the island window and win is a local.
        unsafe { GetWindowRect(self.hwnd, &mut win)? };
        let b = self.content_layout().mixer_button();
        let px = |v: f32| (v * s).round() as i32;
        let bottom = win.top + px(m.top + m.expanded.1 + mix::GAP);
        let exclude = RECT { left: win.left + px(b.left), top: win.top, right: win.left + px(b.right), bottom };
        let at = POINT { x: (exclude.left + exclude.right) / 2, y: bottom };
        let size = SIZE { cx: px(layout.width), cy: px(layout.height) };
        let mut pos = RECT::default();
        let flags = TPM_CENTERALIGN | TPM_TOPALIGN | TPM_VERTICAL | TPM_WORKAREA;
        // SAFETY: every argument is a local that outlives the call.
        unsafe { CalculatePopupWindowPosition(&at, &size, flags.0, Some(&exclude), &mut pos)? };
        let hwnd = create_window(pos)?;

        // SAFETY: hwnd is the popup window just created on this thread.
        let target =
            unsafe { self.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)? };
        let (w, h) = (layout.width, tallest.height);
        let root = self.compositor.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: w * s, Y: h * s })?;
        root.SetScale(Vector3 { X: s, Y: s, Z: 1.0 })?;
        target.SetRoot(&root)?;
        let props = self.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("Open"), 0.0)?;
        for i in 0..ROWS {
            props.InsertScalar(&HSTRING::from(format!("Mix{i}")), 0.0)?;
            props.InsertScalar(&HSTRING::from(format!("MixHover{i}")), 0.0)?;
        }
        let palette = self.painter.palette();
        let kit = Kit {
            compositor: &self.compositor,
            props: &props,
            graphics: &self.graphics,
            painter: &self.painter,
            m,
            s,
            cw: w,
            ch: h,
            palette,
            width: String::new(),
            alpha: String::new(),
            bar_brush: self
                .compositor
                .CreateColorBrushWithColor(crate::scene::theme::composition(palette.accent_mid()))?,
        };
        let group = kit.container()?;
        // it grows out of the button and shrinks back into it, wherever the work area pushed the popup.
        let button = ((exclude.left + exclude.right) as f32 * 0.5 - pos.left as f32) / s;
        group.SetCenterPoint(Vector3 { X: button, Y: 0.0, Z: 0.0 })?;
        let k = format!("({} + {} * p.Open)", mix::OPEN_SCALE, 1.0 - mix::OPEN_SCALE);
        kit.bind(&group.cast()?, "Opacity", "Clamp(p.Open * 2.5, 0, 1)")?;
        kit.bind(&group.cast()?, "Scale", &format!("Vector3({k}, {k}, 1)"))?;
        root.Children()?.InsertAtTop(&group)?;

        let shapes = self.compositor.CreateShapeVisual()?;
        shapes.SetSize(Vector2 { X: w, Y: h })?;
        // the stroke is centered on the geometry, so it's inset half a pixel to avoid clipping.
        let body = self.compositor.CreateRoundedRectangleGeometry()?;
        body.SetSize(Vector2 { X: w - 1.0, Y: layout.height - 1.0 })?;
        body.SetOffset(Vector2 { X: 0.5, Y: 0.5 })?;
        body.SetCornerRadius(Vector2 { X: mix::RADIUS, Y: mix::RADIUS })?;
        let shape = self.compositor.CreateSpriteShapeWithGeometry(&body)?;
        shape.SetFillBrush(&self.compositor.CreateColorBrushWithColor(crate::scene::theme::composition(self.body))?)?;
        shape.SetStrokeBrush(
            &self.compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.ink.alpha(36)))?,
        )?;
        shape.SetStrokeThickness(1.0)?;
        shapes.Shapes()?.Append(&shape)?;
        if palette.glass {
            let glass = self.compositor.CreateSpriteVisual()?;
            glass.SetSize(Vector2 { X: w, Y: h })?;
            glass.SetBrush(&self.compositor.CreateHostBackdropBrush()?)?;
            glass.SetClip(&self.compositor.CreateGeometricClipWithGeometry(&body)?)?;
            group.Children()?.InsertAtTop(&glass)?;
        }
        group.Children()?.InsertAtTop(&shapes)?;
        let surface = kit.surface(w, h)?;
        group.Children()?.InsertAtTop(&kit.sprite(&surface)?)?;
        let mut bars = Vec::new();
        for i in 0..ROWS {
            let bar = kit.slider(tallest.row(i).bar, &format!("Mix{i}"), Some(&format!("MixHover{i}")), 235)?;
            bar.SetOpacity(0.0)?;
            group.Children()?.InsertAtTop(&bar)?;
            bars.push(bar);
        }

        let mut p = Popup {
            hwnd,
            previous: notchee_win::window::foreground(),
            _target: target,
            props,
            body,
            surface,
            bars,
            layout,
            scale: s,
            open: Motion::new(Spring::new(0.0, mix::OPEN_SPRING, 0.001)),
            fills: [Motion::new(Spring::new(0.0, VOLUME_SPRING, 0.001)); ROWS],
            hover: std::array::from_fn(|_| BarHover::new()),
            closing: false,
            tracking: false,
            icon_press: None,
        };
        let samples = p.open.steer(1.0, mix::OPEN_SPRING, Instant::now());
        p.props.StartAnimation(h!("Open"), &keyframes(&self.compositor, &samples)?)?;
        // SAFETY: hwnd is the popup window owned by this thread.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            // the click on the island grants foreground rights; without them an outside click can't close it.
            if !SetForegroundWindow(hwnd).as_bool() {
                eprintln!("[Render] mixer couldn't come to the front");
            }
        }
        Ok(p)
    }

    /// sizes the popup to its rows and redraws them; levels glide when `animate`.
    fn show_rows(&mut self, animate: bool) {
        let now = Instant::now();
        self.mixer.held = self.mixer.held.take().filter(|(_, _, at)| now < *at + WHEEL_HOLD);
        let rows: Vec<AppVolume> = self.rows().to_vec();
        self.painter.load_icons(&rows);
        if let Some((i, app)) = &self.mixer.dragging
            && rows.get(*i).is_none_or(|a| a.app != *app)
        {
            self.mixer.dragging = None;
        }
        let (dragging, held) = (self.mixer.dragging.clone(), self.mixer.held.clone());
        let layout = PopupLayout::new(self.mixer.apps.len());
        let scroll = layout.scrollbar(self.mixer.first, self.mixer.apps.len());
        let Some(p) = self.mixer.popup.as_mut() else { return };
        if p.layout != layout {
            p.layout = layout;
            let _ = p.body.SetSize(Vector2 { X: layout.width - 1.0, Y: layout.height - 1.0 });
            let (w, h) = ((layout.width * p.scale).round() as i32, (layout.height * p.scale).round() as i32);
            // SAFETY: p.hwnd is the popup window on this thread.
            let _ = unsafe { SetWindowPos(p.hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
        for (i, bar) in p.bars.iter().enumerate() {
            let _ = bar.SetOpacity(if i < rows.len() { 1.0 } else { 0.0 });
        }
        for (i, a) in rows.iter().enumerate() {
            let dragged = dragging.as_ref().is_some_and(|(_, app)| *app == a.app);
            let wheeled = held.as_ref().is_some_and(|(app, v, _)| *app == a.app && *v != a.volume.percent());
            if !dragged && !wheeled {
                p.fill(&self.compositor, i, a.volume.shown_level(), now, animate);
            }
        }
        let r = draw(&p.surface, p.scale, |dc, base| {
            self.painter.draw_mixer(dc, &layout, &rows, scroll, base);
            Ok(())
        });
        if let Err(e) = r {
            eprintln!("[Render] mixer draw failed: {e}");
        }
    }

    /// messages of the popup window; `None` lets the default procedure handle one.
    pub(crate) fn popup_message(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if self.mixer.popup.as_ref().is_none_or(|p| p.hwnd != hwnd) {
            return None;
        }
        if msg == WM_TIMER && wparam.0 == TIMER_CLOSE {
            self.mixer.popup = None;
            self.update_mode(Instant::now());
            return Some(LRESULT(0));
        }
        if self.mixer.popup.as_ref().is_some_and(|p| p.closing) {
            return None;
        }
        match msg {
            WM_TIMER if wparam.0 == TIMER_LEAVE => {
                notchee_win::window::kill_timer(hwnd, TIMER_LEAVE);
                if !self.pointer_near_mixer() {
                    self.close_mixer();
                }
            }
            WM_MOUSEMOVE => self.popup_move(point(lparam)),
            WM_MOUSELEAVE => {
                if let Some(p) = self.mixer.popup.as_mut() {
                    p.tracking = false;
                    p.icon_press = None;
                }
                if self.mixer.dragging.is_none() {
                    self.hover_mix(None);
                    notchee_win::window::set_timer(hwnd, TIMER_LEAVE, LEAVE.as_millis() as u32);
                }
            }
            WM_LBUTTONDOWN => self.popup_press(point(lparam)),
            WM_LBUTTONUP => self.popup_release(point(lparam)),
            WM_MOUSEWHEEL => {
                let (x, y) = point(lparam);
                let mut at = POINT { x, y };
                // SAFETY: hwnd is the popup window and at is a local.
                let _ = unsafe { ScreenToClient(hwnd, &mut at) };
                self.popup_wheel((wparam.0 >> 16) as i16 as i32, (at.x, at.y));
            }
            WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => self.close_mixer(),
            WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                self.mixer.dismissed = Some(Instant::now());
                self.close_mixer();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// the island losing the pointer starts the same countdown as the popup losing it.
    pub(super) fn mixer_pointer_left(&self) {
        if let Some(p) = self.mixer.popup.as_ref().filter(|p| !p.closing) {
            notchee_win::window::set_timer(p.hwnd, TIMER_LEAVE, LEAVE.as_millis() as u32);
        }
    }

    fn pointer_near_mixer(&self) -> bool {
        let mut at = POINT::default();
        // SAFETY: at is a local; WindowFromPoint takes a plain point.
        let under = unsafe { GetCursorPos(&mut at).map(|_| WindowFromPoint(at)) };
        under.is_ok_and(|w| w == self.hwnd || self.mixer.popup.as_ref().is_some_and(|p| p.hwnd == w))
    }

    fn popup_point(&self, (x, y): (i32, i32)) -> Option<(f32, f32, PopupLayout)> {
        let p = self.mixer.popup.as_ref()?;
        Some((x as f32 / p.scale, y as f32 / p.scale, p.layout))
    }

    fn popup_move(&mut self, at: (i32, i32)) {
        let Some((x, y, l)) = self.popup_point(at) else { return };
        if let Some((i, app)) = self.mixer.dragging.clone() {
            let level = l.level_at(i, x);
            crate::features::audio::set_app(&app, level);
            if let Some(p) = self.mixer.popup.as_mut() {
                p.fill(&self.compositor, i, level, Instant::now(), false);
            }
            return;
        }
        if let Some(p) = self.mixer.popup.as_mut()
            && !p.tracking
        {
            p.tracking = true;
            notchee_win::window::kill_timer(p.hwnd, TIMER_LEAVE);
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: p.hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: t is a filled TRACKMOUSEEVENT with its cbSize.
            let _ = unsafe { TrackMouseEvent(&mut t) };
        }
        let hover = match l.hit(x, y, self.rows().len()) {
            Some(mix::Hit::Slider(i, _)) => Some(i),
            _ => None,
        };
        self.hover_mix(hover);
    }

    fn popup_press(&mut self, at: (i32, i32)) {
        let Some((x, y, l)) = self.popup_point(at) else { return };
        match l.hit(x, y, self.rows().len()) {
            Some(mix::Hit::Slider(i, level)) => {
                let Some(app) = self.row(i).map(|a| a.app.clone()) else { return };
                crate::features::audio::set_app(&app, level);
                self.mixer.dragging = Some((i, app));
                self.hover_mix(Some(i));
                if let Some(p) = self.mixer.popup.as_mut() {
                    p.fill(&self.compositor, i, level, Instant::now(), false);
                    // SAFETY: p.hwnd is the popup window receiving this press on its own thread.
                    unsafe { SetCapture(p.hwnd) };
                }
            }
            Some(mix::Hit::Icon(i)) => {
                if let Some(p) = self.mixer.popup.as_mut() {
                    p.icon_press = Some(i);
                }
            }
            None => {}
        }
    }

    fn popup_release(&mut self, at: (i32, i32)) {
        if self.mixer.dragging.take().is_some() {
            // SAFETY: releasing capture has no preconditions.
            let _ = unsafe { ReleaseCapture() };
            return self.popup_move(at);
        }
        let Some((x, y, l)) = self.popup_point(at) else { return };
        let pressed = self.mixer.popup.as_mut().and_then(|p| p.icon_press.take());
        if let (Some(i), Some(mix::Hit::Icon(j))) = (pressed, l.hit(x, y, self.rows().len()))
            && i == j
            && let Some(a) = self.row(i)
        {
            crate::features::audio::mute_app(&a.app, !a.volume.muted);
        }
    }

    fn popup_wheel(&mut self, delta: i32, at: (i32, i32)) {
        let Some((x, y, l)) = self.popup_point(at) else { return };
        if self.mixer.dragging.is_some() {
            return;
        }
        let target = match l.hit(x, y, self.rows().len()) {
            Some(mix::Hit::Slider(i, _)) => Wheel::Mix(i),
            _ => Wheel::MixList,
        };
        let steps = self.input.wheel.add(target, delta);
        match (steps, target) {
            (0, _) => {}
            (_, Wheel::Mix(i)) => self.wheel_mix(i, steps),
            _ => {
                let first = mix::scroll(self.mixer.first, self.mixer.apps.len(), steps);
                if first != self.mixer.first {
                    self.mixer.first = first;
                    self.show_rows(false);
                }
            }
        }
    }

    fn hover_mix(&mut self, row: Option<usize>) {
        let Some(p) = self.mixer.popup.as_mut() else { return };
        let now = Instant::now();
        for (i, bar) in p.hover.iter_mut().enumerate() {
            let on = row == Some(i);
            if bar.on == on {
                continue;
            }
            bar.on = on;
            let samples = bar.motion.steer(on as u8 as f32, BAR_HOVER_SPRING, now);
            let r = keyframes(&self.compositor, &samples)
                .and_then(|a| p.props.StartAnimation(&HSTRING::from(format!("MixHover{i}")), &a));
            if let Err(e) = r {
                eprintln!("[Render] bar animation failed: {e}");
            }
        }
    }

    /// steps from the shown value like the volume wheel: a muted app's first step up starts from 0.
    fn wheel_mix(&mut self, i: usize, steps: i32) {
        let Some(a) = self.row(i) else { return };
        let now = Instant::now();
        let shown = (a.volume.shown_level() * 100.0).round() as u32;
        let base = match &self.mixer.held {
            Some((app, v, at)) if *app == a.app && now < *at + WHEEL_HOLD => *v,
            _ => shown,
        };
        let percent = wheel::step(base, VOLUME_STEP, steps);
        if a.volume.is_silent() && percent == 0 {
            return;
        }
        let app = a.app.clone();
        crate::features::audio::set_app(&app, percent as f32 / 100.0);
        self.mixer.held = Some((app, percent, now));
        if let Some(p) = self.mixer.popup.as_mut() {
            p.fill(&self.compositor, i, percent as f32 / 100.0, now, true);
        }
    }
}

impl Popup {
    fn fill(&mut self, compositor: &Compositor, i: usize, target: f32, now: Instant, animate: bool) {
        let name = HSTRING::from(format!("Mix{i}"));
        let f = &mut self.fills[i];
        let r = self.props.StopAnimation(&name).and_then(|_| {
            if animate {
                let samples = f.steer(target, VOLUME_SPRING, now);
                keyframes(compositor, &samples).and_then(|a| self.props.StartAnimation(&name, &a))
            } else {
                f.jump(target, now);
                self.props.InsertScalar(&name, target)
            }
        });
        if let Err(e) = r {
            eprintln!("[Render] mixer fill update failed: {e}");
        }
    }
}

fn create_window(pos: RECT) -> Result<HWND> {
    static CLASS: Once = Once::new();
    // SAFETY: the class and its window procedure are registered once and live for the process.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        CLASS.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: w!("NotcheeMixer"),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            w!("NotcheeMixer"),
            w!("Notchee mixer"),
            WS_POPUP,
            pos.left,
            pos.top,
            pos.right - pos.left,
            pos.bottom - pos.top,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        crate::scene::theme::allow_glass(hwnd);
        Ok(hwnd)
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_ACTIVATE as isize);
    }
    // nested calls message this window while the scene is borrowed; those fall through to the default.
    let handled = crate::app::shell::with_scene(|s| s.popup_message(hwnd, msg, wparam, lparam)).flatten();
    // SAFETY: the arguments are this window procedure's own, passed through unchanged.
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}
