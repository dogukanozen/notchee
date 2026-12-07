use crate::spring::SpringParams;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonState {
    Rest,
    Hover,
    Pressed,
}

impl ButtonState {
    pub fn icon_scale(self) -> f32 {
        match self {
            ButtonState::Rest => 1.0,
            ButtonState::Hover => 1.22,
            ButtonState::Pressed => 0.84,
        }
    }

    pub fn icon_spring(self) -> SpringParams {
        match self {
            ButtonState::Rest => SpringParams::new(0.30, 0.85),
            ButtonState::Hover => SpringParams::new(0.30, 0.55),
            ButtonState::Pressed => SpringParams::new(0.10, 1.0),
        }
    }

    pub fn backdrop(self) -> f32 {
        match self {
            ButtonState::Rest => 0.0,
            ButtonState::Hover => 1.0,
            ButtonState::Pressed => 2.0,
        }
    }
}

pub const BACKDROP_SPRING: SpringParams = SpringParams::new(0.12, 1.0);

#[derive(Clone, Copy, Debug, Default)]
pub struct ButtonPointer {
    hover: Option<usize>,
    pressed: Option<usize>,
}

impl ButtonPointer {
    pub fn state(&self, i: usize) -> ButtonState {
        match (self.hover == Some(i), self.pressed == Some(i)) {
            (true, true) => ButtonState::Pressed,
            (true, false) if self.pressed.is_none() => ButtonState::Hover,
            _ => ButtonState::Rest,
        }
    }

    pub fn hover(&mut self, i: Option<usize>) {
        self.hover = i;
    }

    pub fn press(&mut self) {
        self.pressed = self.hover;
    }

    pub fn release(&mut self) -> Option<usize> {
        self.pressed.take().filter(|&i| self.hover == Some(i))
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_then_click_triggers() {
        let mut p = ButtonPointer::default();
        p.hover(Some(2));
        assert_eq!(p.state(2), ButtonState::Hover);
        assert_eq!(p.state(1), ButtonState::Rest);
        p.press();
        assert_eq!(p.state(2), ButtonState::Pressed);
        assert_eq!(p.release(), Some(2));
        assert_eq!(p.state(2), ButtonState::Hover);
    }

    #[test]
    fn sliding_off_cancels_and_back_resumes() {
        let mut p = ButtonPointer::default();
        p.hover(Some(0));
        p.press();
        p.hover(Some(1));
        assert_eq!(p.state(0), ButtonState::Rest);
        assert_eq!(p.state(1), ButtonState::Rest, "while pressed, other items don't react");
        p.hover(Some(0));
        assert_eq!(p.state(0), ButtonState::Pressed);
        p.hover(None);
        assert_eq!(p.release(), None);
    }

    #[test]
    fn press_on_empty_space_does_nothing() {
        let mut p = ButtonPointer::default();
        p.press();
        p.hover(Some(3));
        assert_eq!(p.state(3), ButtonState::Hover);
        assert_eq!(p.release(), None);
    }
}
