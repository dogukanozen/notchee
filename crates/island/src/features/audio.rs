//! runs on its own MTA thread; `wParam` 1 on `WM_APP_VOLUME` marks an external change. The mixer's app volumes
//! are read when asked, not watched.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Instant;

use notchee_core::meter::{self, BARS, Meter, Reopen, Spectrum};
use notchee_core::mixer::AppVolume;
use notchee_core::volume::Volume;
use notchee_win::window::post;
use windows::Win32::Foundation::{E_FAIL, HWND, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::*;

pub const WM_APP_VOLUME: u32 = crate::app::ids::message("audio.volume");
pub const WM_APP_METER: u32 = crate::app::ids::message("audio.meter");
pub const WM_APP_MIXER: u32 = crate::app::ids::message("audio.mixer");

/// event context of our own changes, so their notifications aren't counted as external.
const OURS: GUID = GUID::from_u128(0x6f1d_2b7a_4c1e_4f0b_9a8e_d3c2_51b7_e04a);

enum Cmd {
    Set(f32),
    ToggleMute,
    Rebind,
    Meter(bool),
    Spectrum,
    Apps,
    SetApp(String, f32),
    MuteApp(String, bool),
}

static SPECTRUM: AtomicBool = AtomicBool::new(false);

pub fn set_spectrum(on: bool) {
    if SPECTRUM.swap(on, Ordering::Relaxed) != on {
        send(Cmd::Spectrum);
    }
}

static LATEST: Mutex<Option<Volume>> = Mutex::new(None);
static TX: Mutex<Option<Sender<Cmd>>> = Mutex::new(None);
static LEVELS: Mutex<[f32; BARS]> = Mutex::new([0.0; BARS]);
static APPS: Mutex<Vec<AppVolume>> = Mutex::new(Vec::new());
/// coalesces posts so a busy window doesn't build up a queue.
static METER_POSTED: AtomicBool = AtomicBool::new(false);
/// `1.0f32` as bits until the settings arrive.
static SENSITIVITY: AtomicU32 = AtomicU32::new(0x3F80_0000);

pub fn latest() -> Option<Volume> {
    *LATEST.lock().unwrap()
}

pub fn levels() -> [f32; BARS] {
    METER_POSTED.store(false, Ordering::Relaxed);
    let k = f32::from_bits(SENSITIVITY.load(Ordering::Relaxed));
    LEVELS.lock().unwrap().map(|l| meter::react(l, k))
}

pub fn set_sensitivity(k: f32) {
    SENSITIVITY.store(k.to_bits(), Ordering::Relaxed);
}

pub fn meter(on: bool) {
    send(Cmd::Meter(on));
}

pub fn set_level(level: f32) {
    send(Cmd::Set(level.clamp(0.0, 1.0)));
}

pub fn toggle_mute() {
    send(Cmd::ToggleMute);
}

pub fn apps() -> Vec<AppVolume> {
    APPS.lock().unwrap().clone()
}

pub fn mute_app(app: &str, on: bool) {
    send(Cmd::MuteApp(app.to_owned(), on));
}

pub fn refresh_apps() {
    send(Cmd::Apps);
}

/// sets every sound session of `app` (an exe file name) and unmutes them, as the Windows mixer does.
pub fn set_app(app: &str, level: f32) {
    send(Cmd::SetApp(app.to_owned(), level.clamp(0.0, 1.0)));
}

fn send(c: Cmd) {
    if let Some(tx) = TX.lock().unwrap().as_ref() {
        let _ = tx.send(c);
    }
}

fn publish(hwnd: isize, v: Volume, external: bool) {
    *LATEST.lock().unwrap() = Some(v);
    post(HWND(hwnd as _), WM_APP_VOLUME, external as usize);
}

pub fn spawn(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    let (tx, rx) = mpsc::channel();
    *TX.lock().unwrap() = Some(tx.clone());
    let _ = std::thread::Builder::new().name("audio".into()).spawn(move || {
        if let Err(e) = run(raw, tx, rx) {
            notchee_win::report!("[Audio] audio source failed to open: {e}");
        }
    });
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback {
    hwnd: isize,
}

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: core audio passes a valid notification or null, which as_ref turns into none.
        if let Some(d) = unsafe { data.as_ref() } {
            publish(
                self.hwnd,
                Volume { level: d.fMasterVolume, muted: d.bMuted.as_bool() },
                d.guidEventContext != OURS,
            );
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatch {
    tx: Sender<Cmd>,
}

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            let _ = self.tx.send(Cmd::Rebind);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

struct Bound {
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
    meter: Option<(IAudioMeterInformation, usize)>,
    sessions: Option<IAudioSessionManager2>,
}

struct Session {
    path: String,
    volume: ISimpleAudioVolume,
    active: bool,
}

/// the system sounds and this process are left out; so are sessions whose process can't be opened.
fn sessions(manager: &IAudioSessionManager2) -> Result<Vec<Session>> {
    let me = std::process::id();
    let mut out = Vec::new();
    // SAFETY: the manager and every session are used on the audio thread that activated them.
    unsafe {
        let list = manager.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let Ok(control) = list.GetSession(i) else { continue };
            let Ok(c2) = control.cast::<IAudioSessionControl2>() else { continue };
            if c2.IsSystemSoundsSession() == S_OK {
                continue;
            }
            let state = c2.GetState()?;
            let pid = c2.GetProcessId().unwrap_or(0);
            if state == AudioSessionStateExpired || pid == 0 || pid == me {
                continue;
            }
            let (Some(path), Ok(volume)) = (notchee_win::process::path(pid), control.cast::<ISimpleAudioVolume>())
            else {
                continue;
            };
            out.push(Session { path, volume, active: state == AudioSessionStateActive });
        }
    }
    Ok(out)
}

fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// one entry per exe, unsorted; its level is a playing session's, since an app can leave idle sessions at old
/// levels.
fn read_apps(manager: &IAudioSessionManager2, names: &mut HashMap<String, String>) -> Vec<AppVolume> {
    let mut apps: Vec<AppVolume> = Vec::new();
    for s in sessions(manager)
        .inspect_err(|e| notchee_win::report!("[Audio] app volumes failed to read: {e}"))
        .unwrap_or_default()
    {
        // SAFETY: the session's volume is used on the audio thread that read it.
        let volume = unsafe {
            Volume {
                level: s.volume.GetMasterVolume().unwrap_or(1.0),
                muted: s.volume.GetMute().map(|m| m.as_bool()).unwrap_or(false),
            }
        };
        let app = file_name(&s.path);
        match apps.iter_mut().find(|a| a.app.eq_ignore_ascii_case(app)) {
            Some(a) if s.active && !a.active => (a.volume, a.active) = (volume, true),
            Some(_) => {}
            None => {
                let name =
                    names.entry(s.path.to_lowercase()).or_insert_with(|| notchee_win::process::name(&s.path)).clone();
                apps.push(AppVolume { app: app.to_owned(), name, volume, active: s.active });
            }
        }
    }
    apps
}

fn write_app(manager: &IAudioSessionManager2, app: &str, level: f32) {
    for s in sessions(manager).unwrap_or_default().iter().filter(|s| file_name(&s.path).eq_ignore_ascii_case(app)) {
        // SAFETY: the session's volume is used on the audio thread that read it and OURS is a static guid.
        unsafe {
            let _ = s.volume.SetMasterVolume(level, &OURS);
            if s.volume.GetMute().is_ok_and(|m| m.as_bool()) {
                let _ = s.volume.SetMute(false, &OURS);
            }
        }
    }
}

fn mute_app_sessions(manager: &IAudioSessionManager2, app: &str, on: bool) {
    for s in sessions(manager).unwrap_or_default().iter().filter(|s| file_name(&s.path).eq_ignore_ascii_case(app)) {
        // SAFETY: the session's volume is used on the audio thread that read it and OURS is a static guid.
        let _ = unsafe { s.volume.SetMute(on, &OURS) };
    }
}

/// `asked` posts even an unchanged list, since the mixer waits for it to open.
fn publish_apps(hwnd: isize, apps: Vec<AppVolume>, asked: bool) {
    let mut shown = APPS.lock().unwrap();
    if asked || *shown != apps {
        *shown = apps;
        post(HWND(hwnd as _), WM_APP_MIXER, 0);
    }
}

fn peaks(b: &Bound) -> Option<(f32, f32)> {
    let (meter, channels) = b.meter.as_ref()?;
    let mut buf = [0.0f32; 2];
    let n = (*channels).clamp(1, 2);
    // SAFETY: the slice is limited to the channel count the meter reported.
    unsafe { meter.GetChannelsPeakValues(&mut buf[..n]).ok()? };
    Some((buf[0], buf[n - 1]))
}

impl Drop for Bound {
    fn drop(&mut self) {
        // SAFETY: callback is the one registered on this endpoint in bind.
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

fn bind(devices: &IMMDeviceEnumerator, hwnd: isize) -> Result<Bound> {
    // SAFETY: the thread is com-initialized in run and every interface is used on it.
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        let callback: IAudioEndpointVolumeCallback = VolumeCallback { hwnd }.into();
        endpoint.RegisterControlChangeNotify(&callback)?;
        let v = Volume { level: endpoint.GetMasterVolumeLevelScalar()?, muted: endpoint.GetMute()?.as_bool() };
        publish(hwnd, v, false);
        let meter = device
            .Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
            .and_then(|m| {
                let n = m.GetMeteringChannelCount()? as usize;
                Ok((m, n))
            })
            .inspect_err(|e| notchee_win::report!("[Audio] peak meter failed to open: {e}"))
            .ok();
        let sessions = device
            .Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
            .inspect_err(|e| notchee_win::report!("[Audio] app volumes failed to open: {e}"))
            .ok();
        Ok(Bound { endpoint, callback, meter, sessions })
    }
}

/// only 32-bit float mixes are supported; shared mode practically always uses that.
struct Loopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    rate: u32,
}

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

impl Loopback {
    fn open(devices: &IMMDeviceEnumerator) -> Result<Self> {
        // SAFETY: format points to the mix format until it is freed once below; the extensible field is only read when the tag says it exists.
        unsafe {
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let f = format.read_unaligned();
            let (bits, tag, channels, rate) = (f.wBitsPerSample, f.wFormatTag, f.nChannels, f.nSamplesPerSec);
            let float = bits == 32
                && (tag == WAVE_FORMAT_IEEE_FLOAT
                    || (tag == WAVE_FORMAT_EXTENSIBLE
                        && std::ptr::addr_of!((*format.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat).read_unaligned()
                            == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT));
            let init = if float {
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, format, None)
            } else {
                Err(Error::new(E_FAIL, format!("mix format is not float ({bits} bit, tag {tag})")))
            };
            CoTaskMemFree(Some(format as _));
            init?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, channels: channels.max(1) as usize, rate })
        }
    }

    fn drain(&self, spectrum: &mut Spectrum) -> Result<usize> {
        let mut total = 0;
        // SAFETY: GetBuffer hands frames of interleaved f32 samples for self.channels, read before the matching ReleaseBuffer.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    spectrum.feed(std::iter::repeat_n(0.0, n));
                } else {
                    let samples = std::slice::from_raw_parts(data.cast::<f32>(), n * self.channels);
                    let c = self.channels;
                    spectrum.feed(samples.chunks_exact(c).map(|f| if c > 1 { (f[0] + f[1]) * 0.5 } else { f[0] }));
                }
                self.capture.ReleaseBuffer(frames)?;
                total += n;
            }
        }
        Ok(total)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        // SAFETY: the client was started in open and is stopped once here.
        let _ = unsafe { self.client.Stop() };
    }
}

