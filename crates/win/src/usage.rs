//! reads Claude's, Codex's, Antigravity's and Grok Build's usage the way their own apps do; the caller parses what
//! comes back.

use std::ffi::c_void;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use notchee_core::usage::rpc_id;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::{HSTRING, PCWSTR, w};

const CLAUDE_HOST: &str = "api.anthropic.com";
const CLAUDE_PATH: &str = "/api/oauth/usage";
const CLAUDE_BETA: &str = "oauth-2025-04-20";
/// the desktop app's package; it names the app's data folder too.
const CLAUDE_PACKAGE: &str = "Claude_pzs8sxrjxfjjc";
/// what the desktop app notes about the plan it's signed in to: percentages and times, no token.
const CLAUDE_HISTORY: &str = "plan-usage-history.json";
const CODEX_REQUESTS: [&str; 3] = [
    r#"{"method":"initialize","id":0,"params":{"clientInfo":{"name":"notchee","title":"Notchee","version":"0.1.0"}}}"#,
    r#"{"method":"initialized"}"#,
    r#"{"method":"account/rateLimits/read","id":1}"#,
];
const CODEX_TIMEOUT: Duration = Duration::from_secs(10);
const ANTIGRAVITY_SERVER: &str = "language_server";
/// Windsurf runs the same server; Antigravity's names its data folder.
const ANTIGRAVITY_FLAG: &str = "--app_data_dir antigravity";
const ANTIGRAVITY_QUOTA_PATH: &str = "/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary";
const ANTIGRAVITY_STATUS_PATH: &str = "/exa.language_server_pb.LanguageServerService/GetUserStatus";
const ANTIGRAVITY_BODY: &str = r#"{"metadata":{"ideName":"antigravity","extensionName":"antigravity","locale":"en"}}"#;
/// Cursor's server keeps the quota of the account Grok Build signs in with.
const GROK_HOST: &str = "api2.cursor.sh";
const GROK_PATH: &str = "/aiserver.v1.DashboardService/GetCurrentPeriodUsage";
const HTTP_TIMEOUT_MS: i32 = 10_000;

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// the folder a tool keeps its data in: the one its variable names when set, else `name` in the home folder.
fn tool_dir(variable: &str, name: &str) -> Option<PathBuf> {
    std::env::var_os(variable).filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| home().map(|h| h.join(name)))
}

pub(crate) fn claude_dir() -> Option<PathBuf> {
    tool_dir("CLAUDE_CONFIG_DIR", ".claude")
}

fn codex_dir() -> Option<PathBuf> {
    tool_dir("CODEX_HOME", ".codex")
}

fn grok_dir() -> Option<PathBuf> {
    tool_dir("GROK_HOME", ".grok")
}

/// the last readings and waits, kept next to the settings file across launches.
fn kept_file() -> Option<PathBuf> {
    crate::store::path().and_then(|p| p.parent().map(|d| d.join("usage.json")))
}

pub fn load_kept() -> Option<String> {
    std::fs::read_to_string(kept_file()?).ok()
}

/// temp file then rename, so a crash never leaves half a file.
pub fn save_kept(text: &str) {
    let Some(file) = kept_file() else { return };
    let tmp = file.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Claude Code writes its sessions here while it's in use, from the terminal or the desktop app.
pub fn claude_activity() -> Option<PathBuf> {
    claude_dir().map(|d| d.join("projects"))
}

/// where Claude's desktop app keeps its data: its own folder, or the ones it used before, with and without a package.
pub fn claude_desktop_dirs() -> Vec<PathBuf> {
    let folder = |variable: &str| std::env::var_os(variable).filter(|d| !d.is_empty()).map(PathBuf::from);
    let local = folder("LOCALAPPDATA").into_iter().flat_map(|d| {
        let packaged = d.join("Packages").join(CLAUDE_PACKAGE).join("LocalCache").join("Roaming").join("Claude");
        [d.join("Claude-Data").join(CLAUDE_PACKAGE), packaged]
    });
    local.chain(folder("APPDATA").map(|d| d.join("Claude"))).filter(|d| d.is_dir()).collect()
}

/// the desktop app's newest note of what's spent; its sign-in stays its own.
pub fn claude_desktop_history() -> Option<String> {
    let files = claude_desktop_dirs().into_iter().map(|d| d.join(CLAUDE_HISTORY));
    let newest = files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f))).max_by_key(|(at, _)| *at)?.1;
    std::fs::read_to_string(newest).ok()
}

