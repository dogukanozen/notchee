#![allow(clippy::undocumented_unsafe_blocks)]
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{HSTRING, IUnknown, Interface, Ref, Result};

const FILETIME_UNIX_OFFSET: i64 = 116_444_736_000_000_000;

fn now_filetime() -> i64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    FILETIME_UNIX_OFFSET + (d.as_nanos() / 100) as i64
}

fn secs(ticks: i64) -> f64 {
    ticks as f64 / 1e7
}

#[derive(Default)]
struct Counts {
    sessions: AtomicU32,
    current: AtomicU32,
    media: AtomicU32,
    playback: AtomicU32,
    timeline: AtomicU32,
}

struct Probe {
    start: Instant,
    counts: Counts,
    last: Mutex<HashMap<String, Instant>>,
    hooked: Mutex<Vec<(Session, i64, i64, i64)>>,
}

impl Probe {
    fn log(&self, tag: &str, app: &str, msg: &str) {
        let t = self.start.elapsed().as_secs_f64();
        let key = format!("{tag}|{app}");
        let gap = {
            let mut last = self.last.lock().unwrap();
            let now = Instant::now();
            let gap = last.get(&key).map(|p| now.duration_since(*p).as_millis());
            last.insert(key, now);
            gap
        };
        let gap = gap.map(|g| format!(" (+{g} ms)")).unwrap_or_default();
        println!("[{t:8.3}] {tag:<9} {app}{gap} {msg}");
    }
}

fn app_id(s: &Session) -> String {
    let app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_else(|_| "?".into());
    let id = s.cast::<IUnknown>().map(|u| u.as_raw() as usize).unwrap_or(0);
    format!("{app}#{:05x}", id & 0xfffff)
}

fn image_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() > 24 && b.starts_with(b"\x89PNG") {
        let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = b[i + 1];
            let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            if (0xC0..=0xCF).contains(&m) && m != 0xC4 && m != 0xC8 && m != 0xCC {
                let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
                let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
                return Some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}

fn thumb(r: &IRandomAccessStreamReference) -> Result<String> {
    let t0 = Instant::now();
    let stream = r.OpenReadAsync()?.join()?;
    let ctype = stream.ContentType()?.to_string();
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf)?;
    let dims = image_dims(&buf).map(|(w, h)| format!("{w}x{h}")).unwrap_or("?".into());
    let magic: String = buf.iter().take(4).map(|b| format!("{b:02X}")).collect();
    // NOTCHEE_PROBE_THUMBS writes cover images to that folder.
    let hash = buf.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    let hash = format!("{:08x}", hash as u32);
    if let Some(dir) = std::env::var_os("NOTCHEE_PROBE_THUMBS") {
        let ext = if buf.starts_with(b"\x89PNG") { "png" } else { "jpg" };
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{hash}.{ext}")), &buf);
    }
    Ok(format!("{ctype} {size} B {dims} #{hash} magic={magic} in {} ms", t0.elapsed().as_millis()))
}

fn dump_media(p: &Probe, s: &Session) {
    let app = app_id(s);
    let t0 = Instant::now();
    let props = match s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) {
        Ok(v) => v,
        Err(e) => return p.log("media", &app, &format!("ERR {e}")),
    };
    let get = |r: Result<HSTRING>| r.map(|h| h.to_string()).unwrap_or_else(|e| format!("ERR {e}"));
    let ptype = props.PlaybackType().and_then(|r| r.Value()).map(|v| format!("{v:?}")).unwrap_or("-".into());
    p.log(
        "media",
        &app,
        &format!(
            "title={:?} artist={:?} album={:?} albumArtist={:?} subtitle={:?} track={}/{} genres={} type={ptype} in {} ms",
            get(props.Title()),
            get(props.Artist()),
            get(props.AlbumTitle()),
            get(props.AlbumArtist()),
            get(props.Subtitle()),
            props.TrackNumber().unwrap_or(-1),
            props.AlbumTrackCount().unwrap_or(-1),
            props.Genres().and_then(|g| g.Size()).unwrap_or(0),
            t0.elapsed().as_millis()
        ),
    );
    match props.Thumbnail() {
        Ok(r) => match thumb(&r) {
            Ok(m) => p.log("thumb", &app, &m),
            Err(e) => p.log("thumb", &app, &format!("ERR {e}")),
        },
        Err(_) => p.log("thumb", &app, "none"),
    }
}

fn dump_playback(p: &Probe, s: &Session) {
    let app = app_id(s);
    let Ok(info) = s.GetPlaybackInfo() else {
        return p.log("playback", &app, "ERR");
    };
    let status = info.PlaybackStatus().map(|v| format!("{v:?}")).unwrap_or("?".into());
    let rate = info.PlaybackRate().and_then(|r| r.Value()).map(|v| format!("{v}")).unwrap_or("-".into());
    let ptype = info.PlaybackType().and_then(|r| r.Value()).map(|v| format!("{v:?}")).unwrap_or("-".into());
    let ctl = info.Controls().ok().map(|c| {
        let f = |b: Result<bool>, n: &'static str| if b.unwrap_or(false) { n } else { "" };
        [
            f(c.IsPlayEnabled(), "play"),
            f(c.IsPauseEnabled(), "pause"),
            f(c.IsPlayPauseToggleEnabled(), "toggle"),
            f(c.IsNextEnabled(), "next"),
            f(c.IsPreviousEnabled(), "prev"),
            f(c.IsPlaybackPositionEnabled(), "seek"),
            f(c.IsShuffleEnabled(), "shuffle"),
            f(c.IsRepeatEnabled(), "repeat"),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(",")
    });
    p.log(
        "playback",
        &app,
        &format!("status={status} rate={rate} type={ptype} controls=[{}]", ctl.unwrap_or_default()),
    );
}

fn dump_timeline(p: &Probe, s: &Session) {
    let app = app_id(s);
    let Ok(tl) = s.GetTimelineProperties() else {
        return p.log("timeline", &app, "ERR");
    };
    let d = |r: Result<windows::Foundation::TimeSpan>| r.map(|t| secs(t.Duration)).unwrap_or(f64::NAN);
    let updated = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);
    let age = if updated > 0 { secs(now_filetime() - updated) } else { f64::NAN };
    p.log(
        "timeline",
        &app,
        &format!(
            "start={:.2} end={:.2} pos={:.2} seek=[{:.2}..{:.2}] updated {age:.2}s ago",
            d(tl.StartTime()),
            d(tl.EndTime()),
            d(tl.Position()),
            d(tl.MinSeekTime()),
            d(tl.MaxSeekTime()),
        ),
    );
}

