use crate::island::Metrics;
use crate::meter;
use crate::settings::PillSettings;
use crate::spring::SpringParams;
use crate::usage::Tool;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self { left, top, right: left + width, bottom: top + height }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub fn overlaps(&self, other: &Rect) -> bool {
        self.left < other.right && other.left < self.right && self.top < other.bottom && other.top < self.bottom
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Prev,
    TogglePlay,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Control(Button),
    Source,
    Speaker,
    Sun,
    Mixer,
    Slider(f32),

    Shortcut(usize),
    Seek(f32),
    Pin,
    Settings,
}

pub const BAR_HOVER_THICKNESS: f32 = 6.0;
pub const KNOB_RADIUS: f32 = 6.0;
pub const BAR_HOVER_SPRING: SpringParams = SpringParams::new(0.2, 1.0);

pub const MAX_SHORTCUTS: usize = 3;

pub const MAX_SOURCE_DOTS: usize = 5;
pub const DOT: f32 = 5.0;
pub const DOT_ACTIVE: f32 = 14.0;
pub const DOT_GAP: f32 = 4.0;
pub const DOT_DIM: f32 = 90.0;
pub const SOURCE_SPRING: SpringParams = SpringParams::new(0.32, 0.78);
pub const EDGE_SPRING: SpringParams = SpringParams::new(0.34, 1.0);
pub const EDGE_KICK: f32 = 190.0;
pub const TRACK_SHIFT: f32 = 12.0;
pub const TRACK_FADE: f32 = 1.8;
pub const STRIP_SPRING: SpringParams = SpringParams::new(0.24, 1.0);
const TIME_WIDTH: f32 = 38.0;
pub const BARS_HEIGHT: f32 = 20.0;
const BARS_GAP: f32 = 10.0;
/// drawing and hit testing both read this layout so they never disagree.
#[derive(Clone, Copy, Debug)]
pub struct ContentLayout {
    pub cover: Rect,
    pub cover_radius: f32,
    pub badge: Rect,
    pub title: Rect,
    pub subtitle: Rect,
    pub track: Rect,
    pub bar: Rect,
    pub bar_hit: Rect,
    pub elapsed: Rect,
    pub total: Rect,
    dots_x: f32,
    dots_y: f32,
    pub buttons: [(Button, Rect); 3],
    pub bars: Rect,
    pub media: Rect,
    pub pin: Rect,
    pub settings: Rect,
    pub speaker: Rect,
    pub sun: Rect,
    mixer: Rect,
    mixer_on: bool,
    bright: bool,
    pub slider: Rect,
    pub slider_hit: Rect,
    pub percent: Rect,
    pub divider: Rect,
    shortcuts: [Rect; MAX_SHORTCUTS],
    shortcut_count: usize,
}

impl ContentLayout {
    pub fn new(m: &Metrics, shortcuts: usize) -> Self {
        let (cw, _) = m.canvas_size();
        let (ew, eh) = m.expanded;
        let pad = 20.0;
        let (left, right) = ((cw - ew) * 0.5 + pad, (cw + ew) * 0.5 - pad);
        let top = 36.0;
        let cover = Rect::new(left, top, 76.0, 76.0);
        let badge = Rect::new(cover.right - 15.0, cover.bottom - 15.0, 20.0, 20.0);

        let tx = cover.right + 18.0;
        let bar = Rect::new(tx, cover.bottom - 16.0, right - tx, 4.0);
        let time_top = bar.bottom + 3.0;

        let mid = cw * 0.5;
        let cy = cover.bottom + 36.0;
        let (side, play, gap) = (36.0, 44.0, 18.0);
        let button = |cx: f32, size: f32| Rect::new(cx - size * 0.5, cy - size * 0.5, size, size);
        let buttons = [
            (Button::Prev, button(mid - play * 0.5 - gap - side * 0.5, side)),
            (Button::TogglePlay, button(mid, play)),
            (Button::Next, button(mid + play * 0.5 + gap + side * 0.5, side)),
        ];

        let pin = Rect::new(right - 25.0, 3.0, 20.0, 20.0);
        let settings = Rect::new(cw - pin.right, pin.top, pin.width(), pin.height());

        let row = eh - 42.0;
        let icon = 24.0;
        let gap = 12.0;
        let n = shortcuts.min(MAX_SHORTCUTS);
        let mut slots = [Rect::new(0.0, 0.0, 0.0, 0.0); MAX_SHORTCUTS];
        for (i, slot) in slots.iter_mut().take(n).enumerate() {
            let from_right = (n - i) as f32;
            *slot = Rect::new(right - from_right * icon - (from_right - 1.0) * gap, row - icon * 0.5, icon, icon);
        }
        let dock = MAX_SHORTCUTS as f32;
        let divider_x = right - dock * icon - (dock - 1.0) * gap - 18.0;
        let choice = 28.0;
        let speaker = Rect::new(left - 2.0, row - choice * 0.5, choice, choice);
        let sun = Rect::new(speaker.right + 4.0, speaker.top, choice, choice);
        let percent = Rect::new(divider_x - 20.0 - 30.0, row - 8.0, 30.0, 16.0);
        let sx = sun.right + 14.0;
        let slider = Rect::new(sx, row - 2.0, percent.left - 4.0 - sx, 4.0);

        let bars = Rect::new(right - meter::width(), top + 8.0, meter::width(), BARS_HEIGHT);
        Self {
            cover,
            cover_radius: 14.0,
            badge,
            title: Rect::new(tx, top + 8.0, right - tx, 20.0),
            subtitle: Rect::new(tx, top + 30.0, right - tx, 18.0),
            track: Rect { left: cover.left - 2.0, top: cover.top - 2.0, right, bottom: badge.bottom + 3.0 },
            bar,
            bar_hit: Rect {
                left: bar.left - 6.0,
                top: bar.top - 8.0,
                right: bar.right + 6.0,
                bottom: bar.bottom + 8.0,
            },
            elapsed: Rect::new(tx, time_top, TIME_WIDTH, 16.0),
            total: Rect::new(right - TIME_WIDTH, time_top, TIME_WIDTH, 16.0),
            dots_x: left - 10.0,
            dots_y: (cover.top + cover.bottom) * 0.5,
            buttons,
            bars,
            media: Rect { left: left - 16.0, top: cover.top, right, bottom: buttons[1].1.bottom },
            pin,
            settings,
            speaker,
            sun,
            mixer: Rect::new(sun.right + 4.0, sun.top, choice, choice),
            mixer_on: false,
            bright: true,
            slider,
            slider_hit: Rect {
                left: slider.left - 6.0,
                top: speaker.top,
                right: slider.right + 6.0,
                bottom: speaker.bottom,
            },
            percent,
            divider: Rect::new(divider_x, row - 12.0, 1.0, 24.0),
            shortcuts: slots,
            shortcut_count: n,
        }
    }

