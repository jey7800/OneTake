use std::{
    io::Write,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::{
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D::*,
            Direct3D11::*,
            Dxgi::{Common::*, IDXGIDevice},
            Gdi::*,
        },
        System::WinRT::{Direct3D11::*, Graphics::Capture::*, *},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{Interface, Result, factory, w},
};

const W: u32 = 1280;
const H: u32 = 720;
include!("sampling.rs");

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all("artifacts")?;
    let encoder = std::env::args().nth(1).unwrap_or_else(|| "libx264".into());
    let flags = match encoder.as_str() {
        "h264_mf" => ["-hw_encoding", "1"],
        "libx264" => ["-preset", "ultrafast"],
        _ => return Err("Unknown encoder".into()),
    };
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        let (mut dev, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            Some(&mut context),
        )?;
        let d = dev.unwrap();
        let ctx = context.unwrap();
        let dxgi = d.cast::<IDXGIDevice>()?;
        let adapter = dxgi.GetAdapter()?.GetDesc()?;
        println!(
            "adapter={}",
            String::from_utf16_lossy(&adapter.Description).trim_end_matches(char::from(0))
        );
        let rt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let top = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let base = CreateWindowExW(
            top,
            w!("STATIC"),
            w!("OneTake test"),
            WS_POPUP | WS_VISIBLE | WINDOW_STYLE(6),
            40,
            40,
            W as i32,
            H as i32,
            None,
            None,
            None,
            None,
        )?;
        let bar = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            None,
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(4),
            0,
            350,
            120,
            40,
            Some(base),
            None,
            None,
            None,
        )?;
        let overlay = CreateWindowExW(
            top,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE | WINDOW_STYLE(4),
            200,
            100,
            400,
            120,
            None,
            None,
            None,
            None,
        )?;
        let pixel = texture(&d, 1, 1, D3D11_BIND_FLAG(0))?;
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let read = || -> Result<u8> {
            let capture = Capture::start(&rt, interop.CreateForMonitor(monitor)?)?;
            sample(&capture, &ctx, &pixel)
        };
        let before = read()?;
        SetWindowDisplayAffinity(overlay, WDA_EXCLUDEFROMCAPTURE)?;
        sleep(Duration::from_millis(150));
        let after = read()?;
        println!(
            "overlay_before={before} overlay_after={after} excluded={}",
            before < 80 && after > 180
        );
        DestroyWindow(overlay)?;
        let capture = Capture::start(&rt, interop.CreateForWindow(base)?)?;
        let target = texture(&d, W, H, D3D11_BIND_RENDER_TARGET)?;
        let input = texture(&d, W, H, D3D11_BIND_SHADER_RESOURCE)?;
        let staging = texture(&d, W, H, D3D11_BIND_FLAG(0))?;
        let (mut srv, mut rtv) = (None, None);
        d.CreateShaderResourceView(&input, None, Some(&mut srv))?;
        d.CreateRenderTargetView(&target, None, Some(&mut rtv))?;
        let rtv = rtv.unwrap();
        let gui = egui::Context::default();
        let mut renderer = egui_directx11::Renderer::new(&d)?;
        let id = renderer.register_user_texture(srv.unwrap());
        let mut child = Command::new(std::env::current_exe()?.with_file_name("ffmpeg.exe"))
            .args([
                "-loglevel",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "bgra",
                "-s",
                "1280x720",
                "-r",
                "30",
                "-i",
                "pipe:0",
                "-pix_fmt",
                "nv12",
                "-c:v",
                &encoder,
            ])
            .args(flags)
            .args([
                "-g",
                "30",
                "-b:v",
                "5M",
                &format!("artifacts/{encoder}.mkv"),
            ])
            .stdin(Stdio::piped())
            .spawn()?;
        let mut bytes = vec![0u8; (W * H * 4) as usize];
        let start = Instant::now();
        let mut times = Vec::new();
        let parent = GetCurrentProcess();
        let worker = HANDLE(child.as_raw_handle());
        let initial = cpu(parent)?;
        let mut peak = 0;
        for i in 0..150 {
            sleep((Duration::from_secs_f64(i as f64 / 30.)).saturating_sub(start.elapsed()));
            MoveWindow(bar, ((i * 12) % 1160) as i32, 350, 120, 40, true)?;
            let f = capture.next()?;
            let size = f.ContentSize()?;
            if (size.Width, size.Height) != (W as i32, H as i32) {
                return Err(format!("Unexpected window size {size:?}").into());
            }
            times.push(f.SystemRelativeTime()?.Duration);
            ctx.CopyResource(&input, &surface(&f)?);
            f.Close()?;
            use egui::*;
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32));
            let output = gui.run_ui(
                RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    let p = ui.painter();
                    p.image(
                        id,
                        rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    p.rect_filled(
                        Rect::from_min_max(pos2(0., 0.), pos2(1280., 230.)),
                        0.,
                        Color32::from_rgb(16, 26, 43),
                    );
                    p.text(
                        pos2(72., 68.),
                        Align2::LEFT_TOP,
                        "OneTake",
                        FontId::proportional(58.),
                        Color32::WHITE,
                    );
                    p.text(
                        pos2(75., 152.),
                        Align2::LEFT_TOP,
                        format!("WINDOW CAPTURE    /    D3D11 + egui    /    FRAME {i:03}"),
                        FontId::monospace(20.),
                        Color32::from_rgb(43, 224, 193),
                    );
                },
            );
            renderer.render(&ctx, &rtv, &gui, egui_directx11::split_output(output).0)?;
            ctx.CopyResource(&staging, &target);
            let mut map = Default::default();
            ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            for (y, row) in bytes.chunks_exact_mut(W as usize * 4).enumerate() {
                row.copy_from_slice(std::slice::from_raw_parts(
                    map.pData.cast::<u8>().add(y * map.RowPitch as usize),
                    W as usize * 4,
                ));
            }
            ctx.Unmap(&staging, 0);
            child.stdin.as_mut().unwrap().write_all(&bytes)?;
            peak = peak.max(memory(parent)? + memory(worker)?);
        }
        DestroyWindow(base)?;
        if !child.wait()?.success() {
            return Err("Encoder failed".into());
        }
        let cores = std::thread::available_parallelism()?.get();
        let seconds = (cpu(parent)? - initial + cpu(worker)?) as f64 / 1e7;
        println!(
            "cpu_seconds={seconds:.3} logical_cpus={cores} cpu_percent={:.2} peak_working_set_mib={:.1}",
            seconds * 100. / start.elapsed().as_secs_f64() / cores as f64,
            peak as f64 / 1048576.
        );
        println!(
            "encoder={encoder} frames={} elapsed_ms={} source_ms={} monotonic={}",
            times.len(),
            start.elapsed().as_millis(),
            (times.last().unwrap() - times[0]) / 10000,
            times.windows(2).all(|p| p[1] > p[0])
        );
    }
    Ok(())
}

use std::os::windows::io::AsRawHandle;
use windows::Win32::System::{ProcessStatus::*, Threading::*};

fn memory(h: HANDLE) -> Result<usize> {
    let mut info = PROCESS_MEMORY_COUNTERS::default();
    unsafe {
        K32GetProcessMemoryInfo(h, &mut info, size_of::<PROCESS_MEMORY_COUNTERS>() as u32).ok()?;
    }
    Ok(info.WorkingSetSize)
}
fn cpu(h: HANDLE) -> Result<u64> {
    let mut k = FILETIME::default();
    let mut u = FILETIME::default();
    unsafe {
        GetProcessTimes(
            h,
            &mut FILETIME::default(),
            &mut FILETIME::default(),
            &mut k,
            &mut u,
        )?;
    }
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) + t.dwLowDateTime as u64;
    Ok(ticks(k) + ticks(u))
}

fn pump_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}
