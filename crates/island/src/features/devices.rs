//! a device shows up as several flapping endpoints, so they're merged by `ContainerId` and must settle first.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use notchee_core::notice::{Notice, Settle};
use notchee_win::window::post;
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher};
use windows::Foundation::{IReference, TypedEventHandler};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::{GUID, HSTRING, IInspectable, Interface, Result};
use windows_collections::{IIterable, IMapView};

pub const WM_APP_DEVICE: u32 = crate::app::ids::message("devices");
const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const AQS: &str = "(System.Devices.Aep.ProtocolId:=\"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}\" OR \
                   System.Devices.Aep.ProtocolId:=\"{bb7bb05e-5972-42b5-94fc-76eaa7084d49}\") AND \
                   System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True";
/// headset endpoints flap a few times within seconds while connecting.
const SETTLE: Duration = Duration::from_secs(2);
/// endpoints report their initial state for a few seconds after start; no cards meanwhile.
const WARMUP: Duration = Duration::from_secs(10);

static READY: Mutex<Vec<Notice>> = Mutex::new(Vec::new());

pub fn take() -> Vec<Notice> {
    std::mem::take(&mut *READY.lock().unwrap())
}

enum Msg {
    Added { id: String, device: String, name: String, connected: bool },
    Updated { id: String, connected: bool },
    Removed { id: String },
}

pub fn spawn(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("devices".into()).spawn(move || {
        if let Err(e) = run(raw) {
            notchee_win::report!("[BT] can't watch Bluetooth: {e}");
        }
    });
}

struct Device {
    name: String,
    settle: Settle<bool>,
}

fn run(hwnd: isize) -> Result<()> {
    // SAFETY: initialises the windows runtime for this device thread before any device call.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let (tx, rx) = mpsc::channel();
    let _watcher = watch(tx)?;
    let start = Instant::now();
    // endpoint -> (device, connected)
    let mut endpoints = HashMap::<String, (String, bool)>::new();
    let mut devices = HashMap::<String, Device>::new();
    loop {
        let deadline = devices.values().filter_map(|d| d.settle.deadline()).min();
        let msg = match deadline {
            Some(d) => rx.recv_timeout(d.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let touched = match msg {
            Ok(Msg::Added { id, device, name, connected }) => {
                devices.entry(device.clone()).or_insert_with(|| Device { name, settle: Settle::new(SETTLE) });
                endpoints.insert(id, (device.clone(), connected));
                Some(device)
            }
            Ok(Msg::Updated { id, connected }) => endpoints.get_mut(&id).map(|e| {
                e.1 = connected;
                e.0.clone()
            }),
            Ok(Msg::Removed { id }) => endpoints.remove(&id).map(|e| e.0),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let now = Instant::now();
        if let Some(device) = touched
            && let Some(d) = devices.get_mut(&device)
        {
            let on = endpoints.values().any(|(of, c)| *of == device && *c);
            d.settle.set(on, now);
        }
        let ready: Vec<Notice> = devices
            .values_mut()
            .filter_map(|d| {
                let connected = d.settle.poll(now)?;
                (now >= start + WARMUP).then(|| Notice::Device { name: d.name.clone(), connected })
            })
            .collect();
        if !ready.is_empty() {
            READY.lock().unwrap().extend(ready);
            post(HWND(hwnd as _), WM_APP_DEVICE, 0);
        }
    }
}

fn connected(props: &IMapView<HSTRING, IInspectable>) -> Option<bool> {
    let v = props.Lookup(&HSTRING::from(CONNECTED)).ok()?;
    v.cast::<IReference<bool>>().ok()?.Value().ok()
}

fn watch(tx: Sender<Msg>) -> Result<DeviceWatcher> {
    let props: IIterable<HSTRING> = vec![HSTRING::from(CONNECTED), HSTRING::from(CONTAINER)].into();
    let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        &HSTRING::from(AQS),
        &props,
        DeviceInformationKind::AssociationEndpoint,
    )?;
    let added = tx.clone();
    w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
        if let Some(info) = info.as_ref() {
            let props = info.Properties()?;
            let name = info.Name()?.to_string();
            let device = props
                .Lookup(&HSTRING::from(CONTAINER))
                .ok()
                .and_then(|v| v.cast::<IReference<GUID>>().ok()?.Value().ok())
                .map_or_else(|| name.clone(), |g| format!("{g:?}"));
            let _ = added.send(Msg::Added {
                id: info.Id()?.to_string(),
                device,
                name,
                connected: connected(&props).unwrap_or(false),
            });
        }
        Ok(())
    }))?;
    let updated = tx.clone();
    w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
        if let Some(update) = update.as_ref()
            && let Some(c) = connected(&update.Properties()?)
        {
            let _ = updated.send(Msg::Updated { id: update.Id()?.to_string(), connected: c });
        }
        Ok(())
    }))?;
    w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
        if let Some(update) = update.as_ref() {
            let _ = tx.send(Msg::Removed { id: update.Id()?.to_string() });
        }
        Ok(())
    }))?;
    w.Start()?;
    Ok(w)
}

pub struct Devices;

impl crate::app::feature::Feature for Devices {
    fn start(&self, hwnd: HWND, _: &notchee_core::settings::Settings) {
        spawn(hwnd);
        crate::app::router::on(WM_APP_DEVICE, |hwnd, _, _| {
            for n in take() {
                crate::app::shell::with_scene(|s| s.notice(n));
                crate::app::topmost::check(hwnd);
            }
            Some(windows::Win32::Foundation::LRESULT(0))
        });
    }
}
