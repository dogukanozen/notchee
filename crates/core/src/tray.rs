//! Windows keeps each tray icon's "show on the taskbar" choice under the path of the exe that added it. A Store
//! update installs the island into a new folder named after the new version, so the shell takes it for a new app and
//! hides its icon again. The island takes the choice over from the version it replaced and drops that version's
//! entries, which point to a folder the update removed.

/// one entry of the shell's tray icon settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    /// the exe that added the icon; the shell may write a known folder's GUID in place of its first folders.
    pub path: String,
    /// `None` until the user, or the shell, decides whether the icon shows on the taskbar.
    pub promoted: Option<bool>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Carry {
    /// this exe's key and the choice it takes over, while it has none of its own.
    pub promote: Option<(String, bool)>,
    /// keys of the package's other versions.
    pub remove: Vec<String>,
}

/// an exe inside `WindowsApps\<name>_<version>_<arch>_<resource>_<publisher>\`.
struct Packaged<'a> {
    folder: &'a str,
    name: &'a str,
    version: [u16; 4],
    publisher: &'a str,
    file: &'a str,
}

impl<'a> Packaged<'a> {
    fn parse(path: &'a str) -> Option<Self> {
        let mut parts = path.rsplit(['\\', '/']);
        let (file, folder, parent) = (parts.next()?, parts.next()?, parts.next()?);
        if !parent.eq_ignore_ascii_case("WindowsApps") {
            return None;
        }
        let [name, version, _arch, _resource, publisher] = folder.split('_').collect::<Vec<_>>()[..] else {
            return None;
        };
        let mut numbers = version.split('.').map(|n| n.parse::<u16>().ok());
        let version = [numbers.next()??, numbers.next()??, numbers.next()??, numbers.next()??];
        Some(Self { folder, name, version, publisher, file })
    }

    fn same_app(&self, other: &Self) -> bool {
        self.name.eq_ignore_ascii_case(other.name)
            && self.publisher.eq_ignore_ascii_case(other.publisher)
            && self.file.eq_ignore_ascii_case(other.file)
    }
}

/// what to change for the exe at `own` among the shell's `entries`; nothing unless `own` runs from a package.
pub fn carry_over(own: &str, entries: &[Entry]) -> Carry {
    let Some(own) = Packaged::parse(own) else { return Carry::default() };
    let mut mine = None;
    let mut earlier = Vec::new();
    for entry in entries {
        let Some(app) = Packaged::parse(&entry.path).filter(|app| app.same_app(&own)) else { continue };
        if app.folder.eq_ignore_ascii_case(own.folder) {
            mine = Some(entry);
        } else {
            earlier.push((app.version, entry));
        }
    }
    // without its own entry the island can't take the choice over, so the earlier ones still hold it.
    let Some(mine) = mine else { return Carry::default() };
    let promote = match mine.promoted {
        Some(_) => None,
        None => earlier
            .iter()
            .filter_map(|(version, entry)| Some((*version, entry.promoted?)))
            .max_by_key(|(version, _)| *version)
            .map(|(_, shown)| (mine.key.clone(), shown)),
    };
    Carry { promote, remove: earlier.iter().map(|(_, entry)| entry.key.clone()).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = r"C:\Program Files\WindowsApps\DevDodo.Notchee_0.1.1.0_x64__zbt9f102hgcgp\notchee.exe";

    fn entry(key: &str, path: &str, promoted: Option<bool>) -> Entry {
        Entry { key: key.into(), path: path.into(), promoted }
    }

    fn store(key: &str, version: &str, promoted: Option<bool>) -> Entry {
        let path = format!(
            r"{{6D809377-6AF0-444B-8957-A3773F02200E}}\WindowsApps\DevDodo.Notchee_{version}_x64__zbt9f102hgcgp\notchee.exe"
        );
        entry(key, &path, promoted)
    }

    #[test]
    fn an_update_takes_the_choice_over_from_the_version_it_replaced_and_drops_it() {
        let entries = [store("old", "0.1.0.0", Some(true)), store("new", "0.1.1.0", None)];
        let carry = carry_over(OWN, &entries);
        assert_eq!(carry, Carry { promote: Some(("new".into(), true)), remove: vec!["old".into()] });
    }

    #[test]
    fn a_hidden_icon_stays_hidden() {
        let entries = [store("old", "0.1.0.0", Some(false)), store("new", "0.1.1.0", None)];
        assert_eq!(carry_over(OWN, &entries).promote, Some(("new".into(), false)));
    }

    #[test]
    fn a_choice_made_for_this_version_is_kept() {
        let entries = [store("old", "0.1.0.0", Some(true)), store("new", "0.1.1.0", Some(false))];
        assert_eq!(carry_over(OWN, &entries), Carry { promote: None, remove: vec!["old".into()] });
    }

    #[test]
    fn the_newest_earlier_choice_wins() {
        let entries = [
            store("a", "0.0.9.0", Some(false)),
            store("b", "0.1.0.0", Some(true)),
            store("c", "0.0.8.0", None),
            store("new", "0.1.1.0", None),
        ];
        let carry = carry_over(OWN, &entries);
        assert_eq!(carry.promote, Some(("new".into(), true)));
        assert_eq!(carry.remove, ["a", "b", "c"]);
    }

    #[test]
    fn earlier_versions_stay_until_the_shell_has_an_entry_for_this_one() {
        assert_eq!(carry_over(OWN, &[store("old", "0.1.0.0", Some(true))]), Carry::default());
    }

    #[test]
    fn other_apps_and_builds_outside_the_package_are_left_alone() {
        let entries = [
            entry("dev", r"C:\repo\notchee\target\release\notchee.exe", Some(true)),
            entry("github", r"C:\Users\x\AppData\Local\Programs\Notchee\notchee.exe", Some(true)),
            entry(
                "other",
                r"{6D809377-6AF0-444B-8957-A3773F02200E}\WindowsApps\Other.App_1.0.0.0_x64__zbt9f102hgcgp\notchee.exe",
                Some(true),
            ),
            entry(
                "settings",
                r"{6D809377-6AF0-444B-8957-A3773F02200E}\WindowsApps\DevDodo.Notchee_0.1.0.0_x64__zbt9f102hgcgp\notchee-settings.exe",
                Some(true),
            ),
            store("new", "0.1.1.0", None),
        ];
        assert_eq!(carry_over(OWN, &entries), Carry::default());
    }

    #[test]
    fn an_exe_outside_a_package_changes_nothing() {
        let entries = [store("old", "0.1.0.0", Some(true)), store("new", "0.1.1.0", None)];
        assert_eq!(carry_over(r"C:\repo\notchee\target\release\notchee.exe", &entries), Carry::default());
    }

    #[test]
    fn names_and_paths_compare_without_case() {
        let entries = [
            entry(
                "old",
                r"C:\PROGRAM FILES\WINDOWSAPPS\DEVDODO.NOTCHEE_0.1.0.0_X64__ZBT9F102HGCGP\NOTCHEE.EXE",
                Some(true),
            ),
            entry("new", &OWN.to_lowercase(), None),
        ];
        assert_eq!(carry_over(OWN, &entries).promote, Some(("new".into(), true)));
    }
}
