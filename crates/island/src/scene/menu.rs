//! custom popup that reimplements what a Windows menu gives for free: dismissal, focus restore, keyboard and placement.

use std::cell::{Cell, RefCell};
use std::sync::Once;
use std::time::{Duration, Instant};

use notchee_core::button::{ButtonPointer, ButtonState};
use notchee_core::menu::{self, MenuLayout, Row};
use notchee_core::spring::{Motion, SAMPLE_STEP, Spring, SpringParams};
use notchee_win::window::{foreground, kill_timer, post, set_timer};
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::{Vector2, Vector3};

use crate::scene::paint::Painter;
use crate::scene::{bind_expression, draw, keyframes};

pub const WM_APP_MENU: u32 = crate::app::ids::message("menu.choose");
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_CLOSE: usize = crate::app::ids::timer("menu.close");
/// clicking the tray icon closes an open menu instead of reopening it, as in Windows.
const REOPEN_GUARD: Duration = Duration::from_millis(300);

pub enum Line {
    Item { label: String, accel: Option<String>, checked: bool },
    Separator,
}

struct Menu {
    hwnd: HWND,
    owner: HWND,
    previous: HWND,
    compositor: Compositor,
    _target: DesktopWindowTarget,
    props: CompositionPropertySet,
    layout: MenuLayout,
    scale: f32,
    pointer: ButtonPointer,
    current: Option<usize>,
    last_mouse: Option<(i32, i32)>,
    tracking: bool,
    closing: bool,
    open: Motion,
    hl_y: Motion,
    hl: Motion,
    press: Motion,
}