    pub fn with_bars(mut self, on: bool) -> Self {
        if on {
            let right = self.bars.left - BARS_GAP;
            self.title.right = right;
            self.subtitle.right = right;
            self.track.right = right;
        }
        self
    }

    /// the mixer button sits after the sun, or in its place when there is no brightness slider; the slider
    /// starts after it either way.
    pub fn with_mixer(mut self, on: bool, bright: bool) -> Self {
        self.mixer_on = on;
        self.bright = bright;
        if on {
            self.slider.left = self.mixer.right + 14.0;
            self.slider_hit.left = self.slider.left - 6.0;
        }
        self
    }

    pub fn mixer_button(&self) -> Rect {
        if self.bright { self.mixer } else { self.sun }
    }

    pub fn shortcuts(&self) -> &[Rect] {
        &self.shortcuts[..self.shortcut_count]
    }

    /// `comp` mirrors this formula as an expression; keep them in sync.
    pub fn source_dot(&self, i: usize, count: f32, active: f32, edge: f32) -> (Rect, f32) {
        let emphasis = |j: usize| (1.0 - (active - j as f32).abs()).max(0.0);
        let height = |j: usize| DOT + (DOT_ACTIVE - DOT) * emphasis(j);
        let column = count * DOT + (DOT_ACTIVE - DOT) + (count - 1.0) * DOT_GAP;
        let top = self.dots_y - column * 0.5 + (0..i).map(|j| height(j) + DOT_GAP).sum::<f32>();
        let on = emphasis(i);
        (Rect::new(self.dots_x - DOT * 0.5, top - on * (-edge).max(0.0), DOT, height(i) + on * edge.abs()), on)
    }

    pub fn dots_center(&self) -> (f32, f32) {
        (self.dots_x, self.dots_y)
    }

    /// `comp` mirrors this formula as an expression; keep them in sync.
    pub fn track_pose(v: f32) -> (f32, f32) {
        (v * TRACK_SHIFT, (1.0 - v.abs() * TRACK_FADE).clamp(0.0, 1.0))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if self.pin.contains(x, y) {
            return Some(Hit::Pin);
        }
        if self.settings.contains(x, y) {
            return Some(Hit::Settings);
        }
        if let Some(i) = self.shortcuts().iter().position(|r| r.contains(x, y)) {
            return Some(Hit::Shortcut(i));
        }
        if self.cover.contains(x, y) || self.badge.contains(x, y) {
            return Some(Hit::Source);
        }
        if self.speaker.contains(x, y) {
            return Some(Hit::Speaker);
        }
        if self.mixer_on && self.mixer_button().contains(x, y) {
            return Some(Hit::Mixer);
        }
        if self.sun.contains(x, y) {
            return Some(Hit::Sun);
        }
        if self.slider_hit.contains(x, y) {
            return Some(Hit::Slider(self.slider_at(x)));
        }
        if self.bar_hit.contains(x, y) {
            return Some(Hit::Seek(self.seek_at(x)));
        }
        self.buttons.iter().find(|(_, r)| r.contains(x, y)).map(|(b, _)| Hit::Control(*b))
    }

    pub fn slider_at(&self, x: f32) -> f32 {
        ((x - self.slider.left) / self.slider.width()).clamp(0.0, 1.0)
    }

    pub fn wheels_source(&self, x: f32, y: f32) -> bool {
        self.media.contains(x, y) && !self.bar_hit.contains(x, y)
    }

    pub fn seek_at(&self, x: f32) -> f32 {
        ((x - self.bar.left) / self.bar.width()).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct HudLayout {
    pub icon: Rect,
    pub bar: Rect,
    pub text: Rect,
}

impl HudLayout {
    pub fn new(m: &Metrics) -> Self {
        let (cw, _) = m.canvas_size();
        let (hw, hh) = m.hud;
        let left = (cw - hw) * 0.5 + 12.0;
        let right = (cw + hw) * 0.5 - 12.0;
        let icon = Rect::new(left, (hh - 22.0) * 0.5, 22.0, 22.0);
        let text = Rect::new(right - 30.0, 0.0, 30.0, hh);
        let bx = icon.right + 8.0;
        Self { icon, bar: Rect::new(bx, (hh - 4.0) * 0.5, text.left - 8.0 - bx, 4.0), text }
    }
}

pub const BANNER_MIN_GROWTH: f32 = 24.0;
/// between two parts in one zone of the closed pill.
pub const PILL_GAP: f32 = 6.0;
/// between two zones.
pub const PILL_GROUP: f32 = 10.0;
pub const PILL_COVER_RADIUS: f32 = 4.0;
pub const RING_STROKE: f32 = 2.5;
pub const MIC_DOT: f32 = 6.0;
pub const PERCENT_GAP: f32 = 2.0;
/// wide enough for "100", so the pill keeps its width as the number moves.
pub const PERCENT_WIDTH: f32 = 20.0;
/// between the microphone dot and the bars while the song name shows.
const MIC_BESIDE_BARS: f32 = 3.0;
/// between the song name and the bars.
const BANNER_TEXT_END: f32 = 12.0;

/// something the closed pill can show; the id is how the settings file names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Cover,
    Bars,
    Mic,
    Timer,
    Claude,
    Codex,
    Antigravity,
    Grok,
}

impl Part {
    pub const ALL: [Part; 8] =
        [Part::Cover, Part::Bars, Part::Mic, Part::Timer, Part::Claude, Part::Codex, Part::Antigravity, Part::Grok];