/// Codex writes its sessions here while it's in use, from the terminal or the desktop app.
pub fn codex_activity() -> Option<PathBuf> {
    codex_dir().map(|d| d.join("sessions"))
}

/// Antigravity writes each conversation's transcript here while it's in use.
pub fn antigravity_activity() -> Option<PathBuf> {
    home().map(|h| h.join(".gemini").join("antigravity").join("brain"))
}

/// Grok Build and Cursor write each conversation's transcript here while they're in use. Grok's own folder isn't
/// watched: its background service writes there while nobody uses it.
pub fn grok_activity() -> Vec<PathBuf> {
    let grok = grok_dir().map(|d| d.join("agent-host").join("projects"));
    let cursor = home().map(|h| h.join(".cursor").join("projects"));
    grok.into_iter().chain(cursor).collect()
}

fn antigravity_daemon_dir() -> Option<PathBuf> {
    home().map(|h| h.join(".gemini").join("antigravity").join("daemon"))
}

pub fn claude_credentials() -> Option<String> {
    std::fs::read_to_string(claude_dir()?.join(".credentials.json")).ok()
}

pub fn grok_credentials() -> Option<String> {
    std::fs::read_to_string(grok_dir()?.join("auth.json")).ok()
}

/// why a read failed; a read the service turned away for coming too often also says how long it asked to wait.
pub struct Failure {
    pub reason: String,
    pub limited: bool,
    /// seconds, from `Retry-After`.
    pub retry_after: Option<u64>,
}

impl From<String> for Failure {
    fn from(reason: String) -> Self {
        Self { reason, limited: false, retry_after: None }
    }
}

/// the usage endpoint answered with Claude Code's token; the token is never refreshed here, since that would sign
/// Claude Code out.
pub fn claude_usage(token: &str) -> Result<String, Failure> {
    let headers = format!("Authorization: Bearer {token}\r\nanthropic-beta: {CLAUDE_BETA}\r\n");
    let request = Request { host: CLAUDE_HOST, port: INTERNET_DEFAULT_HTTPS_PORT, secure: true, path: CLAUDE_PATH };
    answered(send(&request, &headers, None)?)
}

/// Cursor's usage answered with Grok Build's token, which is never refreshed here either.
pub fn grok_usage(token: &str) -> Result<String, Failure> {
    let headers =
        format!("Authorization: Bearer {token}\r\nContent-Type: application/json\r\nConnect-Protocol-Version: 1\r\n");
    let request = Request { host: GROK_HOST, port: INTERNET_DEFAULT_HTTPS_PORT, secure: true, path: GROK_PATH };
    answered(send(&request, &headers, Some("{}"))?)
}

fn answered(reply: Reply) -> Result<String, Failure> {
    match reply {
        Reply { status: 200, body, .. } => Ok(body),
        Reply { status: 429, retry_after, .. } => {
            Err(Failure { reason: "status 429".into(), limited: true, retry_after })
        }
        Reply { status, .. } => Err(format!("status {status}").into()),
    }
}

fn query_antigravity(port: u16, csrf: &str) -> Result<String, String> {
    let headers = format!("Content-Type: application/json\r\nX-Codeium-Csrf-Token: {csrf}\r\n");
    let mut failed = "its server listens nowhere".to_owned();
    for (path, body) in [(ANTIGRAVITY_QUOTA_PATH, "{}"), (ANTIGRAVITY_STATUS_PATH, ANTIGRAVITY_BODY)] {
        let request = Request { host: "127.0.0.1", port, secure: false, path };
        match send(&request, &headers, Some(body)) {
            Ok(Reply { status: 200, body, .. }) => return Ok(body),
            Ok(Reply { status, .. }) => failed = format!("status {status}"),
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

/// asks the language server Antigravity runs while it's open, as its own window does: Antigravity 2.0 writes its
/// port and key to `daemon/hub_*.json`, while the older IDE passed `--csrf_token` on the server's command line.
pub fn antigravity_usage() -> Result<String, String> {
    let servers: Vec<(u32, String)> = crate::process::find(ANTIGRAVITY_SERVER)
        .into_iter()
        .filter_map(|pid| Some((pid, crate::process::command_line(pid).filter(|l| l.contains(ANTIGRAVITY_FLAG))?)))
        .collect();
    if servers.is_empty() {
        return Err("antigravity isn't open".into());
    }
    let mut failed: Option<String> = None;
    if let Some(dir) = antigravity_daemon_dir()
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        let mut files: Vec<_> = entries
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
            .collect();
        files.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, path) in files {
            let Ok(text) = std::fs::read_to_string(path) else { continue };
            let Some((pid, port, csrf)) = notchee_core::usage::parse_antigravity_hub(&text) else { continue };
            if !servers.iter().any(|(live, _)| *live == pid) {
                continue;
            }
            match query_antigravity(port, &csrf) {
                Ok(body) => return Ok(body),
                Err(e) => failed = Some(e),
            }
        }
    }
    for (pid, line) in &servers {
        let Some(csrf) = flag(line, "--csrf_token") else { continue };
        let ports = crate::process::loopback_ports(*pid);
        if ports.is_empty() {
            failed.get_or_insert_with(|| "its server listens nowhere".into());
        }
        for port in ports {
            match query_antigravity(port, csrf) {
                Ok(body) => return Ok(body),
                Err(e) => failed = Some(e),
            }
        }
    }
    Err(failed.unwrap_or_else(|| "its server has no key".into()))
}

/// `--name value` or `--name=value` on a command line.
fn flag<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut words = line.split_whitespace();
    while let Some(word) = words.next() {
        if word == name {
            return words.next();
        }
        if let Some(value) = word.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')) {
            return Some(value);
        }
    }
    None
}

