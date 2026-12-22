use notchee_core::i18n;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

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

/// a day without its year in the language of `tag`, e.g. `27 Dec`.
pub fn short_date(tag: &str, day: &SYSTEMTIME) -> Option<String> {
    let mut buf = [0u16; 32];
    // SAFETY: the tag, the day and the buffer outlive the call, which writes no more than the buffer holds.
    let len = unsafe {
        GetDateFormatEx(
            &HSTRING::from(tag),
            ENUM_DATE_FORMATS_FLAGS(0),
            Some(day),
            w!("d MMM"),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    // the length counts the closing nul; 0 is a failure.
    let len = usize::try_from(len).ok()?.checked_sub(1)?;
    Some(String::from_utf16_lossy(&buf[..len]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_read_in_the_language_asked_for() {
        let day = SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 27, ..Default::default() };
        assert_eq!(short_date("en", &day).as_deref(), Some("27 Dec"));
        assert_eq!(short_date("tr", &day).as_deref(), Some("27 Ara"));
        assert_eq!(short_date("en", &SYSTEMTIME::default()), None, "not a day");
    }

    #[test]
    fn windows_reports_its_display_languages() {
        let langs = preferred();
        assert!(!langs.is_empty());
        assert!(langs.iter().all(|l| !l.is_empty() && !l.contains('\0')), "{langs:?}");
    }
}
