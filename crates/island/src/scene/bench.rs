use super::*;
use crate::scene::paint::adapter_name;

/// `--bench-content [cover]`: CPU cost of redrawing the content surface per device and scale.
pub fn bench_content(cover: Option<&str>) -> Result<()> {
    use notchee_core::media::{Controls, Status, Timeline};
    use windows::Win32::Graphics::Gdi::MonitorFromPoint;
    use windows::Win32::System::WinRT::{
        CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
    };

    // SAFETY: called once on the bench thread, which then pumps the messages the queue needs.
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })?
    };
    let compositor = Compositor::new()?;
    let cover: Option<std::sync::Arc<[u8]>> =
        cover.map(|p| std::fs::read(p).map(Into::into).map_err(|e| Error::new(E_FAIL, e.to_string()))).transpose()?;
    let m = Metrics::default();
    let (cw, ch) = m.canvas_size();
    // SAFETY: MonitorFromPoint takes plain values.
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let devices = [("hardware", create_d3d(Some(monitor))?), ("warp", crate::scene::paint::create_warp()?)];
    for (name, d3d) in devices {
        let mut painter = Painter::new(&d3d.cast::<IDXGIDevice>()?, "Notchee", "")?;
        painter.set_shortcuts(&crate::app::settings::current().shortcuts.apps);
        painter.set_volume(Some(Volume { level: 0.6, muted: false }));
        // SAFETY: the compositor and the painter's device are live.
        let graphics = unsafe { compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&painter.device)? };
        println!("{name}: {}", adapter_name(&d3d));
        // SAFETY: d3d is a live device.
        let ctx = unsafe { d3d.GetImmediateContext()? };
        // SAFETY: the query description and the out-parameter are locals.
        let query = unsafe {
            let mut q = None;
            d3d.CreateQuery(
                &windows::Win32::Graphics::Direct3D11::D3D11_QUERY_DESC {
                    Query: windows::Win32::Graphics::Direct3D11::D3D11_QUERY_EVENT,
                    MiscFlags: 0,
                },
                Some(&mut q),
            )?;
            q.ok_or_else(|| Error::from(E_FAIL))?
        };
        // SAFETY: the query belongs to ctx's device and done is a BOOL passed with its size.
        let finish = || unsafe {
            ctx.End(&query);
            ctx.Flush();
            let mut done = BOOL(0);
            while done.0 == 0 {
                let _ = ctx.GetData(&query, Some(&mut done as *mut _ as *mut _), size_of::<BOOL>() as u32, 0);
            }
        };
        for scale in [1.0f32, 1.5, 2.0, 3.0] {
            let surface = graphics.CreateDrawingSurface(
                Size { Width: (cw * scale).ceil(), Height: (ch * scale).ceil() },
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                DirectXAlphaMode::Premultiplied,
            )?;
            let mut redraw = |i: usize| -> Result<()> {
                let np = NowPlaying {
                    source: "snapshot".into(),
                    app: "Chrome".into(),
                    title: format!("Blinding Lights {i}"),
                    artist: "The Weeknd".into(),
                    status: Status::Playing,
                    timeline: Some(Timeline { duration: 200.0, position: 70.0, rate: 1.0, at: Instant::now() }),
                    controls: Controls { play: true, pause: true, next: true, prev: true, seek: true },
                    cover: cover.clone(),
                    sources: 2,
                    index: 0,
                };
                painter.set_media(Some(&np))?;
                draw(&surface, scale, |dc, base| {
                    painter.draw_content(dc, &m, base);
                    painter.draw_track(dc, &m, base);
                    Ok(())
                })
            };
            for i in 0..5 {
                redraw(i)?;
            }
            finish();
            std::thread::sleep(Duration::from_millis(300));
            let n = 60;
            let (cpu, t) = (process_cpu_ms(), Instant::now());
            for i in 0..n {
                redraw(i)?;
            }
            finish();
            let wall = t.elapsed().as_secs_f64() * 1000.0;
            std::thread::sleep(Duration::from_millis(300));
            let cpu = process_cpu_ms() - cpu;
            println!(
                "  scale {scale}: surface {:.0}x{:.0} px · CPU {:.2} ms/draw · wall {:.2} ms/draw",
                (cw * scale).ceil(),
                (ch * scale).ceil(),
                cpu / n as f64,
                wall / n as f64
            );
        }
    }
    Ok(())
}