/// the desktop app's newest bundled cli, else one on the path, else the one `npm i -g @openai/codex` installed.
pub fn codex_exe() -> Option<PathBuf> {
    let bundled = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("OpenAI").join("Codex").join("bin"));
    let newest = bundled
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let exe = e.ok()?.path().join("codex.exe");
            Some((exe.metadata().ok()?.modified().ok()?, exe))
        })
        .max_by_key(|(at, _)| *at)
        .map(|(_, exe)| exe);
    newest.or_else(|| {
        let path = std::env::var_os("PATH")?;
        let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
        dirs.iter()
            .map(|d| d.join("codex.exe"))
            .find(|p| p.is_file())
            .or_else(|| dirs.iter().find_map(|d| npm_codex(d)))
    })
}

/// npm puts a `codex.cmd` on the path that starts the program inside the package for this machine; this finds it the
/// way that script does.
fn npm_codex(bin: &Path) -> Option<PathBuf> {
    if !bin.join("codex.cmd").is_file() {
        return None;
    }
    let (package, triple) = if cfg!(target_arch = "aarch64") {
        ("codex-win32-arm64", "aarch64-pc-windows-msvc")
    } else {
        ("codex-win32-x64", "x86_64-pc-windows-msvc")
    };
    let codex = bin.join("node_modules").join("@openai").join("codex");
    [
        codex.join("node_modules").join("@openai").join(package).join("vendor"),
        bin.join("node_modules").join("@openai").join(package).join("vendor"),
        codex.join("vendor"),
    ]
    .into_iter()
    .map(|vendor| vendor.join(triple).join("bin").join("codex.exe"))
    .find(|exe| exe.is_file())
}

/// asks a short-lived `codex app-server` for the rate limits; Codex answers with its own sign-in.
pub fn codex_usage(exe: &PathBuf) -> Result<String, String> {
    let mut child = Command::new(exe)
        .arg("app-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| format!("can't start: {e}"))?;
    let (tx, rx) = mpsc::channel();
    let stdout = child.stdout.take().ok_or("no stdout")?;
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    let sent =
        child.stdin.as_mut().ok_or("no stdin").and_then(|stdin| {
            CODEX_REQUESTS.iter().try_for_each(|r| writeln!(stdin, "{r}")).map_err(|_| "can't write")
        });
    let deadline = Instant::now() + CODEX_TIMEOUT;
    let reply = sent.map_err(str::to_owned).and_then(|()| {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) if rpc_id(&line) == Some(1) => break Ok(line),
                Ok(_) => continue,
                Err(_) => break Err("no answer".to_owned()),
            }
        }
    });
    let _ = child.kill();
    let _ = child.wait();
    reply
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle came from a winhttp open call and is closed once, here.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn open(h: *mut c_void, what: &str) -> Result<Handle, String> {
    if h.is_null() { Err(format!("{what}: {}", windows::core::Error::from_thread().message())) } else { Ok(Handle(h)) }
}

