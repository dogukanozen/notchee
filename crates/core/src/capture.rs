//! which apps are using the microphone and camera, by exe path.

use crate::notice::Notice;

/// apps holding each device, by exe path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    pub mic: Vec<String>,
    pub camera: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Off,
    Mic,
    Camera,
    Both,
}

impl Capture {
    pub fn dot(&self) -> Dot {
        match (!self.mic.is_empty(), !self.camera.is_empty()) {
            (true, true) => Dot::Both,
            (false, true) => Dot::Camera,
            (true, false) => Dot::Mic,
            (false, false) => Dot::Off,
        }
    }

    /// the card for an app that started since `before`; a camera start hides the same app's microphone start.
    /// `name` turns an exe path into what the card shows.
    pub fn started(&self, before: &Capture, name: impl Fn(&str) -> String) -> Option<Notice> {
        let new = |now: &[String], then: &[String]| now.iter().find(|a| !then.contains(a)).cloned();
        if let Some(app) = new(&self.camera, &before.camera) {
            return Some(Notice::Capture { camera: true, app: name(&app) });
        }
        new(&self.mic, &before.mic)
            .filter(|a| !self.camera.contains(a))
            .map(|app| Notice::Capture { camera: false, app: name(&app) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(mic: &[&str], camera: &[&str]) -> Capture {
        Capture {
            mic: mic.iter().map(|s| s.to_string()).collect(),
            camera: camera.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn each_device_has_its_own_dot() {
        assert_eq!(capture(&[], &[]).dot(), Dot::Off);
        assert_eq!(capture(&["a"], &[]).dot(), Dot::Mic);
        assert_eq!(capture(&[], &["b"]).dot(), Dot::Camera);
        assert_eq!(capture(&["a"], &["b"]).dot(), Dot::Both);
    }

    fn file(path: &str) -> String {
        path.rsplit('\\').next().unwrap_or(path).to_string()
    }

    #[test]
    fn only_a_new_app_brings_a_card_and_the_camera_wins() {
        let teams = r"C:\Program Files\WindowsApps\MSTeams_8wekyb3d8bbwe\ms-teams.exe";
        let none = capture(&[], &[]);
        assert_eq!(
            capture(&[teams], &[]).started(&none, file),
            Some(Notice::Capture { camera: false, app: "ms-teams.exe".into() })
        );
        assert_eq!(
            capture(&[teams], &[teams]).started(&none, file),
            Some(Notice::Capture { camera: true, app: "ms-teams.exe".into() })
        );
        assert_eq!(
            capture(&[teams], &[teams]).started(&capture(&[], &[teams]), file),
            None,
            "the microphone of an app already filming adds nothing"
        );
        assert_eq!(capture(&[teams], &[]).started(&capture(&[teams], &[]), file), None);
        assert_eq!(capture(&[], &[]).started(&capture(&[teams], &[]), file), None, "stopping brings no card");
    }
}
