//! a launch that dies before it settles leaves its marker behind; the next one starts without the parts that change
//! other programs, so a crash loop can't keep Windows' own flyout hidden.

use std::time::Duration;

/// a launch that runs this long counts as healthy and removes its marker.
pub const SETTLE: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Launch {
    #[default]
    Normal,
    /// `failed` launches in a row died before they settled.
    Recovery { failed: u32 },
}

impl Launch {
    /// the launch the previous marker calls for, and the marker this launch leaves until it settles.
    pub fn begin(marker: Option<&str>) -> (Self, String) {
        match marker {
            None => (Self::Normal, "0".into()),
            Some(text) => {
                let failed = text.trim().parse::<u32>().unwrap_or(0).saturating_add(1);
                (Self::Recovery { failed }, failed.to_string())
            }
        }
    }

    pub fn recovery(self) -> bool {
        matches!(self, Self::Recovery { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settled_launch_leaves_nothing_and_the_next_one_starts_normally() {
        assert_eq!(Launch::begin(None), (Launch::Normal, "0".into()));
        assert!(!Launch::Normal.recovery());
    }

    #[test]
    fn launches_that_died_in_a_row_are_counted() {
        let (first, marker) = Launch::begin(Some("0"));
        assert_eq!(first, Launch::Recovery { failed: 1 });
        assert!(first.recovery());
        assert_eq!(Launch::begin(Some(&marker)).0, Launch::Recovery { failed: 2 });
        assert_eq!(Launch::begin(Some("3\r\n")), (Launch::Recovery { failed: 4 }, "4".into()));
    }

    #[test]
    fn a_damaged_marker_still_means_the_last_launch_died() {
        assert_eq!(Launch::begin(Some("")).0, Launch::Recovery { failed: 1 });
        assert_eq!(Launch::begin(Some("x")).0, Launch::Recovery { failed: 1 });
        assert_eq!(Launch::begin(Some(&u32::MAX.to_string())).0, Launch::Recovery { failed: u32::MAX });
    }
}
