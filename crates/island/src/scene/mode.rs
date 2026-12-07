//! pointer, hover intent, the mode the island animates to and the timers that drive it.

use super::*;

/// the island's own state: the mirrored shape, hover intent, presence, pin and lock.
pub(super) struct IslandPart {
    pub(super) pinned: bool,
    pub(super) locked: bool,
    pub(super) presence: Presence,
    pub(super) presence_at: Instant,
    pub(super) shake: Motion,
    pub(super) mirror: Island,
    pub(super) mirror_at: Instant,
    pub(super) hover: HoverIntent,
    pub(super) measure: Option<Measure>,
}

impl Scene {
    pub fn pointer(&mut self, inside: bool) {
        if self.gauges.dragging.is_some() || self.player.seeking.is_some() {
            self.input.held_pointer = Some(inside);
            return;
        }
        if !inside {
            self.tools.tool_pressed = None;
            self.tools.file_press = None;
            if crate::features::tools::deselect() {
                self.redraw_tools();
            }
            self.set_tool_hover(None);
            self.input.shortcut_pointer.reset();
            self.player.control_pointer.reset();
            self.update_buttons();
            self.hover_bars(false, None);
            self.mixer_pointer_left();
        } else if self.island.locked && self.island.mirror.mode() == Mode::Collapsed && !self.island.presence.hidden() {
            self.shake();
        }
        let now = Instant::now();
        self.island.hover.pointer(inside, now, &self.island.mirror.metrics);
        self.arm(TIMER_HOVER, self.island.hover.deadline(), now);
    }

    pub(super) fn arm(&self, id: usize, deadline: Option<Instant>, now: Instant) {
        match deadline {
            Some(d) => {
                let ms = d.saturating_duration_since(now).as_millis().max(1) as u32;
                notchee_win::window::set_timer(self.hwnd, id, ms);
            }
            None => notchee_win::window::kill_timer(self.hwnd, id),
        }
    }

    pub(super) fn update_mode(&mut self, now: Instant) {
        // a gauge or card brings a concealed island back; every queue change ends up here.
        crate::app::shell::set_notice(self.hud.notices.visible());
        if self.island.presence.hidden() || self.island.locked {
            self.close_mixer();
        }
        let want = if self.island.presence.hidden() {
            Mode::Collapsed
        } else if self.wants_open() {
            Mode::Expanded
        } else if self.hud.notices.visible() {
            Mode::Hud
        } else {
            Mode::Collapsed
        };
        // shelf sources are checked on open; nothing is watched while idle.
        if want == Mode::Expanded && want != self.island.mirror.mode() && crate::features::tools::check_shelf() {
            self.redraw_tools();
        }
        if want != self.island.mirror.mode() {
            if (want == Mode::Expanded) != (self.island.mirror.mode() == Mode::Expanded) {
                crate::features::media::set_open(want == Mode::Expanded);
            }
            if want == Mode::Expanded {
                self.set_strip(Gauge::Volume, false);
                self.drop_banner(now);
            }
            if let Err(e) = self.animate(want, now) {
                eprintln!("[Render] animation failed to start: {e}");
            }
        }
    }

    pub fn timer(&mut self, id: usize) {
        notchee_win::window::kill_timer(self.hwnd, id);
        let now = Instant::now();
        match id {
            TIMER_HOVER => {
                if let Some(mode) = self.island.hover.poll(now) {
                    if mode == Mode::Expanded {
                        self.hud.notices.clear();
                        self.arm(TIMER_HUD, None, now);
                    }
                    self.update_mode(now);
                } else {
                    self.arm(TIMER_HOVER, self.island.hover.deadline(), now);
                }
            }
            TIMER_HUD => {
                if self.hud.notices.poll(now) {
                    self.notices_changed(now);
                } else {
                    self.arm(TIMER_HUD, self.hud.notices.deadline(), now);
                }
            }
            TIMER_SETTLE => self.settled(),
            TIMER_PRESENCE if self.island.presence.hidden() => {
                if !crate::app::shell::keeps_window() {
                    // SAFETY: self.hwnd is the island window on its own thread.
                    unsafe {
                        let _ = ShowWindow(self.hwnd, SW_HIDE);
                    }
                }
                self.visibility_changed();
            }
            TIMER_TICK => self.refresh_tools(),
            TIMER_USAGE if self.tools.sampling => {
                crate::features::tools::sample_usage(false);
                self.redraw_page(Page::System, &crate::features::tools::state());
                self.arm(TIMER_USAGE, Some(now + notchee_core::system::INTERVAL), now);
            }
            // a tick armed by the previous scene lands here.
            TIMER_USAGE => self.arm_usage(),
            TIMER_MIXER => self.mixer_tick(),
            TIMER_PILL => self.usage_changed(),
            TIMER_GLOW => self.glow_ended(),
            TIMER_ELAPSED if self.player.seeking.is_none() => {
                self.redraw_elapsed(None);
                self.arm_elapsed(self.media_seen(), now);
            }
            TIMER_BANNER => {
                if self.pill.banner.poll(now) {
                    self.end_banner(now);
                } else {
                    self.arm(TIMER_BANNER, self.pill.banner.deadline(), now);
                }
            }
            TIMER_LIVE => {
                if self.pill.live.poll(now) {
                    self.apply_live(now);
                } else {
                    self.arm(TIMER_LIVE, self.pill.live.deadline(), now);
                }
            }
            _ => {}
        }
    }

