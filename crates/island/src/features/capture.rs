//! which apps use the microphone and camera. The microphone is read from the audio sessions on capture devices,
//! whose events wake a thread of its own; newer builds (26300 measured) stopped updating the consent store for it.
//! The camera comes from Media Foundation's sensor activity reports, which name each streaming process; the consent
//! store stopped updating for the camera as well.
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};

use notchee_core::capture::{Capture, Dot};
use notchee_win::window::post;
use windows::Win32::Foundation::{HWND, LRESULT, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::core::{BOOL, GUID, Interface, PCWSTR, Ref, Result, implement};

const WM_APP_CAPTURE: u32 = crate::app::ids::message("capture");

static LATEST: Mutex<Option<Capture>> = Mutex::new(None);
static STARTED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// what the window thread last saw; `None` until the first read, which is the baseline and brings no card.
    static SEEN: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

/// the watchers start on first use and then stay: they sleep until Windows reports a change.
fn spawn(hwnd: HWND) {
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let raw = hwnd.0 as isize;
    std::thread::spawn(move || {
        if let Err(e) = watch_mic(HWND(raw as _)) {
            notchee_win::report!("[Capture] microphone watch failed: {e}");
        }
    });
    std::thread::spawn(move || {
        if let Err(e) = watch_camera(HWND(raw as _)) {
            notchee_win::report!("[Capture] camera watch failed: {e}");
        }
    });
}

fn publish(hwnd: HWND, update: impl FnOnce(&mut Capture)) {
    let changed = {
        let mut latest = LATEST.lock().unwrap();
        let mut next = latest.clone().unwrap_or_default();
        update(&mut next);
        let changed = latest.as_ref() != Some(&next);
        *latest = Some(next);
        changed
    };
    if changed {
        post(hwnd, WM_APP_CAPTURE, 0);
    }
}

#[implement(IMMNotificationClient)]
struct DeviceWatch {
    tx: Sender<()>,
}

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[implement(IAudioSessionNotification)]
struct NewSession {
    tx: Sender<()>,
}

impl IAudioSessionNotification_Impl for NewSession_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
}

/// only a session starting, stopping or going away matters; volume and name changes are ignored.
#[implement(IAudioSessionEvents)]
struct SessionWatch {
    tx: Sender<()>,
}

impl IAudioSessionEvents_Impl for SessionWatch_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        let _ = self.tx.send(());
        Ok(())
    }
}

/// every wake rereads all capture devices and registers afresh for their sessions; changes are rare, a read takes
/// a few milliseconds.
fn watch_mic(hwnd: HWND) -> Result<()> {
    // SAFETY: com is initialised once for this thread, which only uses free-threaded audio objects.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    // SAFETY: plain com creation on an initialised thread.
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let (tx, rx) = mpsc::channel();
    let client: IMMNotificationClient = DeviceWatch { tx: tx.clone() }.into();
    // SAFETY: client stays alive in this frame, which never returns while registered.
    unsafe { devices.RegisterEndpointNotificationCallback(&client)? };
    let mut managers: Vec<(IAudioSessionManager2, IAudioSessionNotification)> = Vec::new();
    let mut sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)> = Vec::new();
    loop {
        // SAFETY: each pair was registered below with the same objects.
        unsafe {
            for (m, n) in managers.drain(..) {
                let _ = m.UnregisterSessionNotification(&n);
            }
            for (c, e) in sessions.drain(..) {
                let _ = c.UnregisterAudioSessionNotification(&e);
            }
        }
        let apps = read_mic(&devices, &tx, &mut managers, &mut sessions).unwrap_or_else(|e| {
            notchee_win::report!("[Capture] microphone sessions can't be read: {e}");
            Vec::new()
        });
        publish(hwnd, |c| c.mic = apps);
        if rx.recv().is_err() {
            return Ok(());
        }
        while rx.try_recv().is_ok() {}
    }
}