pub(crate) struct Request<'a> {
    pub(crate) host: &'a str,
    pub(crate) port: u16,
    /// https through the system's proxy; plain http goes straight to a loopback server.
    pub(crate) secure: bool,
    pub(crate) path: &'a str,
}

pub(crate) struct Reply {
    pub(crate) status: u32,
    pub(crate) body: String,
    /// seconds; a date instead of a number isn't read.
    retry_after: Option<u64>,
}

/// a GET, or a POST of `body`.
pub(crate) fn send(r: &Request, headers: &str, body: Option<&str>) -> Result<Reply, String> {
    let (host, path) = (HSTRING::from(r.host), HSTRING::from(r.path));
    let headers: Vec<u16> = headers.encode_utf16().collect();
    let (access, flags) = if r.secure {
        (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE)
    } else {
        (WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_OPEN_REQUEST_FLAGS(0))
    };
    let (verb, data) = match body {
        Some(b) => (w!("POST"), b.as_bytes()),
        None => (w!("GET"), &[][..]),
    };
    // SAFETY: winhttp calls on handles opened here and closed by `Handle`; every buffer outlives the call using it.
    unsafe {
        let session = open(WinHttpOpen(w!("Notchee"), access, PCWSTR::null(), PCWSTR::null(), 0), "open")?;
        let _ = WinHttpSetTimeouts(session.0, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS, HTTP_TIMEOUT_MS);
        let connect = open(WinHttpConnect(session.0, &host, r.port, 0), "connect")?;
        let request = open(
            WinHttpOpenRequest(connect.0, verb, &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags),
            "request",
        )?;
        let optional = (!data.is_empty()).then(|| data.as_ptr().cast::<c_void>());
        WinHttpSendRequest(request.0, Some(&headers), optional, data.len() as u32, data.len() as u32, 0)
            .map_err(|e| format!("send: {}", e.message()))?;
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
        let mut wait = [0u16; 32];
        let mut len = size_of_val(&wait) as u32;
        let retry_after = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CUSTOM,
            w!("Retry-After"),
            Some(wait.as_mut_ptr().cast()),
            &mut len,
            std::ptr::null_mut(),
        )
        .ok()
        .and_then(|()| String::from_utf16_lossy(&wait[..len as usize / 2]).trim().parse().ok());
        let mut body = Vec::new();
        loop {
            let mut available = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut available).map_err(|e| format!("read: {}", e.message()))?;
            if available == 0 {
                break;
            }
            let start = body.len();
            body.resize(start + available as usize, 0u8);
            let mut read = 0u32;
            WinHttpReadData(request.0, body[start..].as_mut_ptr().cast(), available, &mut read)
                .map_err(|e| format!("read: {}", e.message()))?;
            body.truncate(start + read as usize);
        }
        Ok(Reply { status, body: String::from_utf8_lossy(&body).into_owned(), retry_after })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_read_with_a_space_or_an_equals_sign() {
        let line = "server.exe --standalone --csrf_token abc --host_bridge_token=def --app_data_dir antigravity";
        assert_eq!(flag(line, "--csrf_token"), Some("abc"));
        assert_eq!(flag(line, "--host_bridge_token"), Some("def"));
        assert_eq!(flag(line, "--csrf"), None, "a prefix isn't the flag");
        assert_eq!(flag("server.exe --csrf_token", "--csrf_token"), None);
    }

    #[test]
    fn npm_codex_found_where_its_script_looks() {
        let (package, triple) = if cfg!(target_arch = "aarch64") {
            ("codex-win32-arm64", "aarch64-pc-windows-msvc")
        } else {
            ("codex-win32-x64", "x86_64-pc-windows-msvc")
        };
        let nested = format!("node_modules/@openai/codex/node_modules/@openai/{package}/vendor");
        let hoisted = format!("node_modules/@openai/{package}/vendor");
        for (i, vendor) in [nested.as_str(), hoisted.as_str(), "node_modules/@openai/codex/vendor"].iter().enumerate() {
            let bin = std::env::temp_dir().join(format!("notchee-npm-codex-{}-{i}", std::process::id()));
            let exe = bin.join(vendor).join(triple).join("bin").join("codex.exe");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, b"").unwrap();
            assert_eq!(npm_codex(&bin), None, "no codex.cmd, not an npm folder");
            std::fs::write(bin.join("codex.cmd"), b"").unwrap();
            assert_eq!(npm_codex(&bin), Some(exe), "{vendor}");
            std::fs::remove_dir_all(&bin).unwrap();
        }
    }
}