thread_local! {
    static MENU: RefCell<Option<Menu>> = const { RefCell::new(None) };
    static DISMISSED: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn just_dismissed() -> bool {
    DISMISSED.get().is_some_and(|t| t.elapsed() < REOPEN_GUARD)
}

pub fn open(
    compositor: &Compositor,
    graphics: &CompositionGraphicsDevice,
    painter: &Painter,
    anchor: RECT,
    lines: &[Line],
    keyboard: bool,
) -> Result<()> {
    close_now();
    let owner = crate::app::shell::window();
    let rows: Vec<Row> =
        lines.iter().map(|l| if matches!(l, Line::Separator) { Row::Separator } else { Row::Item }).collect();
    let layout = MenuLayout::new(&rows, painter.measure_menu(lines)?);
    let at = POINT { x: (anchor.left + anchor.right) / 2, y: anchor.top };
    let (mut dx, mut dy) = (96, 96);
    // SAFETY: the monitor lookup takes plain values and dx, dy are locals.
    unsafe { GetDpiForMonitor(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut dx, &mut dy)? };
    let s = dx as f32 / 96.0;
    let size = SIZE { cx: (layout.width * s).ceil() as i32, cy: (layout.height * s).ceil() as i32 };
    let mut pos = RECT::default();
    let flags = if keyboard {
        TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_VERTICAL | TPM_WORKAREA
    } else {
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_VERTICAL
    };
    // SAFETY: every argument is a local that outlives the call.
    unsafe { CalculatePopupWindowPosition(&at, &size, flags.0, Some(&anchor), &mut pos)? };
    let above = pos.bottom <= anchor.top;

    let hwnd = create_window(pos)?;
    // SAFETY: hwnd is the menu window just created on this thread.
    let target = unsafe { compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)? };
    let (w, h) = (layout.width, layout.height);
    let root = compositor.CreateContainerVisual()?;
    root.SetSize(Vector2 { X: size.cx as f32, Y: size.cy as f32 })?;
    root.SetScale(Vector3 { X: s, Y: s, Z: 1.0 })?;
    target.SetRoot(&root)?;

    let props = compositor.CreatePropertySet()?;
    for (name, value) in [("Open", 0.0), ("HlY", menu::PAD), ("Hl", 0.0), ("Press", 0.0)] {
        props.InsertScalar(&HSTRING::from(name), value)?;
    }
    let bind = |object: &CompositionObject, property: &str, expression: &str| {
        bind_expression(compositor, &props, object, property, expression)
    };

    let group = compositor.CreateContainerVisual()?;
    group.SetSize(Vector2 { X: w, Y: h })?;
    group.SetCenterPoint(Vector3 {
        X: ((at.x - pos.left) as f32 / s).clamp(0.0, w),
        Y: if above { h } else { 0.0 },
        Z: 0.0,
    })?;
    let k = format!("({} + {} * p.Open)", menu::OPEN_SCALE, 1.0 - menu::OPEN_SCALE);
    bind(&group.cast()?, "Opacity", "Clamp(p.Open, 0, 1)")?;
    bind(&group.cast()?, "Scale", &format!("Vector3({k}, {k}, 1)"))?;
    root.Children()?.InsertAtTop(&group)?;

    let rounded = |size: Vector2, radius: f32| -> Result<CompositionRoundedRectangleGeometry> {
        let g = compositor.CreateRoundedRectangleGeometry()?;
        g.SetSize(size)?;
        g.SetCornerRadius(Vector2 { X: radius, Y: radius })?;
        Ok(g)
    };
    let palette = painter.palette();
    let brush = |a: u8| compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.ink.alpha(a)));

    let body = compositor.CreateShapeVisual()?;
    body.SetSize(Vector2 { X: w, Y: h })?;
    // the stroke is centered on the geometry, so it's inset half a pixel to avoid clipping.
    let g = rounded(Vector2 { X: w - 1.0, Y: h - 1.0 }, menu::RADIUS)?;
    g.SetOffset(Vector2 { X: 0.5, Y: 0.5 })?;
    let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
    shape.SetFillBrush(
        &compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.body.alpha(255)))?,
    )?;
    shape.SetStrokeBrush(&brush(36)?)?;
    shape.SetStrokeThickness(1.0)?;
    body.Shapes()?.Append(&shape)?;
    group.Children()?.InsertAtTop(&body)?;

    let highlight = compositor.CreateShapeVisual()?;
    highlight.SetSize(Vector2 { X: w, Y: h })?;
    let g = rounded(Vector2 { X: w - 2.0 * menu::PAD, Y: menu::ROW }, menu::ITEM_RADIUS)?;
    bind(&g.cast()?, "Offset", &format!("Vector2({}, p.HlY)", menu::PAD))?;
    let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
    shape.SetFillBrush(&brush(255)?)?;
    highlight.Shapes()?.Append(&shape)?;
    bind(&highlight.cast()?, "Opacity", "Clamp(p.Hl, 0, 1) * (0.14 + 0.08 * Clamp(p.Press, 0, 1))")?;
    group.Children()?.InsertAtTop(&highlight)?;

    let surface = graphics.CreateDrawingSurface(
        Size { Width: size.cx as f32, Height: size.cy as f32 },
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        DirectXAlphaMode::Premultiplied,
    )?;
    draw(&surface, s, |dc, base| painter.draw_menu(dc, lines, &layout, base))?;
    let text = compositor.CreateSpriteVisual()?;
    text.SetSize(Vector2 { X: w, Y: h })?;
    let sb = compositor.CreateSurfaceBrushWithSurface(&surface)?;
    sb.SetStretch(CompositionStretch::Fill)?;
    text.SetBrush(&sb)?;
    group.Children()?.InsertAtTop(&text)?;

    let mut m = Menu {
        hwnd,
        owner,
        previous: foreground(),
        compositor: compositor.clone(),
        _target: target,
        props,
        layout,
        scale: s,
        pointer: ButtonPointer::default(),
        current: None,
        last_mouse: None,
        tracking: false,
        closing: false,
        open: Motion::new(Spring::new(0.0, menu::FADE_SPRING, 0.001)),
        hl_y: Motion::new(Spring::new(menu::PAD, menu::FADE_SPRING, 0.001)),
        hl: Motion::new(Spring::new(0.0, menu::FADE_SPRING, 0.001)),
        press: Motion::new(Spring::new(0.0, menu::FADE_SPRING, 0.001)),
    };
    m.animate("Open", 1.0, menu::OPEN_SPRING);
    if keyboard {
        m.set_current(m.layout.first());
    }
    MENU.with(|cell| *cell.borrow_mut() = Some(m));
    DISMISSED.set(None);
    // SAFETY: hwnd is the menu window owned by this thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        // the tray click grants foreground rights; without them an outside click can't dismiss the menu.
        if !SetForegroundWindow(hwnd).as_bool() {
            eprintln!("[Menu] menu couldn't come to the front");
        }
    }
    Ok(())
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
                lpszClassName: w!("NotcheeMenu"),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        });
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            w!("NotcheeMenu"),
            w!("Notchee menu"),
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

pub fn close_now() {
    if let Some(m) = MENU.with(|cell| cell.borrow_mut().take()) {
        // SAFETY: m.hwnd is the menu window, destroyed once as the menu is taken out.
        unsafe {
            let _ = DestroyWindow(m.hwnd);
        }
    }
}

impl Menu {
    fn animate(&mut self, name: &str, target: f32, params: SpringParams) -> Duration {
        let m = match name {
            "Open" => &mut self.open,
            "HlY" => &mut self.hl_y,
            "Hl" => &mut self.hl,
            _ => &mut self.press,
        };
        let samples = m.steer(target, params, Instant::now());
        let r = keyframes(&self.compositor, &samples).and_then(|a| self.props.StartAnimation(&HSTRING::from(name), &a));
        if let Err(e) = r {
            eprintln!("[Menu] menu {name} animation failed: {e}");
        }
        Duration::from_secs_f32(samples.len() as f32 * SAMPLE_STEP)
    }

