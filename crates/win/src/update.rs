//! GitHub's releases for the update check. The request is anonymous: no token, no cookie, nothing about the user.

use notchee_core::channel::Channel;
use notchee_core::update::{self, Release};
use windows::Win32::Networking::WinHttp::INTERNET_DEFAULT_HTTPS_PORT;

use crate::usage::{Reply, Request, send};

const HOST: &str = "api.github.com";
const HEADERS: &str = "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    UpToDate,
    LocalBuild,
    Available(Release),
}

/// `owner/name`, from the repository the workspace names.
fn repository() -> &'static str {
    env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://github.com/").trim_end_matches('/')
}

/// `None` when GitHub has no such thing, as `releases/latest` answers before the first stable release.
fn get(path: &str) -> Result<Option<String>, String> {
    let request = Request { host: HOST, port: INTERNET_DEFAULT_HTTPS_PORT, secure: true, path };
    match send(&request, HEADERS, None)? {
        Reply { status: 200, body, .. } => Ok(Some(body)),
        Reply { status: 404, .. } => Ok(None),
        Reply { status, .. } => Err(format!("status {status}")),
    }
}

/// the newest published release that isn't a pre-release.
pub fn latest() -> Result<Option<String>, String> {
    get(&format!("/repos/{}/releases/latest", repository()))
}

/// the newest releases, pre-releases included, newest first.
pub fn recent() -> Result<Option<String>, String> {
    get(&format!("/repos/{}/releases?per_page=30", repository()))
}

pub fn check(channel: Channel, version: &str) -> Result<Check, String> {
    let found = match channel {
        Channel::Stable => latest()?.and_then(|body| update::newer_stable(version, &body)),
        // a build made by hand has no build time to compare with.
        Channel::Nightly => match Channel::built() {
            Some(built) => recent()?.and_then(|body| update::newer_nightly(built, &body)),
            None => return Ok(Check::LocalBuild),
        },
    };
    Ok(found.map_or(Check::UpToDate, Check::Available))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_repository_is_owner_and_name() {
        let repo = repository();
        assert_eq!(repo.split('/').count(), 2, "{repo}");
        assert!(!repo.contains(':'), "{repo}");
    }
}
