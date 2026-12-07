//! measures what shows an app using the microphone: `cargo run -p notchee --example privacy_probe`, then start and
//! stop a call or recording. Prints, on every change, the audio sessions on capture devices (Core Audio) and the
//! apps the consent store marks in use; the two are compared since newer builds stopped updating the store.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::io::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::core::*;

static START: OnceLock<Instant> = OnceLock::new();

fn log(what: &str) {
    let t = START.get().map_or(0.0, |s| s.elapsed().as_secs_f64());
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{t:9.3}s  {what}");
    let _ = out.flush();
}

fn subkeys(key: HKEY) -> Vec<String> {
    let mut names = Vec::new();
    for i in 0.. {
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let r = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None) };
        if r != ERROR_SUCCESS {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    names
}

fn qword(key: HKEY, sub: &str, name: PCWSTR) -> Option<u64> {
    let sub = HSTRING::from(sub);
    let mut v = 0u64;
    let mut size = 8u32;
    let r = unsafe {
        RegGetValueW(key, &sub, name, RRF_RT_REG_QWORD, None, Some(&mut v as *mut u64 as _), Some(&mut size))
    };
    (r == ERROR_SUCCESS).then_some(v)
}

fn store_in_use(capability: &str) -> Vec<String> {
    let mut store = HKEY::default();
    let path = HSTRING::from(format!(
        r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{capability}"
    ));
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut store) } != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut apps = Vec::new();
    let mut check = |parent: HKEY, sub: &str| {
        if qword(parent, sub, w!("LastUsedTimeStart")).is_some_and(|s| s != 0)
            && qword(parent, sub, w!("LastUsedTimeStop")) == Some(0)
        {
            apps.push(sub.rsplit('#').next().unwrap_or(sub).to_string());
        }
    };
    for name in subkeys(store) {
        if name != "NonPackaged" {
            check(store, &name);
            continue;
        }
        let mut np = HKEY::default();
        if unsafe { RegOpenKeyExW(store, w!("NonPackaged"), None, KEY_READ, &mut np) } == ERROR_SUCCESS {
            for app in subkeys(np) {
                check(np, &app);
            }
            let _ = unsafe { RegCloseKey(np) };
        }
    }
    let _ = unsafe { RegCloseKey(store) };
    apps
}

/// every session on every active capture device, with its process and state.
fn capture_sessions(devices: &IMMDeviceEnumerator) -> Result<Vec<String>> {
    let mut out = Vec::new();
    unsafe {
        let all = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let device = all.Item(i)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let list = manager.GetSessionEnumerator()?;
            for j in 0..list.GetCount()? {
                let control: IAudioSessionControl2 = list.GetSession(j)?.cast()?;
                let state = control.GetState()?;
                let state = if state == AudioSessionStateActive {
                    "ACTIVE"
                } else if state == AudioSessionStateInactive {
                    "inactive"
                } else {
                    "expired"
                };
                let pid = control.GetProcessId().unwrap_or(0);
                let system = control.IsSystemSoundsSession() == S_OK;
                let name = notchee_win::process::path(pid).map_or("?".into(), |p| notchee_win::process::name(&p));
                out.push(format!("dev{i} {name} ({pid}) {state}{}", if system { " system" } else { "" }));
            }
        }
    }
    Ok(out)
}

fn main() -> Result<()> {
    START.get_or_init(Instant::now);
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut last = (Vec::new(), Vec::new(), Vec::new());
    log("watching for 90 s");
    let end = Instant::now() + Duration::from_secs(90);
    while Instant::now() < end {
        let now = (capture_sessions(&devices)?, store_in_use("microphone"), store_in_use("webcam"));
        if now != last {
            log(&format!("sessions {:?}", now.0));
            log(&format!("store mic {:?} · camera {:?}", now.1, now.2));
            last = now;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}
