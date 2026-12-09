//! the side pages and the header above them.

use super::*;

/// the header and side pages: surfaces, the page in view and pointer state.
pub(super) struct ToolsPart {
    pub(super) header: CompositionDrawingSurface,
    pub(super) tool_surfaces: [CompositionDrawingSurface; 5],
    pub(super) page_motion: Motion,
    pub(super) pages: Pages,
    pub(super) page: Page,
    pub(super) tool_hover: Option<ToolHit>,
    pub(super) tool_pressed: Option<ToolHit>,
    pub(super) file_press: Option<(usize, i32, i32)>,
    pub(super) sampling: bool,
    /// the Usage page is in view, so its opening asks for fresh readings once.
    pub(super) usage_open: bool,
    pub(super) timer_arc: super::ring::Arc,
}

impl ToolsPart {
    /// one surface per side page, each sliding with the page position.
    pub(super) fn build(
        kit: &Kit,
        holder: &ContainerVisual,
        header: CompositionDrawingSurface,
        pages: Pages,
    ) -> Result<Self> {
        let (m, cw, ch, compositor) = (kit.m, kit.cw, kit.ch, kit.compositor);
        let alpha = &kit.alpha;
        let tool_surfaces = [
            kit.surface(cw, ch)?,
            kit.surface(cw, ch)?,
            kit.surface(cw, ch)?,
            kit.surface(cw, ch)?,
            kit.surface(cw, ch)?,
        ];
        // the painted ring steps once a second; this one is drawn over its rail and runs down in the compositor.
        let ring = notchee_core::ring::Ring::new(ToolLayout::new(&m).ring, TIMER_RING_STROKE);
        let (timer_arc, arc) = super::ring::Arc::build(
            compositor,
            Vector2 { X: ring.cx, Y: ring.cy },
            ring.radius,
            ring.stroke,
            kit.palette.accent_mid(),
            None,
        )?;
        for (page, surf) in Page::TOOLS.into_iter().zip(&tool_surfaces) {
            let tools = compositor.CreateContainerVisual()?;
            tools.SetSize(Vector2 { X: cw, Y: ch })?;
            kit.bind(&tools.cast()?, "Opacity", alpha)?;
            kit.bind(
                &tools.cast()?,
                "Offset",
                &format!("Vector3(({} - p.Page) * {}, 0, 0)", pages.position(page), m.expanded.0),
            )?;
            tools.Children()?.InsertAtTop(&kit.sprite(surf)?)?;
            if page == Page::Timer {
                let shapes = compositor.CreateShapeVisual()?;
                shapes.SetSize(Vector2 { X: cw, Y: ch })?;
                shapes.Shapes()?.Append(&arc)?;
                tools.Children()?.InsertAtTop(&shapes)?;
            }
            holder.Children()?.InsertAtTop(&tools)?;
        }
        let page = crate::features::tools::state().page;
        Ok(Self {
            header,
            tool_surfaces,
            page_motion: Motion::new(Spring::new(pages.position(page), PAGE_SPRING, 0.001)),
            pages,
            tool_hover: None,
            tool_pressed: None,
            file_press: None,
            page,
            sampling: false,
            usage_open: false,
            timer_arc,
        })
    }
}

impl Scene {
    pub(super) fn tool_hit(&self, x: f32, y: f32) -> Option<ToolHit> {
        let state = crate::features::tools::state();
        let list = match state.page {
            Page::Shelf => vec![1; state.shelf.items().len()],
            _ => state.history.spans(),
        };
        let hit = ToolLayout::new(&self.island.mirror.metrics).hit(&state.pages, state.page, x, y, &list, state.start);
        let stopped = !state.timer.running() && !state.timer.finished();
        hit.filter(|h| match h {
            ToolHit::Clock(_) => stopped,
            ToolHit::File(i) => !state.shelf.items()[*i].missing,
            _ => true,
        })
    }

    pub(super) fn page_hit(&self, x: f32, y: f32) -> Option<Hit> {
        let hit = self.content_layout().hit(x, y);
        if crate::features::tools::state().page == Page::Media || matches!(hit, Some(Hit::Pin | Hit::Settings)) {
            hit
        } else {
            None
        }
    }

