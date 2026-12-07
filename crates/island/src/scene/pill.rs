//! the closed pill: the parts the user put in it, the song-change banner and the sound bars.

use std::time::{SystemTime, UNIX_EPOCH};

use notchee_core::capture::Dot;
use notchee_core::content::{Anchor, PERCENT_GAP, PERCENT_WIDTH, PILL_COVER_RADIUS, Part, PillPlan, RING_STROKE};
use notchee_core::settings::PillSettings;
use notchee_core::tools::TimerRing;
use notchee_core::usage::{Span, Tool};

use super::ring::Arc;
use super::*;

const PART_FADE: Duration = Duration::from_millis(180);
/// half a DIP of arc: too small to see on a ring this size.
const RING_STEP: f32 = 0.5;

/// a part's offset from its anchor and how much it shows, as the property set names them.
fn names(part: Part) -> (HSTRING, HSTRING) {
    let name = match part {
        Part::Cover => "Cover",
        Part::Bars => "Bars",
        Part::Mic => "Mic",
        Part::Timer => "Timer",
        Part::Claude => "Claude",
        Part::Codex => "Codex",
        Part::Antigravity => "Antigravity",
    };
    (format!("Pill{name}At").into(), format!("Pill{name}On").into())
}

/// `Slot::left` as an expression of the body's width; keep them in sync.
pub(super) fn part_x(kit: &Kit, pill: &PillSettings, part: Part) -> String {
    let (cw, width) = (kit.cw, &kit.width);
    let anchor = match pill.anchor(part) {
        Anchor::Left => format!("({cw} - {width}) * 0.5"),
        Anchor::Center => format!("{}", cw * 0.5),
        Anchor::Right => format!("({cw} + {width}) * 0.5"),
    };
    format!("({anchor} + p.{})", names(part).0)
}

fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// where a part's visuals are and whether they show; the offset glides with the island's own spring.
struct View {
    part: Part,
    at: Motion,
    on: bool,
}

/// an AI tool's ring and, when asked for, the usage left beside it.
struct ToolRing {
    tool: Tool,
    arc: Arc,
    text: Option<CompositionDrawingSurface>,
    trailing: bool,
    drawn: Option<u8>,
}

/// the live pill, its sound bars and the song-change banner.
pub(super) struct PillPart {
    pub(super) bar_values: [f32; BARS],
    /// built once and retargeted, since main-thread cost grows with WinRT calls per read.
    pub(super) bar_glides: (Vector4KeyFrameAnimation, ScalarKeyFrameAnimation),
    pub(super) metering: bool,
    pub(super) linear: LinearEasingFunction,
    pub(super) live: Live,
    pub(super) pill_on: bool,
    pub(super) pill_cover: CompositionDrawingSurface,
    pub(super) banner: Banner,
    pub(super) banner_text: CompositionDrawingSurface,
    pub(super) settings: PillSettings,
    pub(super) timer: Arc,
    plan: Option<PillPlan>,
    in_banner: bool,
    views: Vec<View>,
    rings: Vec<ToolRing>,
}

