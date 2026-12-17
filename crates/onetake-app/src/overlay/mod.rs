mod layout;
mod paint;
use crate::shortcuts::{Action, ReaderKeys};
use onetake_core::Reading;
use std::time::{Duration, Instant};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    platform::windows::WindowAttributesExtWindows,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId, WindowLevel},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub mode: &'static str,
    pub seconds: u64,
    pub marks: usize,
}

#[derive(Default)]
pub struct Overlays {
    pub editing: bool,
    script: String,
    keys: Option<ReaderKeys>,
    visible: bool,
    pass: bool,
    playing: bool,
    offset: f64,
    end: f64,
    last: Option<Instant>,
    reader: Option<Panel>,
    controls: Option<Panel>,
    bar: Option<Bar>,
    prefs: Reading,
    layout: Option<layout::Layout>,
    failed: bool,
    dirty: bool,
}
struct Panel {
    window: Window,
    hwnd: HWND,
    cursor: (f64, f64),
}
fn protect(hwnd: HWND, pass: bool, opacity: u16) -> Result<(), String> {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let mut flags = style | WS_EX_LAYERED.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0;
        if pass {
            flags |= WS_EX_TRANSPARENT.0
        } else {
            flags &= !WS_EX_TRANSPARENT.0
        }
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, flags as isize);
        let check = || -> windows::core::Result<u32> {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), (opacity * 255 / 100) as u8, LWA_ALPHA)?;
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            let mut actual = 0;
            GetWindowDisplayAffinity(hwnd, &mut actual)?;
            Ok(actual)
        };
        if check() != Ok(WDA_EXCLUDEFROMCAPTURE.0) {
            return Err(
                "Windows could not verify capture exclusion. Floating windows have been hidden."
                    .into(),
            );
        }
    }
    Ok(())
}
impl Panel {
    fn create(events: &ActiveEventLoop, bar: bool, p: Reading, pass: bool) -> Result<Self, String> {
        let m = events.primary_monitor().ok_or("Display unavailable")?;
        let scale = m.scale_factor();
        let size = Self::size(bar, p, scale);
        let pos = m.position();
        let x = pos.x + (m.size().width as i32 - size.width as i32) / 2;
        let y = pos.y
            + if bar {
                m.size().height as i32 - size.height as i32 - (70. * scale) as i32
            } else {
                (10. * scale) as i32
            };
        let window = events
            .create_window(
                Window::default_attributes()
                    .with_title(if bar {
                        "OneTake controls"
                    } else {
                        "OneTake reader"
                    })
                    .with_visible(false)
                    .with_active(false)
                    .with_resizable(false)
                    .with_decorations(false)
                    .with_skip_taskbar(true)
                    .with_drag_and_drop(false)
                    .with_undecorated_shadow(false)
                    .with_window_level(WindowLevel::AlwaysOnTop)
                    .with_inner_size(size)
                    .with_position(PhysicalPosition::new(x, y)),
            )
            .map_err(|e| e.to_string())?;
        let RawWindowHandle::Win32(h) = window.window_handle().map_err(|e| e.to_string())?.as_raw()
        else {
            return Err("Windows required".into());
        };
        let hwnd = HWND(h.hwnd.get() as _);
        let opacity = if bar { 96 } else { p.opacity };
        protect(hwnd, pass, opacity)?;
        window.set_visible(true);
        protect(hwnd, pass, opacity)?;
        window.request_redraw();
        Ok(Self {
            window,
            hwnd,
            cursor: (0., 0.),
        })
    }
    fn size(bar: bool, p: Reading, s: f64) -> PhysicalSize<u32> {
        let (w, h) = if bar { (408, 48) } else { (p.width, 246) };
        PhysicalSize::new((w as f64 * s).round() as u32, (h as f64 * s).round() as u32)
    }
}

