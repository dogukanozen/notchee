//! GitHub's releases, staged installer downloads, SHA-256 verification and silent application. Requests are
//! anonymous: no token, no cookie, nothing about the user.

use std::ffi::{OsStr, c_void};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use notchee_core::channel::Channel;
use notchee_core::update::{
    self, Release, Staged, hex_decode, hex_encode, is_newer, is_safe_name, is_trusted_download_host, parse_https_url,
};
use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
    BCryptOpenAlgorithmProvider,
};
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::usage::{Reply, Request, send};

const HOST: &str = "api.github.com";
const HEADERS: &str = "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";
const READY_FILE: &str = "ready.json";
/// the tag of the last release installed without asking.
const TRIED_FILE: &str = "tried";
/// next to the exe only when the installer put it there.
const UNINSTALLER: &str = "unins000.exe";
const SETTINGS_OPEN: PCWSTR = w!("Local\\NotcheeSettingsOpen");
const MAX_REDIRECTS: usize = 5;
const MAX_CHECKSUMS_BYTES: u64 = 256 * 1024;
const MAX_INSTALLER_BYTES: u64 = 100 * 1024 * 1024;
const CONNECT_TIMEOUT_MS: i32 = 15_000;
const RECEIVE_TIMEOUT_MS: i32 = 60_000;
const CHUNK_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    UpToDate,
    LocalBuild,
    Available(Release),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageProgress {
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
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
    let current = Channel::current();
    let found = match channel {
        Channel::Stable => latest()?.and_then(|body| update::newer_stable(current, version, &body)),
        // a build made by hand has no build time to compare with.
        Channel::Nightly => match Channel::built() {
            Some(built) => recent()?.and_then(|body| update::newer_nightly(current, built, &body)),
            None => return Ok(Check::LocalBuild),
        },
    };
    Ok(found.map_or(Check::UpToDate, Check::Available))
}

fn updates_dir() -> Option<PathBuf> {
    crate::store::path().and_then(|p| p.parent().map(|d| d.join("updates")))
}

fn single_segment(name: &str) -> bool {
    is_safe_name(name) && Path::new(name).file_name() == Some(OsStr::new(name))
}

/// removes `ready.json` and any stale installers or abandoned partial downloads.
pub fn cleanup_stale(current_version: &str) {
    let Some(dir) = updates_dir() else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "part" || e == "tmp") {
            let _ = std::fs::remove_file(&path);
        }
    }
    let ready_path = dir.join(READY_FILE);
    let keep = load_ready_in(&dir, None, Channel::current(), current_version, Channel::built()).map(|s| s.installer);
    if keep.is_none() {
        let _ = std::fs::remove_file(&ready_path);
    }
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "exe")
                && keep.as_deref() != path.file_name().and_then(OsStr::to_str)
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

pub fn clear_staged() {
    let Some(dir) = updates_dir() else { return };
    let _ = std::fs::remove_file(dir.join(READY_FILE));
}

/// reads the staged installer metadata when it is newer than the running build and its exe is present on disk.
pub fn load_ready(channel: Option<Channel>, current_version: &str) -> Option<Staged> {
    let dir = updates_dir()?;
    load_ready_in(&dir, channel, Channel::current(), current_version, Channel::built())
}

fn load_ready_in(
    dir: &Path,
    wanted: Option<Channel>,
    current_channel: Channel,
    current_version: &str,
    current_built: Option<&str>,
) -> Option<Staged> {
    let ready_path = dir.join(READY_FILE);
    let text = std::fs::read_to_string(&ready_path).ok()?;
    let Some(staged) = Staged::parse(&text) else {
        let _ = std::fs::remove_file(&ready_path);
        return None;
    };
    if !single_segment(&staged.installer)
        || hex_decode(&staged.sha256).is_none()
        || !is_newer(current_channel, current_version, current_built, staged.channel, &staged.tag)
        || !dir.join(&staged.installer).is_file()
    {
        let _ = std::fs::remove_file(&ready_path);
        return None;
    }
    if wanted.is_some_and(|w| w != staged.channel) {
        return None;
    }
    Some(staged)
}

/// serializes staging across the island and the settings app so a channel switch never downloads the same installer twice.
struct NamedLock(Option<HANDLE>);

impl NamedLock {
    fn acquire(name: PCWSTR) -> Self {
        // SAFETY: creating a named session-local mutex and waiting on a valid handle until owned.
        unsafe {
            let Ok(handle) = CreateMutexW(None, false, name) else {
                return Self(None);
            };
            let wait = WaitForSingleObject(handle, INFINITE);
            if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                let _ = CloseHandle(handle);
                return Self(None);
            }
            Self(Some(handle))
        }
    }
}

