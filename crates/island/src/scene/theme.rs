use notchee_core::{
    settings::Theme,
    theme::{Color, Palette},
};
use windows::{
    Graphics::{IGeometrySource2D, IGeometrySource2D_Impl},
    UI::Composition::{
        CompositionBrush, CompositionLinearGradientBrush, CompositionMappingMode, CompositionPath,
        CompositionPathGeometry, Compositor,
    },
    Win32::Foundation::{E_NOTIMPL, HWND},
    Win32::Graphics::Direct2D::{ID2D1Factory, ID2D1Geometry},
    Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute},
    Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    },
    Win32::System::WinRT::Graphics::Direct2D::{IGeometrySource2DInterop, IGeometrySource2DInterop_Impl},
    core::{BOOL, Interface, PCWSTR, Ref, Result, implement, w},
};
use windows_numerics::Vector2;

fn dword(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4;
    // SAFETY: value is a dword and size is its size in bytes.
    unsafe {
        RegGetValueW(root, key, name, RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size))
    }
    .ok()
    .ok()
    .map(|()| value)
}

fn windows_build() -> u32 {
    let mut text = [0u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: text is a buffer of size bytes.
    let read = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if read.is_err() {
        return 0;
    }
    String::from_utf16_lossy(&text).trim_end_matches('\0').parse().unwrap_or(0)
}

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

/// the host backdrop needs Windows 11; with transparency effects off the user asked for solid surfaces.
fn glass_available() -> bool {
    windows_build() >= 22000 && dword(HKEY_CURRENT_USER, PERSONALIZE, w!("EnableTransparency")).unwrap_or(1) != 0
}

pub fn palette(theme: Theme) -> Palette {
    let light = theme == Theme::System && dword(HKEY_CURRENT_USER, PERSONALIZE, w!("AppsUseLightTheme")) == Some(1);
    let p = Palette::resolve(theme, light);
    if p.glass && !glass_available() { p.solid() } else { p }
}

/// lets `window` draw the host backdrop; refused before Windows 11, where glass themes are solid anyway.
pub fn allow_glass(window: HWND) {
    let on = BOOL(1);
    // SAFETY: on is a BOOL that outlives the call and its size is given.
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            &on as *const BOOL as *const std::ffi::c_void,
            size_of::<BOOL>() as u32,
        )
    };
}

/// hands a direct2d geometry to the compositor, which can clip with it.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct GeometrySource(ID2D1Geometry);

impl IGeometrySource2D_Impl for GeometrySource_Impl {}

impl IGeometrySource2DInterop_Impl for GeometrySource_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }

    fn TryGetGeometryUsingFactory(&self, _factory: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(E_NOTIMPL.into())
    }
}

pub fn path(compositor: &Compositor, geometry: &ID2D1Geometry) -> Result<CompositionPathGeometry> {
    let source: IGeometrySource2D = GeometrySource(geometry.clone()).into();
    compositor.CreatePathGeometryWithPath(&CompositionPath::Create(&source)?)
}

/// a gradient from the top-left of what it fills toward `end`, in that shape's own 0..1 space.
pub fn gradient(
    compositor: &Compositor,
    end: (f32, f32),
    stops: &[(f32, Color)],
) -> Result<CompositionLinearGradientBrush> {
    let brush = compositor.CreateLinearGradientBrush()?;
    brush.SetMappingMode(CompositionMappingMode::Relative)?;
    brush.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
    brush.SetEndPoint(Vector2 { X: end.0, Y: end.1 })?;
    let list = brush.ColorStops()?;
    for &(at, c) in stops {
        list.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(at, composition(c))?)?;
    }
    Ok(brush)
}

/// the glass hairline: clear at the top edge, full along the lower sides and bottom.
pub fn edge(compositor: &Compositor, c: Color) -> Result<CompositionLinearGradientBrush> {
    gradient(compositor, (0.0, 1.0), &[(0.0, c.alpha(0)), (0.7, c), (1.0, c)])
}

/// light caught along the top and bottom of clear glass.
pub fn sheen(compositor: &Compositor) -> Result<CompositionLinearGradientBrush> {
    let white = Color::rgb(255, 255, 255);
    gradient(
        compositor,
        (0.0, 1.0),
        &[(0.0, white.alpha(36)), (0.3, white.alpha(0)), (0.8, white.alpha(0)), (1.0, white.alpha(20))],
    )
}

/// a value fill: flat, or graded left to right on themes with two accent colors.
pub fn fill(compositor: &Compositor, p: &Palette, alpha: u8) -> Result<CompositionBrush> {
    if p.accent == p.accent_end {
        return compositor.CreateColorBrushWithColor(composition(p.accent.alpha(alpha)))?.cast();
    }
    gradient(compositor, (1.0, 0.0), &[(0.0, p.accent.alpha(alpha)), (1.0, p.accent_end.alpha(alpha))])?.cast()
}

pub fn current() -> Palette {
    palette(crate::app::settings::current().appearance.theme)
}
pub fn composition(c: Color) -> windows::UI::Color {
    windows::UI::Color { A: c.a, R: c.r, G: c.g, B: c.b }
}
pub fn d2d(c: Color) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        r: c.r as f32 / 255.0,
        g: c.g as f32 / 255.0,
        b: c.b as f32 / 255.0,
        a: c.a as f32 / 255.0,
    }
}
