//! the Media page: track row, progress, elapsed time and source dots.

use super::*;

/// the Media page's player: track row, progress, elapsed time, source dots, controls.
pub(super) struct PlayerPart {
    pub(super) content: CompositionDrawingSurface,
    pub(super) fill: ShapeVisual,
    pub(super) elapsed: CompositionDrawingSurface,
    pub(super) elapsed_visual: SpriteVisual,
    pub(super) source_dots: [Motion; 2],
    pub(super) track_surfaces: [CompositionDrawingSurface; TRACK_SLOTS],
    pub(super) track_motion: [Motion; TRACK_SLOTS],
    pub(super) track: usize,
    pub(super) edge: Motion,
    pub(super) playing: Option<NowPlaying>,
    pub(super) seeking: Option<f32>,
    pub(super) controls: [ButtonMotion; 8],
    pub(super) control_pointer: ButtonPointer,
}

impl PlayerPart {
    /// the control backdrops, the page's sound bars, the track row, progress, elapsed time and source dots, in paint order.
    pub(super) fn build(
        kit: &Kit,
        group: &ContainerVisual,
        header_group: &ContainerVisual,
        content: CompositionDrawingSurface,
    ) -> Result<Self> {
        let (m, cw, ch, palette, compositor, props) = (kit.m, kit.cw, kit.ch, kit.palette, kit.compositor, kit.props);
        let fixed = ContentLayout::new(&m, 0);
        let lit = fixed.with_mixer(true, true).mixer_button();
        for (i, r) in fixed
            .buttons
            .iter()
            .map(|(_, r)| r)
            .chain([&fixed.pin, &fixed.settings, &fixed.speaker, &fixed.sun, &lit])
            .enumerate()
        {
            let name = format!("Ctl{i}");
            props.InsertScalar(&HSTRING::from(&name), 0.0)?;
            let k = format!("p.{name}");
            let rad = r.width() * 0.5;
            let grow = format!("(0.7 + 0.3 * Clamp({k}, 0, 1) - 0.08 * Clamp({k} - 1, 0, 1))");
            let g = compositor.CreateEllipseGeometry()?;
            let (cx, cy) = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
            if i == MIXER {
                // takes the sun's place without a brightness slider, like the button it backs.
                let sx = (fixed.sun.left + fixed.sun.right) * 0.5;
                kit.bind(&g.cast()?, "Center", &format!("Vector2({sx} + {} * p.BrightOn, {cy})", cx - sx))?;
            } else {
                g.SetCenter(Vector2 { X: cx, Y: cy })?;
            }
            kit.bind(&g.cast()?, "Radius", &format!("Vector2({rad} * {grow}, {rad} * {grow})"))?;
            let v = compositor.CreateShapeVisual()?;
            v.SetSize(Vector2 { X: cw, Y: ch })?;
            let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
            shape.SetFillBrush(
                &compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.ink.alpha(56)))?,
            )?;
            v.Shapes()?.Append(&shape)?;
            kit.bind(&v.cast()?, "Opacity", &format!("0.55 * Clamp({k}, 0, 1) + 0.45 * Clamp({k} - 1, 0, 1)"))?;
            if i == PIN || i == SETTINGS {
                header_group.Children()?.InsertAtBottom(&v)?;
            } else {
                group.Children()?.InsertAtBottom(&v)?;
            }
        }

        let bar_step = BAR_WIDTH + BAR_GAP;

        let l = kit.painter.layout(&m);
        if kit.painter.page_bars() {
            let page_bars = kit.bar_shapes(
                &|i| format!("{}", l.bars.left + i as f32 * bar_step),
                &format!("{}", (l.bars.top + l.bars.bottom) * 0.5),
                l.bars.height(),
            )?;
            kit.bind(&page_bars.cast()?, "Opacity", "p.BarsOn")?;
            group.Children()?.InsertAtTop(&page_bars)?;
        }
        // mirrors `ContentLayout::track_pose`; keep them in sync.
        let t = l.track;
        let track_surfaces = [
            kit.surface(t.width(), t.height())?,
            kit.surface(t.width(), t.height())?,
            kit.surface(t.width(), t.height())?,
        ];
        for (i, surf) in track_surfaces.iter().enumerate() {
            let name = format!("Track{i}");
            props.InsertScalar(&HSTRING::from(&name), if i == 0 { 0.0 } else { 1.0 })?;
            let k = format!("p.{name}");
            let v = kit.sprite(surf)?;
            kit.bind(
                &v.cast()?,
                "Offset",
                &format!("Vector3({}, {} + {k} * {TRACK_SHIFT}, 0)", kit.snap(t.left), kit.snap(t.top)),
            )?;
            kit.bind(&v.cast()?, "Opacity", &format!("Clamp(1 - Abs({k}) * {TRACK_FADE}, 0, 1)"))?;
            group.Children()?.InsertAtTop(&v)?;
        }
        let fill = kit.slider(l.bar, "Progress", Some("SeekHover"), 235)?;
        fill.SetOpacity(0.0)?;
        group.Children()?.InsertAtTop(&fill)?;
        let elapsed = kit.surface(l.elapsed.width(), l.elapsed.height())?;
        let elapsed_visual = kit.sprite(&elapsed)?;
        elapsed_visual.SetOffset(Vector3 { X: kit.snap(l.elapsed.left), Y: kit.snap(l.elapsed.top), Z: 0.0 })?;
        elapsed_visual.SetOpacity(0.0)?;
        group.Children()?.InsertAtTop(&elapsed_visual)?;

        // mirrors `ContentLayout::source_dot`; keep them in sync.
        let (dx, dy) = l.dots_center();
        let on = |j: usize| format!("Max(0, 1 - Abs(p.Source - {j}))");
        let height = |j: usize| format!("({DOT} + {} * {})", DOT_ACTIVE - DOT, on(j));
        let column = format!("(p.Sources * {DOT} + {} + (p.Sources - 1) * {DOT_GAP})", DOT_ACTIVE - DOT);
        let dot_brush =
            compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.ink.alpha(255)))?;
        for i in 0..MAX_SOURCE_DOTS {
            let above: String = (0..i).map(|j| format!(" + {} + {DOT_GAP}", height(j))).collect();
            let g = compositor.CreateRoundedRectangleGeometry()?;
            let o: CompositionObject = g.cast()?;
            kit.bind(
                &o,
                "Offset",
                &format!("Vector2({}, {dy} - {column} * 0.5{above} - {} * Max(-p.Edge, 0))", dx - DOT * 0.5, on(i)),
            )?;
            kit.bind(&o, "Size", &format!("Vector2({DOT}, {} + {} * Abs(p.Edge))", height(i), on(i)))?;
            g.SetCornerRadius(Vector2 { X: DOT * 0.5, Y: DOT * 0.5 })?;
            let v = compositor.CreateShapeVisual()?;
            v.SetSize(Vector2 { X: cw, Y: ch })?;
            let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
            shape.SetFillBrush(&dot_brush)?;
            v.Shapes()?.Append(&shape)?;
            let dim = DOT_DIM / 255.0;
            kit.bind(
                &v.cast()?,
                "Opacity",
                &format!(
                    "Clamp(p.Sources - 1, 0, 1) * Clamp(p.Sources - {i}, 0, 1) * ({dim} + {} * {})",
                    1.0 - dim,
                    on(i)
                ),
            )?;
            group.Children()?.InsertAtTop(&v)?;
        }
        Ok(Self {
            content,
            fill,
            elapsed,
            elapsed_visual,
            source_dots: std::array::from_fn(|_| Motion::new(Spring::new(0.0, SOURCE_SPRING, 0.001))),
            track_surfaces,
            track_motion: std::array::from_fn(|i| {
                let v = if i == 0 { 0.0 } else { 1.0 };
                Motion::new(Spring::new(v, SOURCE_SPRING, 0.001))
            }),
            track: 0,
            edge: Motion::new(Spring::new(0.0, EDGE_SPRING, 0.01)),
            playing: None,
            seeking: None,
            controls: std::array::from_fn(|_| ButtonMotion::rest(0.0)),
            control_pointer: ButtonPointer::default(),
        })
    }
}

