//! whether GitHub has a newer build than this one. Only builds without a package ask; the Store updates its own.
//! Stable compares `vX.Y.Z` tags with this build's version. Nightly compares `nightly-YYYYMMDD-HHMM` tags with the
//! time this build was made, which sorts as text, so a Stable build can follow Nightly too.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::channel::Channel;

/// the least time between checks, which are made on launch, waking and unlocking.
pub const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

pub const NIGHTLY_PREFIX: &str = "nightly-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installer {
    pub name: String,
    pub url: String,
    pub checksums_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// the release page; opened as a fallback when an installer isn't staged.
    pub url: String,
    pub installer: Option<Installer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Staged {
    pub tag: String,
    pub channel: Channel,
    pub url: String,
    pub installer: String,
    pub sha256: String,
}

impl Staged {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// true when applying this staged installer switches to the other release channel.
    pub fn switches_channel(&self) -> bool {
        self.channel != Channel::current()
    }

    /// whether it may be installed without asking; switching channels stays the user's click, and `tried`, the tag of
    /// the last unattended install, keeps one that fails from being repeated on every launch.
    pub fn unattended(&self, tried: Option<&str>) -> bool {
        !self.switches_channel() && tried != Some(self.tag.as_str())
    }
}

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

impl Entry {
    fn into_release(self, target_arch: &str) -> Release {
        let installer = installer_for(&self.tag_name, target_arch, &self.assets);
        Release { tag: self.tag_name, url: self.html_url, installer }
    }
}

pub fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" }
}

pub fn parse_https_url(url: &str) -> Option<(&str, u16, &str)> {
    let rest = url.strip_prefix("https://")?;
    if rest.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return None;
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.contains(['@', '?', '#']) {
        return None;
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok().filter(|p| *p > 0)?),
        None => (authority, 443),
    };
    (!host.is_empty()).then_some((host, port, path))
}

pub fn is_trusted_download_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == "github.com"
        || host == "api.github.com"
        || (host.ends_with(".githubusercontent.com") && host.len() > ".githubusercontent.com".len())
}

fn installer_for(tag: &str, target_arch: &str, assets: &[Asset]) -> Option<Installer> {
    if !is_safe_name(tag) {
        return None;
    }
    let want = format!("notchee-{tag}-windows-{target_arch}-setup.exe");
    let setup = assets.iter().find(|a| a.name == want)?;
    let sums = assets.iter().find(|a| a.name == "SHA256SUMS")?;
    let trusted = |url: &str| parse_https_url(url).is_some_and(|(host, _, _)| is_trusted_download_host(host));
    (trusted(&setup.browser_download_url) && trusted(&sums.browser_download_url)).then(|| Installer {
        name: setup.name.clone(),
        url: setup.browser_download_url.clone(),
        checksums_url: sums.browser_download_url.clone(),
    })
}

pub fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':', '\0']) && name != "." && name != ".."
}

pub fn checksum_for(sums: &str, filename: &str) -> Option<[u8; 32]> {
    for raw in sums.lines() {
        let line = raw.trim();
        let Some((hex, rest)) = line.split_once([' ', '\t']) else {
            continue;
        };
        let rest = rest.trim_start();
        let name = rest.strip_prefix('*').unwrap_or(rest);
        let name = name.strip_prefix("./").unwrap_or(name);
        if name == filename {
            return hex_decode(hex);
        }
    }
    None
}

pub fn hex_encode(bytes: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xF) as usize] as char);
    }
    out
}

pub fn hex_decode(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    let (pairs, _) = bytes.as_chunks::<2>();
    for (dst, pair) in out.iter_mut().zip(pairs) {
        *dst = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(out)
}

pub fn is_newer(
    current_channel: Channel,
    current_version: &str,
    current_built: Option<&str>,
    target_channel: Channel,
    tag: &str,
) -> bool {
    match target_channel {
        Channel::Stable => match (tag.strip_prefix('v').and_then(numbers), numbers(current_version)) {
            (Some(theirs), Some(ours)) => current_channel != Channel::Stable || theirs > ours,
            _ => false,
        },
        Channel::Nightly => {
            is_nightly(tag)
                && current_built.is_some_and(|b| {
                    is_stamp(b) && (current_channel != Channel::Nightly || &tag[NIGHTLY_PREFIX.len()..] > b)
                })
        }
    }
}

pub fn due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|at| now.saturating_duration_since(at) >= EVERY)
}

/// `latest` is the body of `releases/latest`; on Stable it counts when its tag is above `version` (`Cargo.toml`'s),
/// and on Nightly any valid stable release counts as a switch back.
pub fn newer_stable(current_channel: Channel, version: &str, latest: &str) -> Option<Release> {
    let entry: Entry = serde_json::from_str(latest).ok()?;
    if entry.draft || entry.prerelease {
        return None;
    }
    is_newer(current_channel, version, None, Channel::Stable, &entry.tag_name).then(|| entry.into_release(arch()))
}