impl PillPart {
    /// every part's visuals, bound to the anchor of its zone; they fade in only while the island rests as a pill.
    pub(super) fn build(kit: &Kit, holder: &ContainerVisual, pill: &PillSettings) -> Result<Self> {
        let (m, cw, ch, compositor, palette) = (kit.m, kit.cw, kit.ch, kit.compositor, kit.palette);
        let (c, bar_step) = (m.collapsed.1, BAR_WIDTH + BAR_GAP);
        let (lh, item) = (m.live.1, Part::item(&m));
        for part in Part::ALL {
            let (at, on) = names(part);
            kit.props.InsertScalar(&at, 0.0)?;
            kit.props.InsertScalar(&on, 0.0)?;
        }
        kit.props.InsertScalar(h!("PillWidth"), m.live.0)?;
        kit.props.InsertScalar(h!("BannerOn"), 0.0)?;
        let x = |part| part_x(kit, pill, part);
        let on = |part| format!("p.{}", names(part).1);
        let row = |height: f32| format!("p.Height * 0.5 - {}", height * 0.5);

        let pill_group = compositor.CreateContainerVisual()?;
        pill_group.SetSize(Vector2 { X: cw, Y: ch })?;
        kit.bind(
            &pill_group.cast()?,
            "Opacity",
            &format!(
                "p.Live * (1 - p.Squeeze) * Clamp((p.Height - {c}) / ({lh} - {c}), 0, 1) * Clamp(1 - (p.Height - {lh}) / 12, 0, 1)"
            ),
        )?;
        let pill_cover = kit.surface(item, item)?;
        let cover_visual = kit.sprite(&pill_cover)?;
        let o: CompositionObject = cover_visual.cast()?;
        kit.bind(&o, "Offset", &format!("Vector3({}, {}, 0)", x(Part::Cover), row(item)))?;
        kit.bind(&o, "Opacity", &on(Part::Cover))?;
        pill_group.Children()?.InsertAtTop(&cover_visual)?;
        let bars_x = x(Part::Bars);
        let pill_bars = kit.bar_shapes(
            &|i| format!("{bars_x} + {}", i as f32 * bar_step),
            "p.Height * 0.5",
            Part::bars_height(&m),
        )?;
        kit.bind(&pill_bars.cast()?, "Opacity", &on(Part::Bars))?;
        pill_group.Children()?.InsertAtTop(&pill_bars)?;

        // a ring the size of the cover, with the usage left on its inner side when asked for.
        let ring = |part: Part, color: Color| -> Result<(Arc, Option<CompositionDrawingSurface>, bool)> {
            let percent = pill.percent && part.tool().is_some();
            let trailing = percent && pill.anchor(part) == Anchor::Right;
            let ring_x = if trailing { PERCENT_WIDTH + PERCENT_GAP } else { 0.0 };
            let group = compositor.CreateContainerVisual()?;
            group.SetSize(Vector2 { X: part.width(&m, pill.percent), Y: item })?;
            let o: CompositionObject = group.cast()?;
            kit.bind(&o, "Offset", &format!("Vector3({}, {}, 0)", x(part), row(item)))?;
            kit.bind(&o, "Opacity", &on(part))?;
            let shapes = compositor.CreateShapeVisual()?;
            shapes.SetSize(Vector2 { X: item, Y: item })?;
            shapes.SetOffset(Vector3 { X: ring_x, Y: 0.0, Z: 0.0 })?;
            let center = Vector2 { X: item * 0.5, Y: item * 0.5 };
            let r = (item - RING_STROKE) * 0.5;
            let track = compositor.CreateEllipseGeometry()?;
            track.SetCenter(center)?;
            track.SetRadius(Vector2 { X: r, Y: r })?;
            let rail = compositor.CreateSpriteShapeWithGeometry(&track)?;
            let rail_color = crate::scene::theme::composition(palette.ink.alpha(46));
            rail.SetStrokeBrush(&compositor.CreateColorBrushWithColor(rail_color)?)?;
            rail.SetStrokeThickness(RING_STROKE)?;
            shapes.Shapes()?.Append(&rail)?;
            let (arc, shape) = Arc::build(compositor, center, r, RING_STROKE, color, Some(RING_STEP))?;
            shapes.Shapes()?.Append(&shape)?;
            group.Children()?.InsertAtTop(&shapes)?;
            let text = if percent {
                let surface = kit.surface(PERCENT_WIDTH, item)?;
                let v = kit.sprite(&surface)?;
                v.SetOffset(Vector3 { X: if trailing { 0.0 } else { item + PERCENT_GAP }, Y: 0.0, Z: 0.0 })?;
                group.Children()?.InsertAtTop(&v)?;
                Some(surface)
            } else {
                None
            };
            pill_group.Children()?.InsertAtTop(&group)?;
            Ok((arc, text, trailing))
        };
        let (timer, _, _) = ring(Part::Timer, palette.accent_mid())?;
        let mut rings = Vec::new();
        for tool in Tool::ALL {
            let part = Part::ALL.into_iter().find(|p| p.tool() == Some(tool)).unwrap();
            let (arc, text, trailing) = ring(part, tool.color())?;
            rings.push(ToolRing { tool, arc, text, trailing, drawn: None });
        }

        let (text_left, text_width) = PillPlan::banner_text(&m);
        let banner_text = kit.surface(text_width, lh)?;
        let banner_visual = kit.sprite(&banner_text)?;
        let width = &kit.width;
        kit.bind(
            &banner_visual.cast()?,
            "Offset",
            &format!("Vector3(({cw} - {width}) * 0.5 + {text_left}, {}, 0)", row(lh)),
        )?;
        // the name shows as the pill grows from its own width to the banner's, and goes as it narrows back.
        let grown = "Clamp((p.Width - p.PillWidth) / Max(p.BannerWidth - p.PillWidth, 1), 0, 1)";
        kit.bind(&banner_visual.cast()?, "Opacity", &format!("p.BannerOn * {grown} * {grown}"))?;
        pill_group.Children()?.InsertAtTop(&banner_visual)?;
        holder.Children()?.InsertAtTop(&pill_group)?;
        let spring = || Motion::new(Spring::new(0.0, m.collapse_spring, 0.01));
        Ok(Self {
            bar_values: [0.0; BARS],
            bar_glides: bar_glides(compositor, BAR_GLIDE)?,
            metering: false,
            linear: compositor.CreateLinearEasingFunction()?,
            live: Live::default(),
            pill_on: false,
            pill_cover,
            banner: Banner::default(),
            banner_text,
            settings: pill.clone(),
            timer,
            plan: None,
            in_banner: false,
            views: Part::ALL.into_iter().map(|part| View { part, at: spring(), on: false }).collect(),
            rings,
        })
    }
}