fn hook(p: &Arc<Probe>, s: &Session) -> Result<()> {
    let app = app_id(s);
    if p.hooked.lock().unwrap().iter().any(|(h, ..)| app_id(h) == app) {
        return Ok(());
    }
    let pm = p.clone();
    let m = s.MediaPropertiesChanged(&TypedEventHandler::new(move |s: Ref<Session>, _| {
        pm.counts.media.fetch_add(1, Ordering::Relaxed);
        if let Some(s) = s.as_ref() {
            dump_media(&pm, s);
        }
        Ok(())
    }))?;
    let pp = p.clone();
    let b = s.PlaybackInfoChanged(&TypedEventHandler::new(move |s: Ref<Session>, _| {
        pp.counts.playback.fetch_add(1, Ordering::Relaxed);
        if let Some(s) = s.as_ref() {
            dump_playback(&pp, s);
        }
        Ok(())
    }))?;
    let pt = p.clone();
    let t = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |s: Ref<Session>, _| {
        pt.counts.timeline.fetch_add(1, Ordering::Relaxed);
        if let Some(s) = s.as_ref() {
            dump_timeline(&pt, s);
        }
        Ok(())
    }))?;
    p.hooked.lock().unwrap().push((s.clone(), m, b, t));
    Ok(())
}

fn scan(p: &Arc<Probe>, mgr: &Manager) -> Result<()> {
    let current = mgr.GetCurrentSession().ok().map(|s| app_id(&s));
    p.log("current", current.as_deref().unwrap_or("-"), "");
    for s in mgr.GetSessions()? {
        dump_media(p, &s);
        dump_playback(p, &s);
        dump_timeline(p, &s);
        hook(p, &s)?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let run_secs: u64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(60);
    // `--seek <sec>`: seeks the system's current session to measure the source's response.
    let seek: Option<f64> = args.iter().position(|a| a == "--seek").and_then(|i| args.get(i + 1)?.parse().ok());
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };

    let p = Arc::new(Probe {
        start: Instant::now(),
        counts: Counts::default(),
        last: Mutex::new(HashMap::new()),
        hooked: Mutex::new(Vec::new()),
    });

    let t0 = Instant::now();
    let mgr = Manager::RequestAsync()?.join()?;
    p.log("manager", "-", &format!("ready in {} ms", t0.elapsed().as_millis()));
    scan(&p, &mgr)?;

    let ps = p.clone();
    let mgr_s = mgr.clone();
    mgr.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        ps.counts.sessions.fetch_add(1, Ordering::Relaxed);
        let ids: Vec<String> =
            mgr_s.GetSessions().map(|v| v.into_iter().map(|s| app_id(&s)).collect()).unwrap_or_default();
        ps.log("sessions", "-", &format!("{ids:?}"));
        if let Ok(v) = mgr_s.GetSessions() {
            for s in v {
                let _ = hook(&ps, &s);
            }
        }
        Ok(())
    }))?;
    let pc = p.clone();
    let mgr_c = mgr.clone();
    mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        pc.counts.current.fetch_add(1, Ordering::Relaxed);
        let cur = mgr_c.GetCurrentSession().ok().map(|s| app_id(&s));
        pc.log("current", cur.as_deref().unwrap_or("-"), "");
        Ok(())
    }))?;

    if let Some(to) = seek {
        let s = mgr.GetCurrentSession()?;
        let t = Instant::now();
        let ok = s.TryChangePlaybackPositionAsync((to * 1e7) as i64)?.join();
        p.log("seek", &app_id(&s), &format!("-> {to:.2}s = {ok:?} in {} ms", t.elapsed().as_millis()));
    }

    println!("listening {run_secs}s — play/pause/skip/seek in different players");
    std::thread::sleep(Duration::from_secs(run_secs));

    let c = &p.counts;
    println!(
        "\nevents in {run_secs}s: sessions={} current={} media={} playback={} timeline={}",
        c.sessions.load(Ordering::Relaxed),
        c.current.load(Ordering::Relaxed),
        c.media.load(Ordering::Relaxed),
        c.playback.load(Ordering::Relaxed),
        c.timeline.load(Ordering::Relaxed),
    );
    for (s, m, b, t) in p.hooked.lock().unwrap().drain(..) {
        let _ = s.RemoveMediaPropertiesChanged(m);
        let _ = s.RemovePlaybackInfoChanged(b);
        let _ = s.RemoveTimelinePropertiesChanged(t);
    }
    Ok(())
}