    pub(super) fn redraw_header(&self) {
        let r = draw(&self.tools.header, self.layout.scale(), |dc, base| {
            self.painter.draw_header(
                dc,
                &self.island.mirror.metrics,
                base,
                crate::features::tools::state().page,
                &crate::features::tools::state().pages,
                self.tools.tool_hover,
            );
            Ok(())
        });
        if let Err(e) = r {
            notchee_win::report!("[Render] heading draw failed: {e}");
        }
    }

    pub(super) fn set_tool_hover(&mut self, hover: Option<ToolHit>) {
        if hover == self.tools.tool_hover {
            return;
        }
        let tab = |h: Option<ToolHit>| matches!(h, Some(ToolHit::Tab(_)));
        let header = tab(hover) || tab(self.tools.tool_hover);
        self.tools.tool_hover = hover;
        if header {
            self.redraw_header();
        } else {
            self.redraw_tools();
        }
    }

    pub(super) fn redraw_tools(&self) {
        let state = crate::features::tools::state();
        for page in Page::TOOLS {
            self.redraw_page(page, &state);
        }
    }

    pub(super) fn redraw_page(&self, page: Page, state: &crate::features::tools::State) {
        let Some(i) = Page::TOOLS.iter().position(|p| *p == page) else {
            return;
        };
        let r = draw(&self.tools.tool_surfaces[i], self.layout.scale(), |dc, base| {
            self.painter.draw_tools(
                dc,
                &self.island.mirror.metrics,
                base,
                &crate::features::tools::View { page, state, hover: self.tools.tool_hover },
            );
            Ok(())
        });
        if let Err(e) = r {
            notchee_win::report!("[Render] tools draw failed: {e}");
        }
    }

    pub fn refresh_tools(&mut self) {
        if self.tools.page != crate::features::tools::state().page {
            self.change_page();
        }
        let state = crate::features::tools::state();
        self.painter.set_shelf(state.shelf.items());
        self.painter.set_clips(state.history.items());
        self.redraw_header();
        self.redraw_tools();
        self.arm_tick();
        self.arm_usage();
        self.sync_ring();
    }

    pub(super) fn arm_tick(&mut self) -> bool {
        let state = crate::features::tools::state();
        let visible = notchee_win::window::visible(self.hwnd);
        let ticking = visible
            && self.island.mirror.mode() == Mode::Expanded
            && state.page == Page::Timer
            && state.timer.running();
        self.arm(
            TIMER_TICK,
            ticking.then(|| crate::features::tools::tick_deadline(&state.timer)).flatten(),
            Instant::now(),
        );
        self.sync_page_ring(ticking);
        ticking
    }

    pub(super) fn arm_usage(&mut self) {
        let visible = notchee_win::window::visible(self.hwnd);
        let open = |page| {
            visible && self.island.mirror.mode() == Mode::Expanded && crate::features::tools::state().page == page
        };
        let usage_open = open(Page::Usage);
        if usage_open && !self.tools.usage_open {
            crate::features::usage::page_opened();
        }
        self.tools.usage_open = usage_open;
        let sampling = open(Page::System);
        if sampling == self.tools.sampling {
            return;
        }
        self.tools.sampling = sampling;
        let now = Instant::now();
        if sampling {
            crate::features::tools::sample_usage(true);
            self.redraw_page(Page::System, &crate::features::tools::state());
        }
        self.arm(TIMER_USAGE, sampling.then(|| now + notchee_core::system::INTERVAL), now);
    }

    pub fn tools_changed(&mut self) {
        self.refresh_tools();
        self.update_mode(Instant::now());
    }

    pub(super) fn change_page(&mut self) {
        self.tools.page = crate::features::tools::state().page;
        self.input.wheel.reset();
        self.input.shortcut_pointer.reset();
        self.player.control_pointer.reset();
        self.update_buttons();
        self.hover_bars(false, None);
        let samples = self.tools.page_motion.steer(
            self.tools.pages.position(crate::features::tools::state().page),
            PAGE_SPRING,
            Instant::now(),
        );
        let r = self.keyframes(&samples).and_then(|a| self.props.StartAnimation(h!("Page"), &a));
        if let Err(e) = r {
            notchee_win::report!("[Render] page transition failed to start: {e}");
        }
        let _ = self.progress(Instant::now());
        self.sync_meter();
    }
}