impl Drop for NamedLock {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: this thread acquired `handle` in `NamedLock::acquire` and releases and closes it once here.
            unsafe {
                let _ = ReleaseMutex(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}

pub fn stage(
    channel: Channel,
    release: &Release,
    mut on_progress: impl FnMut(StageProgress),
) -> Result<Staged, String> {
    let installer = release.installer.as_ref().ok_or_else(|| "release has no matching installer".to_owned())?;
    if !single_segment(&installer.name) {
        return Err("invalid installer name".into());
    }
    let dir = updates_dir().ok_or_else(|| "no settings folder".to_owned())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("updates folder: {e}"))?;

    let _lock = NamedLock::acquire(w!("Local\\NotcheeUpdateStage"));

    if let Some(existing) =
        load_ready_in(&dir, Some(channel), Channel::current(), env!("CARGO_PKG_VERSION"), Channel::built())
        && existing.tag == release.tag
        && existing.installer == installer.name
        && let Some(want) = hex_decode(&existing.sha256)
        && sha256_file(&dir.join(&existing.installer)).is_ok_and(|got| got == want)
    {
        return Ok(existing);
    }

    let sums_bytes = download_bytes(&installer.checksums_url, MAX_CHECKSUMS_BYTES)?;
    let sums = String::from_utf8(sums_bytes).map_err(|_| "checksums file is not utf-8".to_owned())?;
    let expected = update::checksum_for(&sums, &installer.name).ok_or_else(|| "checksum not found".to_owned())?;

    let part_path = dir.join(format!("{}.{}.part", installer.name, std::process::id()));
    let _guard = RemoveOnDrop(&part_path);
    download_to_file(&installer.url, &part_path, MAX_INSTALLER_BYTES, |downloaded, total| {
        on_progress(StageProgress::Downloading { downloaded, total });
    })?;

    on_progress(StageProgress::Verifying);
    let actual = sha256_file(&part_path)?;
    if actual != expected {
        return Err("checksum mismatch".into());
    }

    let target = dir.join(&installer.name);
    if target.exists() {
        if sha256_file(&target).is_ok_and(|got| got == expected) {
            let _ = std::fs::remove_file(&part_path);
        } else {
            let _ = std::fs::remove_file(&target);
            std::fs::rename(&part_path, &target).map_err(|e| format!("move installer: {e}"))?;
        }
    } else {
        std::fs::rename(&part_path, &target).map_err(|e| format!("move installer: {e}"))?;
    }

    let staged = Staged {
        tag: release.tag.clone(),
        channel,
        url: release.url.clone(),
        installer: installer.name.clone(),
        sha256: hex_encode(&expected),
    };
    let json = staged.to_json()?;
    let tmp = dir.join(format!("ready.{}.tmp", std::process::id()));
    std::fs::write(&tmp, json).map_err(|e| format!("write metadata: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp, dir.join(READY_FILE)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("save metadata: {e}"));
    }

    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "exe") && path.file_name() != Some(OsStr::new(&installer.name)) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(staged)
}

/// verifies the staged installer's SHA-256 right before launching it silently.
pub fn apply(staged: &Staged) -> Result<(), String> {
    launch(&verified(staged)?)
}

/// the staged installer that may replace this build without asking. Only an installed copy counts: a build run from
/// `target` would otherwise install the release over the user's own.
pub fn unattended(channel: Channel, current_version: &str) -> Option<Staged> {
    if crate::package::packaged() || !installed() || settings_open() {
        return None;
    }
    load_ready(Some(channel), current_version).filter(|s| s.unattended(tried().as_deref()))
}

fn tried() -> Option<String> {
    std::fs::read_to_string(updates_dir()?.join(TRIED_FILE)).ok().map(|t| t.trim().to_owned())
}

/// like `apply`, but notes the release first; without the note a failing install could repeat forever. False when
/// another copy of the island took this release meanwhile.
pub fn apply_unattended(staged: &Staged) -> Result<bool, String> {
    let _lock = NamedLock::acquire(w!("Local\\NotcheeUpdateInstall"));
    if !staged.unattended(tried().as_deref()) {
        return Ok(false);
    }
    let exe = verified(staged)?;
    std::fs::write(exe.with_file_name(TRIED_FILE), &staged.tag).map_err(|e| format!("note the attempt: {e}"))?;
    launch(&exe).map(|()| true)
}

fn installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name(UNINSTALLER).is_file())
}