impl Scene {
    /// what could show right now; the plan keeps the parts the user put in the pill.
    fn pill_visible(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        if self.pill.live.on() {
            parts.extend([Part::Cover, Part::Bars]);
        }
        if self.capture.dot != Dot::Off {
            parts.push(Part::Mic);
        }
        if !self.pill.timer.off() {
            parts.push(Part::Timer);
        }
        let (now, window) = (unix(), self.pill.settings.ai_window);
        for r in &self.pill.rings {
            if crate::features::usage::latest(r.tool).is_some_and(|u| u.shown(window, now).is_some()) {
                parts.extend(Part::ALL.into_iter().filter(|p| p.tool() == Some(r.tool)));
            }
        }
        parts
    }

    /// lays the pill out again after anything it shows changed; the same plan changes nothing.
    pub(super) fn replan(&mut self, now: Instant) {
        let m = self.island.mirror.metrics;
        let visible = self.pill_visible();
        let banner = self.pill.banner.on();
        let plan = if banner {
            Some(PillPlan::banner(&m, &self.pill.settings, &visible, self.painter.banner_text_width()))
        } else {
            PillPlan::new(&m, &self.pill.settings, &visible)
        };
        if plan == self.pill.plan {
            return;
        }
        let width = plan.as_ref().map(|p| p.width);
        let resized = width != self.pill.plan.as_ref().map(|p| p.width);
        let r = (|| -> Result<()> {
            if banner {
                let base = PillPlan::new(&m, &self.pill.settings, &visible).map_or(m.live.0, |p| p.width);
                self.props.InsertScalar(h!("PillWidth"), base)?;
                self.props.InsertScalar(h!("BannerWidth"), width.unwrap_or(m.banner.0))?;
                self.props.InsertScalar(h!("BannerOn"), 1.0)?;
            } else {
                self.props.InsertScalar(h!("PillWidth"), width.unwrap_or(m.live.0))?;
                // a name still on its way out narrows with the pill; any later change hides it.
                if !self.pill.in_banner {
                    self.props.InsertScalar(h!("BannerOn"), 0.0)?;
                }
            }
            Ok(())
        })();
        if let Err(e) = r {
            eprintln!("[Render] song title width failed: {e}");
        }
        for i in 0..self.pill.views.len() {
            let part = self.pill.views[i].part;
            let slot = plan.as_ref().and_then(|p| p.slot(part)).copied();
            if let Some(slot) = slot {
                self.move_part(i, slot.offset, now);
            }
            if slot.is_some() != self.pill.views[i].on {
                self.pill.views[i].on = slot.is_some();
                self.fade_part(part, slot.is_some());
            }
        }
        self.pill.plan = plan;
        self.pill.in_banner = banner;
        if resized {
            self.island.mirror.set_pill(width);
            crate::app::shell::set_pill(width);
            if self.island.mirror.mode() == Mode::Collapsed
                && let Err(e) = self.animate(Mode::Collapsed, now)
            {
                eprintln!("[Render] animation failed to start: {e}");
            }
        }
        self.update_pill();
        self.sync_meter();
    }

    /// a part already on show glides to its new place; one coming in appears there.
    fn move_part(&mut self, i: usize, offset: f32, now: Instant) {
        let (at, _) = names(self.pill.views[i].part);
        let params = self.island.mirror.metrics.collapse_spring;
        let view = &mut self.pill.views[i];
        let r = if !view.on {
            view.at.jump(offset, now);
            self.props.StopAnimation(&at).and_then(|_| self.props.InsertScalar(&at, offset))
        } else if view.at.spring.target != offset {
            let samples = view.at.steer(offset, params, now);
            keyframes(&self.compositor, &samples).and_then(|a| self.props.StartAnimation(&at, &a))
        } else {
            Ok(())
        };
        if let Err(e) = r {
            eprintln!("[Render] pill part move failed: {e}");
        }
    }

