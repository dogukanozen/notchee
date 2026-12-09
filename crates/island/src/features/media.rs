//! sources send bursty, duplicated events, so the whole session is reread after a quiet gap.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notchee_core::media::{Controls, NowPlaying, Presence, Source, SourcePicker, Status, Timeline, source_keys};
use notchee_win::window::post;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as RawStatus,
};
use windows::Storage::Streams::DataReader;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{IUnknown, Interface, Result, RuntimeType};

pub const WM_APP_MEDIA: u32 = crate::app::ids::message("media");

const QUIET: Duration = Duration::from_millis(80);
const MAX_WAIT: Duration = Duration::from_millis(300);
/// Chrome's session leaves the list for up to a second between YouTube videos.
const LINGER: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug)]
pub enum Command {
    TogglePlay,
    Next,
    Prev,
    NextSource,
    StepSource(bool),
    Seek(f32),
}

enum Msg {
    Changed,
    Command(Command),
    Open(bool),
    Renew(&'static str),
}

static LATEST: Mutex<Option<NowPlaying>> = Mutex::new(None);
static SOURCES: Mutex<Vec<(String, bool)>> = Mutex::new(Vec::new());
static TX: OnceLock<Sender<Msg>> = OnceLock::new();

pub fn latest() -> Option<NowPlaying> {
    LATEST.lock().unwrap().clone()
}

/// every media source's app id and whether it plays, for the mixer's order.
pub fn sources() -> Vec<(String, bool)> {
    SOURCES.lock().unwrap().clone()
}

pub fn command(c: Command) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Command(c));
    }
}

pub fn set_open(open: bool) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Open(open));
    }
}

/// the manager can go stale, serving an old session list with no events; a fresh one is compared at these moments.
pub fn renew(why: &'static str) {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Renew(why));
    }
}

/// unlock is the moment after a wake; the island also renews there, not just on its next open.
pub fn register(hwnd: HWND) {
    // SAFETY: hwnd is the island window, unregistered when it is destroyed.
    if let Err(e) = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } {
        notchee_win::report!("[Media] session notification unavailable: {e}");
    }
}

pub fn spawn(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("media".into()).spawn(move || {
        if let Err(e) = run(raw) {
            notchee_win::report!("[Media] media source failed to open: {e}");
        }
    });
}

struct Hooked {
    identity: usize,
    session: Session,
    tokens: [i64; 3],
}

fn identity(s: &Session) -> usize {
    s.cast::<IUnknown>().map(|u| u.as_raw() as usize).unwrap_or(0)
}

