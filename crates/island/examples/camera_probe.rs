//! measures what shows an app using the camera: `cargo run -p notchee --example camera_probe`, then open and close
//! the camera in an app. Prints every Media Foundation sensor activity report (by process) and, on every change, the
//! apps the consent store marks in use; the two are compared since newer builds stopped updating the store.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::io::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Media::MediaFoundation::*;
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

fn text(read: impl Fn(&mut [u16], *mut u32) -> Result<()>) -> String {
    let mut buf = [0u16; 1024];
    let mut len = 0u32;
    match read(&mut buf, &mut len) {
        Ok(()) => String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(len as usize)]),
        Err(e) => format!("<{e}>"),
    }
}

#[implement(IMFSensorActivitiesReportCallback)]
struct Report;

impl IMFSensorActivitiesReportCallback_Impl for Report_Impl {
    fn OnActivitiesReport(&self, report: Ref<IMFSensorActivitiesReport>) -> Result<()> {
        let report = report.ok()?;
        unsafe {
            let count = report.GetCount()?;
            log(&format!("mf report: {count} sensor(s)"));
            for i in 0..count {
                let sensor = report.GetActivityReport(i)?;
                let name = text(|b, n| sensor.GetFriendlyName(b, n));
                let processes = sensor.GetProcessCount()?;
                log(&format!("  sensor {name:?}: {processes} process(es)"));
                for j in 0..processes {
                    let p = sensor.GetProcessActivity(j)?;
                    let pid = p.GetProcessId()?;
                    let streaming = p.GetStreamingState()?.as_bool();
                    let mode = p.GetStreamingMode()?.0;
                    let exe = notchee_win::process::path(pid).unwrap_or_else(|| "?".into());
                    log(&format!("    pid {pid} {exe} streaming={streaming} mode={mode}"));
                }
            }
        }
        Ok(())
    }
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

fn store_in_use() -> Vec<String> {
    let mut store = HKEY::default();
    let path = w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam");
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut store) } != ERROR_SUCCESS {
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

fn main() -> Result<()> {
    START.get_or_init(Instant::now);
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    }
    let callback: IMFSensorActivitiesReportCallback = Report.into();
    let monitor = unsafe { MFCreateSensorActivityMonitor(&callback)? };
    unsafe { monitor.Start()? };
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(90);
    log(&format!("watching for {seconds} s"));
    let end = Instant::now() + Duration::from_secs(seconds);
    let mut last = None;
    while Instant::now() < end {
        let now = store_in_use();
        if last.as_ref() != Some(&now) {
            log(&format!("store camera {now:?}"));
            last = Some(now);
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    unsafe { monitor.Stop()? };
    Ok(())
}