    fn fade_part(&self, part: Part, on: bool) {
        let (_, prop) = names(part);
        let r = self.compositor.CreateScalarKeyFrameAnimation().and_then(|a| {
            a.InsertKeyFrame(1.0, if on { 1.0 } else { 0.0 })?;
            a.SetDuration(TimeSpan::from(PART_FADE))?;
            self.props.StartAnimation(&prop, &a)
        });
        if let Err(e) = r {
            eprintln!("[Render] pill part fade failed: {e}");
        }
    }

    /// the AI tools' rings after a new reading, and the moment the first window on show ends.
    pub fn usage_changed(&mut self) {
        let (now, at) = (Instant::now(), unix());
        let read = Tool::ALL.into_iter().filter_map(|t| Some((t, crate::features::usage::latest(t)?))).collect();
        self.painter.set_usage(read);
        self.redraw_page(Page::Usage, &crate::features::tools::state());
        let mut ends: Option<u64> = None;
        for i in 0..self.pill.rings.len() {
            let tool = self.pill.rings[i].tool;
            let usage = crate::features::usage::latest(tool);
            let shown = usage.as_ref().and_then(|u| u.shown(self.pill.settings.ai_window, at));
            let value = shown.map(|(_, left)| self.painter.usage_shown(tool, left));
            let ring = value.map(|v| TimerRing { share: f32::from(v) / 100.0, empties_in: None });
            if let Err(e) = self.pill.rings[i].arc.show(&self.compositor, ring, now) {
                eprintln!("[Render] {} ring failed: {e}", tool.name());
            }
            if self.pill.rings[i].text.is_some() && self.pill.rings[i].drawn != value {
                self.pill.rings[i].drawn = value;
                self.redraw_percent(i);
            }
            let running = Span::ALL.map(|s| usage.as_ref().and_then(|u| u.window(s)?.resets_at));
            if let Some(end) = running.into_iter().flatten().filter(|&t| t > at).min() {
                ends = Some(ends.map_or(end, |e| e.min(end)));
            }
        }
        let deadline = ends.map(|e| now + Duration::from_secs(e.saturating_sub(at)));
        self.arm(TIMER_PILL, deadline, now);
        self.replan(now);
    }

    fn redraw_percent(&self, i: usize) {
        let ring = &self.pill.rings[i];
        let Some(surface) = &ring.text else { return };
        let item = Part::item(&self.island.mirror.metrics);
        let area = Rect { left: 0.0, top: 0.0, right: PERCENT_WIDTH, bottom: item };
        let r = draw(surface, self.layout.scale(), |dc, base| {
            if let Some(left) = ring.drawn {
                self.painter.draw_percent(dc, area, left, ring.trailing, base);
            }
            Ok(())
        });
        if let Err(e) = r {
            eprintln!("[Render] usage percent draw failed: {e}");
        }
    }

    pub(super) fn update_banner(&mut self, now: Instant) {
        let quiet = !self.pill.live.on()
            || self.island.locked
            || self.island.presence.hidden()
            || self.island.mirror.mode() == Mode::Expanded;
        let started = self.pill.banner.update(self.player.playing.as_ref(), quiet, now);
        if self.pill.banner.on() {
            self.redraw_banner();
        }
        if started {
            self.arm(TIMER_BANNER, self.pill.banner.deadline(), now);
        }
        if started || self.pill.banner.on() {
            self.replan(now);
        }
    }

    pub(super) fn end_banner(&mut self, now: Instant) {
        self.arm(TIMER_BANNER, self.pill.banner.deadline(), now);
        self.replan(now);
    }

    pub(super) fn drop_banner(&mut self, now: Instant) {
        if self.pill.banner.clear() {
            self.end_banner(now);
        }
    }

    pub(super) fn redraw_banner(&self) {
        let m = &self.island.mirror.metrics;
        let area = Rect { left: 0.0, top: 0.0, right: PillPlan::banner_text(m).1, bottom: m.live.1 };
        let r = draw(&self.pill.banner_text, self.layout.scale(), |dc, base| {
            self.painter.draw_banner(dc, area, base);
            Ok(())
        });
        if let Err(e) = r {
            eprintln!("[Render] song title draw failed: {e}");
        }
    }