    fn set_current(&mut self, i: Option<usize>) {
        if i == self.current {
            return;
        }
        self.current = i;
        match i {
            Some(i) => {
                let y = self.layout.rect(i).top;
                if self.hl.spring.target < 0.5 && self.hl.spring.value < 0.05 {
                    self.hl_y = Motion::new(Spring::new(y, menu::FADE_SPRING, 0.001));
                    let _ = self.props.StopAnimation(h!("HlY"));
                    let _ = self.props.InsertScalar(h!("HlY"), y);
                } else {
                    self.animate("HlY", y, menu::HIGHLIGHT_SPRING);
                }
                self.animate("Hl", 1.0, menu::FADE_SPRING);
            }
            None => {
                self.animate("Hl", 0.0, menu::FADE_SPRING);
            }
        }
        self.update_press();
    }

    fn update_press(&mut self) {
        let pressed = self.current.is_some_and(|i| self.pointer.state(i) == ButtonState::Pressed);
        if (self.press.spring.target > 0.5) != pressed {
            self.animate("Press", pressed as u8 as f32, menu::FADE_SPRING);
        }
    }

    fn hit(&self, lparam: LPARAM) -> Option<usize> {
        let (x, y) = ((lparam.0 & 0xFFFF) as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as i16 as f32);
        self.layout.hit(x / self.scale, y / self.scale)
    }

    fn close(&mut self, chosen: Option<usize>, restore: bool) {
        if self.closing {
            return;
        }
        self.closing = true;
        let took = self.animate("Open", 0.0, menu::CLOSE_SPRING);
        // SAFETY: releasing capture has no preconditions.
        let _ = unsafe { ReleaseCapture() };
        set_timer(self.hwnd, TIMER_CLOSE, (took.as_millis() as u32).max(1));
        if restore && foreground() == self.hwnd && !self.previous.is_invalid() {
            // SAFETY: a previous window that has closed makes SetForegroundWindow fail harmlessly.
            let _ = unsafe { SetForegroundWindow(self.previous) };
        }
        if let Some(i) = chosen {
            post(self.owner, WM_APP_MENU, i);
        }
    }

    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if self.closing {
            return None;
        }
        match msg {
            WM_MOUSEMOVE => {
                let at = ((lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32);
                // a stationary mouse shouldn't take back the highlight the keyboard moved.
                if self.last_mouse == Some(at) {
                    return Some(LRESULT(0));
                }
                self.last_mouse = Some(at);
                if !self.tracking {
                    self.tracking = true;
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    // SAFETY: t is a filled TRACKMOUSEEVENT with its cbSize.
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                }
                let hit = self.hit(lparam);
                self.pointer.hover(hit);
                self.set_current(hit);
                self.update_press();
            }
            WM_MOUSELEAVE => {
                self.tracking = false;
                self.last_mouse = None;
                self.pointer.hover(None);
                self.set_current(None);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                self.pointer.press();
                self.update_press();
                // SAFETY: self.hwnd is the menu window receiving this message on its own thread.
                unsafe { SetCapture(self.hwnd) };
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                // SAFETY: releasing capture has no preconditions.
                unsafe {
                    let _ = ReleaseCapture();
                }
                match self.pointer.release() {
                    Some(i) => self.close(Some(i), true),
                    None => self.update_press(),
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                match key {
                    VK_DOWN | VK_UP => {
                        let next = self.layout.step(self.current, key == VK_DOWN);
                        self.set_current(next);
                    }
                    VK_HOME => self.set_current(self.layout.first()),
                    VK_END => self.set_current(self.layout.last()),
                    VK_RETURN | VK_SPACE => {
                        if let Some(i) = self.current {
                            self.close(Some(i), true);
                        }
                    }
                    VK_ESCAPE | VK_MENU | VK_F10 => self.close(None, true),
                    _ => {}
                }
            }
            WM_ACTIVATE if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                DISMISSED.set(Some(Instant::now()));
                self.close(None, false);
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_TIMER && wparam.0 == TIMER_CLOSE {
        let done = MENU.with(|cell| cell.try_borrow().is_ok_and(|m| m.as_ref().is_some_and(|m| m.hwnd == hwnd)));
        if done {
            close_now();
        } else {
            kill_timer(hwnd, TIMER_CLOSE);
        }
        return LRESULT(0);
    }
    if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_ACTIVATE as isize);
    }
    // nested calls message this window while the menu is borrowed; those fall through to the default.
    let handled = MENU.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard.as_mut().filter(|m| m.hwnd == hwnd).and_then(|m| m.handle(msg, wparam, lparam)),
        Err(_) => None,
    });
    // SAFETY: the arguments are this window procedure's own, passed through unchanged.
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}
