//! measures WMI brightness write time and readback: `cargo run -p notchee --example brightness_probe`.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::time::Instant;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::*;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_DEFAULT, RPC_C_AUTHZ_DEFAULT};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::core::*;

struct Wmi {
    svc: IWbemServices,
    path: BSTR,
    input: IWbemClassObject,
}

impl Wmi {
    fn open() -> Result<Self> {
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let svc = locator.ConnectServer(
                &BSTR::from("root\\wmi"),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )?;
            CoSetProxyBlanket(
                &svc,
                RPC_C_AUTHN_DEFAULT as u32,
                RPC_C_AUTHZ_DEFAULT,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            let rows = svc.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            let mut row = [None];
            let mut n = 0;
            let _ = rows.Next(WBEM_INFINITE, &mut row, &mut n);
            let row = row[0].take().ok_or_else(|| Error::new(E_FAIL, "no built-in screen"))?;
            let mut v = VARIANT::default();
            row.Get(w!("__PATH"), 0, &mut v, None, None)?;
            let path = BSTR::try_from(&v)?;
            let mut class = None;
            svc.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut class),
                None,
            )?;
            let mut sig = None;
            class.unwrap().GetMethod(w!("WmiSetBrightness"), 0, &mut sig, std::ptr::null_mut())?;
            let input = sig.unwrap().SpawnInstance(0)?;
            Ok(Self { svc, path, input })
        }
    }

    fn get(&self) -> Result<u8> {
        unsafe {
            let rows = self.svc.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            let mut row = [None];
            let mut n = 0;
            let _ = rows.Next(WBEM_INFINITE, &mut row, &mut n);
            let row = row[0].take().ok_or_else(|| Error::new(E_FAIL, "no built-in screen"))?;
            let mut v = VARIANT::default();
            row.Get(w!("CurrentBrightness"), 0, &mut v, None, None)?;
            Ok(u32::try_from(&v)? as u8)
        }
    }

    fn set(&self, value: u8) -> Result<()> {
        unsafe {
            self.input.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            self.input.Put(w!("Brightness"), 0, &VARIANT::from(value), 0)?;
            self.svc.ExecMethod(
                &self.path,
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &self.input,
                None,
                None,
            )
        }
    }
}

fn main() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let t = Instant::now();
    let wmi = Wmi::open()?;
    println!("WMI connect {:?}, path {}", t.elapsed(), wmi.path);
    let start = wmi.get()?;
    println!("start {start}");

    for target in [start.saturating_add(10).min(100), start] {
        let t = Instant::now();
        let r = wmi.set(target);
        println!("WMI write {target}: {r:?} {:?}, read back {:?}", t.elapsed(), wmi.get());
    }
    let t = Instant::now();
    for v in (0..20).map(|i| start.saturating_sub(10) + i) {
        wmi.set(v)?;
    }
    println!("WMI 20 consecutive writes {:?}", t.elapsed());
    wmi.set(start)?;

    println!("final {:?}", wmi.get());
    Ok(())
}