    pub fn id(self) -> &'static str {
        match self {
            Part::Cover => "cover",
            Part::Bars => "bars",
            Part::Mic => "mic",
            Part::Timer => "timer",
            Part::Claude => "claude",
            Part::Codex => "codex",
            Part::Antigravity => "antigravity",
            Part::Grok => "grok",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn tool(self) -> Option<Tool> {
        match self {
            Part::Claude => Some(Tool::Claude),
            Part::Codex => Some(Tool::Codex),
            Part::Antigravity => Some(Tool::Antigravity),
            Part::Grok => Some(Tool::Grok),
            _ => None,
        }
    }

    /// what could show in the pill right now, in `ALL` order: the cover and bars while music plays, the mic while
    /// something records, the timer while it runs and the rings of `tools`, the AI tools whose usage is on show.
    pub fn showing(live: bool, mic: bool, timer: bool, tools: &[Tool]) -> Vec<Part> {
        let on = |part: Part| match part {
            Part::Cover | Part::Bars => live,
            Part::Mic => mic,
            Part::Timer => timer,
            Part::Claude | Part::Codex | Part::Antigravity | Part::Grok => {
                part.tool().is_some_and(|t| tools.contains(&t))
            }
        };
        Self::ALL.into_iter().filter(|&part| on(part)).collect()
    }

    /// the cover's side; rings are as big so the pill reads as one row.
    pub fn item(m: &Metrics) -> f32 {
        m.live.1 - 8.0
    }

    pub fn bars_height(m: &Metrics) -> f32 {
        m.live.1 - 12.0
    }

    pub fn width(self, m: &Metrics, percent: bool) -> f32 {
        match self {
            Part::Cover | Part::Timer => Self::item(m),
            Part::Bars => meter::width(),
            Part::Mic => MIC_DOT,
            Part::Claude | Part::Codex | Part::Antigravity | Part::Grok if percent => {
                Self::item(m) + PERCENT_GAP + PERCENT_WIDTH
            }
            Part::Claude | Part::Codex | Part::Antigravity | Part::Grok => Self::item(m),
        }
    }

    /// how far it keeps from the pill's round end.
    fn inset(self, m: &Metrics) -> f32 {
        match self {
            Part::Bars => m.live_radius - 2.0,
            _ => (m.live.1 - Self::item(m)) * 0.5 + 4.0,
        }
    }
}

/// what a part of the pill holds on to while the body resizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Left,
    Center,
    Right,
}

impl Anchor {
    /// from the body's left edge, for a body `width` wide.
    pub fn edge(self, width: f32) -> f32 {
        match self {
            Anchor::Left => 0.0,
            Anchor::Center => width * 0.5,
            Anchor::Right => width,
        }
    }
}

/// a part's left edge, `offset` from its anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub part: Part,
    pub anchor: Anchor,
    pub offset: f32,
    pub width: f32,
}

impl Slot {
    /// `comp` mirrors this as an expression of the body's width; keep them in sync.
    pub fn left(&self, cw: f32, width: f32) -> f32 {
        (cw - width) * 0.5 + self.anchor.edge(width) + self.offset
    }

    fn at(part: Part, anchor: Anchor, left: f32, width: f32, size: f32) -> Self {
        Self { part, anchor, offset: left - anchor.edge(width), width: size }
    }
}

/// the closed pill: the parts on show and how wide it is. Left parts sit from the left end, right parts up to the
/// right end, the middle ones in the middle; the room the user left goes between them, and with a side empty the
/// pill narrows around the middle.
#[derive(Clone, Debug, PartialEq)]
pub struct PillPlan {
    pub width: f32,
    /// the narrowest the parts on show allow.
    pub content: f32,
    pub slots: Vec<Slot>,
}

impl PillPlan {
    /// `None` while nothing but the microphone dot shows: the island stays a line with the dot in its middle.
    pub fn new(m: &Metrics, pill: &PillSettings, visible: &[Part]) -> Option<Self> {
        let zones = pill.zones().map(|z| z.into_iter().filter(|p| visible.contains(p)).collect::<Vec<_>>());
        if zones.iter().flatten().all(|&p| p == Part::Mic) {
            return None;
        }
        Some(Self::place(m, zones, pill.space(), pill.percent))
    }

    /// whether every part the settings name fits in the widest pill.
    pub fn fits(m: &Metrics, pill: &PillSettings) -> bool {
        content(m, &pill.zones(), pill.percent) <= m.banner.0
    }

    fn place(m: &Metrics, mut zones: [Vec<Part>; 3], space: f32, percent: bool) -> Self {
        let cap = m.banner.0;
        // a hand-edited file can name more than fits; the last parts give way.
        while content(m, &zones, percent) > cap {
            let Some(z) = zones.iter_mut().rev().find(|z| !z.is_empty()) else { break };
            z.pop();
        }
        let need = content(m, &zones, percent);
        // whole even DIPs keep edge-anchored text on whole pixels at 100% and 150%.
        let even = |w: f32| (w * 0.5).ceil() * 2.0;
        let width = even((need + space).min(cap).max(need)).min(cap).max(m.live.1);
        let w = |p: Part| p.width(m, percent);
        let [left, center, right] = &zones;
        let mut slots = Vec::new();

        let mut x = left.first().map_or(0.0, |p| p.inset(m));
        for &p in left {
            slots.push(Slot::at(p, Anchor::Left, x, width, w(p)));
            x += w(p) + PILL_GAP;
        }
        let low = if left.is_empty() { center.first().map_or(0.0, |p| p.inset(m)) } else { x - PILL_GAP + PILL_GROUP };

        let start = width - right.last().map_or(0.0, |p| p.inset(m)) - span(m, right, percent);
        let mut x = start;
        for &p in right {
            slots.push(Slot::at(p, Anchor::Right, x, width, w(p)));
            x += w(p) + PILL_GAP;
        }
        let high =
            if right.is_empty() { width - center.last().map_or(0.0, |p| p.inset(m)) } else { start - PILL_GROUP };

        let wide = span(m, center, percent);
        let mut x = ((width - wide) * 0.5).min(high - wide).max(low);
        for &p in center {
            slots.push(Slot::at(p, Anchor::Center, x, width, w(p)));
            x += w(p) + PILL_GAP;
        }
        Self { width, content: need, slots }
    }