fn run(hwnd: isize) -> Result<()> {
    // SAFETY: initialises the windows runtime for this media thread before any media call.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let mgr = Manager::RequestAsync()?.join()?;
    let (tx, rx) = mpsc::channel();
    let _ = TX.set(tx.clone());
    let tokens = listen(&mgr, &tx)?;

    let mut w = Worker {
        mgr,
        tokens,
        tx: tx.clone(),
        hooked: Vec::new(),
        presence: Presence::new(LINGER),
        picker: SourcePicker::new(LINGER),
    };
    let _ = tx.send(Msg::Changed);

    loop {
        let deadline = [w.presence.deadline(), w.picker.deadline()].into_iter().flatten().min();
        let msg = match deadline {
            Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let change = match msg {
            Ok(Msg::Command(c)) => w.execute(c),
            Ok(Msg::Open(open)) => w.set_open(open),
            Ok(Msg::Renew(why)) => w.renew(why),
            Ok(Msg::Changed) => {
                let first = Instant::now();
                let mut change = None;
                while first.elapsed() < MAX_WAIT {
                    match rx.recv_timeout(QUIET) {
                        Ok(Msg::Changed) => {}
                        Ok(Msg::Command(c)) => change = w.execute(c).or(change),
                        Ok(Msg::Open(open)) => change = w.set_open(open).or(change),
                        Ok(Msg::Renew(why)) => change = w.renew(why).or(change),
                        Err(_) => break,
                    }
                }
                rehook(&w.mgr, &mut w.hooked, &w.tx);
                w.refresh().or(change)
            }
            Err(RecvTimeoutError::Timeout) => {
                let change = w.refresh();
                w.presence.poll(Instant::now()).or(change)
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        if let Some(np) = change {
            *LATEST.lock().unwrap() = np;
            post(HWND(hwnd as _), WM_APP_MEDIA, 0);
        }
    }
}

struct Worker {
    mgr: Manager,
    tokens: [i64; 2],
    tx: Sender<Msg>,
    hooked: Vec<Hooked>,
    presence: Presence,
    picker: SourcePicker,
}

impl Worker {
    fn sessions(&self) -> Vec<(Session, Source)> {
        sessions(&self.mgr)
    }

    fn shown_session(&self) -> Option<Session> {
        let shown = self.picker.shown()?;
        self.sessions().into_iter().find(|(_, src)| src.key == shown).map(|(s, _)| s)
    }

    fn set_open(&mut self, open: bool) -> Option<Option<NowPlaying>> {
        self.picker.set_open(open, Instant::now());
        if !open {
            return None;
        }
        self.renew("open")
    }

    fn renew(&mut self, why: &str) -> Option<Option<NowPlaying>> {
        let fresh = match Manager::RequestAsync().and_then(|op| op.join()) {
            Ok(m) => m,
            Err(e) => {
                notchee_win::report!("[Media] media manager renew failed ({why}): {e}");
                return None;
            }
        };
        let held: Vec<Source> = self.sessions().into_iter().map(|(_, s)| s).collect();
        let now: Vec<Source> = sessions(&fresh).into_iter().map(|(_, s)| s).collect();
        if held == now {
            return None;
        }
        let tokens = match listen(&fresh, &self.tx) {
            Ok(t) => t,
            Err(e) => {
                notchee_win::report!("[Media] media manager renew failed ({why}): {e}");
                return None;
            }
        };
        notchee_win::report!(
            "[Media] media manager stale ({why}): {} sessions, playing {} -> {} sessions, playing {}",
            held.len(),
            playing_keys(&held),
            now.len(),
            playing_keys(&now)
        );
        let _ = self.mgr.RemoveSessionsChanged(self.tokens[0]);
        let _ = self.mgr.RemoveCurrentSessionChanged(self.tokens[1]);
        self.mgr = fresh;
        self.tokens = tokens;
        rehook(&self.mgr, &mut self.hooked, &self.tx);
        self.refresh()
    }

    fn refresh(&mut self) -> Option<Option<NowPlaying>> {
        let now = Instant::now();
        let all = self.sessions();
        let sources: Vec<Source> = all.iter().map(|(_, s)| s.clone()).collect();
        *SOURCES.lock().unwrap() = sources.iter().map(|s| (s.app.clone(), s.playing)).collect();
        let system = self
            .mgr
            .GetCurrentSession()
            .ok()
            .and_then(|current| all.iter().find(|(s, _)| *s == current).map(|(_, src)| src.key.clone()));
        let shown = self.picker.pick(&sources, system.as_deref(), now).map(str::to_string);
        let np = shown
            .and_then(|app| all.iter().position(|(_, s)| s.key == app))
            .and_then(|i| read(&all[i].0, &all[i].1.key, sources.len(), i));
        self.presence.update(np, now)
    }

    fn execute(&mut self, c: Command) -> Option<Option<NowPlaying>> {
        let op = match c {
            Command::NextSource | Command::StepSource(_) => {
                let sources: Vec<Source> = self.sessions().into_iter().map(|(_, s)| s).collect();
                match c {
                    Command::StepSource(forward) => self.picker.step(&sources, forward),
                    _ => self.picker.cycle(&sources, true),
                };
                return self.refresh();
            }
            _ => self.shown_session()?,
        };
        if let Command::Seek(progress) = c {
            if !seek(&op, progress).is_ok_and(|ok| ok) {
                notchee_win::report!("[Media] seek failed");
                // the island assumed the new position; snap back to the real one.
                return Some(latest());
            }
            return None;
        }
        let op = match c {
            Command::TogglePlay => op.TryTogglePlayPauseAsync(),
            Command::Next => op.TrySkipNextAsync(),
            _ => op.TrySkipPreviousAsync(),
        };
        if let Err(e) = op.and_then(|op| op.join()) {
            notchee_win::report!("[Media] media command {c:?} failed: {e}");
        }
        None
    }
}

fn listen(mgr: &Manager, tx: &Sender<Msg>) -> Result<[i64; 2]> {
    Ok([mgr.SessionsChanged(&notify(tx))?, mgr.CurrentSessionChanged(&notify(tx))?])
}

fn sessions(mgr: &Manager) -> Vec<(Session, Source)> {
    let Ok(list) = mgr.GetSessions() else { return Vec::new() };
    let list: Vec<Session> = list.into_iter().collect();
    let apps: Vec<String> = list.iter().map(app_id).collect();
    list.into_iter()
        .zip(source_keys(&apps))
        .zip(apps)
        .map(|((s, key), app)| {
            let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|st| st == RawStatus::Playing);
            (s, Source { key, app, playing })
        })
        .collect()
}

fn playing_keys(sources: &[Source]) -> String {
    let keys: Vec<&str> = sources.iter().filter(|s| s.playing).map(|s| s.key.as_str()).collect();
    format!("[{}]", keys.join(", "))
}

fn seek(s: &Session, progress: f32) -> Result<bool> {
    let tl = s.GetTimelineProperties()?;
    let (start, end) = (tl.StartTime()?.Duration, tl.EndTime()?.Duration);
    let mut to = start + ((end - start) as f64 * progress as f64) as i64;
    let (lo, hi) = (tl.MinSeekTime()?.Duration, tl.MaxSeekTime()?.Duration);
    if hi > lo {
        to = to.clamp(lo, hi);
    }
    s.TryChangePlaybackPositionAsync(to)?.join()
}

fn app_id(s: &Session) -> String {
    s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default()
}

/// sessions are tracked by object, not app name, since a reopened app brings a new session under the same name.
fn rehook(mgr: &Manager, hooked: &mut Vec<Hooked>, tx: &Sender<Msg>) {
    let Ok(sessions) = mgr.GetSessions() else { return };
    let live: Vec<Session> = sessions.into_iter().collect();
    let ids: Vec<usize> = live.iter().map(identity).collect();
    hooked.retain(|h| {
        let keep = ids.contains(&h.identity);
        if !keep {
            let _ = h.session.RemoveMediaPropertiesChanged(h.tokens[0]);
            let _ = h.session.RemovePlaybackInfoChanged(h.tokens[1]);
            let _ = h.session.RemoveTimelinePropertiesChanged(h.tokens[2]);
        }
        keep
    });
    for (s, id) in live.into_iter().zip(ids) {
        if hooked.iter().any(|h| h.identity == id) {
            continue;
        }
        let tokens = (|| -> Result<[i64; 3]> {
            Ok([
                s.MediaPropertiesChanged(&notify(tx))?,
                s.PlaybackInfoChanged(&notify(tx))?,
                s.TimelinePropertiesChanged(&notify(tx))?,
            ])
        })();
        match tokens {
            Ok(tokens) => hooked.push(Hooked { identity: id, session: s, tokens }),
            Err(e) => notchee_win::report!("[Media] session listen failed ({}): {e}", app_id(&s)),
        }
    }
}

fn notify<S: RuntimeType + 'static, A: RuntimeType + 'static>(tx: &Sender<Msg>) -> TypedEventHandler<S, A> {
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        let _ = tx.send(Msg::Changed);
        Ok(())
    })
}

