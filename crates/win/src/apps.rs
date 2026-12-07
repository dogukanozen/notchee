//! icons are resolved separately via `icon::app_icon`; fetching them here is ten times slower.

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

pub struct App {
    pub id: String,
    pub name: String,
}

/// call on a COM-initialized thread.
pub fn list() -> Vec<App> {
    let mut out = Vec::new();
    // SAFETY: callers run this on a com-initialized thread, as the doc comment requires.
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(items) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut next = [None];
            // S_FALSE at the end counts as success and leaves the item empty.
            if items.Next(&mut next, None).is_err() {
                break;
            }
            let Some(item) = next[0].take() else { break };
            if let (Some(id), Some(name)) = (text(&item, SIGDN_PARENTRELATIVEPARSING), text(&item, SIGDN_NORMALDISPLAY))
            {
                out.push(App { id, name });
            }
        }
    }
    out.sort_by_cached_key(|a| a.name.to_lowercase());
    out
}

fn text(item: &IShellItem, kind: SIGDN) -> Option<String> {
    // SAFETY: the name pointer comes from GetDisplayName and is freed once after copying.
    unsafe {
        let p = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.filter(|s| !s.is_empty())
    }
}