    /// the bars read the output only while some of them are on screen.
    pub(super) fn sync_meter(&mut self) {
        let playing = self.player.playing.as_ref().is_some_and(|p| p.status == Status::Playing);
        let visible = notchee_win::window::visible(self.hwnd) && !self.island.presence.hidden();
        let in_pill = self.pill.pill_on && self.pill.plan.as_ref().is_some_and(|p| p.slot(Part::Bars).is_some());
        let shown = (self.painter.page_bars() && self.media_seen()) || in_pill;
        let want = playing && visible && shown;
        if want == self.pill.metering {
            return;
        }
        self.pill.metering = want;
        crate::features::audio::meter(want);
        if !want {
            self.glide_bars([0.0; BARS], BAR_REST, shown && visible);
        }
    }

    pub fn levels(&mut self, levels: [f32; BARS]) {
        if self.pill.metering {
            self.glide_bars(levels, BAR_GLIDE, true);
        }
    }

    /// no 0 keyframe, so DWM starts from the current value.
    pub(super) fn glide_bars(&mut self, levels: [f32; BARS], over: Duration, animate: bool) {
        let moved = |from: &[f32], to: &[f32]| {
            from.iter().zip(to).any(|(&s, &t)| s != t && ((s - t).abs() >= BAR_STEP || t == 0.0))
        };
        let quad = moved(&self.pill.bar_values[..4], &levels[..4]);
        let last = moved(&self.pill.bar_values[4..], &levels[4..]);
        if !quad && !last {
            return;
        }
        self.pill.bar_values = levels;
        let v = Vector4 { X: levels[0], Y: levels[1], Z: levels[2], W: levels[3] };
        let r = (|| -> Result<()> {
            if !animate {
                self.props.StopAnimation(h!("Bars"))?;
                self.props.StopAnimation(h!("Bar4"))?;
                self.props.InsertVector4(h!("Bars"), v)?;
                return self.props.InsertScalar(h!("Bar4"), levels[4]);
            }
            let rest;
            let (a, b) = if over == BAR_GLIDE {
                &self.pill.bar_glides
            } else {
                rest = bar_glides(&self.compositor, over)?;
                &rest
            };
            if quad {
                a.InsertKeyFrameWithEasingFunction(1.0, v, &self.pill.linear)?;
                self.props.StartAnimation(h!("Bars"), a)?;
            }
            if last {
                b.InsertKeyFrameWithEasingFunction(1.0, levels[4], &self.pill.linear)?;
                self.props.StartAnimation(h!("Bar4"), b)?;
            }
            Ok(())
        })();
        if let Err(e) = r {
            eprintln!("[Render] bars animation failed: {e}");
        }
    }

    /// music counts only while the pill shows its cover or bars.
    pub(super) fn update_live(&mut self, now: Instant) {
        let changed = if self.pill.settings.shows(Part::Cover) || self.pill.settings.shows(Part::Bars) {
            let playing = self.player.playing.as_ref().is_some_and(|p| p.status == Status::Playing);
            self.pill.live.update(playing, now)
        } else {
            self.pill.live.reset()
        };
        self.arm(TIMER_LIVE, self.pill.live.deadline(), now);
        if changed {
            self.apply_live(now);
        }
    }

    pub(super) fn apply_live(&mut self, now: Instant) {
        let on = self.pill.live.on();
        if !on {
            self.drop_banner(now);
        }
        if on {
            self.redraw_pill_cover();
        }
        self.replan(now);
    }

    pub(super) fn update_pill(&mut self) {
        let on = self.island.mirror.is_live() && self.island.mirror.mode() == Mode::Collapsed;
        if on == self.pill.pill_on {
            return;
        }
        self.pill.pill_on = on;
        let (from, to, d) = if on { (0.0, 1.0, PILL_FADE_IN) } else { (1.0, 0.0, PILL_FADE_OUT) };
        let frames = ((d.as_secs_f32() / STEP) as usize).max(1);
        let samples: Vec<f32> = (0..=frames).map(|k| from + (to - from) * k as f32 / frames as f32).collect();
        let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(h!("Live"), &a));
        if let Err(e) = r {
            eprintln!("[Render] pill content animation failed: {e}");
        }
    }

    pub(super) fn redraw_pill_cover(&self) {
        let item = Part::item(&self.island.mirror.metrics);
        let area = Rect { left: 0.0, top: 0.0, right: item, bottom: item };
        let r = draw(&self.pill.pill_cover, self.layout.scale(), |dc, base| {
            self.painter.draw_pill_cover(dc, area, PILL_COVER_RADIUS, base);
            Ok(())
        });
        if let Err(e) = r {
            eprintln!("[Render] pill cover draw failed: {e}");
        }
    }
}
