//! Windows keeps each tray icon's "show on the taskbar" choice under the path of the exe that added it. A Store
//! update installs the island into a new folder named after the new version, so the shell takes it for a new app and
//! hides its icon again. The island takes the choice over from the version it replaced and drops that version's
//! entries, which point to a folder the update removed.
//!
//! The package's own registry writes land in a private copy the shell never reads, so the island reads and changes
//! these entries through `reg.exe`, which runs outside the package; `parse_query` reads its listing.

/// one entry of the shell's tray icon settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// the full key, as `reg.exe` names it.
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

/// the key holding the shell's tray icon settings, as `reg.exe` prints it.
const ROOT: &str = r"HKEY_CURRENT_USER\Control Panel\NotifyIconSettings\";

/// one icon's key: a number right under [`ROOT`]. Anything else is never changed, let alone deleted.
fn icon_key(key: &str) -> bool {
    key.get(..ROOT.len()).is_some_and(|head| head.eq_ignore_ascii_case(ROOT))
        && key.len() > ROOT.len()
        && key[ROOT.len()..].bytes().all(|b| b.is_ascii_digit())
}

/// the entries in what `reg query <key> /s` prints; keys without an `ExecutablePath` are left out. The listing may
/// join several queries, one `/v <value>` each: a whole `/s` listing dumps every icon's snapshot and takes seconds.
pub fn parse_query(listing: &str) -> Vec<Entry> {
    let mut keys: Vec<(String, Option<String>, Option<bool>)> = Vec::new();
    let mut current = None;
    for line in listing.lines() {
        if line.starts_with("HKEY_") {
            let key = line.trim_end();
            current = icon_key(key).then(|| {
                keys.iter().position(|(k, ..)| k == key).unwrap_or_else(|| {
                    keys.push((key.to_owned(), None, None));
                    keys.len() - 1
                })
            });
            continue;
        }
        let Some((_, path, promoted)) = current.map(|i| &mut keys[i]) else { continue };
        let Some((name, rest)) = line.trim_start().split_once("    ") else { continue };
        let (kind, data) = rest.split_once("    ").unwrap_or((rest, ""));
        let kind = kind.trim_end();
        if name.eq_ignore_ascii_case("ExecutablePath") && matches!(kind, "REG_SZ" | "REG_EXPAND_SZ") {
            *path = Some(data.trim_end().to_owned());
        } else if name.eq_ignore_ascii_case("IsPromoted") && kind == "REG_DWORD" {
            *promoted = u32::from_str_radix(data.trim().trim_start_matches("0x"), 16).ok().map(|v| v != 0);
        }
    }
    keys.into_iter().filter_map(|(key, path, promoted)| Some(Entry { key, path: path?, promoted })).collect()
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

    /// `reg query "HKCU\Control Panel\NotifyIconSettings" /s` on Windows 11, shortened.
    const LISTING: &str = concat!(
        "\r\n",
        "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\4890650968354075473\r\n",
        "    UID    REG_DWORD    0x1\r\n",
        "    ExecutablePath    REG_SZ    {6D809377-6AF0-444B-8957-A3773F02200E}\\WindowsApps\\",
        "DevDodo.Notchee_0.1.1.0_x64__zbt9f102hgcgp\\notchee.exe\r\n",
        "    InitialTooltip    REG_SZ    Notchee\r\n",
        "    IconSnapshot    REG_BINARY    89504E470D0A\r\n",
        "    IsPromoted    REG_DWORD    0x1\r\n",
        "\r\n",
        "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\10381655235234897232\r\n",
        "    ExecutablePath    REG_SZ    C:\\Program Files\\Some App\\app.exe\r\n",
        "    InitialTooltip    REG_SZ    \r\n",
        "\r\n",
        "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\77\r\n",
        "    IsPromoted    REG_DWORD    0x0\r\n",
        "\r\n",
        "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\12\r\n",
        "    ExecutablePath    REG_SZ    C:\\x.exe\r\n",
        "    IsPromoted    REG_DWORD    0x0\r\n",
    );

    #[test]
    fn the_reg_listing_reads_into_entries() {
        let key = |id: &str| format!(r"HKEY_CURRENT_USER\Control Panel\NotifyIconSettings\{id}");
        assert_eq!(
            parse_query(LISTING),
            [
                store(&key("4890650968354075473"), "0.1.1.0", Some(true)),
                entry(&key("10381655235234897232"), r"C:\Program Files\Some App\app.exe", None),
                entry(&key("12"), r"C:\x.exe", Some(false)),
            ]
        );
    }

    #[test]
    fn one_query_per_value_reads_the_same() {
        let paths = concat!(
            "\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\1\r\n",
            "    ExecutablePath    REG_SZ    C:\\a.exe\r\n",
            "\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\2\r\n",
            "    ExecutablePath    REG_SZ    C:\\b.exe\r\n",
            "\r\n",
            "End of search: 2 match(es) found.\r\n",
        );
        let promoted = concat!(
            "\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\2\r\n",
            "    IsPromoted    REG_DWORD    0x1\r\n",
            "\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\3\r\n",
            "    IsPromoted    REG_DWORD    0x0\r\n",
            "\r\n",
            "End of search: 2 match(es) found.\r\n",
        );
        let key = |id: &str| format!(r"HKEY_CURRENT_USER\Control Panel\NotifyIconSettings\{id}");
        assert_eq!(
            parse_query(&format!("{paths}{promoted}")),
            [entry(&key("1"), r"C:\a.exe", None), entry(&key("2"), r"C:\b.exe", Some(true))]
        );
    }

    #[test]
    fn only_numbered_keys_right_under_the_settings_are_read() {
        let listing = concat!(
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\r\n",
            "    ExecutablePath    REG_SZ    C:\\root.exe\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\5\\Deeper\r\n",
            "    ExecutablePath    REG_SZ    C:\\deeper.exe\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\Named\r\n",
            "    ExecutablePath    REG_SZ    C:\\named.exe\r\n",
            "HKEY_CURRENT_USER\\Software\\6\r\n",
            "    ExecutablePath    REG_SZ    C:\\elsewhere.exe\r\n",
            "HKEY_CURRENT_USER\\Control Panel\\NotifyIconSettings\\7\r\n",
            "    executablepath    REG_SZ    C:\\seven.exe\r\n",
            "    ISPROMOTED    REG_DWORD    0x1\r\n",
        );
        assert_eq!(
            parse_query(listing),
            [entry(r"HKEY_CURRENT_USER\Control Panel\NotifyIconSettings\7", r"C:\seven.exe", Some(true))]
        );
    }

    #[test]
    fn a_failed_query_has_no_entries() {
        assert_eq!(parse_query(""), []);
        assert_eq!(parse_query("ERROR: The system was unable to find the specified registry key or value.\r\n"), []);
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
