use crate::content::Rect;
use crate::island::Metrics;
use crate::settings::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
    pub const fn alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }
}

/// `accent` fills what shows a value or starts playback: the play button, slider fills, sound bars, rings.
/// Slider fills and the play button run from `accent` to `accent_end`; the same color is a flat fill.
/// A glass body is a tint over the blurred backdrop, so `body` is translucent there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub body: Color,
    pub ink: Color,
    pub accent: Color,
    pub accent_end: Color,
    pub glass: bool,
    /// a hairline along the sides and bottom that fades out toward the top.
    pub edge: Option<Color>,
    /// soft light along the top and bottom of the body.
    pub sheen: bool,
}

impl Palette {
    const LIGHT: Self = Self::plain(Color::rgb(246, 246, 248), Color::rgb(24, 24, 27));
    const DARK: Self = Self::plain(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255));
    const WHITE: Color = Color::rgb(255, 255, 255);

    const fn plain(body: Color, ink: Color) -> Self {
        Self { body, ink, accent: ink, accent_end: ink, glass: false, edge: None, sheen: false }
    }

    const fn dark_with(accent: Color) -> Self {
        Self { accent, accent_end: accent, ..Self::DARK }
    }

    const fn glass(tint: Color, ink: Color, edge: Color) -> Self {
        Self { glass: true, edge: Some(edge), ..Self::plain(tint, ink) }
    }

    const fn graded(self, from: Color, to: Color) -> Self {
        Self { accent: from, accent_end: to, ..self }
    }

    pub fn resolve(theme: Theme, system_light: bool) -> Self {
        let white = Self::WHITE;
        match theme {
            Theme::System if system_light => Self::LIGHT,
            Theme::System | Theme::Dark => Self::DARK,
            Theme::Light => Self::LIGHT,
            Theme::Graphite => Self::plain(Color::rgb(28, 28, 31), Color::rgb(244, 244, 245)),
            Theme::Night => Self::plain(Color::rgb(16, 27, 48), Color::rgb(231, 238, 251)),
            Theme::Forest => Self::plain(Color::rgb(15, 30, 24), Color::rgb(229, 242, 234)),
            Theme::Sand => Self::plain(Color::rgb(236, 230, 219), Color::rgb(42, 37, 31)),
            Theme::Teal => Self::dark_with(Color::rgb(45, 212, 191)),
            Theme::Orange => Self::dark_with(Color::rgb(255, 159, 10)),
            Theme::Purple => Self::dark_with(Color::rgb(167, 139, 250)),
            Theme::FrostedDark => Self::glass(Color::rgb(28, 28, 30).alpha(140), white, white.alpha(56)),
            Theme::FrostedLight => {
                Self::glass(Color::rgb(246, 246, 248).alpha(158), Color::rgb(17, 17, 19), white.alpha(204))
            }
            Theme::ClearGlass => {
                Self { sheen: true, ..Self::glass(Color::rgb(20, 20, 24).alpha(56), white, white.alpha(115)) }
            }
            Theme::SmokedGlass => Self::glass(Color::rgb(10, 10, 12).alpha(189), white, white.alpha(56)),
            Theme::ObsidianGlass => Self::glass(
                Color::rgb(16, 13, 8).alpha(158),
                Color::rgb(246, 239, 224),
                Color::rgb(226, 196, 128).alpha(153),
            )
            .graded(Color::rgb(184, 141, 62), Color::rgb(236, 213, 156)),
            Theme::SapphireGlass => Self::glass(
                Color::rgb(10, 22, 58).alpha(140),
                Color::rgb(238, 243, 255),
                Color::rgb(120, 160, 255).alpha(140),
            )
            .graded(Color::rgb(109, 152, 255), Color::rgb(195, 214, 255)),
        }
    }

    /// the same look without the blurred backdrop: Windows 10, or transparency effects turned off.
    pub fn solid(self) -> Self {
        if !self.glass {
            return self;
        }
        Self { body: self.body.alpha(255), glass: false, ..self }
    }

    /// the flat color for fills too small to grade: bars, rings, dots.
    pub fn accent_mid(&self) -> Color {
        let mid = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
        let (a, b) = (self.accent, self.accent_end);
        Color { r: mid(a.r, b.r), g: mid(a.g, b.g), b: mid(a.b, b.b), a: a.a }
    }
}

pub fn luma(r: u8, g: u8, b: u8) -> f32 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0
}

/// the switch jumps because a continuously shifting color would match the backdrop at some tone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Backdrop {
    lifted: bool,
}

impl Backdrop {
    const THRESHOLD: f32 = 0.09;
    const HYSTERESIS: f32 = 0.015;
    const LIFT: f32 = 0.10;
    const GAP: f32 = 12.0;
    const STRIP: (f32, f32) = (24.0, 5.0);

    /// sampled beside the resting body, `width` wide, so it doesn't read its own color.
    pub fn strips(m: &Metrics, width: f32) -> [Rect; 2] {
        let center = m.canvas_size().0 * 0.5;
        let edge = width.max(m.collapsed.0) * 0.5 + m.ear + Self::GAP;
        let (w, h) = Self::STRIP;
        let (top, bottom) = (1.0, 1.0 + h);
        [
            Rect { left: center - edge - w, top, right: center - edge, bottom },
            Rect { left: center + edge, top, right: center + edge + w, bottom },
        ]
    }

