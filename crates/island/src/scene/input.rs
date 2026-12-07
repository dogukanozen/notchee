//! clicks, drags, the wheel and swipes on the open island.

use super::*;

/// wheel, swipe and shortcut pointer state.
pub(super) struct InputPart {
    pub(super) wheel: Notches<Wheel>,
    pub(super) source_throttle: Throttle,
    pub(super) swipe: Swipe,
    pub(super) held_pointer: Option<bool>,
    pub(super) icons: Vec<ButtonMotion>,
    pub(super) shortcut_pointer: ButtonPointer,
}

impl InputPart {
    /// the shortcut icons on the Media page.
    pub(super) fn build(kit: &Kit, group: &ContainerVisual) -> Result<Self> {
        let (m, props) = (kit.m, kit.props);
        let l = kit.painter.layout(&m);
        let mut icons = Vec::new();
        for (i, r) in l.shortcuts().iter().enumerate() {
            let (w, h) = (r.width(), r.height());
            let surf = kit.surface(w, h)?;
            draw(&surf, kit.s, |dc, base| {
                kit.painter.draw_shortcut(dc, i, Rect { left: 0.0, top: 0.0, right: w, bottom: h }, base);
                Ok(())
            })?;
            let v = kit.sprite(&surf)?;
            v.SetOffset(Vector3 { X: kit.snap(r.left), Y: kit.snap(r.top), Z: 0.0 })?;
            v.SetCenterPoint(Vector3 { X: w * 0.5, Y: h, Z: 0.0 })?;
            let name = format!("Icon{i}");
            props.InsertScalar(&HSTRING::from(&name), 1.0)?;
            kit.bind(&v.cast()?, "Scale", &format!("Vector3(p.{name}, p.{name}, 1)"))?;
            group.Children()?.InsertAtTop(&v)?;
            icons.push(ButtonMotion::rest(1.0));
        }
        Ok(Self {
            wheel: Notches::default(),
            source_throttle: Throttle::default(),
            swipe: Swipe::default(),
            held_pointer: None,
            icons,
            shortcut_pointer: ButtonPointer::default(),
        })
    }
}

impl Scene {
    pub(super) fn content_point(&self, x: i32, y: i32) -> (f32, f32) {
        let s = self.layout.scale();
        (x as f32 / s, y as f32 / s - self.island.mirror.metrics.top)
    }

    /// returns `true` when a slider drag starts so the caller captures the mouse.
    pub fn press(&mut self, x: i32, y: i32) -> bool {
        if self.island.mirror.mode() != Mode::Expanded {
            return false;
        }
        let (px, py) = (x, y);
        let (x, y) = self.content_point(x, y);
        if let Some(hit) = self.tool_hit(x, y) {
            self.tools.tool_pressed = Some(hit);
            if let ToolHit::File(i) = hit {
                self.tools.file_press = Some((i, px, py));
            }
            return false;
        }
        let gauge = self.strip_gauge();
        match self.page_hit(x, y) {
            Some(Hit::Slider(level)) if self.gauge_ready(gauge) => {
                self.hover_bars(false, Some(gauge));
                self.gauges.dragging = Some(gauge);
                if gauge == Gauge::Volume && self.gauges.volume.is_some_and(|v| v.muted) {
                    crate::features::audio::toggle_mute();
                }
                self.drag_to(gauge, level);
                true
            }
            Some(Hit::Shortcut(_)) => {
                self.input.shortcut_pointer.press();
                self.update_buttons();
                false
            }
            Some(Hit::Control(_) | Hit::Pin | Hit::Settings | Hit::Speaker | Hit::Sun | Hit::Mixer) => {
                self.player.control_pointer.press();
                self.update_buttons();
                false
            }
            Some(Hit::Seek(at)) if self.seekable() => {
                self.hover_bars(true, None);
                self.seek_to(at);
                true
            }
            _ => false,
        }
    }