const FRAME: Duration = Duration::from_millis(33);
impl Overlays {
    fn hide(&mut self) {
        self.visible = false;
        self.playing = false;
        self.last = None;
        self.pass = false;
        self.reader = None;
    }
    fn advance(&mut self, delta: f64) {
        self.offset = (self.offset + delta).clamp(0., self.end);
        if self.offset >= self.end {
            self.playing = false
        }
        self.dirty = true;
    }
    pub fn shortcut(&mut self, a: Action) {
        if self.script.is_empty() {
            return;
        }
        match a {
            Action::Toggle => {
                if self.visible {
                    self.hide()
                } else {
                    self.visible = true;
                    self.failed = false
                }
            }
            Action::Pass if self.visible => self.pass = !self.pass,
            Action::Scroll if self.visible => {
                if self.offset >= self.end {
                    self.offset = 0.
                }
                self.playing = !self.playing;
                self.last = None
            }
            _ => return,
        }
        self.dirty = true;
    }
    pub fn sync(
        &mut self,
        events: &ActiveEventLoop,
        p: Reading,
        bar: Option<Bar>,
    ) -> Result<Option<Instant>, String> {
        if self.editing {
            if let Some(r) = &self.reader
                && r.window.is_visible() == Some(true)
            {
                r.window.set_visible(false);
            }
            if let Some(b) = &self.controls
                && b.window.is_visible() == Some(true)
            {
                b.window.set_visible(false);
            }
            self.last = None;
            return Ok(None);
        }
        if self.failed {
            return Ok(None);
        }
        let result = self.update(events, p, bar);
        if result.is_err() {
            self.hide();
            self.controls = None;
            self.failed = true;
        }
        result
    }
    fn update(
        &mut self,
        events: &ActiveEventLoop,
        p: Reading,
        bar: Option<Bar>,
    ) -> Result<Option<Instant>, String> {
        if let Some(r) = &self.reader
            && r.window.is_visible() == Some(false)
        {
            protect(r.hwnd, self.pass, p.opacity)?;
            r.window.set_visible(true);
            self.dirty = true;
            protect(r.hwnd, self.pass, p.opacity)?;
        }
        if let Some(b) = &self.controls
            && b.window.is_visible() == Some(false)
        {
            protect(b.hwnd, false, 96)?;
            b.window.set_visible(true);
            b.window.request_redraw();
            protect(b.hwnd, false, 96)?;
        }
        if self.visible {
            if self.reader.is_none() {
                self.reader = Some(Panel::create(events, false, p, self.pass)?);
                self.layout = None;
            }
            let r = self.reader.as_ref().unwrap();
            if self.prefs != p || self.dirty {
                let size = Panel::size(false, p, r.window.scale_factor());
                if size != r.window.inner_size() {
                    let _ = r.window.request_inner_size(size);
                }
                if p.width != self.prefs.width || p.font != self.prefs.font {
                    self.layout = None;
                }
                if p.opacity != self.prefs.opacity || self.pass != self.applied_pass() {
                    protect(r.hwnd, self.pass, p.opacity)?;
                }
                r.window.request_redraw();
            }
        }
        self.dirty = false;
        self.prefs = p;
        if p.bar && bar.is_some() {
            if self.controls.is_none() {
                self.controls = Some(Panel::create(events, true, p, false)?);
            }
            if self.bar != bar {
                self.controls.as_ref().unwrap().window.request_redraw();
            }
        } else {
            self.controls = None;
        }
        self.bar = bar;
        if self.playing && self.visible {
            let now = Instant::now();
            let last = *self.last.get_or_insert(now);
            if now - last >= FRAME {
                self.last = Some(now);
                self.advance((now - last).as_secs_f64().min(0.25) * p.speed as f64);
                self.reader.as_ref().unwrap().window.request_redraw();
                self.dirty = false;
            }
            return Ok(self.last.map(|t| t + FRAME));
        }
        Ok(None)
    }
    fn applied_pass(&self) -> bool {
        self.reader.as_ref().is_some_and(|r| unsafe {
            GetWindowLongPtrW(r.hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0
        })
    }
    pub fn event(&mut self, id: WindowId, event: &WindowEvent, p: &mut Reading) -> Option<Action> {
        let bar = self.controls.as_ref().is_some_and(|r| r.window.id() == id);
        let panel = if bar {
            self.controls.as_mut()
        } else {
            self.reader.as_mut()
        }?;
        if panel.window.id() != id {
            return None;
        }
        let scale = panel.window.scale_factor();
        match event {
            WindowEvent::RedrawRequested => {
                let size = panel.window.inner_size();
                if size.width > 0 && size.height > 0 {
                    let hwnd = panel.hwnd;
                    paint::draw(hwnd, size, scale, bar, self);
                }
            }
            WindowEvent::Resized(_) => {
                if !bar {
                    self.layout = None;
                }
                panel.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                inner_size_writer,
            } => {
                let _ = inner_size_writer.clone().request_inner_size(Panel::size(
                    bar,
                    *p,
                    *scale_factor,
                ));
                if !bar {
                    self.layout = None;
                }
            }
            WindowEvent::CloseRequested => {
                if bar {
                    p.bar = false;
                } else {
                    self.hide()
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                panel.cursor = (position.x / scale, position.y / scale)
            }
            WindowEvent::MouseWheel { delta, .. } if !bar && !self.pass => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y as f64 * p.font as f64 * 1.5,
                    MouseScrollDelta::PixelDelta(pt) => pt.y / scale,
                };
                self.advance(-dy);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if bar || !self.pass => {
                let (x, y) = panel.cursor;
                if bar {
                    if x >= 324. {
                        return Some(Action::Mark);
                    }
                    if x >= 236. {
                        return Some(Action::Pause);
                    }
                    if x >= 156. {
                        return Some(Action::Record);
                    }
                } else if y < 38. {
                    let gap = p.width as f64 - x;
                    if gap <= 60. {
                        return Some(Action::Toggle);
                    }
                    if gap <= 120. {
                        return Some(Action::Pass);
                    }
                    if gap <= 180. {
                        self.offset = 0.;
                        self.dirty = true;
                        return None;
                    }
                    if gap <= 246. {
                        return Some(Action::Scroll);
                    }
                }
                let _ = panel.window.drag_window();
            }
            _ => {}
        }
        None
    }
}
mod dialog;
#[cfg(test)]
mod tests;
