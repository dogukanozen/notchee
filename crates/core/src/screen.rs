//! which connected screen the island belongs on; Windows renumbers displays as they come and go, so a picked one
//! is remembered by its id.

use crate::settings::IslandSettings;

/// the model and connection in a monitor's device path, e.g. `DELD116#4&341e6355&0&UID4145`.
pub fn id(path: &str) -> Option<&str> {
    let (_, rest) = path.split_once("DISPLAY#")?;
    let id = rest.split_once("#{").map_or(rest, |(id, _)| id);
    (!id.is_empty()).then_some(id)
}

fn model(id: &str) -> &str {
    id.split('#').next().unwrap_or_default()
}

/// the number of the picked screen among the connected ones' numbers and ids, or `None` while it isn't connected;
/// a duplicated screen comes once per monitor. The same model on another port counts when only one screen has it.
pub fn chosen(island: &IslandSettings, connected: &[(u32, &str)]) -> Option<u32> {
    let want = island.monitor_id.as_str();
    if want.is_empty() {
        return connected.iter().map(|(number, _)| *number).find(|number| *number == island.monitor);
    }
    if let Some((number, _)) = connected.iter().find(|(_, id)| *id == want) {
        return Some(*number);
    }
    let mut same = connected.iter().filter(|(_, id)| !id.is_empty() && model(id) == model(want)).map(|(n, _)| *n);
    let first = same.next()?;
    same.all(|number| number == first).then_some(first)
}

/// a window position: the screen's handle, then left and top in pixels.
pub type Spot = (isize, i32, i32);

/// whether the window can stay as it is. Windows moves windows itself when screens change, so the spot last asked
/// for proves nothing without `at`, where the window really is; while our own move runs it is still on its way.
pub fn settled(asked: Option<Spot>, want: Spot, at: Option<(i32, i32)>, moving: bool) -> bool {
    asked == Some(want) && (moving || at.is_none_or(|at| at == (want.1, want.2)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: &str = "AUO0291#4&341e6355&0&UID8388688";
    const TOUCH: &str = "VSCD039#4&341e6355&0&UID24644";
    const DELL: &str = "DELD116#4&341e6355&0&UID4145";
    const DELL_ELSEWHERE: &str = "DELD116#4&341e6355&0&UID4150";

    fn picked(monitor: u32, id: &str) -> IslandSettings {
        IslandSettings { monitor, monitor_id: id.into(), ..Default::default() }
    }

    #[test]
    fn the_id_is_read_from_the_device_path() {
        let path = r"\\?\DISPLAY#DELD116#4&341e6355&0&UID4145#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(id(path), Some(DELL));
        assert_eq!(id(""), None);
        assert_eq!(id(r"\\?\DISPLAY#"), None);
    }

    #[test]
    fn a_renumbered_screen_is_still_found() {
        let s = picked(2, DELL);
        assert_eq!(chosen(&s, &[(1, LAPTOP), (2, DELL)]), Some(2));
        assert_eq!(chosen(&s, &[(1, LAPTOP), (2, TOUCH), (3, DELL)]), Some(3));
    }

    #[test]
    fn a_missing_screen_never_falls_back_to_its_old_number() {
        assert_eq!(chosen(&picked(2, DELL), &[(1, LAPTOP), (2, TOUCH)]), None);
        assert_eq!(chosen(&picked(2, DELL), &[(1, ""), (2, "")]), None);
    }

    #[test]
    fn another_port_counts_only_when_the_model_is_unique() {
        let s = picked(3, DELL);
        assert_eq!(chosen(&s, &[(1, LAPTOP), (2, DELL_ELSEWHERE)]), Some(2));
        assert_eq!(chosen(&s, &[(1, DELL_ELSEWHERE), (2, DELL)]), Some(2), "the exact one wins");
        assert_eq!(chosen(&s, &[(1, DELL_ELSEWHERE), (2, "DELD116#4&341e6355&0&UID9")]), None);
    }

    #[test]
    fn a_duplicated_screen_is_found_by_either_monitor() {
        let both = [(1, LAPTOP), (2, TOUCH), (2, DELL)];
        assert_eq!(chosen(&picked(3, DELL), &both), Some(2));
        assert_eq!(chosen(&picked(3, TOUCH), &both), Some(2));
        assert_eq!(chosen(&picked(3, DELL), &[(1, LAPTOP), (2, DELL_ELSEWHERE), (2, "DELD116#9")]), Some(2));
    }

    #[test]
    fn a_window_moved_from_outside_is_not_settled() {
        let want = (7, 2608, 14);
        assert!(settled(Some(want), want, Some((2608, 14)), false));
        assert!(!settled(Some(want), want, Some((2608, 0)), false), "pushed off the top edge");
        assert!(settled(Some(want), want, Some((2608, 0)), true), "our own move is under way");
        assert!(settled(Some(want), want, None, false), "an unreadable position is no reason to move");
        assert!(!settled(None, want, Some((2608, 14)), false), "never placed");
        assert!(!settled(Some((8, 2608, 14)), want, Some((2608, 14)), false), "another screen");
    }

    #[test]
    fn without_an_id_the_number_decides() {
        assert_eq!(chosen(&picked(2, ""), &[(1, LAPTOP), (2, TOUCH)]), Some(2));
        assert_eq!(chosen(&picked(3, ""), &[(1, LAPTOP), (2, TOUCH)]), None);
    }
}