enum Source {
    Peak(Meter),
    Spectrum(Spectrum, Loopback),
}

impl Source {
    fn open(devices: &IMMDeviceEnumerator) -> Self {
        if SPECTRUM.load(Ordering::Relaxed) {
            match Loopback::open(devices) {
                Ok(l) => return Self::Spectrum(Spectrum::new(l.rate), l),
                Err(e) => notchee_win::report!("[Audio] spectrum failed to open, using the peak meter: {e}"),
            }
        }
        Self::Peak(Meter::default())
    }

    fn levels(&self) -> [f32; BARS] {
        match self {
            Self::Peak(m) => m.levels(),
            Self::Spectrum(s, _) => s.levels(),
        }
    }

    /// fails when the capture broke off, as when the device's format changes; it stays silent until opened again.
    fn read(&mut self, bound: Option<&Bound>) -> Result<[f32; BARS]> {
        Ok(match self {
            Self::Peak(m) => {
                let (left, right) = bound.and_then(peaks).unwrap_or_default();
                m.push(left, right)
            }
            Self::Spectrum(s, l) => {
                // loopback sends no packets while nothing plays; that gap counts as silence.
                if l.drain(s)? == 0 {
                    s.feed(std::iter::repeat_n(0.0, (l.rate as f32 * meter::INTERVAL.as_secs_f32()) as usize));
                }
                s.push()
            }
        })
    }
}