    /// samples our spring into linear keyframes because DWM's spring formula differs from ours.
    pub(super) fn animate(&mut self, mode: Mode, now: Instant) -> Result<()> {
        self.island.mirror.advance((now - self.island.mirror_at).as_secs_f32());
        self.island.mirror_at = now;
        self.island.mirror.set_mode(mode);
        crate::app::shell::set_target(mode);
        if self.arm_tick() {
            self.redraw_tools();
        }
        self.arm_usage();
        if mode == Mode::Expanded {
            self.progress(now)?;
        }
        self.hud_fade(mode)?;

        let values = |i: &Island| i.channels().map(|(_, s)| s.value);
        let mut sim = self.island.mirror.clone();
        let mut samples = vec![values(&sim)];
        while sim.is_animating() {
            sim.step(STEP);
            samples.push(values(&sim));
        }
        let duration = (samples.len().max(2) - 1) as f32 * STEP;
        for (i, (name, _)) in self.island.mirror.channels().into_iter().enumerate() {
            let channel: Vec<f32> = samples.iter().map(|v| v[i]).collect();
            self.props.StartAnimation(&HSTRING::from(name), &self.keyframes(&channel)?)?;
        }
        post_region(self.hwnd, &self.island.mirror.metrics, self.layout, mode, true);
        self.island.measure = Some(Measure { mode, started: now, cpu_ms: process_cpu_ms() });
        notchee_win::window::set_timer(self.hwnd, TIMER_SETTLE, ((duration * 1000.0).ceil() as u32).max(1));
        self.update_pill();
        self.sync_meter();
        Ok(())
    }

    pub(super) fn hud_fade(&mut self, mode: Mode) -> Result<()> {
        let fade = mode == Mode::Expanded || (mode == Mode::Collapsed && self.island.mirror.is_live());
        match mode {
            Mode::Hud => {
                if self.hud.hud_dirty {
                    self.redraw_hud();
                }
                self.props.StopAnimation(h!("HudOn"))?;
                self.props.InsertScalar(h!("HudOn"), 1.0)?;
                self.hud.hud_on = true;
            }
            _ if fade && self.hud.hud_on => {
                let frames = (0.12 / STEP) as usize;
                let samples: Vec<f32> = (0..=frames).map(|k| 1.0 - k as f32 / frames as f32).collect();
                self.props.StartAnimation(h!("HudOn"), &self.keyframes(&samples)?)?;
                self.hud.hud_on = false;
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn settled(&mut self) {
        let mode = self.island.mirror.mode();
        post_region(self.hwnd, &self.island.mirror.metrics, self.layout, mode, false);
        if mode == Mode::Collapsed {
            // a peeking island goes back out of sight once it has closed.
            crate::app::shell::recheck();
            let _ = self.progress(Instant::now());
            if self.hud.hud_on {
                let _ = self.props.InsertScalar(h!("HudOn"), 0.0);
                self.hud.hud_on = false;
            }
        }
        let Some(m) = self.island.measure.take() else { return };
        eprintln!(
            "{:?}: {:.0} ms · process CPU {:.1} ms",
            m.mode,
            m.started.elapsed().as_secs_f64() * 1000.0,
            process_cpu_ms() - m.cpu_ms
        );
    }
}
