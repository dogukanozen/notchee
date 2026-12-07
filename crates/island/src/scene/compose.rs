//! building blocks for compositor visuals: checked expressions, sampled keyframes and surface drawing.

use super::*;

/// drives `property` of `object` with `expression`, reading `props` as `p`; a `p.Name` missing from the set is an
/// error here, since the compositor would quietly evaluate it as nothing.
pub(crate) fn bind_expression(
    compositor: &Compositor,
    props: &CompositionPropertySet,
    object: &CompositionObject,
    property: &str,
    expression: &str,
) -> Result<()> {
    for name in notchee_core::expr::references(expression, "p") {
        let mut value = 0.0;
        if props.TryGetScalar(&HSTRING::from(name), &mut value)? == CompositionGetValueStatus::NotFound {
            return Err(Error::new(E_INVALIDARG, format!("{property} reads missing p.{name}: {expression}")));
        }
    }
    let a = compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(expression))?;
    a.SetReferenceParameter(h!("p"), props)?;
    object.StartAnimation(&HSTRING::from(property), &a)
}

pub(crate) fn keyframes(compositor: &Compositor, samples: &[f32]) -> Result<ScalarKeyFrameAnimation> {
    let last = (samples.len().max(2) - 1) as f32;
    let linear = compositor.CreateLinearEasingFunction()?;
    let a = compositor.CreateScalarKeyFrameAnimation()?;
    a.SetDuration(TimeSpan { Duration: (last * STEP * 1e7) as i64 })?;
    for (k, v) in samples.iter().enumerate() {
        a.InsertKeyFrameWithEasingFunction(k as f32 / last, *v, &linear)?;
    }
    if samples.len() == 1 {
        a.InsertKeyFrameWithEasingFunction(1.0, samples[0], &linear)?;
    }
    Ok(a)
}

/// the surface may be part of an atlas, so drawing is offset by `base` and clipped.
pub(crate) fn draw(
    surface: &CompositionDrawingSurface,
    scale: f32,
    paint: impl FnOnce(&ID2D1DeviceContext, Matrix3x2) -> Result<()>,
) -> Result<()> {
    let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
    let size = surface.Size()?;
    // SAFETY: drawing happens between the surface's BeginDraw and EndDraw on the thread that owns it.
    unsafe {
        let mut offset = POINT::default();
        let dc: ID2D1DeviceContext = interop.BeginDraw(None, &mut offset)?;
        dc.SetDpi(96.0 * scale, 96.0 * scale);
        dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let (ox, oy) = (offset.x as f32 / scale, offset.y as f32 / scale);
        dc.SetTransform(&Matrix3x2::identity());
        dc.PushAxisAlignedClip(
            &D2D_RECT_F { left: ox, top: oy, right: ox + size.Width / scale, bottom: oy + size.Height / scale },
            D2D1_ANTIALIAS_MODE_ALIASED,
        );
        dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        let result = paint(&dc, Matrix3x2::translation(ox, oy));
        dc.SetTransform(&Matrix3x2::identity());
        dc.PopAxisAlignedClip();
        interop.EndDraw()?;
        result
    }
}

pub(super) fn bar_glides(
    compositor: &Compositor,
    over: Duration,
) -> Result<(Vector4KeyFrameAnimation, ScalarKeyFrameAnimation)> {
    let quad = compositor.CreateVector4KeyFrameAnimation()?;
    quad.SetDuration(TimeSpan::from(over))?;
    let last = compositor.CreateScalarKeyFrameAnimation()?;
    last.SetDuration(TimeSpan::from(over))?;
    Ok((quad, last))
}

/// what every part needs while the scene is built: the compositor and its property set, the canvas and its
/// scale, the palette, and the expressions several parts read.
pub(super) struct Kit<'a> {
    pub(super) compositor: &'a Compositor,
    pub(super) props: &'a CompositionPropertySet,
    pub(super) graphics: &'a CompositionGraphicsDevice,
    pub(super) painter: &'a Painter,
    pub(super) m: Metrics,
    pub(super) s: f32,
    pub(super) cw: f32,
    pub(super) ch: f32,
    pub(super) palette: notchee_core::theme::Palette,
    /// the body's width, narrowed while the island squeezes away.
    pub(super) width: String,
    /// content opacity, which rises late in the opening.
    pub(super) alpha: String,
    pub(super) bar_brush: CompositionColorBrush,
}

