//! prints the peak meter's dB spread: `cargo run --release -p notchee --example meter_probe -- 10`.
#![allow(clippy::undocumented_unsafe_blocks)]

use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::*;

fn db(p: f32) -> f32 {
    if p <= 0.0 { -96.0 } else { (20.0 * p.log10()).max(-96.0) }
}

fn percentiles(name: &str, mut v: Vec<f32>) {
    v.sort_by(f32::total_cmp);
    let at = |q: f32| v[((v.len() - 1) as f32 * q) as usize];
    println!(
        "{name:>10}: p5 {:6.1}  p25 {:6.1}  p50 {:6.1}  p75 {:6.1}  p95 {:6.1}  max {:6.1}",
        at(0.05),
        at(0.25),
        at(0.5),
        at(0.75),
        at(0.95),
        at(1.0)
    );
}

fn main() -> Result<()> {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        let meter: IAudioMeterInformation = device.Activate(CLSCTX_ALL, None)?;
        let n = meter.GetMeteringChannelCount()? as usize;
        println!(
            "channels {n}, master volume {:.0}%, muted {}",
            endpoint.GetMasterVolumeLevelScalar()? * 100.0,
            endpoint.GetMute()?.as_bool()
        );
        let mut peaks = Vec::new();
        let mut buf = [0f32; 8];
        let end = Instant::now() + Duration::from_secs(secs);
        let mut next = Instant::now();
        while Instant::now() < end {
            meter.GetChannelsPeakValues(&mut buf[..n.min(8)])?;
            peaks.push((buf[0], buf[1.min(n - 1)]));
            next += Duration::from_millis(33);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let left: Vec<f32> = peaks.iter().map(|p| db(p.0)).collect();
        let right: Vec<f32> = peaks.iter().map(|p| db(p.1)).collect();
        let delta: Vec<f32> = left.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let lr: Vec<f32> = left.iter().zip(&right).map(|(l, r)| (l - r).abs()).collect();
        println!("{} readings (dB)", peaks.len());
        percentiles("left", left);
        percentiles("right", right);
        percentiles("|Δ| left", delta);
        percentiles("|left-right|", lr);
        let mut m = notchee_core::meter::Meter::default();
        let bars: Vec<[f32; 5]> = peaks.iter().map(|&(l, r)| m.push(l, r)).collect();
        for i in [2, 1, 0] {
            let v: Vec<f32> = bars.iter().map(|b| b[i] * 100.0).collect();
            let d: Vec<f32> = v.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
            percentiles(&format!("bar{i} %"), v);
            percentiles(&format!("|Δ|bar{i}"), d);
        }
    }
    Ok(())
}
