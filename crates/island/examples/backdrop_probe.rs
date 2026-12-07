//! measures whether a never-activated, topmost, no-redirection window like the island gets a live, blurred
//! backdrop from the host backdrop brush: `cargo run -p notchee --example backdrop_probe -- <host|bare|tint>`.
//! `host` sets the documented `DWMWA_USE_HOSTBACKDROPBRUSH` (Windows 11), `bare` leaves it off, `tint` is a
//! half-transparent color for comparison. A backdrop window under it changes color and shows stripes; the screen
//! is read back with DXGI desktop duplication, only inside these two windows.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::cell::Cell;
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::UI::Composition::{CompositionBrush, Compositor, Visual};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;
use windows_numerics::Vector2;

const BACK: RECT = RECT { left: 200, top: 200, right: 600, bottom: 400 };
const GLASS: RECT = RECT { left: 200, top: 200, right: 400, bottom: 400 };

#[derive(Clone, Copy, Debug)]
enum Fill {
    Red,
    Blue,
    Stripes,
    White,
    Black,
}

thread_local! {
    static FILL: Cell<Fill> = const { Cell::new(Fill::Red) };
}

extern "system" fn back_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let (w, h) = (BACK.right - BACK.left, BACK.bottom - BACK.top);
            let fill = |r: RECT, c: u32| {
                let b = CreateSolidBrush(COLORREF(c));
                FillRect(dc, &r, b);
                let _ = DeleteObject(b.into());
            };
            match FILL.get() {
                Fill::Red => fill(RECT { left: 0, top: 0, right: w, bottom: h }, 0x0000_00E0),
                Fill::Blue => fill(RECT { left: 0, top: 0, right: w, bottom: h }, 0x00E0_3000),
                Fill::White => fill(RECT { left: 0, top: 0, right: w, bottom: h }, 0x00FF_FFFF),
                Fill::Black => fill(RECT { left: 0, top: 0, right: w, bottom: h }, 0x0000_0000),
                Fill::Stripes => {
                    for x in (0..w).step_by(8) {
                        let c = if (x / 8) % 2 == 0 { 0x00FF_FFFF } else { 0x0000_0000 };
                        fill(RECT { left: x, top: 0, right: x + 8, bottom: h }, c);
                    }
                }
            }
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