/// apps with an active session on any capture device, by exe path; the system sounds session has no app.
fn read_mic(
    devices: &IMMDeviceEnumerator,
    tx: &Sender<()>,
    managers: &mut Vec<(IAudioSessionManager2, IAudioSessionNotification)>,
    sessions: &mut Vec<(IAudioSessionControl, IAudioSessionEvents)>,
) -> Result<Vec<String>> {
    let mut apps = Vec::new();
    // SAFETY: com calls on live objects of this thread; the registered callbacks are kept in the lists.
    unsafe {
        let all = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let manager: IAudioSessionManager2 = all.Item(i)?.Activate(CLSCTX_ALL, None)?;
            // the enumerator must exist before new sessions are reported.
            let list = manager.GetSessionEnumerator()?;
            let created: IAudioSessionNotification = NewSession { tx: tx.clone() }.into();
            manager.RegisterSessionNotification(&created)?;
            managers.push((manager, created));
            for j in 0..list.GetCount()? {
                let control = list.GetSession(j)?;
                let events: IAudioSessionEvents = SessionWatch { tx: tx.clone() }.into();
                control.RegisterAudioSessionNotification(&events)?;
                let state = control.GetState()?;
                let control2: IAudioSessionControl2 = control.cast()?;
                sessions.push((control, events));
                if state != AudioSessionStateActive || control2.IsSystemSoundsSession() == S_OK {
                    continue;
                }
                if let Some(path) = control2.GetProcessId().ok().and_then(notchee_win::process::path) {
                    apps.push(path);
                }
            }
        }
    }
    apps.sort();
    apps.dedup();
    Ok(apps)
}

#[implement(IMFSensorActivitiesReportCallback)]
struct CameraWatch {
    hwnd: isize,
}

impl IMFSensorActivitiesReportCallback_Impl for CameraWatch_Impl {
    fn OnActivitiesReport(&self, report: Ref<IMFSensorActivitiesReport>) -> Result<()> {
        let apps = streaming(report.ok()?)?;
        publish(HWND(self.hwnd as _), |c| c.camera = apps);
        Ok(())
    }
}

/// apps streaming from any camera, by exe path; a report lists every sensor in use, so it replaces the last one.
/// apps that only open a camera to list it are reported too, with streaming off.
fn streaming(report: &IMFSensorActivitiesReport) -> Result<Vec<String>> {
    let mut apps = Vec::new();
    // SAFETY: com calls on the report Media Foundation hands the callback, read before the callback returns.
    unsafe {
        for i in 0..report.GetCount()? {
            let sensor = report.GetActivityReport(i)?;
            for j in 0..sensor.GetProcessCount()? {
                let process = sensor.GetProcessActivity(j)?;
                if !process.GetStreamingState()?.as_bool() {
                    continue;
                }
                if let Some(path) = notchee_win::process::path(process.GetProcessId()?) {
                    apps.push(path);
                }
            }
        }
    }
    apps.sort();
    apps.dedup();
    Ok(apps)
}

/// reports arrive on Media Foundation's own threads; this one only keeps the monitor alive.
fn watch_camera(hwnd: HWND) -> Result<()> {
    // SAFETY: com and media foundation are started once for this thread, which never returns once they are.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    }
    let callback: IMFSensorActivitiesReportCallback = CameraWatch { hwnd: hwnd.0 as isize }.into();
    // SAFETY: the monitor holds the callback and this frame holds the monitor for good.
    let monitor = unsafe { MFCreateSensorActivityMonitor(&callback)? };
    // SAFETY: the monitor was just created on this initialised thread.
    unsafe { monitor.Start()? };
    loop {
        std::thread::park();
    }
}

/// what the scene shows now, for a scene that is being rebuilt.
pub fn dot() -> Dot {
    let on = crate::app::settings::current().notices.mic_camera;
    LATEST.lock().unwrap().as_ref().filter(|_| on).map_or(Dot::Off, Capture::dot)
}

fn apply(on: bool) {
    let Some(now) = LATEST.lock().unwrap().clone() else { return };
    let before = SEEN.replace(Some(now.clone()));
    let dot = if on { now.dot() } else { Dot::Off };
    let card = before.and_then(|b| now.started(&b, notchee_win::process::name)).filter(|_| on);
    crate::app::shell::with_scene(|s| {
        s.capture_dot(dot);
        if let Some(n) = card {
            s.notice(n);
        }
    });
    if dot != Dot::Off {
        crate::app::topmost::check(crate::app::shell::window());
    }
}

pub struct CaptureDot;

impl crate::app::feature::Feature for CaptureDot {
    fn start(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        crate::app::router::on(WM_APP_CAPTURE, |_, _, _| {
            apply(crate::app::settings::current().notices.mic_camera);
            Some(LRESULT(0))
        });
        if settings.notices.mic_camera {
            spawn(hwnd);
        }
    }

    fn settings(&self, hwnd: HWND, settings: &notchee_core::settings::Settings) {
        if settings.notices.mic_camera {
            spawn(hwnd);
        }
        crate::app::shell::with_scene(|s| s.capture_dot(dot()));
    }
}
