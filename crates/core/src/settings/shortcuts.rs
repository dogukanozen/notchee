//! the `[shortcuts]` table of the settings file.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ShortcutSettings {
    pub apps: Vec<String>,
}

/// this table in the default settings file, with the comments users read.
pub(super) const DEFAULT: &str = "\
[shortcuts]
# Apps opened from the menu, left to right (up to 3). The id is the AppID column of PowerShell's
# `Get-StartApps`; write paths in single quotes ('C:\\...'). Example:
# apps = [\"Microsoft.WindowsTerminal_8wekyb3d8bbwe!App\", \"Chrome\"]
apps = []

";

#[cfg(test)]
mod tests {

    use crate::settings::parse;

    #[test]
    fn shortcuts_keep_order() {
        let s = parse(
            r#"[shortcuts]
apps = ["Chrome", 'C:\Apps\x.exe']"#,
        )
        .unwrap();
        assert_eq!(s.shortcuts.apps, ["Chrome", r"C:\Apps\x.exe"]);
    }
}