    /// a tinted body moves by the same step and keeps its hue.
    pub fn body(&mut self, body: Color, backdrop: f32) -> Color {
        let tone = luma(body.r, body.g, body.b);
        let dark = tone < 0.5;
        let near = (backdrop - tone).abs();
        let limit = if self.lifted { Self::THRESHOLD + Self::HYSTERESIS } else { Self::THRESHOLD };
        self.lifted = near < limit;
        if !self.lifted {
            return body;
        }
        let v = if dark { backdrop + Self::LIFT } else { backdrop - Self::LIFT };
        let v = (v.clamp(0.0, 1.0) * 255.0).round();
        let shift = |c: u8| (v + (c as f32 - tone * 255.0).round()).clamp(0.0, 255.0) as u8;
        Color::rgb(shift(body.r), shift(body.g), shift(body.b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color = Color::rgb(0, 0, 0);
    const WHITE: Color = Color::rgb(255, 255, 255);

    #[test]
    fn dark_body_lifts_above_dark_backdrop_only() {
        let mut b = Backdrop::default();
        assert_eq!(b.body(BLACK, 0.0), Color::rgb(26, 26, 26));
        assert_eq!(b.body(BLACK, 0.08), Color::rgb(46, 46, 46));
        assert_eq!(b.body(BLACK, 0.12), BLACK);
        assert_eq!(b.body(BLACK, 0.5), BLACK);
        assert_eq!(b.body(BLACK, 1.0), BLACK);
    }

    #[test]
    fn dark_body_never_matches_backdrop() {
        let mut b = Backdrop::default();
        for i in (0..=255u8).chain((0..=255u8).rev()) {
            let bg = i as f32 / 255.0;
            let c = b.body(BLACK, bg);
            assert!((c.r as i32 - i as i32).abs() >= 23, "backdrop {i}: body {}", c.r);
        }
    }

    #[test]
    fn light_body_darkens_below_light_backdrop_only() {
        let mut b = Backdrop::default();
        assert_eq!(b.body(WHITE, 1.0), Color::rgb(230, 230, 230));
        assert_eq!(b.body(WHITE, 0.0), WHITE);
    }

    #[test]
    fn tinted_body_lifts_by_the_same_step_and_keeps_its_hue() {
        let night = Palette::resolve(Theme::Night, false).body;
        let tone = luma(night.r, night.g, night.b);
        let mut b = Backdrop::default();
        let c = b.body(night, tone);
        assert!(c.b > c.r && c.b > c.g, "still blue: {c:?}");
        assert!(luma(c.r, c.g, c.b) - tone >= 0.09, "{c:?}");
        assert_eq!(b.body(night, 0.5), night);
    }

    #[test]
    fn plain_themes_fill_with_ink_and_accent_themes_keep_the_dark_body() {
        for theme in
            [Theme::System, Theme::Light, Theme::Dark, Theme::Graphite, Theme::Night, Theme::Forest, Theme::Sand]
        {
            let p = Palette::resolve(theme, false);
            assert_eq!(p.accent, p.ink, "{theme:?}");
        }
        for theme in [Theme::Teal, Theme::Orange, Theme::Purple] {
            let p = Palette::resolve(theme, true);
            assert_eq!((p.body, p.ink), (BLACK, WHITE), "{theme:?}");
            assert_ne!(p.accent, p.ink, "{theme:?}");
        }
    }

    #[test]
    fn glass_themes_are_translucent_and_turn_solid_without_the_backdrop() {
        let glass = [
            Theme::FrostedDark,
            Theme::FrostedLight,
            Theme::ClearGlass,
            Theme::SmokedGlass,
            Theme::ObsidianGlass,
            Theme::SapphireGlass,
        ];
        for theme in glass {
            let p = Palette::resolve(theme, false);
            assert!(p.glass && p.body.a < 255 && p.edge.is_some(), "{theme:?}");
            let s = p.solid();
            assert!(!s.glass && s.body.a == 255 && s.body.alpha(p.body.a) == p.body, "{theme:?}");
            assert_eq!((s.ink, s.accent, s.edge), (p.ink, p.accent, p.edge), "{theme:?}");
        }
        let dark = Palette::resolve(Theme::Dark, false);
        assert_eq!(dark.solid(), dark);
        assert_eq!(dark.accent_mid(), dark.accent);
    }

    #[test]
    fn strips_sit_beside_every_resting_body_inside_the_canvas() {
        for shape in [crate::settings::Shape::Notch, crate::settings::Shape::Island] {
            let m = Metrics::for_shape(shape);
            let (cw, _) = m.canvas_size();
            for width in [m.locked_width, m.live.1, m.live.0, m.collapsed.0, 250.0, m.banner.0] {
                let body = width * 0.5 + m.ear;
                let [l, r] = Backdrop::strips(&m, width);
                assert!(l.left >= 0.0 && l.right <= cw * 0.5 - body, "{shape:?} {width}");
                assert!(r.left >= cw * 0.5 + body && r.right <= cw, "{shape:?} {width}");
                assert!(l.bottom <= m.collapsed.1 && r.bottom <= m.collapsed.1);
            }
            assert_eq!(
                Backdrop::strips(&m, m.live.0),
                Backdrop::strips(&m, m.collapsed.0),
                "as before for a short pill"
            );
        }
    }

    #[test]
    fn threshold_has_hysteresis() {
        let mut b = Backdrop::default();
        assert_ne!(b.body(BLACK, 0.08), BLACK);
        assert_ne!(b.body(BLACK, 0.10), BLACK, "when on, stays light just above the threshold");
        assert_eq!(b.body(BLACK, 0.11), BLACK);
        assert_eq!(b.body(BLACK, 0.10), BLACK, "when off, doesn't lighten above the threshold");
    }
}
