use super::{Action, Bar, Overlays, Reading};
use std::{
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
        System::WinRT::{Direct3D11::*, Graphics::Capture::*},
        UI::WindowsAndMessaging::*,
    },
    core::{Interface, Result, factory, w},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::windows::EventLoopBuilderExtWindows,
    window::WindowId,
};
include!("../../../onetake-probe/src/sampling.rs");

#[test]
fn transport() {
    let mut o = Overlays {
        script: "Text".into(),
        end: 100.,
        ..Default::default()
    };
    o.shortcut(Action::Toggle);
    o.shortcut(Action::Scroll);
    o.advance(28.);
    o.shortcut(Action::Pause);
    assert!(o.playing);
    o.shortcut(Action::Scroll);
    assert!(!o.playing);
    o.advance(-50.);
    assert_eq!(o.offset, 0.);
    o.shortcut(Action::Scroll);
    o.advance(101.);
    assert_eq!(o.offset, 100.);
    assert!(!o.playing);
    o.shortcut(Action::Scroll);
    assert_eq!(o.offset, 0.);
    o.shortcut(Action::Pass);
    assert!(o.pass);
    o.shortcut(Action::Toggle);
    assert!(!o.visible && !o.pass && !o.playing);
}
#[test]
fn invalid_window_rejected() {
    assert!(super::protect(HWND::default(), false, 80).is_err());
}

// winit owns dispatch. Pumping WM_PAINT recursively inside resumed can starve WGC.
fn pump_messages() {}
struct Trial;
impl ApplicationHandler for Trial {
    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    fn resumed(&mut self, events: &ActiveEventLoop) {
        test_panels(events).unwrap();
        events.exit();
    }
}
#[test]
#[ignore = "Requires interactive Windows desktop. Reads one WGC pixel over a synthetic plate."]
fn protected_panels() {
    let events = EventLoop::builder().with_any_thread(true).build().unwrap();
    events.run_app(&mut Trial).unwrap();
}
fn test_panels(events: &ActiveEventLoop) -> Result<()> {
    unsafe {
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
        let rt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast()?;
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let base = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            None,
            WS_POPUP | WS_VISIBLE | WINDOW_STYLE(6),
            150,
            60,
            650,
            400,
            None,
            None,
            None,
            None,
        )?;
        assert!(UpdateWindow(base).as_bool());
        let pixel = texture(&d, 1, 1, D3D11_BIND_FLAG(0))?;
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let read = || -> Result<u8> {
            sleep(Duration::from_millis(160));
            let capture = Capture::start(&rt, interop.CreateForMonitor(monitor)?)?;
            sample(&capture, &ctx, &pixel)
        };
        let white = read()?;
        println!("Plate={white}");
        assert!(white > 200);
        let p = Reading::default();
        let mut o = Overlays {
            visible: true,
            script: "# OneTake\n- **Synthetic** check\n".repeat(12),
            ..Default::default()
        };
        let bar = Some(Bar {
            mode: "REC",
            seconds: 123,
            marks: 1,
        });
        o.sync(events, p, bar).unwrap();
        o.editing = true;
        o.sync(events, p, bar).unwrap();
        assert_eq!(o.reader.as_ref().unwrap().window.is_visible(), Some(false));
        o.editing = false;
        o.sync(events, p, bar).unwrap();
        for controls in [false, true] {
            let panel = if controls {
                o.controls.as_ref()
            } else {
                o.reader.as_ref()
            }
            .unwrap();
            let id = panel.window.id();
            let hwnd = panel.hwnd;
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                290,
                140,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            )?;
            let _ = UpdateWindow(hwnd);
            o.event(id, &WindowEvent::RedrawRequested, &mut p.clone());
            if !controls {
                assert!(o.end > 100.);
                assert!(!o.applied_pass());
                let unlocked = read()?;
                println!("Interactive reader={unlocked}");
                assert!(unlocked > 200);
                o.shortcut(Action::Scroll);
                assert!(o.sync(events, p, bar).unwrap().is_some());
                sleep(Duration::from_millis(100));
                o.sync(events, p, bar).unwrap();
                assert!(o.offset > 1.);
                o.shortcut(Action::Scroll);
                o.shortcut(Action::Pass);
                o.sync(events, p, bar).unwrap();
                assert!(o.applied_pass());
            }
            println!("Sampling controls={controls}");
            let protected = read()?;
            // Negative control using only synthetic text. Never modify production affinity.
            SetWindowDisplayAffinity(hwnd, WDA_NONE)?;
            let exposed = read()?;
            println!("controls={controls} excluded={protected} visible={exposed}");
            assert!(protected > 200 && exposed < 120);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        DestroyWindow(base)?;
        Ok(())
    }
}
