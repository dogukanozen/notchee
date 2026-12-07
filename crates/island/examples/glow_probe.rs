//! measures whether a full-width composition window over the screen's top edge both shows its visuals and lets
//! clicks through to a window of another thread, for each window style: `cargo run -p notchee --example glow_probe`.
//! moves and clicks the mouse over its own windows for a few seconds, then puts it back.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::UI::Composition::{Compositor, Visual};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Vector2;

const BACK: RECT = RECT { left: 100, top: 0, right: 700, bottom: 200 };
const GLOW: RECT = RECT { left: 100, top: 0, right: 700, bottom: 120 };
const CLICK: POINT = POINT { x: 400, y: 60 };
const OPAQUE: POINT = POINT { x: 250, y: 60 };
const HALF: POINT = POINT { x: 550, y: 60 };

static BACK_HWND: AtomicIsize = AtomicIsize::new(0);
static CLICKS: AtomicU32 = AtomicU32::new(0);
static GLOW_CLICKS: AtomicU32 = AtomicU32::new(0);
static HIT_TRANSPARENT: AtomicU32 = AtomicU32::new(0);

extern "system" fn back_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                CLICKS.fetch_add(1, Ordering::SeqCst);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let blue = CreateSolidBrush(COLORREF(0x00FF0000));
                FillRect(dc, &ps.rcPaint, blue);
                let _ = DeleteObject(blue.into());
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

extern "system" fn glow_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST if HIT_TRANSPARENT.load(Ordering::SeqCst) == 1 => LRESULT(HTTRANSPARENT as isize),
            WM_LBUTTONDOWN => {
                GLOW_CLICKS.fetch_add(1, Ordering::SeqCst);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn register(name: PCWSTR, proc: WNDPROC) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: proc,
            hInstance: GetModuleHandleW(None).unwrap().into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap(),
            lpszClassName: name,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

fn window(name: PCWSTR, r: RECT, ex: WINDOW_EX_STYLE) -> Result<HWND> {
    unsafe {
        CreateWindowExW(
            ex,
            name,
            name,
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )
    }
}

fn pump(d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pixel(p: POINT) -> (u8, u8, u8) {
    unsafe {
        let screen = GetDC(None);
        let c = GetPixel(screen, p.x, p.y);
        ReleaseDC(None, screen);
        ((c.0 & 0xFF) as u8, ((c.0 >> 8) & 0xFF) as u8, ((c.0 >> 16) & 0xFF) as u8)
    }
}

fn click(at: POINT) {
    unsafe {
        let _ = SetCursorPos(at.x, at.y);
        pump(Duration::from_millis(80));
        let input = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, ..Default::default() } },
        };
        SendInput(&[input(MOUSEEVENTF_LEFTDOWN), input(MOUSEEVENTF_LEFTUP)], size_of::<INPUT>() as i32);
    }
}

fn back_thread() {
    unsafe {
        register(w!("GlowProbeBack"), Some(back_proc));
        let back = window(w!("GlowProbeBack"), BACK, WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).unwrap();
        BACK_HWND.store(back.0 as isize, Ordering::SeqCst);
        let _ = ShowWindow(back, SW_SHOWNOACTIVATE);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?;
        let mut home = POINT::default();
        GetCursorPos(&mut home)?;

        std::thread::spawn(back_thread);
        while BACK_HWND.load(Ordering::SeqCst) == 0 {
            std::thread::sleep(Duration::from_millis(10));
        }
        let back = HWND(BACK_HWND.load(Ordering::SeqCst) as _);
        register(w!("GlowProbe"), Some(glow_proc));
        let compositor = Compositor::new()?;

        let base = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let modes: [(&str, WINDOW_EX_STYLE, bool, bool); 4] = [
            ("layered+transparent", base | WS_EX_LAYERED | WS_EX_TRANSPARENT, false, false),
            ("layered+transparent+alpha255", base | WS_EX_LAYERED | WS_EX_TRANSPARENT, true, false),
            ("transparent only", base | WS_EX_TRANSPARENT, false, false),
            ("nchittest HTTRANSPARENT", base, false, true),
        ];
        pump(Duration::from_millis(400));
        let before = (pixel(OPAQUE), pixel(HALF));
        println!("without glow: opaque spot {:?}, half spot {:?}", before.0, before.1);
        println!("{:<30} | opaque rgb      | half rgb        | from point | back clicks | glow clicks", "mode");
        for (name, ex, alpha, hit) in modes {
            HIT_TRANSPARENT.store(hit as u32, Ordering::SeqCst);
            let glow = window(w!("GlowProbe"), GLOW, ex)?;
            if alpha {
                SetLayeredWindowAttributes(glow, COLORREF(0), 255, LWA_ALPHA)?;
            }
            let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(glow, true)?;
            let root = compositor.CreateContainerVisual()?;
            let w = (GLOW.right - GLOW.left) as f32;
            let h = (GLOW.bottom - GLOW.top) as f32;
            for (x, a) in [(0.0, 255u8), (w / 2.0, 128u8)] {
                let s = compositor.CreateSpriteVisual()?;
                s.SetOffset(windows_numerics::Vector3 { X: x, Y: 0.0, Z: 0.0 })?;
                s.SetSize(Vector2 { X: w / 2.0, Y: h })?;
                s.SetBrush(&compositor.CreateColorBrushWithColor(windows::UI::Color { A: a, R: 255, G: 0, B: 0 })?)?;
                root.Children()?.InsertAtTop(&s)?;
            }
            target.SetRoot(&root.cast::<Visual>()?)?;
            let _ = ShowWindow(glow, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(glow, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            pump(Duration::from_millis(700));
            let (o, half) = (pixel(OPAQUE), pixel(HALF));
            let from = WindowFromPoint(CLICK);
            let who = if from == glow {
                "glow"
            } else if from == back {
                "back"
            } else {
                "other"
            };
            CLICKS.store(0, Ordering::SeqCst);
            GLOW_CLICKS.store(0, Ordering::SeqCst);
            click(CLICK);
            pump(Duration::from_millis(300));
            println!(
                "{name:<30} | {o:<15?} | {half:<15?} | {who:<10} | {:<11} | {}",
                CLICKS.load(Ordering::SeqCst),
                GLOW_CLICKS.load(Ordering::SeqCst)
            );
            drop(target);
            let _ = DestroyWindow(glow);
            pump(Duration::from_millis(200));
        }
        let _ = SetCursorPos(home.x, home.y);
        let _ = PostMessageW(Some(back), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    Ok(())
}
