//! where the island sits, whether it shows, where the pointer is and which scene draws it; window-thread state
//! in `Cell`s, since window calls send messages that re-enter the procedure mid-update.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};

use notchee_core::i18n;
use notchee_core::island::{Metrics, Mode};
use notchee_core::settings::{Autohide, Fullscreen, Settings, Shape};
use notchee_win::display;
use notchee_win::window::{cursor, kill_timer, post, set_timer};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::app::settings;
use crate::app::{ids, router};
use crate::features::fullscreen;
use crate::features::tools;
use crate::scene;
use crate::scene::backdrop;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub width: u32,
    pub height: u32,
    pub dpi: f32,
}

impl Layout {
    pub fn scale(&self) -> f32 {
        self.dpi / 96.0
    }
}

/// the region is applied after the current handler returns, outside any scene borrow.
const WM_APP_REGION: u32 = ids::message("shell.region");
/// the scene lives on the window thread, so pointer events from other threads are routed through here.
const WM_APP_POINTER: u32 = ids::message("shell.pointer");
/// visibility is decided outside any scene borrow, so the scene asks for it through here.
const WM_APP_VISIBILITY: u32 = ids::message("shell.visibility");
/// the strip at the top edge that still takes the mouse while autohide keeps the island out of sight.
const PEEK_STRIP: f32 = 2.0;

static INSIDE: AtomicBool = AtomicBool::new(false);
static FLOATING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TARGET: AtomicU8 = AtomicU8::new(0);
static LOCKED: AtomicBool = AtomicBool::new(false);
/// the closed pill's width while it shows something, as `f32` bits; 0 for the line.
static PILL: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static SCENE: RefCell<Option<scene::Scene>> = const { RefCell::new(None) };
    static LAYOUT: Cell<Option<Layout>> = const { Cell::new(None) };
    static PLACED: Cell<Option<(isize, i32, i32)>> = const { Cell::new(None) };
    static USER_HIDDEN: Cell<bool> = const { Cell::new(false) };
    static FULLSCREEN: Cell<bool> = const { Cell::new(false) };
    static MAXIMIZED: Cell<bool> = const { Cell::new(false) };
    static NOTICE: Cell<bool> = const { Cell::new(false) };
    static PEEKING: Cell<bool> = const { Cell::new(false) };
    static PEEK_HIDDEN: Cell<bool> = const { Cell::new(false) };
    static SHOWN: Cell<bool> = const { Cell::new(true) };
    static FOLLOWED: Cell<isize> = const { Cell::new(0) };
    static MOVING: Cell<isize> = const { Cell::new(0) };
    static REGION: Cell<Option<Region>> = const { Cell::new(None) };
}

pub fn set_window(hwnd: HWND) {
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
}

pub fn set_scene(scene: Option<scene::Scene>) {
    SCENE.with(|cell| *cell.borrow_mut() = scene);
}

pub fn user_hidden() -> bool {
    USER_HIDDEN.get()
}

pub fn pointer_left() {
    if INSIDE.swap(false, Ordering::Relaxed) {
        post_pointer(false);
        recheck();
    }
}

pub fn pointer_inside() -> bool {
    INSIDE.load(Ordering::Relaxed)
}

/// the shell's own messages and timers, and the scene's timers, which it routes into the scene.
pub fn start(_hwnd: HWND) {
    router::on(WM_APP_REGION, |hwnd, _, _| {
        apply_region(hwnd);
        Some(LRESULT(0))
    });
    router::on(WM_APP_POINTER, |_, wparam, _| {
        with_scene(|s| s.pointer(wparam.0 != 0));
        Some(LRESULT(0))
    });
    router::on(WM_APP_VISIBILITY, |hwnd, _, _| {
        apply_visibility(hwnd);
        Some(LRESULT(0))
    });
    router::on_timer(backdrop::TIMER_BACKDROP, |hwnd, _| update_backdrop(hwnd));
    router::on_timer(TIMER_FOLLOW, |hwnd, _| follow(hwnd));
    for id in scene::TIMERS {
        router::on_timer(id, |hwnd, id| {
            with_scene(|s| s.timer(id));
            if id == scene::TIMER_PRESENCE {
                finish_move(hwnd);
            }
        });
    }
}