/// called by the settings app; the installer closes its window, so nothing installs by itself while it is open.
pub fn mark_settings_open() {
    // SAFETY: the name is a static string; the handle is left open so the mutex lives as long as the process.
    if let Err(e) = unsafe { CreateMutexW(None, false, SETTINGS_OPEN) } {
        crate::report!("[Update] can't mark the settings window as open: {e}");
    }
}

fn settings_open() -> bool {
    // SAFETY: the name is a static string and the handle is closed right after it opens.
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, SETTINGS_OPEN).map(|h| CloseHandle(h)).is_ok() }
}

fn verified(staged: &Staged) -> Result<PathBuf, String> {
    if !single_segment(&staged.installer) {
        clear_staged();
        return Err("invalid installer name".into());
    }
    let expected = hex_decode(&staged.sha256).ok_or_else(|| {
        clear_staged();
        "invalid staged checksum".to_owned()
    })?;
    let dir = updates_dir().ok_or_else(|| "no settings folder".to_owned())?;
    let exe = dir.join(&staged.installer);
    if !exe.is_file() {
        clear_staged();
        return Err("staged installer missing".into());
    }
    let actual = sha256_file(&exe).inspect_err(|_| clear_staged())?;
    if actual != expected {
        clear_staged();
        let _ = std::fs::remove_file(&exe);
        return Err("staged installer checksum mismatch".into());
    }
    Ok(exe)
}

fn launch(exe: &Path) -> Result<(), String> {
    Command::new(exe)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS", "/LAUNCH=1"])
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()
        .map_err(|e| format!("launch installer: {e}"))?;
    Ok(())
}

struct RemoveOnDrop<'a>(&'a Path);

impl Drop for RemoveOnDrop<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle was returned by WinHTTP and is closed once here.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn open_http(h: *mut c_void, what: &str) -> Result<WinHttpHandle, String> {
    if h.is_null() {
        Err(format!("{what}: {}", windows::core::Error::from_thread().message()))
    } else {
        Ok(WinHttpHandle(h))
    }
}

fn download_bytes(url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    stream_url(url, max_bytes, |chunk, _| {
        out.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(out)
}

fn download_to_file(
    url: &str,
    dest: &Path,
    max_bytes: u64,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let mut file = File::create(dest).map_err(|e| format!("create file: {e}"))?;
    let mut downloaded = 0u64;
    stream_url(url, max_bytes, |chunk, total| {
        file.write_all(chunk).map_err(|e| format!("write file: {e}"))?;
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total);
        Ok(())
    })?;
    file.flush().map_err(|e| format!("flush file: {e}"))?;
    Ok(())
}

fn stream_url(
    start_url: &str,
    max_bytes: u64,
    mut on_chunk: impl FnMut(&[u8], Option<u64>) -> Result<(), String>,
) -> Result<(), String> {
    let mut current = start_url.to_owned();
    // SAFETY: winhttp handles are wrapped in `WinHttpHandle` and every buffer outlives the call using it.
    unsafe {
        let session = open_http(
            WinHttpOpen(w!("Notchee"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
            "open",
        )?;
        let _ = WinHttpSetTimeouts(
            session.0,
            CONNECT_TIMEOUT_MS,
            CONNECT_TIMEOUT_MS,
            CONNECT_TIMEOUT_MS,
            RECEIVE_TIMEOUT_MS,
        );

        for _ in 0..=MAX_REDIRECTS {
            let (host, port, path) =
                parse_https_url(&current).ok_or_else(|| "download URL must be HTTPS".to_owned())?;
            if !is_trusted_download_host(host) {
                return Err(format!("untrusted download host: {host}"));
            }
            let connect = open_http(WinHttpConnect(session.0, &HSTRING::from(host), port, 0), "connect")?;
            let request = open_http(
                WinHttpOpenRequest(
                    connect.0,
                    w!("GET"),
                    &HSTRING::from(path),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    std::ptr::null(),
                    WINHTTP_FLAG_SECURE,
                ),
                "request",
            )?;
            let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
            let _ = WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&policy));

            WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| format!("send: {}", e.message()))?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| format!("receive: {}", e.message()))?;

            let mut status = 0u32;
            let mut len = size_of::<u32>() as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut status as *mut u32).cast()),
                &mut len,
                std::ptr::null_mut(),
            )
            .map_err(|e| format!("status: {}", e.message()))?;

            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                current = query_header_string(request.0, WINHTTP_QUERY_LOCATION)?;
                continue;
            }
            if status != 200 {
                return Err(format!("status {status}"));
            }

            let total = query_header_string(request.0, WINHTTP_QUERY_CONTENT_LENGTH)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .filter(|n| *n > 0);
            if total.is_some_and(|n| n > max_bytes) {
                return Err("download exceeds maximum size".into());
            }

            let mut received = 0u64;
            let mut buf = vec![0u8; CHUNK_BYTES];
            loop {
                let mut available = 0u32;
                WinHttpQueryDataAvailable(request.0, &mut available).map_err(|e| format!("read: {}", e.message()))?;
                if available == 0 {
                    return Ok(());
                }
                let want = (available as usize).min(buf.len()) as u32;
                let mut read = 0u32;
                WinHttpReadData(request.0, buf.as_mut_ptr().cast(), want, &mut read)
                    .map_err(|e| format!("read: {}", e.message()))?;
                if read == 0 {
                    return Ok(());
                }
                received += u64::from(read);
                if received > max_bytes {
                    return Err("download exceeds maximum size".into());
                }
                on_chunk(&buf[..read as usize], total)?;
            }
        }
    }
    Err("too many redirects".into())
}

