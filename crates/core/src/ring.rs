use crate::content::Rect;

/// a progress ring that fills clockwise from the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub stroke: f32,
}

impl Ring {
    /// the stroke stays inside the rect.
    pub fn new(r: Rect, stroke: f32) -> Self {
        Self {
            cx: (r.left + r.right) * 0.5,
            cy: (r.top + r.bottom) * 0.5,
            radius: (r.width().min(r.height()) - stroke) * 0.5,
            stroke,
        }
    }

    pub fn point(&self, share: f32) -> (f32, f32) {
        let a = share.clamp(0.0, 1.0) * std::f32::consts::TAU;
        (self.cx + self.radius * a.sin(), self.cy - self.radius * a.cos())
    }

    pub fn full(share: f32) -> bool {
        share >= 0.999
    }

    pub fn large(share: f32) -> bool {
        share > 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_clockwise_from_the_top_inside_its_rect() {
        let ring = Ring::new(Rect { left: 0.0, top: 0.0, right: 100.0, bottom: 100.0 }, 10.0);
        assert_eq!(ring.radius, 45.0);
        let near = |(x, y): (f32, f32), (ex, ey): (f32, f32)| (x - ex).abs() < 0.01 && (y - ey).abs() < 0.01;
        assert!(near(ring.point(0.0), (50.0, 5.0)));
        assert!(near(ring.point(0.25), (95.0, 50.0)));
        assert!(near(ring.point(0.5), (50.0, 95.0)));
        assert!(near(ring.point(2.0), ring.point(1.0)), "share is clamped");
        assert!(Ring::large(0.6) && !Ring::large(0.5));
        assert!(Ring::full(1.0) && !Ring::full(0.99));
    }
}
