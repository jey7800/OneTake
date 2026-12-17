use super::*;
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
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, Interface, factory},
};

#[derive(Clone, Debug)]
pub struct Target {
    pub name: String,
    pub handle: isize,
    pub pid: Option<u32>,
}

pub fn targets() -> Vec<Target> {
    // Enumeration callbacks run synchronously while the vector is exclusively borrowed.
    unsafe extern "system" fn display(h: HMONITOR, _: HDC, r: *mut RECT, data: LPARAM) -> BOOL {
        unsafe {
            let list = &mut *(data.0 as *mut Vec<Target>);
            let r = *r;
            list.push(Target {
                name: format!(
                    "Display {}   ·   {} × {}",
                    list.len() + 1,
                    r.right - r.left,
                    r.bottom - r.top
                ),
                handle: h.0 as isize,
                pid: None,
            });
            BOOL(1)
        }
    }
    unsafe extern "system" fn window(h: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != std::process::id() && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() {
                let mut buf = [0; 240];
                let n = GetWindowTextW(h, &mut buf);
                if n > 0 {
                    let list = &mut *(data.0 as *mut Vec<Target>);
                    list.push(Target {
                        name: String::from_utf16_lossy(&buf[..n as usize]),
                        handle: h.0 as isize,
                        pid: Some(pid),
                    });
                }
            }
            BOOL(1)
        }
    }
    let mut list = Vec::new();
    let data = LPARAM(&mut list as *mut _ as isize);
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(display), data);
        let _ = EnumWindows(Some(window), data);
    }
    list
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub fn run(target: Target, live: &Live) -> Fallible<()> {
    // COM objects and the immediate context stay on this thread. Only owned bytes cross threads.
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        let _apt = Apartment;
        let (mut d, mut ctx) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d),
            None,
            Some(&mut ctx),
        )?;
        let d = d.unwrap();
        let ctx = ctx.unwrap();
        let rt: IDirect3DDevice =
            CreateDirect3D11DeviceFromDXGIDevice(&d.cast::<IDXGIDevice>()?)?.cast()?;
        let factory = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let hwnd = HWND(target.handle as _);
        let item: GraphicsCaptureItem = if let Some(pid) = target.pid {
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if owner != pid {
                return Err("Selected window changed. Refresh sources.".into());
            }
            factory.CreateForWindow(hwnd)?
        } else {
            factory.CreateForMonitor(HMONITOR(target.handle as _))?
        };
        let lost = Arc::new(AtomicBool::new(false));
        let on_close = lost.clone();
        let _token = item.Closed(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            on_close.store(true, Ordering::Release);
            Ok(())
        }))?;
        let mut size = item.Size()?;
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&rt, format, 2, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        let mut staging = None;
        let mut converter = None;
        let mut use_gpu = None;
        let mut output_size = None;
        let mut spare = super::Buffers::default();
        let mut last = 0;
        session.StartCapture()?;
        while !live.closed() {
            let tick = Instant::now();
            if lost.load(Ordering::Acquire) {
                return Err("Capture target closed.".into());
            }
            if target.pid.is_some() && (!IsWindow(Some(hwnd)).as_bool() || IsIconic(hwnd).as_bool())
            {
                return Err("Captured window was closed or minimized.".into());
            }
            // Drain old frames instead of accumulating capture latency.
            let mut frame = pool.TryGetNextFrame().ok();
            if frame.is_some()
                && let Ok(newer) = pool.TryGetNextFrame()
            {
                frame = Some(newer)
            }
            if let Some(frame) = frame {
                let actual = frame.ContentSize()?;
                if actual.Width < 2 || actual.Height < 2 {
                    return Err("Empty capture surface".into());
                }
                if actual != size {
                    frame.Close()?;
                    size = actual;
                    pool.Recreate(&rt, format, 2, size)?;
                    staging = None;
                    converter = None;
                    continue;
                }
                let ts = frame.SystemRelativeTime()?.Duration;
                if ts <= last {
                    frame.Close()?;
                    continue;
                }
                last = ts;
                let src: ID3D11Texture2D = frame
                    .Surface()?
                    .cast::<IDirect3DDxgiInterfaceAccess>()?
                    .GetInterface()?;
                let (w, h) = (size.Width as usize, size.Height as usize);
                let (ow, oh) = *output_size.get_or_insert_with(|| fit(w, h, 1920, 1080, false));
                let (dw, dh) = fit(w, h, ow, oh, true);
                let mut bytes = spare.take();
                if use_gpu != Some(false) {
                    let result = (|| -> windows::core::Result<()> {
                        if converter.is_none() {
                            converter =
                                Some(nv12::Converter::new(&d, &ctx, (w, h), (ow, oh), (dw, dh))?);
                        }
                        converter.as_ref().unwrap().read(&ctx, &src, &mut bytes)
                    })();
                    // The encoder pipe has one pixel format for the whole session.
                    if use_gpu == Some(true) {
                        result?;
                    } else {
                        use_gpu = Some(result.is_ok());
                    }
                }
                if use_gpu == Some(true) {
                    frame.Close()?;
                } else {
                    if staging.is_none() {
                        let desc = D3D11_TEXTURE2D_DESC {
                            Width: w as u32,
                            Height: h as u32,
                            MipLevels: 1,
                            ArraySize: 1,
                            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            SampleDesc: DXGI_SAMPLE_DESC {
                                Count: 1,
                                Quality: 0,
                            },
                            Usage: D3D11_USAGE_STAGING,
                            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                            ..Default::default()
                        };
                        d.CreateTexture2D(&desc, None, Some(&mut staging))?;
                    }
                    let texture = staging.as_ref().unwrap();
                    ctx.CopyResource(texture, &src);
                    frame.Close()?;
                    let mut map = Default::default();
                    ctx.Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                    bytes.resize(ow * oh * 4, 0);
                    if (map.RowPitch as usize) < w * 4 || map.pData.is_null() {
                        ctx.Unmap(texture, 0);
                        return Err("Invalid mapped frame".into());
                    }
                    if (dw, dh) != (ow, oh) {
                        bytes.fill(0)
                    }
                    for y in 0..dh {
                        let src = std::slice::from_raw_parts(
                            map.pData
                                .cast::<u8>()
                                .add((y * h / dh) * map.RowPitch as usize),
                            w * 4,
                        );
                        let off = ((y + (oh - dh) / 2) * ow + (ow - dw) / 2) * 4;
                        let row = &mut bytes[off..off + dw * 4];
                        if dw == w {
                            row.copy_from_slice(src)
                        } else {
                            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                                let sx = x * w / dw * 4;
                                pixel.copy_from_slice(&src[sx..sx + 4]);
                            }
                        }
                    }
                    ctx.Unmap(texture, 0);
                }
                // Publish only after conversion. Reuse the old pixels if no reader owns them.
                let old = live.screen.lock().unwrap().replace(Frame {
                    w: ow,
                    h: oh,
                    nv12: use_gpu == Some(true),
                    data: Arc::new(bytes),
                    at: tick,
                });
                spare.retire(old);
            }
            let fps = if live.recording.load(Ordering::Relaxed) {
                30
            } else {
                10
            };
            thread::sleep(Duration::from_secs_f64(1. / fps as f64).saturating_sub(tick.elapsed()));
        }
        session.Close()?;
        pool.Close()?;
        Ok(())
    }
}
fn fit(w: usize, h: usize, max_w: usize, max_h: usize, upscale: bool) -> (usize, usize) {
    let ratio = (max_w as f64 / w as f64)
        .min(max_h as f64 / h as f64)
        .min(if upscale { f64::INFINITY } else { 1. });
    let even = |v: usize| ((v as f64 * ratio) as usize & !1).max(2);
    (even(w), even(h))
}
