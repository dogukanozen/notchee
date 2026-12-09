//! the error log: the tagged lines of the debug console, also kept in `notchee.log` next to the settings file, so a
//! build without a console leaves them for a bug report. Nothing in it leaves the machine, and the console line's
//! rule holds here too: a tag and what failed, never what the user plays, copies, opens or types.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::System::SystemInformation::GetLocalTime;

/// past this the file becomes [`OLD`] and a new one starts, so the two stay under twice this.
const LIMIT: u64 = 256 * 1024;
const FILE: &str = "notchee.log";
const OLD: &str = "notchee.old.log";

static LOG: OnceLock<Mutex<Log>> = OnceLock::new();

/// where the log goes; `None` when there is no settings folder.
pub fn path() -> Option<PathBuf> {
    crate::store::path()?.parent().map(|d| d.join(FILE))
}

/// from here on error lines go to the file too, and a panic leaves its message there before the process ends. Only
/// the exes' `main` calls it, so unit tests never write the user's log.
pub fn start() {
    let who = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    if LOG.set(Mutex::new(Log::new(None, who))).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("[Panic] {info}"));
        previous(info);
    }));
}

/// one error line; use [`crate::report!`], which prints it to the console as well.
pub fn write(line: &str) {
    let Some(log) = LOG.get() else { return };
    log.lock().unwrap_or_else(PoisonError::into_inner).append(line);
}

fn stamp(who: &str, line: &str) -> String {
    // SAFETY: GetLocalTime takes no arguments and only returns the current time.
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {who} {} {line}\n",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        t.wMilliseconds,
        std::process::id()
    )
}

struct Log {
    /// found on the first line, so a process that never fails never looks for the folder.
    path: Option<PathBuf>,
    who: String,
    file: Option<File>,
    size: u64,
}

impl Log {
    fn new(path: Option<PathBuf>, who: String) -> Self {
        Self { path, who, file: None, size: 0 }
    }

    fn append(&mut self, line: &str) {
        let line = stamp(&self.who, line);
        let len = line.len() as u64;
        if self.file.is_none() || self.size + len > LIMIT {
            self.open(len);
        }
        if let Some(f) = &mut self.file
            && f.write_all(line.as_bytes()).is_ok()
        {
            self.size += len;
        }
    }

    /// the island, the settings app and Claude Code's hook runs share the file; whoever finds it full moves it aside.
    fn open(&mut self, need: u64) {
        self.file = None;
        if self.path.is_none() {
            self.path = path();
        }
        let Some(file) = self.path.as_deref() else { return };
        if size(file) + need > LIMIT {
            let _ = std::fs::rename(file, file.with_file_name(OLD));
        }
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        self.file = OpenOptions::new().create(true).append(true).open(file).ok();
        self.size = size(file);
    }
}

fn size(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| m.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("notchee-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn lines_carry_the_time_the_process_and_the_tag() {
        let dir = folder("line");
        let mut log = Log::new(Some(dir.join(FILE)), "notchee".into());
        log.append("[Startup] it failed");
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.starts_with("20"), "{text}");
        assert!(text.ends_with(&format!(" notchee {} [Startup] it failed\n", std::process::id())), "{text}");
    }

    #[test]
    fn a_full_file_moves_aside_and_the_two_stay_under_twice_the_limit() {
        let dir = folder("full");
        let mut log = Log::new(Some(dir.join(FILE)), "notchee".into());
        let line = "x".repeat(1000);
        for _ in 0..(3 * LIMIT / 1000) {
            log.append(&line);
        }
        let (new, old) = (size(&dir.join(FILE)), size(&dir.join(OLD)));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(old > 0 && old <= LIMIT && new <= LIMIT, "{new} {old}");
    }

    #[test]
    fn without_start_nothing_is_written() {
        assert!(LOG.get().is_none());
        write("[Test] goes nowhere");
    }
}
