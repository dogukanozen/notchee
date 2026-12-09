//! volume and brightness: sliders, fills, the strip that switches between them and wheel steps.

use super::*;

/// volume and brightness levels, their fills and the strip between them.
pub(super) struct GaugesPart {
    pub(super) volume: Option<Volume>,
    pub(super) brightness: Option<u8>,
    pub(super) fills: [Motion; 2],
    pub(super) strip: Gauge,
    pub(super) strip_motion: Motion,
    pub(super) dragging: Option<Gauge>,
    pub(super) wheel_volume: Option<(u32, Instant)>,
    pub(super) bars: [BarHover; 3],
    pub(super) brightness_slider: bool,
}

impl GaugesPart {
    /// the marker under the chosen slider and the volume and brightness sliders on the Media page.
    pub(super) fn build(kit: &Kit, group: &ContainerVisual) -> Result<Self> {
        let (m, cw, ch, palette, compositor) = (kit.m, kit.cw, kit.ch, kit.palette, kit.compositor);
        let l = kit.painter.layout(&m);
        let (speaker, sun) = (l.speaker, l.sun);
        let g = compositor.CreateEllipseGeometry()?;
        let o: CompositionObject = g.cast()?;
        let (sx, tx, cy) =
            ((speaker.left + speaker.right) * 0.5, (sun.left + sun.right) * 0.5, (speaker.top + speaker.bottom) * 0.5);
        kit.bind(&o, "Center", &format!("Vector2({sx} + {} * p.Strip, {cy})", tx - sx))?;
        let rad = speaker.width() * 0.5;
        g.SetRadius(Vector2 { X: rad, Y: rad })?;
        let chosen = compositor.CreateShapeVisual()?;
        chosen.SetSize(Vector2 { X: cw, Y: ch })?;
        let shape = compositor.CreateSpriteShapeWithGeometry(&g)?;
        shape.SetFillBrush(
            &compositor.CreateColorBrushWithColor(crate::scene::theme::composition(palette.ink.alpha(40)))?,
        )?;
        chosen.Shapes()?.Append(&shape)?;
        kit.bind(&chosen.cast()?, "Opacity", "p.BrightOn")?;
        group.Children()?.InsertAtBottom(&chosen)?;
        let volume_bar = kit.slider(l.slider, "Volume", Some("VolumeHover"), 160)?;
        kit.bind(&volume_bar.cast()?, "Opacity", "1 - Clamp(p.Strip, 0, 1) * p.BrightOn")?;
        group.Children()?.InsertAtTop(&volume_bar)?;
        let brightness_bar = kit.slider(l.slider, "Brightness", Some("BrightnessHover"), 160)?;
        kit.bind(&brightness_bar.cast()?, "Opacity", "Clamp(p.Strip, 0, 1) * p.BrightOn")?;
        group.Children()?.InsertAtTop(&brightness_bar)?;
        Ok(Self {
            wheel_volume: None,
            volume: None,
            brightness: None,
            fills: [Motion::new(Spring::new(0.0, VOLUME_SPRING, 0.001)); 2],
            strip: Gauge::Volume,
            strip_motion: Motion::new(Spring::new(0.0, STRIP_SPRING, 0.001)),
            dragging: None,
            bars: std::array::from_fn(|_| BarHover::new()),
            brightness_slider: true,
        })
    }
}

impl Scene {
    pub fn volume(&mut self, v: Option<Volume>, external: bool) {
        let now = Instant::now();
        let first = self.gauges.volume.is_none();
        let shown = |v: Option<Volume>| (volume_glyph(v), v.map(|v| v.percent()));
        let redraw = shown(self.gauges.volume) != shown(v);
        self.gauges.volume = v;
        self.painter.set_volume(v);
        if redraw {
            self.redraw_content();
        }
        self.hud.hud_dirty = true;
        let wheeled = self.gauges.wheel_volume.filter(|(_, at)| !external && now < *at + WHEEL_HOLD);
        if external || v.is_some_and(|v| Some(v.percent()) == wheeled.map(|(p, _)| p) && !v.muted) {
            self.gauges.wheel_volume = None;
        }
        let level = v.map(|v| wheeled.map_or(v.shown_level(), |(p, _)| p as f32 / 100.0));
        self.gauge_changed(Gauge::Volume, level, external && self.hud.hud_enabled, first, now);
    }

    pub(super) fn brightness_row(&self) -> bool {
        self.gauges.brightness.is_some() && self.gauges.brightness_slider
    }

    pub(super) fn strip_gauge(&self) -> Gauge {
        if self.brightness_row() { self.gauges.strip } else { Gauge::Volume }
    }

    pub(super) fn gauge_ready(&self, gauge: Gauge) -> bool {
        match gauge {
            Gauge::Volume => self.gauges.volume.is_some(),
            Gauge::Brightness => self.brightness_row(),
        }
    }

    pub(super) fn set_strip(&mut self, gauge: Gauge, animate: bool) {
        if self.gauges.strip == gauge {
            return;
        }
        self.gauges.strip = gauge;
        self.painter.set_strip_bright(gauge == Gauge::Brightness);
        let target = if gauge == Gauge::Brightness { 1.0 } else { 0.0 };
        let now = Instant::now();
        let r = if animate {
            let samples = self.gauges.strip_motion.steer(target, STRIP_SPRING, now);
            self.keyframes(&samples).and_then(|a| self.props.StartAnimation(h!("Strip"), &a))
        } else {
            self.gauges.strip_motion.jump(target, now);
            self.props.StopAnimation(h!("Strip")).and_then(|_| self.props.InsertScalar(h!("Strip"), target))
        };
        if let Err(e) = r {
            notchee_win::report!("[Render] slider switch failed: {e}");
        }
        self.redraw_content();
    }

