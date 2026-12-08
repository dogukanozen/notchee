//! the files between Claude Code's hooks and the island: Claude Code's settings, which hold the hooks, and the inbox
//! each hook leaves its signal in.

use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use notchee_core::agent::{self, Signal};

/// a hook's stdin is a small JSON object; past this it isn't one the island reads.
const MOST: u64 = 1 << 20;
/// how much of the transcript's end is read for the title first.
const TAIL: u64 = 1 << 20;
/// a transcript is read whole only up to this.
const MOST_TRANSCRIPT: u64 = 256 << 20;

fn claude_settings() -> Option<PathBuf> {
    crate::usage::claude_dir().map(|d| d.join("settings.json"))
}

fn inbox() -> Option<PathBuf> {
    crate::store::path().and_then(|p| p.parent().map(|d| d.join("agents")))
}

/// the folder the island watches, made if it isn't there.
pub fn watched() -> Option<PathBuf> {
    let dir = inbox()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// `notchee.exe --claude-hook`: Claude Code runs it with one event on stdin; whatever happens, Claude's turn goes on.
pub fn receive() {
    let mut input = String::new();
    if std::io::stdin().take(MOST).read_to_string(&mut input).is_err() {
        return;
    }
    let (Some(mut signal), Some(dir)) = (agent::signal(&input), inbox()) else { return };
    if let Some(title) = agent::transcript(&input).and_then(|p| title(Path::new(&p))) {
        signal.name = title;
    }
    let file = dir.join(agent::file_name(&input));
    let tmp = file.with_extension("tmp");
    if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&tmp, signal.encode()).is_ok() {
        let _ = std::fs::rename(&tmp, &file);
    }
}

/// Claude Code writes the title again as the session goes on, so the end of the transcript almost always has it.
fn title(transcript: &Path) -> Option<String> {
    let mut file = std::fs::File::open(transcript).ok()?;
    let len = file.metadata().ok()?.len();
    let mut read = |from: u64| {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(from)).ok()?;
        (&mut file).take(MOST_TRANSCRIPT).read_to_end(&mut bytes).ok()?;
        agent::title(&String::from_utf8_lossy(&bytes))
    };
    let tail = len.saturating_sub(TAIL);
    read(tail).or_else(|| (tail > 0).then(|| read(0)).flatten())
}

/// the signals waiting in the inbox, oldest first; each is read once.
pub fn take() -> Vec<Signal> {
    let Some(entries) = inbox().and_then(|d| std::fs::read_dir(d).ok()) else { return Vec::new() };
    let mut files: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((std::fs::metadata(&p).and_then(|m| m.modified()).ok()?, p)))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|(_, p)| {
            let text = std::fs::read_to_string(&p).ok();
            let _ = std::fs::remove_file(&p);
            Signal::decode(&text?)
        })
        .collect()
}

/// signals left while the island wasn't running are stale.
pub fn clear() {
    let Some(entries) = inbox().and_then(|d| std::fs::read_dir(d).ok()) else { return };
    for e in entries.flatten() {
        let _ = std::fs::remove_file(e.path());
    }
}

/// points Notchee's hooks in Claude Code's settings at `exe`, or takes them out; true when the file was written.
pub fn set_hooks(exe: Option<&Path>) -> Result<bool, String> {
    let exe = exe.map(|p| p.to_str().ok_or("the exe path isn't valid UTF-8")).transpose()?;
    edit(exe.is_some(), |text| agent::set_hooks(text, exe))
}

/// takes Notchee's hooks out when they point at `exe`; the uninstaller calls it before the exe goes.
pub fn remove_hooks_of(exe: &Path) -> Result<bool, String> {
    let exe = exe.to_str().ok_or("the exe path isn't valid UTF-8")?;
    edit(false, |text| agent::remove_hooks_of(text, exe))
}

fn edit(adds: bool, change: impl FnOnce(Option<&str>) -> Result<Option<String>, String>) -> Result<bool, String> {
    let file = claude_settings().ok_or("USERPROFILE is not set")?;
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    if text.is_none() && adds && !file.parent().is_some_and(Path::exists) {
        return Err("Claude Code's folder isn't there".into());
    }
    let Some(next) = change(text.as_deref().map(|t| t.trim_start_matches('\u{feff}')))? else {
        return Ok(false);
    };
    let tmp = file.with_extension("json.notchee.tmp");
    std::fs::write(&tmp, next).and_then(|()| std::fs::rename(&tmp, &file)).map_err(|e| e.to_string())?;
    Ok(true)
}