/// `list` is the body of `releases`; the newest Nightly made after `built` (`YYYYMMDD-HHMM`, when this build was), or
/// the newest Nightly overall when switching from Stable.
pub fn newer_nightly(current_channel: Channel, built: &str, list: &str) -> Option<Release> {
    if !is_stamp(built) {
        return None;
    }
    let entries: Vec<Entry> = serde_json::from_str(list).ok()?;
    entries
        .into_iter()
        .filter(|e| !e.draft && is_newer(current_channel, "", Some(built), Channel::Nightly, &e.tag_name))
        .max_by(|a, b| a.tag_name.cmp(&b.tag_name))
        .map(|e| e.into_release(arch()))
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
        let found = newer_stable(Channel::Stable, "0.1.0", &latest("v0.2.0")).unwrap();
        assert_eq!(found.tag, "v0.2.0");
        assert!(found.url.ends_with("/v0.2.0"));
        assert!(
            newer_stable(Channel::Stable, "0.1.9", &latest("v0.1.10")).is_some(),
            "numbers compare as numbers, not text"
        );
        assert!(newer_stable(Channel::Stable, "1.0.0", &latest("v2.0.0")).is_some());
    }

    #[test]
    fn the_same_or_an_older_stable_tag_is_not() {
        assert_eq!(newer_stable(Channel::Stable, "0.2.0", &latest("v0.2.0")), None);
        assert_eq!(newer_stable(Channel::Stable, "0.3.0", &latest("v0.2.9")), None);
    }

    #[test]
    fn odd_answers_offer_nothing() {
        assert_eq!(newer_stable(Channel::Stable, "0.1.0", "not json"), None);
        assert_eq!(newer_stable(Channel::Stable, "0.1.0", r#"{"message":"Not Found"}"#), None);
        assert_eq!(newer_stable(Channel::Stable, "0.1.0", &latest("nightly-20261208-0300")), None);
        assert_eq!(newer_stable(Channel::Stable, "0.1.0", &latest("v1.2")), None);
        assert_eq!(newer_stable(Channel::Stable, "0.1.0", &latest("v1.2.3.4")), None);
        let pre = latest("v9.0.0").replace(r#""prerelease":false"#, r#""prerelease":true"#);
        assert_eq!(newer_stable(Channel::Stable, "0.1.0", &pre), None);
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
        let found = newer_nightly(Channel::Nightly, "20261208-0300", list).unwrap();
        assert_eq!((found.tag.as_str(), found.url.as_str()), ("nightly-20261209-0300", "u9"));
        assert_eq!(newer_nightly(Channel::Nightly, "20261209-0300", list), None);
        assert_eq!(
            newer_nightly(Channel::Nightly, "20261208-2359", list).unwrap().tag,
            "nightly-20261209-0300",
            "any build time works"
        );
    }

    #[test]
    fn a_build_without_its_time_never_asks_for_nightly() {
        let list = r#"[{"tag_name":"nightly-20261209-0300","html_url":"u","prerelease":true}]"#;
        assert_eq!(newer_nightly(Channel::Nightly, "", list), None);
        assert_eq!(newer_nightly(Channel::Stable, "", list), None);
        assert_eq!(newer_nightly(Channel::Nightly, "nightly-20261208-0300", list), None);
        assert_eq!(newer_nightly(Channel::Nightly, "v0.1.0", list), None);
    }

    #[test]
    fn switching_channels_allows_downgrades_and_older_build_stamps() {
        assert_eq!(newer_stable(Channel::Nightly, "0.1.2", &latest("v0.1.1")).unwrap().tag, "v0.1.1");
        let list = r#"[{"tag_name":"nightly-20261209-0300","html_url":"u9","prerelease":true}]"#;
        assert_eq!(newer_nightly(Channel::Stable, "20261211-1700", list).unwrap().tag, "nightly-20261209-0300");
    }

    #[test]
    fn an_unattended_install_stays_on_the_channel_and_runs_once_per_release() {
        let other = if Channel::current() == Channel::Stable { Channel::Nightly } else { Channel::Stable };
        let staged = |channel| Staged {
            tag: "v0.2.0".into(),
            channel,
            url: String::new(),
            installer: String::new(),
            sha256: String::new(),
        };
        assert!(staged(Channel::current()).unattended(None));
        assert!(staged(Channel::current()).unattended(Some("v0.1.9")));
        assert!(!staged(Channel::current()).unattended(Some("v0.2.0")));
        assert!(!staged(other).unattended(None));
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
    fn a_check_waits_six_hours_after_the_last() {
        let now = Instant::now();
        assert!(due(None, now));
        assert!(!due(Some(now), now + Duration::from_secs(60)));
        assert!(!due(Some(now), now + Duration::from_secs(6 * 60 * 60 - 1)));
        assert!(due(Some(now), now + Duration::from_secs(6 * 60 * 60)));
    }

    #[test]
    fn picks_matching_installer_and_checksums_from_trusted_hosts() {
        let assets = vec![
            Asset {
                name: "notchee-v0.2.0-windows-x64-setup.exe".into(),
                browser_download_url: "https://github.com/dogukanozen/notchee/releases/download/v0.2.0/notchee-v0.2.0-windows-x64-setup.exe".into(),
            },
            Asset {
                name: "notchee-v0.2.0-windows-arm64-setup.exe".into(),
                browser_download_url: "https://objects.githubusercontent.com/notchee-v0.2.0-windows-arm64-setup.exe".into(),
            },
            Asset {
                name: "SHA256SUMS".into(),
                browser_download_url: "https://github.com/dogukanozen/notchee/releases/download/v0.2.0/SHA256SUMS".into(),
            },
        ];
        assert_eq!(installer_for("v0.2.0", "x64", &assets).unwrap().name, "notchee-v0.2.0-windows-x64-setup.exe");
        assert_eq!(installer_for("v0.2.0", "arm64", &assets).unwrap().name, "notchee-v0.2.0-windows-arm64-setup.exe");
        assert!(installer_for("v0.2.0", "x64", &assets[..2]).is_none(), "needs SHA256SUMS");
        let untrusted = vec![
            Asset {
                name: "notchee-v0.2.0-windows-x64-setup.exe".into(),
                browser_download_url: "https://evil.example.com/setup.exe".into(),
            },
            assets[2].clone(),
        ];
        assert!(installer_for("v0.2.0", "x64", &untrusted).is_none());
    }

    #[test]
    fn parses_https_urls_and_trusts_only_github_hosts() {
        assert_eq!(
            parse_https_url("https://objects.githubusercontent.com/path/to/file?x=1"),
            Some(("objects.githubusercontent.com", 443, "/path/to/file?x=1"))
        );
        assert_eq!(parse_https_url("https://github.com:8443/a"), Some(("github.com", 8443, "/a")));
        assert_eq!(parse_https_url("http://github.com/a"), None);
        assert_eq!(parse_https_url("https://user@github.com/a"), None);
        assert_eq!(parse_https_url("https://github.com/a\r\n"), None);
        assert!(is_trusted_download_host("github.com"));
        assert!(is_trusted_download_host("API.GitHub.COM"));
        assert!(is_trusted_download_host("objects.githubusercontent.com"));
        assert!(is_trusted_download_host("release-assets.githubusercontent.com"));
        assert!(!is_trusted_download_host("githubusercontent.com"));
        assert!(!is_trusted_download_host("evilgithub.com"));
        assert!(!is_trusted_download_host("evil.githubusercontent.com.attacker.test"));
    }

    #[test]
    fn reads_sha256_sums_and_round_trips_hex() {
        let digest = [0xabu8; 32];
        let hex = hex_encode(&digest);
        assert_eq!(hex_decode(&hex), Some(digest));
        assert_eq!(hex_decode(&hex.to_uppercase()), Some(digest));
        assert_eq!(hex_decode("abcd"), None);
        let sums = format!(
            "0000000000000000000000000000000000000000000000000000000000000000  other.exe\r\n\
             {hex} *./notchee-v0.2.0-windows-x64-setup.exe\r\n\
             nothex  bad.exe\n"
        );
        assert_eq!(checksum_for(&sums, "notchee-v0.2.0-windows-x64-setup.exe"), Some(digest));
        assert_eq!(checksum_for(&sums, "bad.exe"), None);
        assert_eq!(checksum_for(&sums, "missing.exe"), None);
    }

    #[test]
    fn staged_round_trips_and_checks_freshness() {
        let staged = Staged {
            tag: "v0.2.0".into(),
            channel: Channel::Stable,
            url: "https://github.com/o/r/releases/tag/v0.2.0".into(),
            installer: "notchee-v0.2.0-windows-x64-setup.exe".into(),
            sha256: "aa".repeat(32),
        };
        assert_eq!(Staged::parse(&staged.to_json().unwrap()), Some(staged.clone()));
        assert_eq!(staged.switches_channel(), Channel::current() != Channel::Stable);
        assert!(is_newer(Channel::Stable, "0.1.1", None, Channel::Stable, "v0.2.0"));
        assert!(!is_newer(Channel::Stable, "0.1.1", None, Channel::Stable, "v0.1.1"));
        assert!(is_newer(Channel::Nightly, "0.1.2", None, Channel::Stable, "v0.1.1"));
        assert!(is_newer(Channel::Nightly, "0.1.1", Some("20261208-0300"), Channel::Nightly, "nightly-20261209-0300"));
        assert!(is_newer(Channel::Stable, "0.1.1", Some("20261211-1700"), Channel::Nightly, "nightly-20261209-0300"));
        assert!(!is_newer(Channel::Nightly, "0.1.1", None, Channel::Nightly, "nightly-20261209-0300"));
    }
}
