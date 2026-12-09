//! the HUD and cards shown on the closed island.

use super::*;

/// the HUD surface and the queue of cards it shows.
pub(super) struct HudPart {
    pub(super) hud_surface: CompositionDrawingSurface,
    pub(super) notices: Notices,
    pub(super) hud_enabled: bool,
    pub(super) brightness_hud: bool,
    pub(super) cards: NoticeSettings,
    pub(super) hud_on: bool,
    pub(super) hud_dirty: bool,
}

impl HudPart {
    /// the HUD surface and its volume and brightness bars, shown while the island is a HUD.
    pub(super) fn build(kit: &Kit, holder: &ContainerVisual) -> Result<Self> {
        let (m, cw, ch, compositor) = (kit.m, kit.cw, kit.ch, kit.compositor);
        let c = m.collapsed.1;
        let hh = m.hud.1;
        let hud_group = compositor.CreateContainerVisual()?;
        hud_group.SetSize(Vector2 { X: cw, Y: ch })?;
        kit.bind(&hud_group.cast()?, "Opacity", &format!("p.HudOn * Clamp((p.Height - {c}) / ({hh} - {c}), 0, 1)"))?;
        let hud_surface = kit.surface(cw, hh)?;
        hud_group.Children()?.InsertAtTop(&kit.sprite(&hud_surface)?)?;
        let volume_bar = kit.slider(HudLayout::new(&m).bar, "Volume", None, 235)?;
        kit.bind(&volume_bar.cast()?, "Opacity", "(1 - p.Card) * (1 - p.HudBright)")?;
        hud_group.Children()?.InsertAtTop(&volume_bar)?;
        let brightness_bar = kit.slider(HudLayout::new(&m).bar, "Brightness", None, 235)?;
        kit.bind(&brightness_bar.cast()?, "Opacity", "(1 - p.Card) * p.HudBright")?;
        hud_group.Children()?.InsertAtTop(&brightness_bar)?;
        holder.Children()?.InsertAtTop(&hud_group)?;
        Ok(Self {
            hud_surface,
            notices: Notices::default(),
            hud_enabled: true,
            brightness_hud: true,
            cards: NoticeSettings::default(),
            hud_on: false,
            hud_dirty: true,
        })
    }
}

impl Scene {
    pub(super) fn redraw_hud(&mut self) {
        let m = self.island.mirror.metrics;
        let card = self.hud.notices.current().filter(|n| !n.is_gauge()).cloned();
        let bright = self.hud.notices.current() == Some(&Notice::Brightness);
        let _ = self.props.InsertScalar(h!("Card"), if card.is_some() { 1.0 } else { 0.0 });
        let _ = self.props.InsertScalar(h!("HudBright"), if bright { 1.0 } else { 0.0 });
        let r = draw(&self.hud.hud_surface, self.layout.scale(), |dc, base| {
            match &card {
                Some(n) => self.painter.draw_card(dc, &m, base, n),
                None => self.painter.draw_hud(dc, &m, base, bright),
            }
            Ok(())
        });
        if let Err(e) = r {
            notchee_win::report!("[Render] volume indicator draw failed: {e}");
        }
        self.hud.hud_dirty = false;
    }

    pub fn notice(&mut self, n: Notice) {
        if self.wants_open() || !self.hud.cards.allows(&n) {
            return;
        }
        let now = Instant::now();
        self.hud.notices.push(n, now);
        self.notices_changed(now);
    }

    pub(super) fn notices_changed(&mut self, now: Instant) {
        self.arm(TIMER_HUD, self.hud.notices.deadline(), now);
        if self.hud.notices.visible() {
            self.redraw_hud();
        }
        self.glow_card(now);
        self.update_mode(now);
    }
}