/// applies what the features don't own: following, shape, language, scene and placement.
pub fn settings_changed(hwnd: HWND, current: Settings) {
    arm_follow(hwnd);
    set_shape(current.appearance.shape);
    let language_changed = set_language(&current.appearance.language);
    let shortcuts_changed = with_scene(|s| s.settings(current)) == Some(true);
    watch_backdrop(hwnd, SHOWN.get());
    if !relocate(hwnd)
        && (shortcuts_changed || language_changed)
        && let Some(layout) = LAYOUT.get()
    {
        relayout_scene(layout, false);
    }
}

/// a Windows theme change can change the palette, which is drawn into the scene.
pub fn theme_changed() {
    if with_scene(|s| s.settings(settings::current())) == Some(true)
        && let Some(layout) = LAYOUT.get()
    {
        relayout_scene(layout, false);
    }
}

pub fn set_target(mode: Mode) {
    let v = match mode {
        Mode::Collapsed => 0,
        Mode::Expanded => 1,
        Mode::Hud => 2,
    };
    TARGET.store(v, Ordering::Relaxed);
}

pub fn set_locked(on: bool) {
    if LOCKED.swap(on, Ordering::Relaxed) != on {
        crate::features::tray::locked_changed(window());
    }
}

pub fn locked() -> bool {
    LOCKED.load(Ordering::Relaxed)
}

pub fn set_pill(width: Option<f32>) {
    PILL.store(width.map_or(0, f32::to_bits), Ordering::Relaxed);
}

pub enum DropEvent {
    Enter,
    Leave,
    Drop(Vec<String>),
}

pub fn drop_allowed() -> bool {
    SHOWN.get() && !LOCKED.load(Ordering::Relaxed) && tools::shows(notchee_core::tools::Page::Shelf)
}

pub fn drop_over(screen: POINT) -> bool {
    let hwnd = window();
    let inside = screen_inside(hwnd, screen);
    set_inside(hwnd, inside, false);
    inside
}

pub fn drop_files(e: DropEvent) {
    let hwnd = window();
    match e {
        DropEvent::Enter => tools::begin_drop(),
        DropEvent::Leave => {
            tools::end_drop(None);
            set_inside(hwnd, false, false);
        }
        DropEvent::Drop(paths) => {
            tools::end_drop(Some(paths));
            track_leave(hwnd);
        }
    }
    with_scene(|s| s.tools_changed());
}

/// the whole window is hit-testable while animating, so inside is judged against the target mode's body; over a
/// fullscreen app showing only alerts the mouse never counts.
pub fn inside(x: i32, y: i32) -> bool {
    if conceal() == Conceal::Alerts {
        return false;
    }
    match LAYOUT.get() {
        Some(layout) => {
            let (l, t, r, b) = hot_rect(&metrics(), layout, target());
            x >= l && x < r && y >= t && y < b
        }
        None => true,
    }
}

pub fn metrics() -> Metrics {
    Metrics::for_shape(if FLOATING.load(Ordering::Relaxed) { Shape::Island } else { Shape::Notch })
}

pub fn set_shape(shape: Shape) {
    FLOATING.store(shape == Shape::Island, Ordering::Relaxed);
}

fn screen_inside(hwnd: HWND, mut p: POINT) -> bool {
    // SAFETY: p is a local the call converts in place.
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    inside(p.x, p.y)
}

pub fn set_inside(hwnd: HWND, inside: bool, track: bool) {
    if inside != INSIDE.swap(inside, Ordering::Relaxed) {
        if inside && track {
            track_leave(hwnd);
        }
        post_pointer(inside);
        if inside && conceal() == Conceal::Peek {
            PEEKING.set(true);
        }
        recheck();
    }
}

fn track_leave(hwnd: HWND) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: t is a filled TRACKMOUSEEVENT with its cbSize.
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

pub fn sync_pointer(hwnd: HWND) {
    let inside = screen_inside(hwnd, cursor());
    set_inside(hwnd, inside, true);
    if inside {
        track_leave(hwnd);
    }
}

pub fn target() -> Mode {
    match TARGET.load(Ordering::Relaxed) {
        1 => Mode::Expanded,
        2 => Mode::Hud,
        _ => Mode::Collapsed,
    }
}

pub fn window() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as _)
}

pub fn post_pointer(inside: bool) {
    post(window(), WM_APP_POINTER, inside as usize);
}

