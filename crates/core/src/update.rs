//! whether GitHub has a newer build than this one. Only builds without a package ask; the Store updates its own.
//! Stable compares `vX.Y.Z` tags with this build's version. Nightly compares `nightly-YYYYMMDD-HHMM` tags with the
//! time this build was made, which sorts as text, so a Stable build can follow Nightly too.

use std::time::{Duration, Instant};

use serde::Deserialize;

/// at most one check a day, made on launch and on waking.
pub const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

pub const NIGHTLY_PREFIX: &str = "nightly-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// the release page; the island opens it, it never downloads anything itself.
    pub url: String,
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

impl From<Entry> for Release {
    fn from(e: Entry) -> Self {
        Self { tag: e.tag_name, url: e.html_url }
    }
}

pub fn due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|at| now.saturating_duration_since(at) >= EVERY)
}

/// `latest` is the body of `releases/latest`; it counts when its tag is above `version` (`Cargo.toml`'s).
pub fn newer_stable(version: &str, latest: &str) -> Option<Release> {
    let entry: Entry = serde_json::from_str(latest).ok()?;
    if entry.draft || entry.prerelease {
        return None;
    }
    let theirs = numbers(entry.tag_name.strip_prefix('v')?)?;
    (theirs > numbers(version)?).then(|| entry.into())
}

/// `list` is the body of `releases`; the newest Nightly made after `built` (`YYYYMMDD-HHMM`, when this build was).
pub fn newer_nightly(built: &str, list: &str) -> Option<Release> {
    if !is_stamp(built) {
        return None;
    }
    let entries: Vec<Entry> = serde_json::from_str(list).ok()?;
    entries
        .into_iter()
        .filter(|e| !e.draft && is_nightly(&e.tag_name) && &e.tag_name[NIGHTLY_PREFIX.len()..] > built)
        .max_by(|a, b| a.tag_name.cmp(&b.tag_name))
        .map(Release::from)
}

/// `nightly-` then a stamp.
pub fn is_nightly(tag: &str) -> bool {
    tag.strip_prefix(NIGHTLY_PREFIX).is_some_and(is_stamp)
}

/// `YYYYMMDD-HHMM`; any other shape could sort wrongly as text.
pub fn is_stamp(stamp: &str) -> bool {
    let bytes = stamp.as_bytes();
    bytes.len() == 13 && bytes.iter().enumerate().all(|(i, b)| if i == 8 { *b == b'-' } else { b.is_ascii_digit() })
}

/// what the card and the menu show: `0.2.0` for a stable tag, the date for a Nightly one.
pub fn label(tag: &str) -> String {
    if is_nightly(tag) {
        let d = &tag[NIGHTLY_PREFIX.len()..];
        return format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]);
    }
    tag.strip_prefix('v').unwrap_or(tag).to_owned()
}

/// `X.Y.Z`, ignoring a `-pre` or `+build` part.
fn numbers(version: &str) -> Option<(u64, u64, u64)> {
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latest(tag: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","html_url":"https://github.com/o/r/releases/tag/{tag}","draft":false,"prerelease":false}}"#
        )
    }

    #[test]
    fn a_higher_stable_tag_is_offered() {
        let found = newer_stable("0.1.0", &latest("v0.2.0")).unwrap();
        assert_eq!(found.tag, "v0.2.0");
        assert!(found.url.ends_with("/v0.2.0"));
        assert!(newer_stable("0.1.9", &latest("v0.1.10")).is_some(), "numbers compare as numbers, not text");
        assert!(newer_stable("1.0.0", &latest("v2.0.0")).is_some());
    }

    #[test]
    fn the_same_or_an_older_stable_tag_is_not() {
        assert_eq!(newer_stable("0.2.0", &latest("v0.2.0")), None);
        assert_eq!(newer_stable("0.3.0", &latest("v0.2.9")), None);
    }

    #[test]
    fn odd_answers_offer_nothing() {
        assert_eq!(newer_stable("0.1.0", "not json"), None);
        assert_eq!(newer_stable("0.1.0", r#"{"message":"Not Found"}"#), None);
        assert_eq!(newer_stable("0.1.0", &latest("nightly-20261208-0300")), None);
        assert_eq!(newer_stable("0.1.0", &latest("v1.2")), None);
        assert_eq!(newer_stable("0.1.0", &latest("v1.2.3.4")), None);
        let pre = latest("v9.0.0").replace(r#""prerelease":false"#, r#""prerelease":true"#);
        assert_eq!(newer_stable("0.1.0", &pre), None);
    }

    #[test]
    fn a_pre_release_suffix_compares_by_its_numbers() {
        assert_eq!(numbers("0.2.0-nightly.1"), Some((0, 2, 0)));
        assert_eq!(numbers("1.2.3+abc"), Some((1, 2, 3)));
    }

    #[test]
    fn the_newest_nightly_above_this_one_is_offered() {
        let list = r#"[
            {"tag_name":"nightly-20261207-0300","html_url":"u7","prerelease":true},
            {"tag_name":"nightly-20261209-0300","html_url":"u9","prerelease":true},
            {"tag_name":"nightly-20261210-0300","html_url":"u10","prerelease":true,"draft":true},
            {"tag_name":"v9.0.0","html_url":"stable","prerelease":false},
            {"tag_name":"nightly-20261208-1200","html_url":"u8","prerelease":true}
        ]"#;
        let found = newer_nightly("20261208-0300", list).unwrap();
        assert_eq!((found.tag.as_str(), found.url.as_str()), ("nightly-20261209-0300", "u9"));
        assert_eq!(newer_nightly("20261209-0300", list), None);
        assert_eq!(newer_nightly("20261208-2359", list).unwrap().tag, "nightly-20261209-0300", "any build time works");
    }

    #[test]
    fn a_build_without_its_time_never_asks_for_nightly() {
        let list = r#"[{"tag_name":"nightly-20261209-0300","html_url":"u","prerelease":true}]"#;
        assert_eq!(newer_nightly("", list), None);
        assert_eq!(newer_nightly("nightly-20261208-0300", list), None);
        assert_eq!(newer_nightly("v0.1.0", list), None);
    }

    #[test]
    fn nightly_tags_have_one_shape() {
        assert!(is_nightly("nightly-20261208-0300"));
        assert!(!is_nightly("nightly-2026128-0300"));
        assert!(!is_nightly("nightly-20261208_0300"));
        assert!(!is_nightly("nightly-20261208-0300x"));
        assert!(!is_nightly("v0.1.0-nightly.20261208"));
    }

    #[test]
    fn labels_are_short() {
        assert_eq!(label("v0.2.0"), "0.2.0");
        assert_eq!(label("nightly-20261209-0300"), "2026-12-09");
    }

    #[test]
    fn a_check_waits_a_day_after_the_last() {
        let now = Instant::now();
        assert!(due(None, now));
        assert!(!due(Some(now), now + Duration::from_secs(60)));
        assert!(due(Some(now), now + EVERY));
    }
}
