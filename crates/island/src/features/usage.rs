//! Claude's, Codex's, Antigravity's and Grok Build's usage windows: read when a tool is used, when a window starts
//! over and when the Usage page opens, never on a beat, and only while the user asked for it.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};

use notchee_core::settings::Settings;
use notchee_core::usage::{
    Kept, Refresh, Tool, Usage, alerts, claude_org, claude_token, grok_token, kept_text, parse_antigravity,
    parse_claude, parse_claude_desktop, parse_codex, parse_grok, parse_kept, wanted,
};
use notchee_win::usage as source;
use notchee_win::window::post;
use windows::Win32::Foundation::{HANDLE, HWND, LRESULT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::HSTRING;

pub const WM_APP_USAGE: u32 = crate::app::ids::message("usage");

/// readings for the window thread; `false` marks one kept from the last launch.
static READY: Mutex<Vec<(Tool, Usage, bool)>> = Mutex::new(Vec::new());
/// the worker's inbox and the event that wakes it to look there.
static CONTROL: Mutex<Option<(Sender<Ask>, isize)>> = Mutex::new(None);

enum Ask {
    Wanted(Vec<Tool>),
    /// the Usage page opened: read every tool again, still at most once a minute each.
    Read,
    /// Claude Code finished a turn.
    TurnEnded(Tool),
    /// the user left the tool's desktop app, which doesn't show in its folder when it's used.
    Left(Tool),
    /// the screen came back on: what fell due while timeouts stood still in standby is read now.
    Woke,
}

thread_local! {
    /// the last reading per tool, which its next cards compare against.
    static LAST: RefCell<HashMap<Tool, Usage>> = RefCell::new(HashMap::new());
    /// tools showing a reading kept from the last launch; their first fresh one is still the baseline.
    static KEPT: RefCell<HashSet<Tool>> = RefCell::new(HashSet::new());
    /// the tool whose desktop app is in front.
    static FRONT: Cell<Option<Tool>> = const { Cell::new(None) };
}

fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// the last reading for `tool`, while it's read at all.
pub fn latest(tool: Tool) -> Option<Usage> {
    LAST.with_borrow(|l| l.get(&tool).cloned())
}

/// the Usage page came into view.
pub fn page_opened() {
    send(Ask::Read);
}

/// `tool` finished a turn; while its usage is read at all, it's read again soon.
pub fn turn_ended(tool: Tool) {
    send(Ask::TurnEnded(tool));
}

/// another window came to the front; leaving a tool's desktop app reads the tool again.
pub fn foreground_changed() {
    if !wanted(&crate::app::settings::current()).contains(&Tool::Codex) {
        return;
    }
    let front = notchee_win::process::of_window(notchee_win::window::foreground())
        .and_then(notchee_win::process::path)
        .and_then(|exe| Tool::of_app(&exe));
    if let Some(tool) = FRONT.replace(front).filter(|_| FRONT.get().is_none()) {
        send(Ask::Left(tool));
    }
}

/// the screen came back on, maybe after standby, where timeouts and timers don't count: a window that ended
/// meanwhile leaves the rings now, not hours later.
pub fn display_on() {
    send(Ask::Woke);
    if LAST.with_borrow(|l| !l.is_empty()) {
        crate::app::shell::with_scene(|s| s.usage_changed());
    }
}

fn send(ask: Ask) {
    if let Some((tx, event)) = CONTROL.lock().unwrap().as_ref()
        && tx.send(ask).is_ok()
    {
        // SAFETY: event is the worker's wake event, which is never closed.
        let _ = unsafe { SetEvent(HANDLE(*event as _)) };
    }
}

fn spawn(hwnd: HWND, on: Vec<Tool>) {
    // SAFETY: an unnamed auto-reset event with default security; it lives as long as the process.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else {
        notchee_win::report!("[Usage] can't create the wake event");
        return;
    };
    let (tx, rx) = mpsc::channel();
    let (raw, wake) = (hwnd.0 as isize, event.0 as isize);
    *CONTROL.lock().unwrap() = Some((tx, wake));
    let _ = std::thread::Builder::new().name("usage".into()).spawn(move || run(raw, wake, rx, on));
}