/// # Safety
/// `request` must be a valid WinHTTP request handle with received response headers.
unsafe fn query_header_string(request: *mut c_void, info_level: u32) -> Result<String, String> {
    let mut len = 0u32;
    // SAFETY: passing None with len 0 asks WinHTTP for the required buffer size in bytes.
    let first =
        unsafe { WinHttpQueryHeaders(request, info_level, PCWSTR::null(), None, &mut len, std::ptr::null_mut()) };
    match first {
        Ok(()) => return Ok(String::new()),
        Err(e) if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() && len > 0 => {}
        Err(e) => return Err(format!("header: {}", e.message())),
    }
    let mut buf = vec![0u16; (len as usize).div_ceil(2)];
    // SAFETY: buf is sized to at least `len` bytes as requested by the preceding call.
    unsafe {
        WinHttpQueryHeaders(
            request,
            info_level,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| format!("header: {}", e.message()))?;
    let units = (len as usize / 2).min(buf.len());
    Ok(String::from_utf16_lossy(&buf[..units]).trim_end_matches('\0').to_owned())
}

struct BcryptAlg(BCRYPT_ALG_HANDLE);

impl Drop for BcryptAlg {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by BCryptOpenAlgorithmProvider and is closed once here.
        let _ = unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
    }
}

struct BcryptHash(BCRYPT_HASH_HANDLE);

impl Drop for BcryptHash {
    fn drop(&mut self) {
        // SAFETY: the handle was created by BCryptCreateHash and is destroyed once here.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

pub fn sha256_file(path: &Path) -> Result<[u8; 32], String> {
    let mut file = File::open(path).map_err(|e| format!("open file: {e}"))?;
    let mut alg = BCRYPT_ALG_HANDLE::default();
    // SAFETY: opens the built-in SHA-256 provider into `alg`, wrapped immediately in `BcryptAlg`.
    unsafe {
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0))
    }
    .ok()
    .map_err(|e| format!("sha256 provider: {e:?}"))?;
    let alg = BcryptAlg(alg);

    let mut hash = BCRYPT_HASH_HANDLE::default();
    // SAFETY: creates a reusable hash handle from `alg`, wrapped immediately in `BcryptHash`.
    unsafe { BCryptCreateHash(alg.0, &mut hash, None, None, 0) }.ok().map_err(|e| format!("sha256 create: {e:?}"))?;
    let hash = BcryptHash(hash);