fn publish_levels(hwnd: isize, levels: [f32; BARS]) {
    *LEVELS.lock().unwrap() = levels;
    if !METER_POSTED.swap(true, Ordering::Relaxed) {
        post(HWND(hwnd as _), WM_APP_METER, 0);
    }
}

fn run(hwnd: isize, tx: Sender<Cmd>, rx: Receiver<Cmd>) -> Result<()> {
    // SAFETY: initialises com for this audio thread before any audio call.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    // SAFETY: com is initialized on this thread just above.
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let watch: IMMNotificationClient = DeviceWatch { tx }.into();
    // SAFETY: watch lives until it is unregistered at the end of run.
    unsafe { devices.RegisterEndpointNotificationCallback(&watch)? };
    let mut bound = bind(&devices, hwnd).inspect_err(|e| notchee_win::report!("[Audio] no audio device: {e}")).ok();
    let mut metering: Option<(Source, Instant)> = None;
    let mut reopen = Reopen::default();
    let mut names = HashMap::new();

    loop {
        let first = match &metering {
            Some((_, next)) => match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => break,
            },
        };
        let Some(first) = first else {
            if let Some((m, next)) = &mut metering {
                if reopen.take(Instant::now()) {
                    // the peak meter and the volume hang on the same device, so all of it is bound again.
                    drop(bound.take());
                    bound =
                        bind(&devices, hwnd).inspect_err(|e| notchee_win::report!("[Audio] no audio device: {e}")).ok();
                    *m = Source::open(&devices);
                }
                let before = m.levels();
                let levels = m.read(bound.as_ref()).unwrap_or_else(|e| {
                    notchee_win::report!("[Audio] sound capture broke off: {e}");
                    *m = Source::Peak(Meter::default());
                    reopen.broke(Instant::now());
                    m.levels()
                });
                if levels != before {
                    publish_levels(hwnd, levels);
                }
                let now = Instant::now();
                *next = (*next + meter::INTERVAL).max(now);
            }
            continue;
        };
        // drags send dozens of positions a second; only the last one is applied.
        let mut cmds = vec![first];
        cmds.extend(rx.try_iter());
        let last_set = cmds.iter().rposition(|c| matches!(c, Cmd::Set(_)));
        let last_app = cmds.iter().rposition(|c| matches!(c, Cmd::SetApp(..)));
        let asked = cmds.iter().any(|c| matches!(c, Cmd::Apps));
        let read = asked || last_app.is_some() || cmds.iter().any(|c| matches!(c, Cmd::MuteApp(..)));
        for (i, c) in cmds.into_iter().enumerate() {
            match c {
                Cmd::Rebind => {
                    reopen.cancel();
                    drop(bound.take());
                    bound =
                        bind(&devices, hwnd).inspect_err(|e| notchee_win::report!("[Audio] no audio device: {e}")).ok();
                    if let Some((source, _)) = &mut metering {
                        *source = Source::open(&devices);
                    }
                }
                Cmd::Spectrum => {
                    if let Some((source, _)) = &mut metering {
                        *source = Source::open(&devices);
                    }
                }
                Cmd::Set(level) if Some(i) == last_set => {
                    if let Some(b) = &bound {
                        // SAFETY: the endpoint is used on the thread that bound it and OURS is a static guid.
                        let _ = unsafe { b.endpoint.SetMasterVolumeLevelScalar(level, &OURS) };
                    }
                }
                Cmd::ToggleMute => {
                    if let Some(b) = &bound {
                        // SAFETY: the endpoint is used on the thread that bound it and OURS is a static guid.
                        unsafe {
                            let muted = b.endpoint.GetMute().map(|m| m.as_bool()).unwrap_or(false);
                            let _ = b.endpoint.SetMute(!muted, &OURS);
                        }
                    }
                }
                Cmd::Meter(on) => {
                    if on != metering.is_some() {
                        metering = on.then(|| (Source::open(&devices), Instant::now()));
                    }
                }
                Cmd::SetApp(app, level) if Some(i) == last_app => {
                    if let Some(m) = bound.as_ref().and_then(|b| b.sessions.as_ref()) {
                        write_app(m, &app, level);
                    }
                }
                Cmd::MuteApp(app, on) => {
                    if let Some(m) = bound.as_ref().and_then(|b| b.sessions.as_ref()) {
                        mute_app_sessions(m, &app, on);
                    }
                }
                Cmd::Set(_) | Cmd::SetApp(..) | Cmd::Apps => {}
            }
        }
        if read {
            let apps = bound.as_ref().and_then(|b| b.sessions.as_ref()).map(|m| read_apps(m, &mut names));
            publish_apps(hwnd, apps.unwrap_or_default(), asked);
        }
    }
    // SAFETY: watch is the callback registered at the start of run.
    let _ = unsafe { devices.UnregisterEndpointNotificationCallback(&watch) };
    Ok(())
}

pub struct Audio;

impl crate::app::feature::Feature for Audio {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        spawn(hwnd);
        crate::app::router::on(WM_APP_VOLUME, |hwnd, wparam, _| {
            let external = wparam.0 != 0;
            if external {
                crate::features::osd::changed();
            }
            crate::app::shell::with_scene(|s| s.volume(latest(), external));
            if external {
                crate::app::topmost::check(hwnd);
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
        crate::app::router::on(WM_APP_MIXER, |_, _, _| {
            crate::app::shell::with_scene(|s| s.apps(apps()));
            Some(windows::Win32::Foundation::LRESULT(0))
        });
        crate::app::router::on(WM_APP_METER, |_, _, _| {
            crate::app::shell::with_scene(|s| s.levels(levels()));
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }
}