pub fn with_scene<R>(f: impl FnOnce(&mut scene::Scene) -> R) -> Option<R> {
    SCENE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut guard) => guard.as_mut().map(f),
        Err(_) => None,
    })
}

fn relayout_scene(layout: Layout, enter: bool) {
    let m = &metrics();
    post_region(window(), m, layout, Mode::Collapsed, false);
    set_target(Mode::Collapsed);
    SCENE.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            let (pinned, locked) = guard.take().map_or((false, false), |s| (s.pinned(), s.locked()));
            match scene::Scene::new(window(), *m, layout, locked, enter || !SHOWN.get()) {
                Ok(mut scene) => {
                    scene.set_pinned(pinned);
                    if enter && SHOWN.get() {
                        // SAFETY: repositioning the island window in z-order takes plain values.
                        unsafe {
                            let _ = SetWindowPos(
                                window(),
                                Some(HWND_TOPMOST),
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                            );
                        }
                        scene.present(true);
                    }
                    *guard = Some(scene);
                }
                Err(e) => eprintln!("[Shell] scene rebuild failed: {e}"),
            }
        }
    });
    update_backdrop(window());
}

pub fn watch_backdrop(hwnd: HWND, visible: bool) {
    if visible && settings::current().appearance.adapt && !crate::scene::theme::current().glass {
        set_timer(hwnd, backdrop::TIMER_BACKDROP, backdrop::INTERVAL_MS);
    } else {
        kill_timer(hwnd, backdrop::TIMER_BACKDROP);
    }
}

fn update_backdrop(hwnd: HWND) {
    let Some(layout) = LAYOUT.get() else { return };
    if !settings::current().appearance.adapt {
        return;
    }
    if with_scene(|s| s.backdrop_readable()) != Some(true) {
        return;
    }
    let Some(strips) = with_scene(|s| s.backdrop_strips(&metrics())) else { return };
    if let Some(luma) = backdrop::sample(hwnd, &strips, layout.scale()) {
        with_scene(|s| s.backdrop(luma));
    }
}

/// on the island the gap above the body counts too, so pushing to the screen edge opens it.
fn resting(m: &Metrics) -> (f32, f32) {
    m.rest(LOCKED.load(Ordering::Relaxed), Some(PILL.load(Ordering::Relaxed)).filter(|&b| b != 0).map(f32::from_bits)).0
}

fn hot_rect(m: &Metrics, layout: Layout, mode: Mode) -> (i32, i32, i32, i32) {
    let s = layout.scale();
    let (cw, _) = m.canvas_size();
    let (w, h, pad_x, pad_y) = match mode {
        Mode::Collapsed => {
            let (w, h) = resting(m);
            (w, h, 16.0, 5.0)
        }
        Mode::Expanded => (m.expanded.0, m.expanded.1, m.ear, 0.0),
        Mode::Hud => (m.hud.0, m.hud.1, m.ear, 0.0),
    };
    let px = |v: f32| (v * s).round().max(0.0) as i32;
    (px((cw - w) * 0.5 - pad_x), 0, px((cw + w) * 0.5 + pad_x), px(m.top + h + pad_y))
}

/// the transparent area around the closed island passes clicks through to windows below.
#[derive(Clone, Copy)]
struct Region {
    left: i32,
    right: i32,
    bottom: i32,
}

pub fn post_region(hwnd: HWND, m: &Metrics, layout: Layout, mode: Mode, animating: bool) {
    let (left, _, right, bottom) = hot_rect(m, layout, mode);
    REGION.set((!animating).then_some(Region { left, right, bottom }));
    post(hwnd, WM_APP_REGION, 0);
}

pub fn process_cpu_ms() -> f64 {
    let mut t = [FILETIME::default(); 4];
    // SAFETY: the pseudo handle needs no closing and t holds the four out-parameters.
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut t[0], &mut t[1], &mut t[2], &mut t[3]);
    }
    let ticks = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    (ticks(t[2]) + ticks(t[3])) as f64 / 10_000.0
}

/// text drawn once into the scene changes only with a rebuild, so callers rebuild when this returns true.
pub fn set_language(choice: &str) -> bool {
    i18n::set(notchee_win::locale::resolve(choice))
}

const FOLLOW_EVERY_MS: u32 = 250;
const TIMER_FOLLOW: usize = ids::timer("shell.follow");

