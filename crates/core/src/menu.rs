use crate::content::Rect;
use crate::spring::SpringParams;

pub const PAD: f32 = 4.0;
pub const ROW: f32 = 28.0;
pub const SEPARATOR: f32 = 7.0;
pub const TEXT_LEFT: f32 = 28.0;
pub const CHECK: Rect = Rect { left: 8.0, top: 0.0, right: 24.0, bottom: ROW };
pub const TEXT_RIGHT: f32 = 12.0;
pub const ACCEL_GAP: f32 = 20.0;
pub const MIN_WIDTH: f32 = 168.0;
pub const RADIUS: f32 = 8.0;
pub const ITEM_RADIUS: f32 = 5.0;

pub const OPEN_SCALE: f32 = 0.94;
pub const OPEN_SPRING: SpringParams = SpringParams::new(0.24, 0.86);
pub const CLOSE_SPRING: SpringParams = SpringParams::new(0.12, 1.0);
pub const HIGHLIGHT_SPRING: SpringParams = SpringParams::new(0.16, 1.0);
pub const FADE_SPRING: SpringParams = SpringParams::new(0.10, 1.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Item,
    Separator,
}

#[derive(Clone, Debug)]
pub struct MenuLayout {
    rows: Vec<(Row, Rect)>,
    pub width: f32,
    pub height: f32,
}

impl MenuLayout {
    pub fn new(rows: &[Row], text: f32) -> Self {
        let width = (TEXT_LEFT + text + TEXT_RIGHT + 2.0 * PAD).max(MIN_WIDTH).ceil();
        let mut y = PAD;
        let rows = rows
            .iter()
            .map(|&row| {
                let h = if row == Row::Item { ROW } else { SEPARATOR };
                let r = Rect { left: PAD, top: y, right: width - PAD, bottom: y + h };
                y += h;
                (row, r)
            })
            .collect();
        Self { rows, width, height: y + PAD }
    }

    pub fn rows(&self) -> &[(Row, Rect)] {
        &self.rows
    }

    pub fn rect(&self, i: usize) -> Rect {
        self.rows[i].1
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.rows.iter().position(|(row, r)| *row == Row::Item && r.contains(x, y))
    }

    pub fn step(&self, from: Option<usize>, down: bool) -> Option<usize> {
        let n = self.rows.len();
        let mut i = match from {
            Some(i) => i,
            None if down => n - 1,
            None => 0,
        };
        for _ in 0..n {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
            if self.rows[i].0 == Row::Item {
                return Some(i);
            }
        }
        None
    }

    pub fn first(&self) -> Option<usize> {
        self.step(None, true)
    }

    pub fn last(&self) -> Option<usize> {
        self.step(None, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tray() -> MenuLayout {
        MenuLayout::new(&[Row::Item, Row::Item, Row::Item, Row::Separator, Row::Item], 100.0)
    }

    #[test]
    fn rows_stack_inside_padding() {
        let l = tray();
        assert_eq!(l.width, MIN_WIDTH);
        assert_eq!(l.height, 2.0 * PAD + 4.0 * ROW + SEPARATOR);
        assert_eq!(l.rect(0).top, PAD);
        assert_eq!(l.rect(4).bottom, l.height - PAD);
        assert_eq!(l.rect(1).left, PAD);
        assert_eq!(l.rect(1).right, l.width - PAD);
        let wide = MenuLayout::new(&[Row::Item], 400.0);
        assert_eq!(wide.width, TEXT_LEFT + 400.0 + TEXT_RIGHT + 2.0 * PAD);
    }

    #[test]
    fn separator_and_padding_do_not_hit() {
        let l = tray();
        let mid = |i: usize| (l.rect(i).top + l.rect(i).bottom) * 0.5;
        assert_eq!(l.hit(50.0, mid(0)), Some(0));
        assert_eq!(l.hit(50.0, mid(4)), Some(4));
        assert_eq!(l.hit(50.0, mid(3)), None);
        assert_eq!(l.hit(50.0, 1.0), None);
        assert_eq!(l.hit(1.0, mid(0)), None);
    }

    #[test]
    fn keyboard_skips_separator_and_wraps() {
        let l = tray();
        assert_eq!(l.first(), Some(0));
        assert_eq!(l.last(), Some(4));
        assert_eq!(l.step(Some(2), true), Some(4));
        assert_eq!(l.step(Some(4), false), Some(2));
        assert_eq!(l.step(Some(4), true), Some(0));
        assert_eq!(l.step(Some(0), false), Some(4));
    }
}