impl Scene {
    /// the shown index may be stale mid-transition; the media thread decides the edge, this is visual only.
    pub(super) fn stretch_edge(&mut self, forward: bool) {
        let Some(p) = self.player.playing.as_ref() else { return };
        let at_end = if forward { p.index + 1 >= p.sources } else { p.index == 0 };
        if !at_end || !self.media_seen() {
            return;
        }
        let samples = self.player.edge.kick(if forward { EDGE_KICK } else { -EDGE_KICK }, Instant::now());
        let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(h!("Edge"), &a));
        if let Err(e) = r {
            notchee_win::report!("[Render] edge stretch failed to start: {e}");
        }
    }

    pub(super) fn content_layout(&self) -> ContentLayout {
        self.painter.layout(&self.island.mirror.metrics)
    }

    pub(super) fn redraw_content(&self) {
        self.redraw_header();
        let m = self.island.mirror.metrics;
        let r = draw(&self.player.content, self.layout.scale(), |dc, base| {
            self.painter.draw_content(dc, &m, base);
            Ok(())
        });
        if let Err(e) = r {
            notchee_win::report!("[Render] content draw failed: {e}");
        }
    }

    pub(super) fn redraw_track(&self) {
        let m = self.island.mirror.metrics;
        let t = self.content_layout().track;
        let r = draw(&self.player.track_surfaces[self.player.track], self.layout.scale(), |dc, base| {
            self.painter.draw_track(dc, &m, Matrix3x2::translation(-t.left, -t.top) * base);
            Ok(())
        });
        if let Err(e) = r {
            notchee_win::report!("[Render] media row draw failed: {e}");
        }
    }

    pub(super) fn swap_track(&mut self, dir: f32, now: Instant) {
        let (out, inc) = (self.player.track, (self.player.track + 1) % TRACK_SLOTS);
        self.player.track = inc;
        let seen = self.media_seen();
        for (i, m) in self.player.track_motion.iter_mut().enumerate() {
            let name = HSTRING::from(format!("Track{i}"));
            let r = if !seen {
                let v = if i == inc { 0.0 } else { 1.0 };
                m.jump(v, now);
                self.props.StopAnimation(&name).and_then(|_| self.props.InsertScalar(&name, v))
            } else if i == out || i == inc {
                if i == inc {
                    m.jump(dir, now);
                }
                let target = if i == inc { 0.0 } else { -dir };
                let samples = m.steer(target, SOURCE_SPRING, now);
                keyframes(&self.compositor, &samples).and_then(|a| self.props.StartAnimation(&name, &a))
            } else {
                continue;
            };
            if let Err(e) = r {
                notchee_win::report!("[Render] media row slide failed: {e}");
            }
        }
    }

    pub(super) fn media_seen(&self) -> bool {
        self.island.mirror.mode() == Mode::Expanded
            && crate::features::tools::state().page == Page::Media
            && notchee_win::window::visible(self.hwnd)
    }

    pub(super) fn arm_elapsed(&self, seen: bool, now: Instant) {
        let seen = seen && self.painter.progress();
        let next = seen.then(|| self.player.playing.as_ref()?.timeline?.next_second_at(now)).flatten();
        self.arm(TIMER_ELAPSED, next.map(|d| now + d + Duration::from_millis(4)), now);
    }

    pub(super) fn redraw_elapsed(&self, at: Option<f32>) {
        let Some(tl) = self.player.playing.as_ref().and_then(|p| p.timeline).filter(|_| self.painter.progress()) else {
            let _ = self.player.elapsed_visual.SetOpacity(0.0);
            return;
        };
        let position = at.map_or_else(|| tl.position_at(Instant::now()), |at| at * tl.duration);
        let r = self.content_layout().elapsed;
        let area = Rect { left: 0.0, top: 0.0, right: r.width(), bottom: r.height() };
        let drawn = draw(&self.player.elapsed, self.layout.scale(), |dc, base| {
            self.painter.draw_elapsed(dc, area, &tl.elapsed_text(position), base);
            Ok(())
        });
        match drawn {
            Ok(()) => {
                let _ = self.player.elapsed_visual.SetOpacity(1.0);
            }
            Err(e) => notchee_win::report!("[Render] time draw failed: {e}"),
        }
    }

    pub(super) fn sources_changed(&mut self, now: Instant) {
        let (count, index) = self.player.playing.as_ref().map_or((0, 0), |p| {
            let n = p.sources.min(MAX_SOURCE_DOTS);
            (n, p.index.min(n.saturating_sub(1)))
        });
        let seen = self.media_seen();
        for (m, (name, target)) in
            self.player.source_dots.iter_mut().zip([(h!("Source"), index as f32), (h!("Sources"), count as f32)])
        {
            if m.spring.value == target && m.spring.is_settled() {
                continue;
            }
            let r = if seen {
                let samples = m.steer(target, SOURCE_SPRING, now);
                keyframes(&self.compositor, &samples).and_then(|a| self.props.StartAnimation(name, &a))
            } else {
                m.jump(target, now);
                self.props.StopAnimation(name).and_then(|_| self.props.InsertScalar(name, target))
            };
            if let Err(e) = r {
                notchee_win::report!("[Render] source dots update failed: {e}");
            }
        }
    }

    pub fn media(&mut self, playing: Option<NowPlaying>) {
        if let Err(e) = self.painter.set_media(playing.as_ref()) {
            notchee_win::report!("[Render] media setup failed: {e}");
        }
        let swap = match (&self.player.playing, &playing) {
            (Some(old), Some(new)) if old.source != new.source => Some(if new.index < old.index { -1.0 } else { 1.0 }),
            _ => None,
        };
        self.player.playing = playing;
        self.redraw_content();
        let now = Instant::now();
        if let Some(dir) = swap {
            self.swap_track(dir, now);
        }
        self.redraw_track();
        self.sources_changed(now);
        if let Err(e) = self.progress(now) {
            notchee_win::report!("[Render] progress update failed: {e}");
        }
        let present = if self.player.playing.is_some() { 1.0 } else { 0.0 };
        let _ = self.props.InsertScalar(h!("BarsOn"), present);
        if self.pill.live.on() {
            self.redraw_pill_cover();
        }
        self.update_live(now);
        self.update_banner(now);
        self.sync_meter();
    }

    /// no curve while closed so DWM doesn't wake every frame for a hidden fill.
    pub(super) fn progress(&self, now: Instant) -> Result<()> {
        let timeline = self.player.playing.as_ref().and_then(|p| p.timeline).filter(|_| self.painter.progress());
        self.player.fill.SetOpacity(if timeline.is_some() { 1.0 } else { 0.0 })?;
        self.redraw_elapsed(None);
        let Some(tl) = timeline else {
            self.arm(TIMER_ELAPSED, None, now);
            return Ok(());
        };
        let p = tl.progress_at(now);
        self.props.StopAnimation(h!("Progress"))?;
        self.props.InsertScalar(h!("Progress"), p)?;
        let seen = self.media_seen();
        self.arm_elapsed(seen, now);
        if seen && let Some(left) = tl.remaining_at(now).filter(|d| !d.is_zero()) {
            let linear = self.compositor.CreateLinearEasingFunction()?;
            let a = self.compositor.CreateScalarKeyFrameAnimation()?;
            a.SetDuration(TimeSpan { Duration: (left.as_secs_f64() * 1e7) as i64 })?;
            a.InsertKeyFrameWithEasingFunction(0.0, p, &linear)?;
            a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &linear)?;
            self.props.StartAnimation(h!("Progress"), &a)?;
        }
        Ok(())
    }

    pub(super) fn seekable(&self) -> bool {
        self.painter.progress() && self.player.playing.as_ref().is_some_and(|p| p.controls.seek && p.timeline.is_some())
    }

    pub(super) fn seek_to(&mut self, at: f32) {
        self.player.seeking = Some(at);
        self.redraw_elapsed(Some(at));
        let r = self.props.StopAnimation(h!("Progress")).and_then(|_| self.props.InsertScalar(h!("Progress"), at));
        if let Err(e) = r {
            notchee_win::report!("[Render] progress update failed: {e}");
        }
    }
}
