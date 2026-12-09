//! the light along the screen's top edge that some cards bring: a window per lit screen, under the island and
//! letting clicks through to what's beneath (`WS_EX_LAYERED | WS_EX_TRANSPARENT`, measured by `glow_probe`).
//! The windows exist only while the light plays.

use std::sync::Once;

use notchee_core::glow::{self, Call, Glow, Spread};
use notchee_core::settings::{GlowScreens, GlowStyle};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::*;

/// the light only changes downward, so it is drawn this wide and stretched across the screen.
const DRAWN_WIDTH: f32 = 512.0;

struct Strip {
    hwnd: HWND,
    _target: DesktopWindowTarget,
    light: SpriteVisual,
    /// the screen and its DPI the window was laid out for.
    place: (isize, u32),
}

impl Drop for Strip {
    fn drop(&mut self) {
        // SAFETY: hwnd is the strip's window, destroyed once with the strip.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

#[derive(Default)]
pub(super) struct GlowPart {
    strips: Vec<Strip>,
    glow: Glow,
    /// what the windows were drawn with; another style or colour draws them again.
    drawn: Option<(GlowStyle, Color)>,
    /// the deadline of the card the light last came on for: a card lights once, and again only when it comes again.
    lit_for: Option<Instant>,
    /// the style and screens the scene was given; changing them shows the light once.
    picked: Option<(GlowStyle, GlowScreens)>,
}

impl Scene {
    /// lights the top edge for the card now showing, if the user picked it.
    pub(super) fn glow_card(&mut self, now: Instant) {
        let Some(until) = self.hud.notices.deadline() else { return };
        let Some(call) = self.hud.notices.current().and_then(|n| self.hud.cards.glows(n)) else { return };
        if self.glow.lit_for.replace(until) == Some(until) {
            return;
        }
        self.light(call, now);
    }

    /// a new style or screen choice shows the light once, so the user sees it where it plays.
    pub(super) fn glow_settings(&mut self, s: &NoticeSettings) {
        let picked = (s.glow_style, s.glow_screens);
        if self.glow.picked.replace(picked).is_some_and(|old| old != picked)
            && let Some(call) = Call::of(&Notice::Agent { turn: notchee_core::agent::Turn::Done, name: String::new() })
        {
            self.light(call, Instant::now());
        }
    }

    pub(super) fn glow_ended(&mut self) {
        self.glow.glow.stop();
        self.glow.strips.clear();
        self.glow.drawn = None;
    }

    fn light(&mut self, call: Call, now: Instant) {
        let style = self.hud.cards.glow_style;
        let screens = lit_screens(self.hwnd, self.hud.cards.glow_screens);
        if screens.is_empty() {
            return;
        }
        if let Err(e) = self.lay_strips(&screens, style, call.color) {
            notchee_win::report!("[Render] top edge light failed: {e}");
            self.glow_ended();
            return;
        }
        let curves = self.glow.glow.fire(style, call.twice, animations_off(), now).clone();
        let axis = match glow::spread(style) {
            Spread::Width => Some("Scale.X"),
            Spread::Height => Some("Scale.Y"),
            Spread::None => None,
        };
        let r = (|| -> Result<()> {
            let opacity = keyframes(&self.compositor, &curves.opacity)?;
            let spread = keyframes(&self.compositor, &curves.spread)?;
            for s in &self.glow.strips {
                s.light.StartAnimation(h!("Opacity"), &opacity)?;
                if let Some(axis) = axis {
                    s.light.StartAnimation(&HSTRING::from(axis), &spread)?;
                }
            }
            Ok(())
        })();
        if let Err(e) = r {
            notchee_win::report!("[Render] top edge light animation failed: {e}");
        }
        let island = self.hwnd;
        for s in &self.glow.strips {
            // SAFETY: both are live windows of this thread; the strip goes right under the island.
            unsafe {
                let _ = SetWindowPos(s.hwnd, Some(island), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = ShowWindow(s.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.arm(TIMER_GLOW, self.glow.glow.end(), now);
    }

    /// keeps the windows already on the right screens with the right drawing, so a light that is playing carries on.
    fn lay_strips(&mut self, screens: &[HMONITOR], style: GlowStyle, color: Color) -> Result<()> {
        if self.glow.drawn != Some((style, color)) {
            self.glow.strips.clear();
            self.glow.drawn = Some((style, color));
        }
        let mut keep = Vec::with_capacity(screens.len());
        for &mon in screens {
            let dpi = monitor_dpi(mon)?;
            let place = (mon.0 as isize, dpi);
            let old = self.glow.strips.iter().position(|s| s.place == place);
            keep.push(match old {
                Some(i) => self.glow.strips.swap_remove(i),
                None => self.strip(mon, dpi, style, color)?,
            });
        }
        self.glow.strips = keep;
        Ok(())
    }

    fn strip(&self, mon: HMONITOR, dpi: u32, style: GlowStyle, color: Color) -> Result<Strip> {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: mon is a live monitor handle and info carries its cbSize.
        unsafe { GetMonitorInfoW(mon, &mut info).ok()? };
        let s = dpi as f32 / 96.0;
        let width = (info.rcMonitor.right - info.rcMonitor.left) as f32 / s;
        let h = glow::height(style);
        let pos = RECT {
            left: info.rcMonitor.left,
            top: info.rcWork.top,
            right: info.rcMonitor.right,
            bottom: info.rcWork.top + (h * s).ceil() as i32,
        };
        let hwnd = create_window(pos)?;
        // SAFETY: hwnd is the strip window just created on this thread.
        let target =
            unsafe { self.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)? };
        let root = self.compositor.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: (pos.right - pos.left) as f32, Y: (pos.bottom - pos.top) as f32 })?;
        root.SetScale(Vector3 { X: s, Y: s, Z: 1.0 })?;
        target.SetRoot(&root)?;

        let size = Vector2 { X: DRAWN_WIDTH, Y: h };
        let surface = self.graphics.CreateDrawingSurface(
            Size { Width: (DRAWN_WIDTH * s).ceil(), Height: (h * s).ceil() },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        draw(&surface, s, |dc, base| {
            self.painter.draw_glow(dc, base, style, size, color);
            Ok(())
        })?;
        let brush = self.compositor.CreateSurfaceBrushWithSurface(&surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        let light = self.compositor.CreateSpriteVisual()?;
        light.SetSize(Vector2 { X: width, Y: h })?;
        light.SetBrush(&brush)?;
        light.SetCenterPoint(Vector3 { X: width * 0.5, Y: 0.0, Z: 0.0 })?;
        light.SetOpacity(0.0)?;
        root.Children()?.InsertAtTop(&light)?;
        Ok(Strip { hwnd, _target: target, light, place: (mon.0 as isize, dpi) })
    }
}

/// the island's screen, or every screen, less those a fullscreen app covers unless the island shows over it.
fn lit_screens(island: HWND, which: GlowScreens) -> Vec<HMONITOR> {
    if !crate::app::shell::glow_allowed() {
        return Vec::new();
    }
    // SAFETY: island is the island window, so its monitor lookup is valid.
    let home = unsafe { MonitorFromWindow(island, MONITOR_DEFAULTTOPRIMARY) };
    match which {
        GlowScreens::Island => vec![home],
        GlowScreens::All => {
            let over = crate::app::settings::current().island.fullscreen == notchee_core::settings::Fullscreen::Show;
            notchee_win::display::list()
                .into_iter()
                .map(|d| d.handle)
                .filter(|&m| m == home || over || !crate::features::fullscreen::covers(m))
                .collect()
        }
    }
}

fn monitor_dpi(mon: HMONITOR) -> Result<u32> {
    let (mut dx, mut dy) = (96, 96);
    // SAFETY: mon is a live monitor handle and dx, dy are locals.
    unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)? };
    Ok(dx)
}

/// Windows' "Animation effects" setting; off, the light fades in and out without moving.
fn animations_off() -> bool {
    let mut on = BOOL(1);
    // SAFETY: the action writes one BOOL into `on`, a local that outlives the call.
    let r = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    r.is_ok() && !on.as_bool()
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
                lpszClassName: w!("NotcheeGlow"),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });
        CreateWindowExW(
            WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE
                | WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT,
            w!("NotcheeGlow"),
            w!("Notchee light"),
            WS_POPUP,
            pos.left,
            pos.top,
            pos.right - pos.left,
            pos.bottom - pos.top,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    // SAFETY: the arguments are this window procedure's own, passed through unchanged.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