    /// the song-change banner, the same whatever the settings: cover at the left end, the name, bars at the right
    /// end and, while it shows, the microphone dot just left of the bars; nothing else. Each part keeps the anchor
    /// of its zone, so the offsets are what put it there at the banner's width.
    pub fn banner(m: &Metrics, pill: &PillSettings, visible: &[Part], text: f32) -> Self {
        let base = Self::new(m, pill, visible).map_or(m.live.0, |p| p.width);
        let width = Self::banner_width(m, text, base);
        let bars = width - Part::Bars.inset(m) - meter::width();
        let mut slots = vec![
            Slot::at(Part::Cover, pill.anchor(Part::Cover), Part::Cover.inset(m), width, Part::item(m)),
            Slot::at(Part::Bars, pill.anchor(Part::Bars), bars, width, meter::width()),
        ];
        if visible.contains(&Part::Mic) && pill.shows(Part::Mic) {
            let left = bars - MIC_BESIDE_BARS - MIC_DOT;
            slots.push(Slot::at(Part::Mic, pill.anchor(Part::Mic), left, width, MIC_DOT));
        }
        Self { width, content: width, slots }
    }

    /// the song name's box: its left from the body's left edge, and its width at the widest.
    pub fn banner_text(m: &Metrics) -> (f32, f32) {
        let left = Part::Cover.inset(m) + Part::item(m) + PILL_GROUP;
        (left, m.banner.0 - left - Self::banner_end(m))
    }

    fn banner_end(m: &Metrics) -> f32 {
        Part::Bars.inset(m) + meter::width() + BANNER_TEXT_END
    }

    /// as wide as the name needs, a little wider than the pill it grows from so the change shows, at most the cap.
    pub fn banner_width(m: &Metrics, text: f32, base: f32) -> f32 {
        let needed = Self::banner_text(m).0 + text + Self::banner_end(m);
        needed.max(base + BANNER_MIN_GROWTH).min(m.banner.0)
    }

    pub fn slot(&self, part: Part) -> Option<&Slot> {
        self.slots.iter().find(|s| s.part == part)
    }
}

fn span(m: &Metrics, zone: &[Part], percent: bool) -> f32 {
    zone.iter().map(|p| p.width(m, percent)).sum::<f32>() + zone.len().saturating_sub(1) as f32 * PILL_GAP
}

