use notchee_core::i18n;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::core::PWSTR;

/// the Windows display languages in order of preference, e.g. `["tr-TR", "en-US"]`.
pub fn preferred() -> Vec<String> {
    let (mut count, mut len) = (0u32, 0u32);
    // SAFETY: buf is sized from the length the first call reports.
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err()
        {
            return Vec::new();
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// the catalog tag for the `[appearance] language` setting.
pub fn resolve(choice: &str) -> &'static str {
    i18n::negotiate(choice, &preferred())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_reports_its_display_languages() {
        let langs = preferred();
        assert!(!langs.is_empty());
        assert!(langs.iter().all(|l| !l.is_empty() && !l.contains('\0')), "{langs:?}");
    }
}