fn chosen_monitor() -> HMONITOR {
    let island = settings::current().island;
    if !island.follow_mouse {
        return monitor(island.monitor);
    }
    let followed = HMONITOR(FOLLOWED.get() as _);
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: followed is checked valid first and info carries its cbSize.
    if followed.is_invalid() || !unsafe { GetMonitorInfoW(followed, &mut info) }.as_bool() {
        let mon = cursor_monitor();
        FOLLOWED.set(mon.0 as isize);
        return mon;
    }
    followed
}

fn cursor_monitor() -> HMONITOR {
    // SAFETY: MonitorFromPoint takes plain values.
    unsafe { MonitorFromPoint(cursor(), MONITOR_DEFAULTTOPRIMARY) }
}

/// keeps polling while hidden for fullscreen so the island appears once the mouse reaches another screen.
pub fn arm_follow(hwnd: HWND) {
    if settings::current().island.follow_mouse && !USER_HIDDEN.get() {
        set_timer(hwnd, TIMER_FOLLOW, FOLLOW_EVERY_MS);
    } else {
        kill_timer(hwnd, TIMER_FOLLOW);
    }
    if !settings::current().island.follow_mouse {
        FOLLOWED.set(0);
    }
}

pub fn follow(hwnd: HWND) {
    let mon = cursor_monitor().0 as isize;
    if MOVING.get() != 0 {
        if mon == FOLLOWED.get() {
            MOVING.set(0);
            with_scene(|s| s.present(true));
        } else {
            MOVING.set(mon);
        }
        return;
    }
    let busy = target() != Mode::Collapsed
        || with_scene(|s| s.pinned()).unwrap_or(false)
        // SAFETY: GetCapture only reads this thread's capture state.
        || unsafe { !GetCapture().is_invalid() };
    if mon == FOLLOWED.get() || busy {
        return;
    }
    if SHOWN.get() && with_scene(|s| s.present(false)).is_some() {
        MOVING.set(mon);
        return;
    }
    FOLLOWED.set(mon);
    relocate(hwnd);
    update_fullscreen(hwnd);
}

fn finish_move(hwnd: HWND) {
    let mon = MOVING.replace(0);
    if mon == 0 {
        return;
    }
    FOLLOWED.set(mon);
    relocate(hwnd);
    update_fullscreen(hwnd);
}

pub fn monitor(n: u32) -> HMONITOR {
    // SAFETY: MonitorFromPoint takes plain values.
    let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    if n == 0 {
        return primary;
    }
    match display::list().into_iter().find(|d| d.number == n) {
        Some(d) => d.handle,
        None => {
            eprintln!(r"[Shell] \\.\DISPLAY{n} not connected, using the main screen");
            primary
        }
    }
}

pub fn place(hwnd: HWND, m: &Metrics) -> Result<Option<Layout>> {
    // SAFETY: mon is a live monitor handle, info carries its cbSize and hwnd is the island window.
    unsafe {
        let mon = chosen_monitor();
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut info);
        let (mut dx, mut dy) = (96, 96);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)?;
        let dpi = dx as f32 * settings::current().appearance.size.factor();
        let scale = dpi / 96.0;
        let (cw, ch) = m.canvas_size();
        let w = (cw * scale).ceil() as i32;
        let h = (ch * scale).ceil() as i32;
        let rc = info.rcMonitor;
        let (x, y) = (rc.left + (rc.right - rc.left - w) / 2, info.rcWork.top);
        let layout = Layout { width: w as u32, height: h as u32, dpi };
        let placed = (mon.0 as isize, x, y);
        let rebuild = PLACED.get().map(|p| p.0) != Some(placed.0) || LAYOUT.get() != Some(layout);
        if PLACED.get() == Some(placed) && !rebuild {
            return Ok(None);
        }
        // the move reports DPI changes synchronously, so state is written first to avoid placing twice.
        PLACED.set(Some(placed));
        LAYOUT.set(Some(layout));
        SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE)?;
        Ok(rebuild.then_some(layout))
    }
}

pub fn relocate(hwnd: HWND) -> bool {
    match place(hwnd, &metrics()) {
        Ok(Some(layout)) => {
            relayout_scene(layout, true);
            true
        }
        Ok(None) => false,
        Err(e) => {
            eprintln!("[Shell] layout failed: {e}");
            false
        }
    }
}