    let mut buf = vec![0u8; CHUNK_BYTES];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read file: {e}"))?;
        if n == 0 {
            break;
        }
        // SAFETY: hashes `buf[..n]` into the live `hash` handle.
        unsafe { BCryptHashData(hash.0, &buf[..n], 0) }.ok().map_err(|e| format!("sha256 update: {e:?}"))?;
    }

    let mut digest = [0u8; 32];
    // SAFETY: finishes the hash into the 32-byte `digest` array matching SHA-256 output length.
    unsafe { BCryptFinishHash(hash.0, &mut digest, 0) }.ok().map_err(|e| format!("sha256 finish: {e:?}"))?;
    Ok(digest)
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

    #[test]
    fn sha256_file_matches_known_vectors() {
        let dir = std::env::temp_dir().join(format!("notchee-sha256-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let empty = dir.join("empty");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(
            hex_encode(&sha256_file(&empty).unwrap()),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let abc = dir.join("abc");
        std::fs::write(&abc, b"abc").unwrap();
        assert_eq!(
            hex_encode(&sha256_file(&abc).unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let big = dir.join("big");
        std::fs::write(&big, vec![b'a'; 150_000]).unwrap();
        assert_eq!(
            hex_encode(&sha256_file(&big).unwrap()),
            "1ef149b3d0000b5a74c1d390452b9b5e00bae34d4bef1b52f6b4f65997f0da62"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn load_ready_in_validates_and_cleans_broken_or_old_entries() {
        let dir = std::env::temp_dir().join(format!("notchee-staged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let exe_name = "notchee-v9.9.9-windows-x64-setup.exe";
        std::fs::write(dir.join(exe_name), b"installer").unwrap();
        let sha = hex_encode(&sha256_file(&dir.join(exe_name)).unwrap());

        let valid = Staged {
            tag: "v9.9.9".into(),
            channel: Channel::Stable,
            url: "https://github.com/dogukanozen/notchee/releases/tag/v9.9.9".into(),
            installer: exe_name.into(),
            sha256: sha,
        };
        std::fs::write(dir.join(READY_FILE), valid.to_json().unwrap()).unwrap();
        assert_eq!(load_ready_in(&dir, Some(Channel::Stable), Channel::Stable, "0.1.1", None), Some(valid.clone()));
        assert_eq!(load_ready_in(&dir, Some(Channel::Nightly), Channel::Stable, "0.1.1", None), None);
        assert!(dir.join(READY_FILE).is_file(), "channel filter keeps staged metadata for the other channel");

        // downgrade from Nightly to Stable remains valid for switching back
        let downgrade_name = "notchee-v0.1.1-windows-x64-setup.exe";
        std::fs::write(dir.join(downgrade_name), b"installer").unwrap();
        let downgrade = Staged {
            tag: "v0.1.1".into(),
            channel: Channel::Stable,
            url: "https://github.com/dogukanozen/notchee/releases/tag/v0.1.1".into(),
            installer: downgrade_name.into(),
            sha256: hex_encode(&sha256_file(&dir.join(downgrade_name)).unwrap()),
        };
        std::fs::write(dir.join(READY_FILE), downgrade.to_json().unwrap()).unwrap();
        assert_eq!(
            load_ready_in(&dir, Some(Channel::Stable), Channel::Nightly, "0.1.2", Some("20261210-0000")),
            Some(downgrade.clone())
        );
        // once running the target Stable version, ready.json is stale and cleaned up
        assert_eq!(load_ready_in(&dir, None, Channel::Stable, "0.1.1", None), None);
        assert!(!dir.join(READY_FILE).exists());

        // Stable to Nightly switch stays valid even when Nightly build stamp is older
        let nightly_name = "notchee-nightly-20261209-0300-windows-x64-setup.exe";
        std::fs::write(dir.join(nightly_name), b"installer").unwrap();
        let nightly = Staged {
            tag: "nightly-20261209-0300".into(),
            channel: Channel::Nightly,
            url: "https://github.com/dogukanozen/notchee/releases/tag/nightly-20261209-0300".into(),
            installer: nightly_name.into(),
            sha256: hex_encode(&sha256_file(&dir.join(nightly_name)).unwrap()),
        };
        std::fs::write(dir.join(READY_FILE), nightly.to_json().unwrap()).unwrap();
        assert_eq!(
            load_ready_in(&dir, Some(Channel::Nightly), Channel::Stable, "0.1.1", Some("20261211-1700")),
            Some(nightly)
        );
        assert_eq!(load_ready_in(&dir, None, Channel::Nightly, "0.1.2", Some("20261209-0300")), None);
        assert!(!dir.join(READY_FILE).exists());

        // stale version deletes ready.json
        std::fs::write(dir.join(READY_FILE), valid.to_json().unwrap()).unwrap();
        assert_eq!(load_ready_in(&dir, None, Channel::Stable, "9.9.9", None), None);
        assert!(!dir.join(READY_FILE).exists());

        // path traversal installer name deletes ready.json
        let bad = Staged { installer: "..\\evil.exe".into(), ..valid };
        std::fs::write(dir.join(READY_FILE), bad.to_json().unwrap()).unwrap();
        assert_eq!(load_ready_in(&dir, None, Channel::Stable, "0.1.1", None), None);
        assert!(!dir.join(READY_FILE).exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