extern "system" fn glass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe fn window(class: PCWSTR, proc: WNDPROC, r: RECT, ex: WINDOW_EX_STYLE) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: proc,
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        CreateWindowExW(
            ex,
            class,
            w!("probe"),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

struct Capture {
    ctx: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    device: ID3D11Device,
    stage: Option<ID3D11Texture2D>,
    origin: (i32, i32),
}

impl Capture {
    unsafe fn new(at: (i32, i32)) -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut a = 0;
            while let Ok(adapter) = factory.EnumAdapters1(a) {
                let mut o = 0;
                while let Ok(output) = adapter.EnumOutputs(o) {
                    let d = output.GetDesc()?.DesktopCoordinates;
                    if d.left <= at.0 && at.0 < d.right && d.top <= at.1 && at.1 < d.bottom {
                        let (mut device, mut ctx) = (None, None);
                        D3D11CreateDevice(
                            &adapter,
                            D3D_DRIVER_TYPE_UNKNOWN,
                            HMODULE::default(),
                            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                            None,
                            D3D11_SDK_VERSION,
                            Some(&mut device),
                            None,
                            Some(&mut ctx),
                        )?;
                        let device = device.unwrap();
                        let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
                        return Ok(Self { ctx: ctx.unwrap(), dup, device, stage: None, origin: (d.left, d.top) });
                    }
                    o += 1;
                }
                a += 1;
            }
            Err(Error::from(E_FAIL))
        }
    }

    /// drains the frames that arrived since the last call and keeps the newest image.
    unsafe fn grab(&mut self) -> Result<()> {
        unsafe {
            for i in 0..60 {
                let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut res = None;
                match self.dup.AcquireNextFrame(if i == 0 { 300 } else { 40 }, &mut info, &mut res) {
                    Ok(()) => {
                        if info.LastPresentTime != 0 || self.stage.is_none() {
                            let tex: ID3D11Texture2D = res.unwrap().cast()?;
                            if self.stage.is_none() {
                                let mut desc = D3D11_TEXTURE2D_DESC::default();
                                tex.GetDesc(&mut desc);
                                desc.Usage = D3D11_USAGE_STAGING;
                                desc.BindFlags = 0;
                                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                                desc.MiscFlags = 0;
                                let mut stage = None;
                                self.device.CreateTexture2D(&desc, None, Some(&mut stage))?;
                                self.stage = stage;
                            }
                            self.ctx.CopyResource(self.stage.as_ref().unwrap(), &tex);
                        }
                        self.dup.ReleaseFrame()?;
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        if i > 0 {
                            break;
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        }
    }

    /// mean color and mean neighbour difference (sharpness) of a screen rectangle.
    unsafe fn stats(&self, r: RECT) -> Result<([f32; 3], f32)> {
        unsafe {
            let stage = self.stage.as_ref().ok_or_else(|| Error::from(E_FAIL))?;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(stage, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let (mut sum, mut edge, mut n, mut m) = ([0f64; 3], 0f64, 0f64, 0f64);
            for y in r.top..r.bottom {
                let row = (map.pData as *const u8).add((y - self.origin.1) as usize * map.RowPitch as usize);
                let mut prev = None;
                for x in r.left..r.right {
                    let p = row.add((x - self.origin.0) as usize * 4);
                    let (b, g, rr) = (*p as f64, *p.add(1) as f64, *p.add(2) as f64);
                    sum[0] += rr;
                    sum[1] += g;
                    sum[2] += b;
                    n += 1.0;
                    let l = 0.2126 * rr + 0.7152 * g + 0.0722 * b;
                    if let Some(q) = prev {
                        edge += f64::abs(l - q);
                        m += 1.0;
                    }
                    prev = Some(l);
                }
            }
            self.ctx.Unmap(stage, 0);
            Ok(([(sum[0] / n) as f32, (sum[1] / n) as f32, (sum[2] / n) as f32], (edge / m) as f32))
        }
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

fn main() -> Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "host".into());
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok();
        let _queue = CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?;

        let back = window(w!("ProbeBack"), Some(back_proc), BACK, WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE)?;
        let _ = ShowWindow(back, SW_SHOWNOACTIVATE);
        let glass = window(
            w!("ProbeGlass"),
            Some(glass_proc),
            GLASS,
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
        )?;
        if !["bare", "tint"].contains(&mode.as_str()) {
            let on = BOOL(1);
            let r = DwmSetWindowAttribute(
                glass,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &on as *const BOOL as *const c_void,
                size_of::<BOOL>() as u32,
            );
            println!("DWMWA_USE_HOSTBACKDROPBRUSH: {r:?}");
        }
        let compositor = Compositor::new()?;
        let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(glass, true)?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetSize(Vector2 { X: (GLASS.right - GLASS.left) as f32, Y: (GLASS.bottom - GLASS.top) as f32 })?;
        let brush: CompositionBrush = if mode == "tint" {
            compositor.CreateColorBrushWithColor(windows::UI::Color { A: 128, R: 255, G: 255, B: 255 })?.cast()?
        } else if mode == "mask" {
            // the island's ears: the backdrop as a mask brush's source.
            let mask = compositor.CreateMaskBrush()?;
            let host = compositor.CreateHostBackdropBrush()?;
            println!("mask SetSource(host): {:?}", mask.SetSource(&host));
            let shape = compositor.CreateColorBrushWithColor(windows::UI::Color { A: 255, R: 0, G: 0, B: 0 })?;
            println!("mask SetMask(color): {:?}", mask.SetMask(&shape));
            mask.cast()?
        } else {
            compositor.CreateHostBackdropBrush()?.cast()?
        };
        println!("SetBrush: {:?}", visual.SetBrush(&brush));
        if mode == "clip" {
            // the island's body: the backdrop cut to a rounded rectangle.
            let g = compositor.CreateRoundedRectangleGeometry()?;
            g.SetSize(Vector2 { X: 200.0, Y: 200.0 })?;
            g.SetCornerRadius(Vector2 { X: 30.0, Y: 30.0 })?;
            let clip = compositor.CreateGeometricClipWithGeometry(&g)?;
            println!("SetClip(geometric): {:?}", visual.SetClip(&clip));
        }
        target.SetRoot(&visual.cast::<Visual>()?)?;
        let _ = ShowWindow(glass, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(glass, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        println!("foreground is ours: {}", GetForegroundWindow() == glass || GetForegroundWindow() == back);

        let mut cap = Capture::new((BACK.left + 10, BACK.top + 10))?;
        pump(Duration::from_millis(1200));
        let inside = RECT { left: 220, top: 240, right: 380, bottom: 360 };
        let outside = RECT { left: 420, top: 240, right: 580, bottom: 360 };
        println!("mode {mode}: backdrop   | glass rgb        sharp | open rgb         sharp");
        for fill in [Fill::Red, Fill::Blue, Fill::Stripes, Fill::White, Fill::Black, Fill::Stripes, Fill::Red] {
            FILL.set(fill);
            let _ = InvalidateRect(Some(back), None, true);
            pump(Duration::from_millis(900));
            cap.grab()?;
            let (g, gs) = cap.stats(inside)?;
            let (o, os) = cap.stats(outside)?;
            println!(
                "  {:<8} | {:>3.0} {:>3.0} {:>3.0}  {:>6.1} | {:>3.0} {:>3.0} {:>3.0}  {:>6.1}",
                format!("{fill:?}"),
                g[0],
                g[1],
                g[2],
                gs,
                o[0],
                o[1],
                o[2],
                os
            );
        }
        let _ = DestroyWindow(glass);
        let _ = DestroyWindow(back);
    }
    Ok(())
}