const FILETIME_UNIX_OFFSET: i64 = 116_444_736_000_000_000;

fn instant_of(filetime: i64, now: Instant) -> Instant {
    let wall = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let now_ft = FILETIME_UNIX_OFFSET + (wall.as_nanos() / 100) as i64;
    let age = Duration::from_nanos(((now_ft - filetime).clamp(0, 36_000_000_000)) as u64 * 100);
    now.checked_sub(age).unwrap_or(now)
}

fn read(s: &Session, key: &str, sources: usize, index: usize) -> Option<NowPlaying> {
    let now = Instant::now();
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let info = s.GetPlaybackInfo().ok()?;
    let status = match info.PlaybackStatus().ok()? {
        RawStatus::Playing => Status::Playing,
        RawStatus::Paused => Status::Paused,
        _ => Status::Stopped,
    };
    let rate = info.PlaybackRate().and_then(|r| r.Value()).ok().map(|v| v as f32);
    let timeline = s.GetTimelineProperties().ok().and_then(|tl| {
        let start = tl.StartTime().ok()?.Duration;
        let end = tl.EndTime().ok()?.Duration;
        let pos = tl.Position().ok()?.Duration;
        let at = tl.LastUpdatedTime().map(|t| instant_of(t.UniversalTime, now)).unwrap_or(now);
        Timeline::new((end - start) as f32 / 1e7, (pos - start) as f32 / 1e7, rate, status, at)
    });
    let controls = info
        .Controls()
        .map(|c| Controls {
            play: c.IsPlayEnabled().unwrap_or(false),
            pause: c.IsPauseEnabled().unwrap_or(false),
            next: c.IsNextEnabled().unwrap_or(false),
            prev: c.IsPreviousEnabled().unwrap_or(false),
            seek: c.IsPlaybackPositionEnabled().unwrap_or(false),
        })
        .unwrap_or_default();
    Some(NowPlaying {
        source: key.to_string(),
        app: app_id(s),
        title: props.Title().map(|h| h.to_string()).unwrap_or_default(),
        artist: props.Artist().map(|h| h.to_string()).unwrap_or_default(),
        status,
        timeline,
        controls,
        cover: props.Thumbnail().ok().and_then(|r| read_cover(&r).ok()),
        sources,
        index,
    })
}

fn read_cover(r: &windows::Storage::Streams::IRandomAccessStreamReference) -> Result<Arc<[u8]>> {
    let stream = r.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf)?;
    Ok(buf.into())
}

pub struct Media;

impl crate::app::feature::Feature for Media {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        use windows::Win32::UI::WindowsAndMessaging::{
            PBT_APMRESUMEAUTOMATIC, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK,
        };
        spawn(hwnd);
        register(hwnd);
        crate::app::router::on(WM_APP_MEDIA, |_, _, _| {
            crate::app::shell::with_scene(|s| s.media(latest()));
            Some(windows::Win32::Foundation::LRESULT(0))
        });
        crate::app::router::on(WM_POWERBROADCAST, |_, wparam, _| {
            if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC {
                renew("resume");
            }
            Some(windows::Win32::Foundation::LRESULT(1))
        });
        crate::app::router::on(WM_WTSSESSION_CHANGE, |_, wparam, _| {
            if wparam.0 as u32 == WTS_SESSION_UNLOCK {
                renew("unlock");
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }

    fn explorer_restarted(&self, _: HWND) {
        renew("explorer");
    }
}