    pub fn drag(&mut self, x: i32, y: i32) {
        if let Some(gauge) = self.gauges.dragging {
            let (x, _) = self.content_point(x, y);
            let level = self.content_layout().slider_at(x);
            self.drag_to(gauge, level);
            return;
        }
        if self.player.seeking.is_some() {
            let (x, _) = self.content_point(x, y);
            self.seek_to(self.content_layout().seek_at(x));
            return;
        }
        if let Some((i, px, py)) = self.tools.file_press
            // SAFETY: GetSystemMetrics takes a plain value.
            && ((x - px).abs() > unsafe { GetSystemMetrics(SM_CXDRAG) }
                // SAFETY: GetSystemMetrics takes a plain value.
                || (y - py).abs() > unsafe { GetSystemMetrics(SM_CYDRAG) })
        {
            // the drag runs in the shell's own loop, so it's posted instead of started while the scene is borrowed.
            self.tools.file_press = None;
            self.tools.tool_pressed = None;
            notchee_win::window::post(self.hwnd, crate::features::shelf::WM_APP_SHELF_DRAG, i);
            return;
        }
        let hit = if self.island.mirror.mode() == Mode::Expanded {
            let (x, y) = self.content_point(x, y);
            let tool = self.tool_hit(x, y);
            if tool != self.tools.tool_hover {
                self.set_tool_hover(tool);
            }
            self.page_hit(x, y)
        } else {
            None
        };
        self.input.shortcut_pointer.hover(match hit {
            Some(Hit::Shortcut(i)) => Some(i),
            _ => None,
        });
        self.player.control_pointer.hover(match hit {
            Some(Hit::Control(b)) => self.control(b),
            Some(Hit::Pin) => Some(PIN),
            Some(Hit::Settings) => Some(SETTINGS),
            Some(Hit::Speaker) if self.gauges.volume.is_some() => Some(SPEAKER),
            Some(Hit::Sun) if self.brightness_row() => Some(SUN),
            Some(Hit::Mixer) => Some(MIXER),
            _ => None,
        });
        self.update_buttons();
        let seek = matches!(hit, Some(Hit::Seek(_))) && self.seekable();
        let strip = self.strip_gauge();
        let gauge = match hit {
            Some(Hit::Slider(_)) if self.gauge_ready(strip) => Some(strip),
            _ => None,
        };
        self.hover_bars(seek, gauge);
    }

    pub(super) fn control(&self, b: Button) -> Option<usize> {
        let c = self.player.playing.as_ref()?.controls;
        let enabled = match b {
            Button::Prev => c.prev,
            Button::Next => c.next,
            Button::TogglePlay => c.play || c.pause,
        };
        enabled.then(|| self.content_layout().buttons.iter().position(|(x, _)| *x == b)).flatten()
    }