/// how the island is kept out of sight: not at all, only until a gauge or card comes, also until the mouse reaches
/// the top edge, or entirely.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Conceal {
    None,
    Alerts,
    Peek,
    Full,
}

fn conceal() -> Conceal {
    let island = settings::current().island;
    if USER_HIDDEN.get() {
        return Conceal::Full;
    }
    if FULLSCREEN.get() {
        match island.fullscreen {
            Fullscreen::Hide => return Conceal::Full,
            Fullscreen::Alerts => return Conceal::Alerts,
            Fullscreen::Show => {}
        }
    }
    match island.autohide {
        Autohide::Always => Conceal::Peek,
        Autohide::Maximized if MAXIMIZED.get() => Conceal::Peek,
        _ => Conceal::None,
    }
}

pub fn recheck() {
    post(window(), WM_APP_VISIBILITY, 0);
}

/// the top edge lights only where the island could show: not while the user hid it, and over a fullscreen app
/// only when the island shows there too.
pub fn glow_allowed() -> bool {
    !USER_HIDDEN.get() && (!FULLSCREEN.get() || settings::current().island.fullscreen == Fullscreen::Show)
}

/// a gauge or card on screen brings a concealed island back for as long as it shows.
pub fn set_notice(on: bool) {
    if NOTICE.replace(on) != on {
        recheck();
    }
}

/// while autohide keeps the island out of sight its window stays up with only the top strip taking the mouse.
pub fn keeps_window() -> bool {
    PEEK_HIDDEN.get()
}

pub fn apply_visibility(hwnd: HWND) {
    let kind = conceal();
    if PEEKING.get()
        && (kind != Conceal::Peek
            || (!INSIDE.load(Ordering::Relaxed)
                && target() == Mode::Collapsed
                && !with_scene(|s| s.pinned()).unwrap_or(false)))
    {
        PEEKING.set(false);
    }
    let show = tools::alert_visible()
        || match kind {
            Conceal::None => true,
            Conceal::Alerts => NOTICE.get(),
            Conceal::Peek => NOTICE.get() || PEEKING.get(),
            Conceal::Full => false,
        };
    let peek_hidden = !show && kind == Conceal::Peek;
    if peek_hidden != PEEK_HIDDEN.replace(peek_hidden) {
        post(hwnd, WM_APP_REGION, 0);
        if show == SHOWN.get() {
            // SAFETY: hwnd is the island window, shown and hidden on its own thread.
            unsafe {
                if peek_hidden {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                } else {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }
    if show == SHOWN.replace(show) {
        return;
    }
    // SAFETY: hwnd is the island window, shown and hidden on its own thread.
    unsafe {
        if !show {
            tools::end_entry(hwnd, true);
        }
        if !show && INSIDE.swap(false, Ordering::Relaxed) {
            post_pointer(false);
        }
        if show {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        if with_scene(|s| s.present(show)).is_none() && !show {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        watch_backdrop(hwnd, show);
        with_scene(|s| s.visibility_changed());
    }
}

pub fn update_fullscreen(hwnd: HWND) {
    let (full, maximized) = fullscreen::active(hwnd);
    FULLSCREEN.set(full);
    MAXIMIZED.set(maximized);
    apply_visibility(hwnd);
}

pub fn toggle_hidden(hwnd: HWND) {
    USER_HIDDEN.set(!USER_HIDDEN.get());
    arm_follow(hwnd);
    apply_visibility(hwnd);
}

fn apply_region(hwnd: HWND) {
    let strip = match LAYOUT.get() {
        Some(layout) if PEEK_HIDDEN.get() => {
            let (l, _, r, _) = hot_rect(&metrics(), layout, Mode::Collapsed);
            Some(Region { left: l, right: r, bottom: (PEEK_STRIP * layout.scale()).round().max(1.0) as i32 })
        }
        _ => None,
    };
    // SAFETY: the window takes ownership of the region, which is not used again here.
    unsafe {
        match strip.or(REGION.get()) {
            Some(Region { left, right, bottom }) => {
                SetWindowRgn(hwnd, Some(CreateRectRgn(left, 0, right, bottom)), false);
            }
            None => {
                SetWindowRgn(hwnd, None, false);
            }
        }
    }
}
