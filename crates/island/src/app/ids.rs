//! window message and timer numbers derived from a name, so each module picks its own without a shared list;
//! the router reports two names that land on one number.

use notchee_win::window::LAST_APP_MESSAGE;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

const fn fnv(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0x811c_9dc5;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
}

/// a private window message for `name`, e.g. `message("media")`.
pub const fn message(name: &str) -> u32 {
    WM_APP + 1 + fnv(name) % (LAST_APP_MESSAGE - WM_APP)
}

/// a `SetTimer` id for `name`, e.g. `timer("scene.hover")`; never zero.
pub const fn timer(name: &str) -> usize {
    1 + (fnv(name) & 0x7fff_ffff) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_stay_in_the_private_range() {
        for name in ["", "a", "media", "scene.region", "a much longer name than any module uses"] {
            let m = message(name);
            assert!(m > WM_APP && m <= LAST_APP_MESSAGE, "{name}: {m:#x}");
            assert!(timer(name) > 0);
        }
        assert_ne!(message("media"), message("audio.volume"));
    }

    #[test]
    fn no_two_names_in_the_source_share_a_number() {
        let mut seen = std::collections::HashMap::new();
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (kind, call) in [("message", "ids::message(\""), ("timer", "ids::timer(\"")] {
                    for rest in text.split(call).skip(1) {
                        let name = rest[..rest.find('"').unwrap()].to_owned();
                        let n = if kind == "message" { message(&name) as usize } else { timer(&name) };
                        if let Some(other) = seen.insert((kind, n), name.clone()) {
                            assert_eq!(other, name, "{kind} {n:#x} is shared");
                        }
                    }
                }
            }
        }
        assert!(seen.len() > 20, "the source scan found only {} names", seen.len());
    }
}
