#![windows_subsystem = "windows"]
mod capture;
mod edit;
mod graphics;
mod overlay;
mod shortcuts;
mod studio;
use winit::platform::windows::EventLoopBuilderExtWindows;
enum Event {
    Paint(Instant),
    Shortcut(shortcuts::Action, Instant),
}
use std::{io::Write, path::PathBuf, time::Instant};
use studio::Studio;
use windows::Win32::Foundation::HWND;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};

fn home() -> PathBuf {
    std::env::current_exe()
        .expect("Executable location")
        .parent()
        .unwrap()
        .into()
}
fn log(event: &str) {
    let path = home().join("OneTake.log");
    let append = path.metadata().is_ok_and(|m| m.len() < 256 * 1024);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(path)
    {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let _ = writeln!(f, "{} {event}", stamp.as_secs());
    }
}
fn fatal(message: &str) {
    log("application error");
    rfd::MessageDialog::new()
        .set_title("OneTake")
        .set_description(message)
        .set_level(rfd::MessageLevel::Error)
        .show();
}
struct Desktop {
    graphics: graphics::Graphics,
    window: Window,
    state: egui_winit::State,
    studio: Studio,
    excluded: bool,
}
struct App {
    desktop: Option<Desktop>,
    ctx: egui::Context,
    deadline: Option<Instant>,
}
impl App {
    fn launch(&self, events: &ActiveEventLoop) -> Result<Desktop, Box<dyn std::error::Error>> {
        let window = events.create_window(
            Window::default_attributes()
                .with_title("OneTake")
                .with_theme(Some(winit::window::Theme::Dark))
                .with_inner_size(LogicalSize::new(1060, 730))
                .with_min_inner_size(LogicalSize::new(760, 560))
                .with_visible(false),
        )?;
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err("Windows required".into());
        };
        let graphics = graphics::Graphics::new(HWND(handle.hwnd.get() as _))?;
        let state = egui_winit::State::new(
            self.ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        let mut studio = Studio::new(home());
        if let Some(path) = std::env::args_os().nth(1) {
            studio.open_path(path.into());
        }
        window.set_visible(true);
        window.request_redraw();
        Ok(Desktop {
            window,
            state,
            studio,
            excluded: false,
            graphics,
        })
    }
}
impl ApplicationHandler<Event> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.desktop.is_none() {
            match self.launch(events) {
                Ok(d) => self.desktop = Some(d),
                Err(e) => {
                    fatal(&e.to_string());
                    events.exit()
                }
            }
        }
    }
    fn user_event(&mut self, _: &ActiveEventLoop, event: Event) {
        let t = match event {
            Event::Paint(t) => t,
            Event::Shortcut(action, t) => {
                if let Some(d) = &mut self.desktop {
                    d.studio.shortcut(action, t);
                }
                Instant::now()
            }
        };
        self.deadline = Some(self.deadline.map_or(t, |d| d.min(t)));
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let mut overlay = None;
        let busy = self.desktop.as_mut().is_some_and(|d| {
            let (busy, finished) = d.studio.background();
            let (wake, error) = d.studio.floating(events);
            overlay = wake;
            if finished || error {
                d.window.request_redraw();
            }
            busy
        });
        let now = Instant::now();
        if self.deadline.is_some_and(|t| t <= now) {
            self.deadline = None;
            if let Some(d) = &self.desktop {
                d.window.request_redraw();
            }
        }
        let next = [
            overlay,
            self.deadline,
            busy.then(|| now + std::time::Duration::from_millis(150)),
        ]
        .into_iter()
        .flatten()
        .min();
        events.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(d) = &mut self.desktop else { return };
        let w = &d.window;
        if id != w.id() {
            if d.studio.floating_event(id, &event) {
                w.request_redraw();
            }
            return;
        }
        if d.state.on_window_event(w, &event).repaint {
            w.request_redraw()
        }
        match event {
            WindowEvent::DroppedFile(path) => {
                d.studio.open_path(path);
                w.request_redraw();
            }
            WindowEvent::CloseRequested => {
                if d.studio.can_close() {
                    events.exit()
                } else {
                    w.request_redraw()
                }
            }
            WindowEvent::RedrawRequested => {
                let size = w.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                let output = self
                    .ctx
                    .run_ui(d.state.take_egui_input(w), |ui| d.studio.show(ui));
                let exclude = d.studio.exclude_window();
                if d.excluded != exclude {
                    w.set_content_protected(exclude);
                    d.excluded = exclude;
                }
                let (out, platform, _) = egui_directx11::split_output(output);
                d.state.handle_platform_output(w, platform);
                if let Err(e) = d.graphics.paint(size.into(), &self.ctx, out) {
                    fatal(&e.to_string());
                    events.exit()
                }
            }
            _ => {}
        }
    }
}
fn main() {
    log("start");
    let mut builder = EventLoop::<Event>::with_user_event();
    let forward = std::rc::Rc::new(std::cell::OnceCell::<
        winit::event_loop::EventLoopProxy<Event>,
    >::new());
    let sink = forward.clone();
    builder.with_msg_hook(move |ptr| {
        // winit passes the thread's current Win32 MSG for the duration of this callback.
        if let Some((action, time)) = shortcuts::message(unsafe { &*ptr.cast() })
            && let Some(proxy) = sink.get()
        {
            let _ = proxy.send_event(Event::Shortcut(action, time));
            return true;
        }
        false
    });
    let events = builder.build().unwrap();
    let _ = forward.set(events.create_proxy());
    let ctx = egui::Context::default();
    let proxy = events.create_proxy();
    ctx.set_request_repaint_callback(move |request| {
        if let Some(t) = Instant::now().checked_add(request.delay) {
            let _ = proxy.send_event(Event::Paint(t));
        }
    });
    if let Err(e) = events.run_app(&mut App {
        desktop: None,
        ctx,
        deadline: None,
    }) {
        fatal(&e.to_string())
    }
    log("stop");
}