    pub fn brightness(&mut self, b: Option<u8>, external: bool) {
        let now = Instant::now();
        let first = self.gauges.brightness.is_none();
        if self.gauges.brightness != b {
            self.gauges.brightness = b;
            self.painter.set_brightness(b);
            self.redraw_content();
        }
        let _ = self.props.InsertScalar(h!("BrightOn"), if self.brightness_row() { 1.0 } else { 0.0 });
        self.hud.hud_dirty = true;
        let level = b.map(notchee_core::brightness::level);
        self.gauge_changed(Gauge::Brightness, level, external && self.hud.brightness_hud, first, now);
    }

    pub(super) fn gauge_changed(&mut self, gauge: Gauge, level: Option<f32>, show: bool, first: bool, now: Instant) {
        let notice = gauge.notice();
        if level.is_none() {
            self.hud.notices.dismiss(&notice, now);
        } else if show && !first && self.gauges.dragging.is_none() && !self.wants_open() {
            self.hud.notices.push(notice.clone(), now);
        }
        self.arm(TIMER_HUD, self.hud.notices.deadline(), now);
        if self.hud.notices.visible() {
            self.redraw_hud();
        }
        let visible =
            self.island.mirror.mode() == Mode::Expanded && crate::features::tools::state().page == Page::Media;
        let animate =
            (visible || self.hud.notices.current() == Some(&notice)) && !first && self.gauges.dragging != Some(gauge);
        if let Err(e) = self.fill(gauge, level.unwrap_or(0.0), now, animate) {
            notchee_win::report!("[Render] indicator fill update failed: {e}");
        }
        self.update_mode(now);
    }

    pub(super) fn fill(&mut self, gauge: Gauge, target: f32, now: Instant, animate: bool) -> Result<()> {
        let f = &mut self.gauges.fills[gauge as usize];
        self.props.StopAnimation(gauge.prop())?;
        if !animate {
            f.jump(target, now);
            return self.props.InsertScalar(gauge.prop(), target);
        }
        let samples = f.steer(target, VOLUME_SPRING, now);
        self.props.StartAnimation(gauge.prop(), &self.keyframes(&samples)?)
    }

    pub(super) fn hover_bars(&mut self, seek: bool, gauge: Option<Gauge>) {
        let now = Instant::now();
        let wanted = [seek, gauge == Some(Gauge::Volume), gauge == Some(Gauge::Brightness)];
        let mut moves = Vec::new();
        for ((name, on), bar) in BARS_HOVER.into_iter().zip(wanted).zip(self.gauges.bars.iter_mut()) {
            if bar.on == on {
                continue;
            }
            bar.on = on;
            moves.push((name, bar.motion.steer(on as u8 as f32, BAR_HOVER_SPRING, now)));
        }
        for (name, samples) in moves {
            let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(&HSTRING::from(name), &a));
            if let Err(e) = r {
                notchee_win::report!("[Render] bar animation failed: {e}");
            }
        }
    }

    pub(super) fn drag_to(&mut self, gauge: Gauge, level: f32) {
        match gauge {
            Gauge::Volume => crate::features::audio::set_level(level),
            Gauge::Brightness => {
                let percent = Some(crate::features::brightness::set_level(level));
                if self.gauges.brightness != percent {
                    self.gauges.brightness = percent;
                    self.painter.set_brightness(percent);
                    self.redraw_content();
                }
            }
        }
        let _ = self.fill(gauge, level, Instant::now(), false);
    }

    pub(super) fn wheel_gauge(&mut self, gauge: Gauge, steps: i32) {
        let now = Instant::now();
        let level = match gauge {
            Gauge::Volume => {
                let Some(v) = self.gauges.volume else { return };
                let shown = (v.shown_level() * 100.0).round() as u32;
                let base = self.gauges.wheel_volume.filter(|(_, at)| now < *at + WHEEL_HOLD).map_or(shown, |(p, _)| p);
                let percent = wheel::step(base, VOLUME_STEP, steps);
                if v.is_silent() && percent == 0 {
                    return;
                }
                self.gauges.wheel_volume = Some((percent, now));
                crate::features::audio::set_level(percent as f32 / 100.0);
                if v.muted {
                    crate::features::audio::toggle_mute();
                }
                percent as f32 / 100.0
            }
            Gauge::Brightness => {
                let Some(b) = self.gauges.brightness else { return };
                let percent = wheel::step(u32::from(b), BRIGHTNESS_STEP, steps) as u8;
                if percent == b {
                    return;
                }
                let level = notchee_core::brightness::level(percent);
                let percent = Some(crate::features::brightness::set_level(level));
                if self.gauges.brightness != percent {
                    self.gauges.brightness = percent;
                    self.painter.set_brightness(percent);
                    self.redraw_content();
                }
                level
            }
        };
        if let Err(e) = self.fill(gauge, level, now, true) {
            notchee_win::report!("[Render] indicator fill update failed: {e}");
        }
    }
}
