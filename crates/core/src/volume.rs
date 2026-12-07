#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

impl Volume {
    /// muted and 0% look the same but are distinct system states; reaching 0 doesn't mute.
    pub fn is_silent(&self) -> bool {
        self.muted || self.percent() == 0
    }

    pub fn shown_level(&self) -> f32 {
        if self.is_silent() { 0.0 } else { self.level.clamp(0.0, 1.0) }
    }

    pub fn percent(&self) -> u32 {
        (self.level.clamp(0.0, 1.0) * 100.0).round() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_zero_counts_as_silent() {
        let v = Volume { level: 0.004, muted: false };
        assert!(v.is_silent());
        assert_eq!(v.shown_level(), 0.0);
        assert!(!Volume { level: 0.01, muted: false }.is_silent());
    }

    #[test]
    fn muted_shows_empty() {
        let v = Volume { level: 0.62, muted: true };
        assert_eq!(v.shown_level(), 0.0);
        assert_eq!(v.percent(), 62);
    }
}