/// the change notifications for `tool`, each with whether it's for the desktop app's folder.
fn watch(tool: Tool) -> Vec<(HANDLE, bool)> {
    let dirs: Vec<PathBuf> = match tool {
        Tool::Claude => source::claude_activity().into_iter().collect(),
        Tool::Codex => source::codex_activity().into_iter().collect(),
        Tool::Antigravity => source::antigravity_activity().into_iter().collect(),
        Tool::Grok => source::grok_activity(),
    };
    // the Codex app appends to its session file without moving the file's write time; only the size tells.
    let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
    // the desktop app's note sits next to its caches, which change all the time below.
    let flat = if tool == Tool::Claude { source::claude_desktop_dirs() } else { Vec::new() };
    let deep = dirs.iter().map(|dir| (dir, true));
    deep.chain(flat.iter().map(|dir| (dir, false)))
        .filter_map(|(dir, below)| {
            // SAFETY: the path is a nul-terminated string that outlives the call.
            let h = unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), below, filter) }.ok()?;
            Some((h, !below))
        })
        .collect()
}

fn run(hwnd: isize, wake: isize, rx: Receiver<Ask>, mut on: Vec<Tool>) {
    let mut armed: Vec<Tool> = Vec::new();
    let mut watches: Vec<(Tool, HANDLE, bool)> = Vec::new();
    let mut refresh: HashMap<Tool, Refresh> = HashMap::new();
    let mut failed: HashMap<Tool, String> = HashMap::new();
    let mut kept: HashMap<Tool, Kept> = HashMap::new();
    loop {
        if on != armed {
            watches.retain(|&(tool, h, _)| {
                let keep = on.contains(&tool);
                if !keep {
                    // SAFETY: h is a change notification opened by `watch` and closed once, here.
                    let _ = unsafe { FindCloseChangeNotification(h) };
                }
                keep
            });
            refresh.retain(|tool, _| on.contains(tool));
            let added: Vec<Tool> = on.iter().copied().filter(|t| !armed.contains(t)).collect();
            if !added.is_empty() {
                kept = source::load_kept().map(|t| parse_kept(&t)).unwrap_or_default();
            }
            let now = unix();
            let mut shown = false;
            for tool in added {
                watches.extend(watch(tool).into_iter().map(|(h, desktop)| (tool, h, desktop)));
                let mut r = Refresh::new(tool);
                if let Some(k) = kept.get(&tool) {
                    r.resume(k, now);
                    if let Some(u) = &k.usage {
                        READY.lock().unwrap().push((tool, u.clone(), false));
                        shown = true;
                    }
                }
                r.want();
                refresh.insert(tool, r);
            }
            if shown {
                post(HWND(hwnd as _), WM_APP_USAGE, 0);
            }
            armed = on.clone();
        }
        let now = unix();
        if let Some((&tool, r)) = refresh.iter_mut().find(|(_, r)| r.due().is_some_and(|d| d <= now)) {
            let (usage, limited) = read(tool, &mut failed);
            let k = kept.entry(tool).or_default();
            let usage = usage.filter(|u| k.takes(u));
            r.read(now, usage.as_ref());
            if let Some(retry_after) = limited {
                r.hold(now, retry_after);
            }
            k.read = now;
            k.held = r.held();
            if let Some(u) = usage {
                k.seen = u.seen_at.unwrap_or(now);
                k.usage = Some(u.clone());
                READY.lock().unwrap().push((tool, u, true));
                post(HWND(hwnd as _), WM_APP_USAGE, 0);
            }
            source::save_kept(&kept_text(&kept));
            continue;
        }
        let next = refresh.values().filter_map(Refresh::due).min();
        let timeout = next.map_or(INFINITE, |d| (d.saturating_sub(now).min(86_400) * 1000) as u32);
        let handles: Vec<HANDLE> = std::iter::once(HANDLE(wake as _)).chain(watches.iter().map(|w| w.1)).collect();
        // SAFETY: every handle is the wake event or a change notification that stays open while waiting.
        let r = unsafe { WaitForMultipleObjects(&handles, false, timeout) };
        if r == WAIT_TIMEOUT {
            continue;
        }
        match r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize {
            0 => loop {
                match rx.try_recv() {
                    Ok(Ask::Wanted(v)) => on = v,
                    Ok(Ask::Read) => refresh.values_mut().for_each(Refresh::want),
                    Ok(Ask::TurnEnded(tool)) => {
                        if let Some(r) = refresh.get_mut(&tool) {
                            r.turn_ended();
                        }
                    }
                    Ok(Ask::Left(tool)) => {
                        if let Some(r) = refresh.get_mut(&tool) {
                            r.want();
                        }
                    }
                    Ok(Ask::Woke) => {}
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            },
            i if i <= watches.len() => {
                let (tool, h, desktop) = watches[i - 1];
                // the desktop app writes its folder all the time, which says nothing about the terminal's account.
                if !desktop || !claude_signed_in() {
                    refresh.entry(tool).or_insert_with(|| Refresh::new(tool)).want();
                }
                // SAFETY: h is an open change notification from `watch`.
                let _ = unsafe { FindNextChangeNotification(h) };
            }
            _ => {
                notchee_win::report!("[Usage] waiting failed; usage is no longer read");
                return;
            }
        }
    }
}

/// Claude Code's own sign-in is valid, so its account is the one that's read.
fn claude_signed_in() -> bool {
    let ms = unix() * 1000;
    source::claude_credentials().is_some_and(|c| claude_token(&c, ms).is_some())
}

/// the reading, and the seconds to wait (`Some(None)` when unsaid) when the service turned the read away.
fn read(tool: Tool, failed: &mut HashMap<Tool, String>) -> (Option<Usage>, Option<Option<u64>>) {
    let unparsed = || "the answer didn't parse".to_owned();
    let mut limited = None;
    let mut reason = |f: source::Failure| {
        if f.limited {
            limited = Some(f.retry_after);
        }
        f.reason
    };
    let result = match tool {
        Tool::Claude => {
            let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let credentials = source::claude_credentials().unwrap_or_default();
            match claude_token(&credentials, ms) {
                Some(token) => source::claude_usage(&token)
                    .map_err(&mut reason)
                    .and_then(|body| parse_claude(&body).ok_or_else(unparsed)),
                // only the terminal leaves a sign-in; the desktop app notes what's spent instead, maybe on another
                // account.
                None => source::claude_desktop_history()
                    .and_then(|text| parse_claude_desktop(&text, claude_org(&credentials, ms).as_deref(), unix()))
                    .ok_or_else(|| "no valid sign-in and no recent note from the desktop app".to_owned()),
            }
        }
        Tool::Codex => source::codex_exe()
            .ok_or_else(|| "codex isn't installed".to_owned())
            .and_then(|exe| source::codex_usage(&exe))
            .and_then(|line| parse_codex(&line, unix()).ok_or_else(unparsed)),
        Tool::Antigravity => source::antigravity_usage().and_then(|body| parse_antigravity(&body).ok_or_else(unparsed)),
        Tool::Grok => source::grok_credentials()
            .and_then(|c| grok_token(&c, unix()))
            .ok_or_else(|| "no valid sign-in".to_owned())
            .and_then(|token| source::grok_usage(&token).map_err(&mut reason))
            .and_then(|body| parse_grok(&body).ok_or_else(unparsed)),
    };
    let usage = match result {
        Ok(u) => {
            failed.remove(&tool);
            Some(u)
        }
        Err(e) => {
            if failed.get(&tool) != Some(&e) {
                notchee_win::report!("[Usage] {} not read: {e}", tool.name());
                failed.insert(tool, e);
            }
            None
        }
    };
    (usage, limited)
}

fn take(hwnd: HWND) {
    let ready = std::mem::take(&mut *READY.lock().unwrap());
    let notices = crate::app::settings::current().notices;
    let now = unix();
    let changed = !ready.is_empty();
    for (tool, usage, fresh) in ready {
        let before = LAST.with_borrow_mut(|l| l.insert(tool, usage.clone()));
        // a reading from the last launch only shows; cards compare fresh readings, the first one being the baseline.
        let baseline = KEPT.with_borrow_mut(|k| {
            if fresh {
                k.remove(&tool)
            } else {
                k.insert(tool);
                true
            }
        });
        let before = before.filter(|_| !baseline);
        for n in alerts(tool, before.as_ref(), &usage, notices.ai_usage, notices.step(), now) {
            crate::app::shell::with_scene(|s| s.notice(n));
            crate::app::topmost::check(hwnd);
        }
    }
    if changed {
        crate::app::shell::with_scene(|s| s.usage_changed());
    }
}

pub struct UsageCards;

impl crate::app::feature::Feature for UsageCards {
    fn start(&self, hwnd: HWND, settings: &Settings) {
        spawn(hwnd, wanted(settings));
        crate::app::router::on(WM_APP_USAGE, |hwnd, _, _| {
            take(hwnd);
            Some(LRESULT(0))
        });
    }

    fn settings(&self, _: HWND, settings: &Settings) {
        let on = wanted(settings);
        let dropped = LAST.with_borrow_mut(|l| {
            let before = l.len();
            l.retain(|tool, _| on.contains(tool));
            l.len() != before
        });
        if dropped {
            crate::app::shell::with_scene(|s| s.usage_changed());
        }
        send(Ask::Wanted(on));
    }
}