    pub(super) fn update_buttons(&mut self) {
        let now = Instant::now();
        let mut moves = Vec::new();
        for (i, m) in self.input.icons.iter_mut().enumerate() {
            let state = self.input.shortcut_pointer.state(i);
            if state != m.state {
                m.state = state;
                let samples = m.motion.steer(state.icon_scale(), state.icon_spring(), now);
                moves.push((format!("Icon{i}"), samples));
            }
        }
        for (i, m) in self.player.controls.iter_mut().enumerate() {
            let state = self.player.control_pointer.state(i);
            if state != m.state {
                m.state = state;
                moves.push((format!("Ctl{i}"), m.motion.steer(state.backdrop(), BACKDROP_SPRING, now)));
            }
        }
        for (name, samples) in moves {
            let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(&HSTRING::from(&name), &a));
            if let Err(e) = r {
                eprintln!("[Render] {name} animation failed: {e}");
            }
        }
    }

    pub fn end_drag(&mut self) -> bool {
        if let Some(at) = self.player.seeking.take() {
            let now = Instant::now();
            if let Some(tl) = self.player.playing.as_mut().and_then(|p| p.timeline.as_mut()) {
                tl.seek(at, now);
            }
            crate::features::media::command(Command::Seek(at));
            if let Err(e) = self.progress(now) {
                eprintln!("[Render] progress update failed: {e}");
            }
        } else if self.gauges.dragging.take().is_none() {
            return false;
        }
        if let Some(inside) = self.input.held_pointer.take() {
            self.pointer(inside);
        }
        true
    }

    pub fn click(&mut self, x: i32, y: i32) {
        let released = self.input.shortcut_pointer.release();
        let released_control = self.player.control_pointer.release();
        self.update_buttons();
        if self.island.mirror.mode() != Mode::Expanded {
            return;
        }
        let (x, y) = self.content_point(x, y);
        if !matches!(self.tool_hit(x, y), Some(ToolHit::Clock(_))) && crate::features::tools::end_entry(self.hwnd, true)
        {
            self.tools_changed();
        }
        let tool_released = self.tools.tool_pressed.take();
        self.tools.file_press = None;
        if let Some(hit) = self.tool_hit(x, y) {
            if tool_released == Some(hit) {
                if let ToolHit::Clock(_) = hit {
                    crate::features::tools::begin_entry(self.hwnd);
                    self.tools_changed();
                    return;
                }
                crate::features::tools::activate(self.hwnd, hit);
                self.tools.tool_hover = None;
                self.tools_changed();
            }
            return;
        }
        let hit = self.page_hit(x, y);
        if let Some(Hit::Shortcut(i)) = hit {
            if released == Some(i) {
                crate::features::shortcut::open(&self.painter.shortcuts()[i]);
            }
            return;
        }
        if hit == Some(Hit::Pin) {
            if released_control == Some(PIN) {
                self.set_pinned(!self.island.pinned);
            }
            return;
        }
        if hit == Some(Hit::Settings) {
            if released_control == Some(SETTINGS) {
                crate::app::settings::open();
            }
            return;
        }
        if hit == Some(Hit::Speaker) {
            if released_control == Some(SPEAKER) {
                if self.strip_gauge() == Gauge::Volume {
                    crate::features::audio::toggle_mute();
                } else {
                    self.set_strip(Gauge::Volume, true);
                }
            }
            return;
        }
        if hit == Some(Hit::Mixer) {
            if released_control == Some(MIXER) {
                self.toggle_mixer();
            }
            return;
        }
        if hit == Some(Hit::Sun) {
            if released_control == Some(SUN) && self.brightness_row() {
                self.set_strip(Gauge::Brightness, true);
            }
            return;
        }
        if self.player.playing.is_none() {
            return;
        }
        let command = match hit {
            Some(Hit::Control(b)) if released_control.is_none() || released_control != self.control(b) => return,
            Some(Hit::Control(Button::Prev)) => Command::Prev,
            Some(Hit::Control(Button::TogglePlay)) => Command::TogglePlay,
            Some(Hit::Control(Button::Next)) => Command::Next,
            Some(Hit::Source) => Command::NextSource,
            _ => return,
        };
        crate::features::media::command(command);
    }

    pub fn wheel(&mut self, delta: i32, x: i32, y: i32) {
        if self.island.mirror.mode() != Mode::Expanded
            || self.gauges.dragging.is_some()
            || self.player.seeking.is_some()
        {
            return;
        }
        let (x, y) = self.content_point(x, y);
        let Some(target) = self.wheel_target(x, y) else {
            self.input.wheel.reset();
            return;
        };
        let steps = self.input.wheel.add(target, delta);
        if steps == 0 {
            return;
        }
        match target {
            Wheel::Gauge(gauge) => self.wheel_gauge(gauge, steps),
            Wheel::Source => match self.input.source_throttle.pass(steps, SOURCE_INTERVAL, Instant::now()) {
                0 => {}
                s => {
                    let forward = s < 0;
                    crate::features::media::command(Command::StepSource(forward));
                    self.stretch_edge(forward);
                }
            },
            Wheel::Clipboard => {
                for _ in 0..steps.unsigned_abs() {
                    crate::features::tools::scroll(steps);
                }
                self.redraw_tools();
            }
            Wheel::Clock(part) => {
                crate::features::tools::adjust(part, steps);
                self.redraw_tools();
            }
            Wheel::Mix(_) | Wheel::MixList => {}
        }
    }

    pub fn swipe(&mut self, delta: i32) {
        if self.island.mirror.mode() != Mode::Expanded
            || self.gauges.dragging.is_some()
            || self.player.seeking.is_some()
        {
            return;
        }
        let hit = match self.input.swipe.add(delta, Instant::now()) {
            1 => ToolHit::Right,
            -1 => ToolHit::Left,
            _ => return,
        };
        crate::features::tools::end_entry(self.hwnd, true);
        crate::features::tools::activate(self.hwnd, hit);
        self.tools.tool_hover = None;
        self.tools_changed();
    }

    pub(super) fn wheel_target(&self, x: f32, y: f32) -> Option<Wheel> {
        let state = crate::features::tools::state();
        match state.page {
            Page::Media => match self.page_hit(x, y) {
                Some(Hit::Slider(_)) if self.gauge_ready(self.strip_gauge()) => Some(Wheel::Gauge(self.strip_gauge())),
                _ => (self.content_layout().wheels_source(x, y)
                    && self.player.playing.as_ref().is_some_and(|p| p.sources >= 2))
                .then_some(Wheel::Source),
            },
            Page::Clipboard => {
                ToolLayout::new(&self.island.mirror.metrics).list().contains(x, y).then_some(Wheel::Clipboard)
            }
            Page::Timer => match self.tool_hit(x, y) {
                Some(ToolHit::Clock(part)) if state.entry.is_none() => Some(Wheel::Clock(part)),
                _ => None,
            },
            Page::Shelf | Page::System | Page::Usage => None,
        }
    }
}