fn content(m: &Metrics, zones: &[Vec<Part>; 3], percent: bool) -> f32 {
    let groups: Vec<&Vec<Part>> = zones.iter().filter(|z| !z.is_empty()).collect();
    let (Some(first), Some(last)) = (groups.first(), groups.last()) else { return 0.0 };
    let ends = first[0].inset(m) + last[last.len() - 1].inset(m);
    ends + groups.iter().map(|z| span(m, z, percent)).sum::<f32>() + (groups.len() - 1) as f32 * PILL_GROUP
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spring::Spring;

    fn pill(left: &[&str], center: &[&str], right: &[&str], space: i32, percent: bool) -> PillSettings {
        let ids = |z: &[&str]| z.iter().map(|s| s.to_string()).collect();
        PillSettings { left: ids(left), center: ids(center), right: ids(right), space, percent, ..Default::default() }
    }

    fn rect(m: &Metrics, plan: &PillPlan, s: &Slot) -> Rect {
        let (cw, _) = m.canvas_size();
        let h = match s.part {
            Part::Bars => Part::bars_height(m),
            Part::Mic => MIC_DOT,
            _ => Part::item(m),
        };
        Rect::new(s.left(cw, plan.width), (m.live.1 - h) * 0.5, s.width, h)
    }

    #[test]
    fn the_default_pill_puts_cover_bars_and_dot_where_they_were() {
        let m = Metrics::default();
        let (cw, _) = m.canvas_size();
        let p = PillSettings::default();
        // the positions before the pill could be arranged: cover 8 DIP in, bars 10 DIP in, the dot in the middle.
        let (cover, bars, mic, w) = (Part::item(&m), meter::width(), MIC_DOT, m.live.0);
        let music = PillPlan::new(&m, &p, &[Part::Cover, Part::Bars]).unwrap();
        assert_eq!(music.width, w);
        assert_eq!(music.slot(Part::Cover).unwrap().left(cw, w), (cw - w) * 0.5 + 8.0);
        assert_eq!(music.slot(Part::Bars).unwrap().left(cw, w), (cw + w) * 0.5 - 10.0 - bars);
        assert_eq!(rect(&m, &music, music.slot(Part::Cover).unwrap()).height(), cover);
        assert_eq!(rect(&m, &music, music.slot(Part::Bars).unwrap()).height(), m.live.1 - 12.0);
        let with_dot = PillPlan::new(&m, &p, &[Part::Cover, Part::Bars, Part::Mic]).unwrap();
        let dot = with_dot.slot(Part::Mic).unwrap();
        assert_eq!(dot.left(cw, with_dot.width) + mic * 0.5, cw * 0.5, "the dot stays in the middle");

        let (text_left, text_width) = PillPlan::banner_text(&m);
        assert_eq!((text_left, text_width), (8.0 + cover + 10.0, m.banner.0 - text_left - 10.0 - bars - 12.0));
        for text in [0.0, 150.0, 999.0] {
            let b = PillPlan::banner(&m, &p, &[Part::Cover, Part::Bars], text);
            let before = (text_left + text + 10.0 + bars + 12.0).clamp(w + BANNER_MIN_GROWTH, m.banner.0);
            assert_eq!(b.width, before, "{text}");
            assert_eq!(b.slot(Part::Cover).unwrap().left(cw, b.width), (cw - b.width) * 0.5 + 8.0);
            assert_eq!(b.slot(Part::Bars).unwrap().left(cw, b.width), (cw + b.width) * 0.5 - 10.0 - bars);
            assert!(b.slot(Part::Mic).is_none());
            // the dot widens the pill it grows from, so the banner may start wider.
            let b = PillPlan::banner(&m, &p, &[Part::Cover, Part::Bars, Part::Mic], text);
            let dot = b.slot(Part::Mic).unwrap();
            assert_eq!(dot.left(cw, b.width) + mic * 0.5, (cw + b.width) * 0.5 - 10.0 - bars - 3.0 - 3.0);
            assert_eq!(dot.anchor, Anchor::Center, "the dot keeps its zone's anchor");
        }
        assert_eq!(PillPlan::banner_width(&m, 0.0, w), w + BANNER_MIN_GROWTH, "a short name still grows the pill");
        assert_eq!(PillPlan::banner_width(&m, 999.0, w), m.banner.0, "a long one stops at the cap");
        assert_eq!(PillPlan::banner_width(&m, 0.0, m.banner.0), m.banner.0, "a full pill can't grow");
    }

    #[test]
    fn the_banner_hides_everything_but_music_and_the_dot() {
        let m = Metrics::default();
        let p = pill(&["claude", "cover"], &["timer"], &["codex", "bars"], 40, true);
        let all = Part::ALL;
        let b = PillPlan::banner(&m, &p, &all, 100.0);
        assert_eq!(b.slots.iter().map(|s| s.part).collect::<Vec<_>>(), vec![Part::Cover, Part::Bars]);
        let base = PillPlan::new(&m, &p, &all).unwrap();
        assert!(b.width >= base.width + BANNER_MIN_GROWTH || b.width == m.banner.0);
        let away = pill(&["timer"], &[], &[], 40, false);
        let b = PillPlan::banner(&m, &away, &all, 100.0);
        let (cw, _) = m.canvas_size();
        assert_eq!(b.slot(Part::Cover).unwrap().left(cw, b.width), (cw - b.width) * 0.5 + 8.0, "even left out");
        assert_eq!(b.slot(Part::Bars).unwrap().anchor, Anchor::Right);
        assert!(b.slot(Part::Mic).is_none(), "a dot left out of the pill stays out");
    }

    #[test]
    fn parts_fit_inside_the_capsule_on_either_end() {
        let m = Metrics::default();
        let (cw, _) = m.canvas_size();
        let layouts = [
            PillSettings::default(),
            pill(&["bars", "timer"], &["claude"], &["codex", "cover"], 0, false),
            pill(&["claude", "codex"], &["mic"], &["timer", "bars"], 0, true),
            pill(&["mic"], &[], &["claude"], 0, true),
        ];
        for p in layouts {
            let plan = PillPlan::new(&m, &p, &Part::ALL).unwrap();
            let (w, h, r) = (plan.width, m.live.1, m.live_radius);
            let inside = |x: f32, y: f32| {
                let cx = x.clamp((cw - w) * 0.5 + r, (cw + w) * 0.5 - r);
                (x - cx).hypot(y - y.min(h - r)) <= r + 1e-3
            };
            let rects: Vec<Rect> = plan.slots.iter().map(|s| rect(&m, &plan, s)).collect();
            for (s, rect) in plan.slots.iter().zip(&rects) {
                for (x, y) in
                    [(rect.left, rect.top), (rect.right, rect.top), (rect.left, rect.bottom), (rect.right, rect.bottom)]
                {
                    assert!(inside(x, y), "{p:?} {s:?} corner ({x}, {y})");
                }
                assert_eq!((rect.top + rect.bottom) * 0.5, h * 0.5);
            }
            for (i, a) in rects.iter().enumerate() {
                for b in &rects[i + 1..] {
                    assert!(a.right + PILL_GAP <= b.left + 1e-3 || b.right + PILL_GAP <= a.left + 1e-3, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn the_pill_is_its_parts_plus_the_space_never_less_and_at_most_the_cap() {
        let m = Metrics::default();
        let all = Part::ALL;
        let tight = PillPlan::new(&m, &pill(&["cover"], &[], &["bars"], 0, false), &all).unwrap();
        assert_eq!(tight.content, 8.0 + Part::item(&m) + PILL_GROUP + meter::width() + 10.0);
        assert_eq!(tight.width, tight.content + 1.0, "rounded up to even DIPs");
        let roomy = PillPlan::new(&m, &pill(&["cover"], &[], &["bars"], 51, false), &all).unwrap();
        assert_eq!(roomy.width, tight.content + 51.0);
        let wide = PillPlan::new(&m, &pill(&["cover"], &[], &["bars"], 9999, false), &all).unwrap();
        assert_eq!(wide.width, m.banner.0);
        let negative = PillPlan::new(&m, &pill(&["cover"], &[], &["bars"], -40, false), &all).unwrap();
        assert_eq!(negative.width, tight.width, "never narrower than its parts");
        let lone = PillPlan::new(&m, &pill(&[], &["timer"], &[], 0, false), &all).unwrap();
        assert!(lone.width >= m.live.1, "at least as wide as it is tall: {}", lone.width);

        let crowded = pill(&["cover", "claude", "codex", "timer"], &["mic"], &["claude", "codex", "bars"], 0, true);
        assert!(PillPlan::fits(&m, &crowded));
        let mut too_much = PillSettings { space: 0, percent: true, ..PillSettings::default() };
        too_much.left = vec!["cover".into(), "claude".into(), "codex".into(), "timer".into(), "bars".into()];
        let m_small = Metrics { banner: (120.0, m.banner.1), ..m };
        assert!(!PillPlan::fits(&m_small, &too_much));
        let plan = PillPlan::new(&m_small, &too_much, &all).unwrap();
        assert!(plan.width <= m_small.banner.0 && plan.content <= m_small.banner.0);
        assert!(plan.slots.len() < 5, "the last parts give way");
    }

    #[test]
    fn an_empty_side_narrows_the_pill_around_the_middle() {
        let m = Metrics::default();
        let (cw, _) = m.canvas_size();
        let p = PillSettings::default();
        let both = PillPlan::new(&m, &p, &[Part::Cover, Part::Bars]).unwrap();
        let bars = PillPlan::new(&m, &p, &[Part::Bars]).unwrap();
        assert_eq!(both.width - bars.width, Part::item(&m) + PILL_GROUP + 8.0 - 10.0);
        let b = bars.slot(Part::Bars).unwrap();
        assert_eq!(b.left(cw, bars.width) + b.width, (cw + bars.width) * 0.5 - 10.0, "still at the right end");
        let timer = PillPlan::new(&m, &pill(&[], &["timer"], &[], 30, false), &Part::ALL).unwrap();
        let t = timer.slot(Part::Timer).unwrap();
        assert_eq!(t.left(cw, timer.width) + t.width * 0.5, cw * 0.5);
        let ring = PillPlan::new(&m, &p, &[Part::Timer, Part::Bars]).unwrap();
        let t = ring.slot(Part::Timer).unwrap();
        assert_eq!(t.left(cw, ring.width) + t.width + PILL_GAP, ring.slot(Part::Bars).unwrap().left(cw, ring.width));
        assert!(PillPlan::new(&m, &p, &[Part::Mic]).is_none(), "the dot alone stays on the line");
        assert!(PillPlan::new(&m, &p, &[]).is_none());
        assert!(PillPlan::new(&m, &p, &[Part::Claude]).is_none(), "left out of the pill");
    }

    #[test]
    fn the_space_goes_between_the_sides_and_the_middle_gives_way_to_a_crowded_one() {
        let m = Metrics::default();
        let (cw, _) = m.canvas_size();
        let p = pill(&["cover", "claude", "codex"], &["mic"], &["bars"], 0, true);
        let plan = PillPlan::new(&m, &p, &Part::ALL).unwrap();
        let end = |part| {
            let s = plan.slot(part).unwrap();
            (s.left(cw, plan.width), s.left(cw, plan.width) + s.width)
        };
        assert!(end(Part::Mic).0 >= end(Part::Codex).1 + PILL_GROUP - 1e-3, "clear of the left side");
        assert!(end(Part::Mic).1 <= end(Part::Bars).0 - PILL_GROUP + 1e-3);
        let roomy = PillPlan::new(&m, &PillSettings { space: 120, ..p.clone() }, &Part::ALL).unwrap();
        let mic = roomy.slot(Part::Mic).unwrap();
        assert_eq!(mic.left(cw, roomy.width) + MIC_DOT * 0.5, cw * 0.5, "back in the middle with room");
        assert_eq!(roomy.slot(Part::Cover).unwrap().left(cw, roomy.width), (cw - roomy.width) * 0.5 + 8.0);
        assert_eq!(roomy.slot(Part::Claude).unwrap().width, Part::item(&m) + PERCENT_GAP + PERCENT_WIDTH);
    }
    #[test]
    fn page_bars_sit_at_the_end_of_the_title_line_only_when_asked() {
        let m = Metrics::default();
        let plain = ContentLayout::new(&m, 3);
        let l = ContentLayout::new(&m, 3).with_bars(true);
        assert_eq!(ContentLayout::new(&m, 3).with_bars(false).title, plain.title);
        assert!(l.title.right < l.bars.left && l.subtitle.right < l.bars.left && l.track.right < l.bars.left);
        assert_eq!(l.bars.right, l.bar.right);
        assert!(l.title.width() > 150.0, "title keeps room: {}", l.title.width());
        let mid = |r: Rect| (r.top + r.bottom) * 0.5;
        assert_eq!(mid(l.bars), mid(l.title));
        assert!(l.bars.bottom < l.bar_hit.top);
        assert!(l.media.contains(l.bars.left, l.bars.top) && l.media.contains(l.bars.right - 0.1, l.bars.bottom - 0.1));
        assert_eq!(l.hit(l.bars.left + 1.0, mid(l.bars)), None, "bars are not a button");
        assert_eq!(l.bars.width(), meter::width());
    }

    #[test]
    fn buttons_sit_centered_under_the_cover() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 0);
        let (cw, _) = m.canvas_size();
        let mid = |r: Rect| ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let [(_, prev), (_, play), (_, next)] = l.buttons;
        assert_eq!(mid(play).0, cw * 0.5);
        assert!((mid(play).0 - mid(prev).0 - (mid(next).0 - mid(play).0)).abs() < 1e-3);
        assert!(play.width() > prev.width() && prev.width() == next.width());
        assert_eq!((mid(prev).1, mid(next).1), (mid(play).1, mid(play).1));
        assert!(prev.right < play.left && play.right < next.left);
        assert!(l.badge.bottom < play.top && l.elapsed.bottom < play.top);
        assert!(l.title.width() > 150.0);
        assert_eq!(l.hit(play.left + 1.0, mid(play).1), Some(Hit::Control(Button::TogglePlay)));
        assert_eq!(l.hit(l.cover.left + 1.0, l.cover.top + 1.0), Some(Hit::Source));
        assert_eq!(l.hit(l.title.left + 1.0, l.title.top + 1.0), None);
    }

    #[test]
    fn pin_sits_in_the_top_right_corner_above_the_title() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 0);
        let (cw, _) = m.canvas_size();
        assert!(l.pin.top >= 0.0 && l.pin.bottom < l.title.top);
        assert!(l.pin.right <= (cw + m.expanded.0) * 0.5);
        assert_eq!(l.hit(l.pin.left + 1.0, l.pin.top + 1.0), Some(Hit::Pin));
    }

    #[test]
    fn settings_mirrors_pin_above_cover() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 0);
        let (cw, _) = m.canvas_size();
        assert_eq!(l.settings.left, cw - l.pin.right);
        assert_eq!((l.settings.top, l.settings.bottom), (l.pin.top, l.pin.bottom));
        assert!(l.settings.left >= (cw - m.expanded.0) * 0.5);
        assert!(l.settings.bottom < l.cover.top);
        assert_eq!(l.hit(l.settings.left + 1.0, l.settings.top + 1.0), Some(Hit::Settings));
    }

    #[test]
    fn progress_sits_beside_the_cover_under_the_artist() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 0);
        assert_eq!(l.bar.left, l.title.left);
        assert!(l.subtitle.bottom < l.bar_hit.top);
        assert!(l.bar.bottom <= l.cover.bottom && l.bar_hit.left > l.badge.right);
        let bar_mid = (l.bar.top + l.bar.bottom) * 0.5;
        assert_eq!(l.hit(l.bar.left, bar_mid), Some(Hit::Seek(0.0)));
        assert_eq!(l.hit((l.bar.left + l.bar.right) * 0.5, l.bar.top - 6.0), Some(Hit::Seek(0.5)));
        assert_eq!(l.hit(l.bar.right + 3.0, bar_mid), Some(Hit::Seek(1.0)));
    }

    #[test]
    fn times_sit_under_the_bar_at_its_ends() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 0);
        assert_eq!(l.elapsed.left, l.bar.left);
        assert_eq!(l.total.right, l.bar.right);
        assert!(l.elapsed.top > l.bar.bottom && l.total.top == l.elapsed.top);
        assert!(l.elapsed.right < l.total.left);
        assert!(l.total.right <= (m.canvas_size().0 + m.expanded.0) * 0.5);
        assert_eq!(l.hit(l.elapsed.left + 2.0, l.elapsed.bottom - 2.0), None);
    }

    #[test]
    fn strip_holds_choice_slider_percent_and_shortcuts_on_one_line() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 3);
        let mid = |r: Rect| (r.top + r.bottom) * 0.5;
        let row = mid(l.slider);
        for r in [l.speaker, l.sun, l.percent, l.divider, l.shortcuts()[0], l.shortcuts()[2]] {
            assert_eq!(mid(r), row, "{r:?}");
        }
        assert!(l.buttons[1].1.bottom < l.speaker.top);
        assert!(l.speaker.bottom <= m.expanded.1 - 12.0);
        assert!(l.speaker.left >= (m.canvas_size().0 - m.expanded.0) * 0.5);
        assert!(l.speaker.right < l.sun.left && l.sun.right < l.slider_hit.left);
        assert!(l.slider.right < l.percent.left && l.percent.right < l.divider.left);
        assert!(l.divider.right < l.shortcuts()[0].left);
        assert!(l.slider.width() > 180.0, "{}", l.slider.width());
        assert_eq!(l.hit(l.speaker.left + 1.0, row), Some(Hit::Speaker));
        assert_eq!(l.hit(l.sun.left + 1.0, row), Some(Hit::Sun));
        assert_eq!(l.hit(l.slider.left, row), Some(Hit::Slider(0.0)));
        assert_eq!(l.hit(l.slider.right + 3.0, row), Some(Hit::Slider(1.0)));
        assert_eq!(l.hit(l.percent.left + 2.0, row), None);
    }

    #[test]
    fn source_dots_stack_left_of_cover_and_keep_their_height() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 0);
        let (cx, cy) = l.dots_center();
        assert!(cx - DOT * 0.5 > (m.canvas_size().0 - m.expanded.0) * 0.5);
        assert!(cx + DOT * 0.5 < l.cover.left);
        for active in [0.0, 0.4, 1.0, 2.7, 4.0] {
            let n = MAX_SOURCE_DOTS as f32;
            let first = l.source_dot(0, n, active, 0.0).0;
            let last = l.source_dot(MAX_SOURCE_DOTS - 1, n, active, 0.0).0;
            assert!((first.top + last.bottom - 2.0 * cy).abs() < 1e-3, "centered at {active}");
            assert!(first.top >= l.cover.top - 1e-3 && last.bottom <= l.cover.bottom + 1e-3);
            for i in 1..MAX_SOURCE_DOTS {
                let (a, b) = (l.source_dot(i - 1, n, active, 0.0).0, l.source_dot(i, n, active, 0.0).0);
                assert!((b.top - a.bottom - DOT_GAP).abs() < 1e-3);
            }
        }
        let (dot, on) = l.source_dot(1, 3.0, 1.0, 0.0);
        assert_eq!((dot.height(), on), (DOT_ACTIVE, 1.0));
        let (dot, on) = l.source_dot(0, 3.0, 1.0, 0.0);
        assert_eq!((dot.height(), on), (DOT, 0.0));
    }

    #[test]
    fn edge_stretches_the_end_dot_outward_and_leaves_the_rest() {
        let l = ContentLayout::new(&Metrics::default(), 0);
        let dot = |i, active, edge| l.source_dot(i, 3.0, active, edge).0;
        let (rest, out) = (dot(2, 2.0, 0.0), dot(2, 2.0, 4.0));
        assert_eq!((out.top, out.bottom), (rest.top, rest.bottom + 4.0), "last stretches down");
        let (rest, out) = (dot(0, 0.0, 0.0), dot(0, 0.0, -4.0));
        assert_eq!((out.top, out.bottom), (rest.top - 4.0, rest.bottom), "first stretches up");
        for (i, active, edge) in [(0, 2.0, 4.0), (1, 2.0, 4.0), (1, 0.0, -4.0), (2, 0.0, -4.0)] {
            assert_eq!(dot(i, active, edge), dot(i, active, 0.0), "dot {i} stays");
        }

        let mut s = Spring::new(0.0, EDGE_SPRING, 0.01);
        s.velocity = EDGE_KICK;
        let (mut peak, mut low, mut t) = (0.0f32, 0.0f32, 0.0);
        while !s.is_settled() {
            s.step(1.0 / 120.0);
            (peak, low, t) = (peak.max(s.value), low.min(s.value), t + 1.0 / 120.0);
        }
        assert!((3.0..5.0).contains(&peak), "peak {peak} DIP");
        assert!(low >= 0.0, "never shrinks the dot: {low}");
        assert!(t < 0.8, "{t} s");
    }

    #[test]
    fn media_area_holds_dots_cover_title_and_buttons_but_not_the_bar() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 3);
        let (cx, cy) = l.dots_center();
        assert!(l.wheels_source(cx, cy));
        assert!(l.media.left >= (m.canvas_size().0 - m.expanded.0) * 0.5);
        for r in [l.cover, l.badge, l.title, l.subtitle, l.buttons[0].1, l.buttons[2].1] {
            assert!(l.media.contains(r.left, r.top) && l.media.contains(r.right - 0.1, r.bottom - 0.1));
        }
        for r in [l.pin, l.settings, l.slider_hit] {
            assert!(r.bottom <= l.media.top || r.top >= l.media.bottom, "{r:?}");
        }
        let bar_mid = (l.bar.top + l.bar.bottom) * 0.5;
        assert!(!l.wheels_source((l.bar.left + l.bar.right) * 0.5, bar_mid));
        assert!(l.wheels_source(l.cover.left + 1.0, l.cover.top + 1.0));
    }

    #[test]
    fn track_holds_the_source_part_and_fades_before_reaching_neighbours() {
        let m = Metrics::default();
        let l = ContentLayout::new(&m, 3);
        let ring = Rect {
            left: l.badge.left - 2.0,
            top: l.badge.top - 2.0,
            right: l.badge.right + 2.0,
            bottom: l.badge.bottom + 2.0,
        };
        for r in [l.cover, ring, l.title, l.subtitle] {
            assert!(l.track.contains(r.left, r.top) && l.track.contains(r.right - 0.1, r.bottom - 0.1), "{r:?}");
        }
        let (cx, _) = l.dots_center();
        assert!(cx + DOT * 0.5 < l.track.left, "dots stay outside, they move on their own");

        assert_eq!(ContentLayout::track_pose(0.0), (0.0, 1.0));
        let gone = 1.0 / TRACK_FADE;
        for v in [gone, -gone, 1.0, -1.0] {
            assert_eq!(ContentLayout::track_pose(v).1, 0.0, "{v}");
        }
        let (shift, _) = ContentLayout::track_pose(gone);
        assert!(l.cover.top - shift > l.pin.bottom.max(l.settings.bottom));
        assert!(l.subtitle.bottom + shift < l.bar.top);
        assert!(ring.bottom + shift < l.buttons[0].1.top);
    }

    #[test]
    fn hud_fits_its_body() {
        let m = Metrics::default();
        let h = HudLayout::new(&m);
        let (cw, _) = m.canvas_size();
        assert!(h.icon.left >= (cw - m.hud.0) * 0.5);
        assert!(h.text.right <= (cw + m.hud.0) * 0.5);
        assert!(h.bar.width() > 100.0);
        assert!(h.icon.bottom <= m.hud.1);
    }

    #[test]
    fn mixer_button_follows_the_sun_and_shortens_the_slider() {
        let m = Metrics::default();
        let off = ContentLayout::new(&m, 3);
        let row = (off.slider.top + off.slider.bottom) * 0.5;
        let on = ContentLayout::new(&m, 3).with_mixer(true, true);
        let b = on.mixer_button();
        assert!(matches!(off.hit(b.right - 1.0, row), Some(Hit::Slider(_))), "off: the slider runs there");
        assert_eq!(on.hit(b.left + 1.0, row), Some(Hit::Mixer));
        assert_eq!(on.hit(on.sun.left + 1.0, row), Some(Hit::Sun));
        assert!(on.sun.right < b.left && b.right < on.slider_hit.left);
        assert_eq!(on.slider.right, off.slider.right);
        assert!(on.slider.width() > 150.0, "{}", on.slider.width());
        assert_eq!(on.hit(on.slider.left, row), Some(Hit::Slider(0.0)));
        let dark = ContentLayout::new(&m, 3).with_mixer(true, false);
        assert_eq!(dark.mixer_button(), dark.sun, "takes the sun's place without brightness");
        assert_eq!(dark.hit(dark.sun.left + 1.0, row), Some(Hit::Mixer));
        assert_eq!(dark.slider, on.slider);
    }

    #[test]
    fn slider_and_shortcuts_have_independent_hit_areas() {
        let m = Metrics::default();
        let none = ContentLayout::new(&m, 0);
        let l = ContentLayout::new(&m, 9);
        assert_eq!(l.shortcuts().len(), MAX_SHORTCUTS);
        assert_eq!(l.slider, none.slider);
        assert!(l.slider_hit.right < l.shortcuts()[0].left);
        for (i, r) in l.shortcuts().iter().enumerate() {
            assert_eq!(l.hit(r.left + 1.0, r.top + 1.0), Some(Hit::Shortcut(i)));
        }
    }

    #[test]
    fn pill_shows_what_is_happening_in_a_fixed_order() {
        assert!(Part::showing(false, false, false, &[]).is_empty());
        assert_eq!(Part::showing(true, false, false, &[]), [Part::Cover, Part::Bars]);
        assert_eq!(
            Part::showing(true, true, true, &[Tool::Antigravity, Tool::Claude]),
            [Part::Cover, Part::Bars, Part::Mic, Part::Timer, Part::Claude, Part::Antigravity]
        );
        assert_eq!(Part::showing(false, false, true, &[Tool::Codex]), [Part::Timer, Part::Codex]);
    }
}