impl Kit<'_> {
    pub(super) fn bind(&self, object: &CompositionObject, property: &str, expression: &str) -> Result<()> {
        bind_expression(self.compositor, self.props, object, property, expression)
    }

    /// rounds to whole device pixels so sprites stay sharp.
    pub(super) fn snap(&self, v: f32) -> f32 {
        (v * self.s).round() / self.s
    }

    pub(super) fn surface(&self, w: f32, h: f32) -> Result<CompositionDrawingSurface> {
        self.graphics.CreateDrawingSurface(
            Size { Width: (w * self.s).ceil(), Height: (h * self.s).ceil() },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )
    }

    /// sized in surface pixels so fractional scales don't stretch and blur it.
    pub(super) fn sprite(&self, surface: &CompositionDrawingSurface) -> Result<SpriteVisual> {
        let px = surface.Size()?;
        let v = self.compositor.CreateSpriteVisual()?;
        v.SetSize(Vector2 { X: px.Width / self.s, Y: px.Height / self.s })?;
        let brush = self.compositor.CreateSurfaceBrushWithSurface(surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        v.SetBrush(&brush)?;
        Ok(v)
    }

    pub(super) fn container(&self) -> Result<ContainerVisual> {
        let v = self.compositor.CreateContainerVisual()?;
        v.SetSize(Vector2 { X: self.cw, Y: self.ch })?;
        Ok(v)
    }

    pub(super) fn slider(&self, bar: Rect, value: &str, hover: Option<&str>, alpha: u8) -> Result<ShapeVisual> {
        let (compositor, cw, ch, palette) = (self.compositor, self.cw, self.ch, self.palette);
        let (bh, bw) = (bar.height(), bar.width());
        let cy = (bar.top + bar.bottom) * 0.5;
        let h = hover.map_or("0".to_string(), |h| format!("p.{h}"));
        let th = format!("({bh} + {} * {h})", BAR_HOVER_THICKNESS - bh);
        let w = format!("(p.{value} * {bw})");
        let at = format!("Vector2({}, {cy} - {th} * 0.5)", bar.left);
        let v = compositor.CreateShapeVisual()?;
        v.SetSize(Vector2 { X: cw, Y: ch })?;
        let add = |geometry: CompositionGeometry, brush: CompositionBrush| -> Result<()> {
            let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
            shape.SetFillBrush(&brush)?;
            v.Shapes()?.Append(&shape)
        };
        let flat = |c: notchee_core::theme::Color| -> Result<CompositionBrush> {
            compositor.CreateColorBrushWithColor(crate::scene::theme::composition(c))?.cast()
        };
        let rounded = |size: &str, corner: &str| -> Result<CompositionGeometry> {
            let g = compositor.CreateRoundedRectangleGeometry()?;
            let o: CompositionObject = g.cast()?;
            self.bind(&o, "Offset", &at)?;
            self.bind(&o, "Size", size)?;
            self.bind(&o, "CornerRadius", corner)?;
            g.cast()
        };
        if hover.is_some() {
            add(
                rounded(&format!("Vector2({bw}, {th})"), &format!("Vector2({th} * 0.5, {th} * 0.5)"))?,
                flat(palette.ink.alpha(46))?,
            )?;
        }
        add(
            rounded(&format!("Vector2({w}, {th})"), &format!("Vector2(Min({th} * 0.5, {w} * 0.5), {th} * 0.5)"))?,
            crate::scene::theme::fill(compositor, &palette, alpha)?,
        )?;
        if hover.is_some() {
            let g = compositor.CreateEllipseGeometry()?;
            let o: CompositionObject = g.cast()?;
            self.bind(&o, "Center", &format!("Vector2({} + {w}, {cy})", bar.left))?;
            self.bind(&o, "Radius", &format!("Vector2({KNOB_RADIUS} * {h}, {KNOB_RADIUS} * {h})"))?;
            add(g.cast()?, flat(palette.accent_end)?)?;
        }
        Ok(v)
    }

    /// mirrors `meter::bar_height`; keep them in sync.
    pub(super) fn bar_shapes(&self, left: &dyn Fn(usize) -> String, cy: &str, max: f32) -> Result<ShapeVisual> {
        let v = self.compositor.CreateShapeVisual()?;
        v.SetSize(Vector2 { X: self.cw, Y: self.ch })?;
        for (i, level) in BAR_EXPR.iter().enumerate() {
            let h = format!("({BAR_MIN} + {} * Clamp({level}, 0, 1))", max - BAR_MIN);
            let g = self.compositor.CreateRoundedRectangleGeometry()?;
            let o: CompositionObject = g.cast()?;
            self.bind(&o, "Offset", &format!("Vector2({}, {cy} - {h} * 0.5)", left(i)))?;
            self.bind(&o, "Size", &format!("Vector2({BAR_WIDTH}, {h})"))?;
            g.SetCornerRadius(Vector2 { X: BAR_WIDTH * 0.5, Y: BAR_WIDTH * 0.5 })?;
            let shape = self.compositor.CreateSpriteShapeWithGeometry(&g)?;
            shape.SetFillBrush(&self.bar_brush)?;
            v.Shapes()?.Append(&shape)?;
        }
        Ok(v)
    }
}
