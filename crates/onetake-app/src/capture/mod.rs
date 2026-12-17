mod inputs;
mod nv12;
mod record;
pub(crate) mod recovery;
use crate::shortcuts::{Action, Keys};
use std::sync::atomic::AtomicU64;
mod screen;
use egui::{Color32, ComboBox, RichText, TextureHandle, Ui};
use onetake_core::Document;
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::SyncSender,
    },
    thread,
    time::{Duration, Instant},
};
type Fallible<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub(crate) fn ffmpeg() -> Command {
    #[cfg(not(test))]
    let mut c = Command::new(crate::home().join("ffmpeg.exe"));
    #[cfg(test)]
    let mut c = Command::new("ffmpeg.exe");
    c.creation_flags(0x08000000)
        .args(["-hide_banner", "-loglevel", "error", "-n"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    c
}
#[derive(Clone)]
struct Frame {
    nv12: bool,
    w: usize,
    h: usize,
    data: Arc<Vec<u8>>,
    at: Instant,
}
// Readers may hold the previous image until the next encoder tick.
#[derive(Default)]
struct Buffers(Vec<Arc<Vec<u8>>>);
impl Buffers {
    fn take(&mut self) -> Vec<u8> {
        let Some(i) = self.0.iter().position(|v| Arc::strong_count(v) == 1) else {
            return Vec::new();
        };
        Arc::try_unwrap(self.0.swap_remove(i)).unwrap_or_default()
    }
    fn retire(&mut self, old: Option<Frame>) {
        if let Some(frame) = old {
            if self.0.len() == 2 {
                self.0.remove(0);
            }
            self.0.push(frame.data);
        }
    }
}
impl Frame {
    fn pixel(&self, x: usize, y: usize) -> Color32 {
        let index = y * self.w + x;
        if !self.nv12 {
            let px = &self.data[index * 4..];
            return Color32::from_rgb(px[2], px[1], px[0]);
        }
        let uv = self.w * self.h + (y / 2) * self.w + (x & !1);
        let y = 298 * (self.data[index] as i32 - 16);
        let u = self.data[uv] as i32 - 128;
        let v = self.data[uv + 1] as i32 - 128;
        let channel = |c: i32| ((c + 128) >> 8).clamp(0, 255) as u8;
        Color32::from_rgb(
            channel(y + 459 * v),
            channel(y - 55 * u - 136 * v),
            channel(y + 541 * u),
        )
    }
}
struct Packet {
    captured: Instant,
    rate: u32,
    mono: Vec<f32>,
}
#[derive(Default)]
struct Live {
    screen: Mutex<Option<Frame>>,
    camera: Mutex<Option<Frame>>,
    audio: Mutex<Option<SyncSender<Packet>>>,
    level: AtomicUsize,
    recording: AtomicBool,
    stop: AtomicBool,
    error: Mutex<Option<String>>,
    hardware: Mutex<Option<bool>>,
    available: AtomicU64,
    #[cfg(test)]
    simulated_free: Mutex<Option<u64>>,
    camera_lost: AtomicBool,
    mic_lost: AtomicBool,
}
impl Live {
    fn lose_mic(&self) {
        self.level.store(0, Ordering::Relaxed);
        self.mic_lost.store(true, Ordering::Release)
    }
    fn lose_camera(&self) {
        let mut slot = self.camera.lock().unwrap();
        if let Some(frame) = slot.as_mut() {
            // Keep the encoder's negotiated pixel format and byte count.
            let mut black = vec![0; frame.data.len()];
            if frame.nv12 {
                black[..frame.w * frame.h].fill(16);
                black[frame.w * frame.h..].fill(128);
            } else {
                for pixel in black.chunks_exact_mut(4) {
                    pixel[3] = 255;
                }
            }
            frame.data = Arc::new(black);
            frame.at = Instant::now();
        }
        self.camera_lost.store(true, Ordering::Release)
    }
    fn fail(&self, message: &str) {
        self.error
            .lock()
            .unwrap()
            .get_or_insert_with(|| message.to_owned());
        self.stop.store(true, Ordering::Release);
    }
    fn closed(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    fn spawn(self: &Arc<Self>, f: impl FnOnce(Arc<Self>) -> Fallible<()> + Send + 'static) {
        let live = self.clone();
        thread::spawn(move || {
            if let Err(e) = f(live.clone()) {
                live.fail(&e.to_string())
            }
        });
    }
}
struct Job {
    time: Arc<record::Timeline>,
    worker: thread::JoinHandle<Result<record::Take, String>>,
    stopping: bool,
    pause: bool,
}
#[derive(Default)]
pub struct Recorder {
    targets: Vec<screen::Target>,
    cams: Vec<String>,
    mics: Vec<String>,
    selected: usize,
    cam: usize,
    mic: usize,
    live: Option<Arc<Live>>,
    job: Option<Job>,
    uploaded: [Option<Instant>; 2],
    textures: [Option<TextureHandle>; 2],
    last: Option<Instant>,
    status: String,
    software: bool,
    initialized: bool,
    paused: bool,
    elapsed: u64,
    marks: usize,
    keys: Option<Keys>,
    pending: Vec<String>,
    restoring: Option<(
        String,
        thread::JoinHandle<Result<recovery::Restored, String>>,
    )>,
    scan: Option<thread::JoinHandle<(Vec<String>, Vec<String>)>>,
}
impl Drop for Recorder {
    fn drop(&mut self) {
        self.end_preview()
    }
}
impl Recorder {
    pub fn exclude_window(&self) -> bool {
        self.live.is_some()
            && self
                .targets
                .get(self.selected)
                .is_some_and(|t| t.pid.is_none())
    }
    pub fn interrupted(doc: &Document) -> bool {
        !recovery::pending(doc).is_empty()
    }
    fn end_preview(&mut self) {
        if let Some(live) = self.live.take() {
            live.stop.store(true, Ordering::Release)
        }
        self.keys = None;
        self.paused = false;
        self.textures = [None, None];
        self.uploaded = [None, None];
        self.last = None;
    }
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.restoring.is_some()
    }
    pub fn can_edit(&self) -> bool {
        !self.busy() && !self.paused
    }
    pub fn leave(&mut self) {
        debug_assert!(self.can_edit());
        self.end_preview();
    }
    fn refresh(&mut self) {
        self.targets = screen::targets();
        self.cams.clear();
        self.mics.clear();
        self.scan = Some(thread::spawn(|| (inputs::cameras(), inputs::microphones())));
        self.selected = 0;
        self.cam = 0;
        self.mic = 0;
        self.initialized = true;
    }
    fn preview(&mut self) {
        let Some(target) = self.targets.get(self.selected).cloned() else {
            return;
        };
        if !crate::home().join("ffmpeg.exe").is_file() {
            self.status = "Missing ffmpeg.exe beside OneTake.exe.".into();
            return;
        }
        self.status.clear();
        let live = Arc::new(Live::default());
        live.spawn(move |l| screen::run(target, &l));
        if self.cam > 0 {
            let name = self.cams[self.cam - 1].clone();
            live.spawn(move |l| {
                if let Err(e) = inputs::camera(name, &l) {
                    if l.camera.lock().unwrap().is_none() {
                        return Err(e);
                    }
                    l.lose_camera();
                }
                Ok(())
            });
        }
        if self.mic > 0 {
            let name = self.mics[self.mic - 1].clone();
            live.spawn(move |l| inputs::mic(name, l));
        }
        let software = self.software;
        live.spawn(move |l| {
            let start = Instant::now();
            while !l.closed() {
                let dims = l.screen.lock().unwrap().as_ref().map(|f| (f.w, f.h));
                if let Some((w, h)) = dims {
                    *l.hardware.lock().unwrap() = Some(!software && record::hardware(w, h));
                    break;
                }
                if start.elapsed() > Duration::from_secs(8) {
                    return Err("Screen capture timed out.".into());
                }
                thread::sleep(Duration::from_millis(40));
            }
            Ok(())
        });
        self.live = Some(live);
    }
    fn start(&mut self, doc: &Document, hw: bool) {
        let root = doc.path().parent().unwrap().to_path_buf();
        let live = self.live.as_ref().unwrap().clone();
        let (camera, mic) = (
            self.cam != 0 && !live.camera_lost.load(Ordering::Acquire),
            self.mic != 0 && !live.mic_lost.load(Ordering::Acquire),
        );
        if !self.paused {
            self.elapsed = 0;
            self.marks = 0;
        }
        self.paused = false;
        self.status.clear();
        let time = Arc::new(record::Timeline::new());
        let clock = time.clone();
        let worker = thread::spawn(move || {
            record::run(&root, &live, &clock, camera, mic, hw).map_err(|e| e.to_string())
        });
        self.job = Some(Job {
            time,
            worker,
            stopping: false,
            pause: false,
        });
        crate::log("recording started");
    }
    fn ready(&self) -> Option<bool> {
        let l = self.live.as_ref()?;
        if l.closed() || self.restoring.is_some() || !self.pending.is_empty() {
            return None;
        }
        if (self.cam > 0 && l.camera.lock().unwrap().is_none())
            || (self.mic > 0
                && l.level.load(Ordering::Relaxed) == 0
                && !l.mic_lost.load(Ordering::Acquire))
        {
            return None;
        }
        *l.hardware.lock().unwrap()
    }
    pub fn bar(&self) -> Option<crate::overlay::Bar> {
        use crate::overlay::Bar;
        self.live.as_ref()?;
        let (mode, seconds) = if let Some(j) = &self.job {
            (
                if j.stopping || j.time.ticks() != 0 {
                    "Saving"
                } else {
                    "REC"
                },
                (self.elapsed + j.time.start.elapsed().as_micros() as u64) / 1_000_000,
            )
        } else if self.paused {
            ("Paused", self.elapsed / 1_000_000)
        } else if self.ready().is_some() {
            ("Ready", 0)
        } else {
            ("Waiting", 0)
        };
        Some(Bar {
            mode,
            seconds,
            marks: self.marks,
        })
    }
    pub fn shortcut(&mut self, doc: &Document, action: Action, at: Instant) {
        if !matches!(action, Action::Record | Action::Pause | Action::Mark) {
            return;
        }
        if let Some(job) = &mut self.job {
            if job.stopping || job.time.ticks() != 0 {
                return;
            }
            if action == Action::Mark {
                let Some(t) = at.checked_duration_since(job.time.start) else {
                    return;
                };
                let us = t.as_micros() as u64;
                let result = job.time.journal.lock().unwrap().mark(us);
                self.marks += 1;
                self.status = match result {
                    Ok(()) => format!(
                        "Marker {} at {:.1} s",
                        self.marks,
                        (self.elapsed + us) as f64 / 1e6
                    ),
                    Err(e) => format!("Marker kept in memory only. {e}"),
                };
            } else {
                job.pause = action == Action::Pause;
                job.stopping = true;
                job.time.stop();
            }
        } else if self.paused && action == Action::Record {
            self.paused = false;
            self.status = format!("Recording saved   ·   {:.1} s", self.elapsed as f64 / 1e6);
        } else if ((action == Action::Record && !self.paused)
            || (action == Action::Pause && self.paused))
            && let Some(hw) = self.ready()
        {
            self.start(doc, hw);
        }
    }
    pub fn poll(&mut self, doc: &mut Document, dirty: &mut bool) {
        if self
            .restoring
            .as_ref()
            .is_some_and(|(_, h)| h.is_finished())
        {
            let (id, worker) = self.restoring.take().unwrap();
            let result = worker
                .join()
                .unwrap_or_else(|_| Err("Recovery stopped".into()))
                .and_then(|r| recovery::attach(doc, &id, r).map_err(|e| e.to_string()));
            if result.is_ok() {
                *dirty = false;
            }
            self.status = result.unwrap_or_else(|e| format!("Recovery failed. {e}"));
            self.pending = recovery::pending(doc);
        }
        if self.job.as_ref().is_some_and(|j| j.worker.is_finished()) {
            let job = self.job.take().unwrap();
            let mut journal = job.time.journal.lock().unwrap();
            self.status = match job
                .worker
                .join()
                .unwrap_or_else(|_| Err("Recording thread stopped".into()))
            {
                Ok(t) => {
                    match doc.add_recording(&t.id, t.duration, t.camera, t.mic, &journal.markers) {
                        Ok(()) => {
                            journal.commit(&doc.path().parent().unwrap().join("media").join(&t.id));
                            self.elapsed += t.duration;
                            self.paused = job.pause;
                            *dirty = false;
                            format!("Saved {}   ·   {:.1} s", t.id, t.duration as f64 / 1e6)
                        }
                        Err(e) => format!(
                            "Files retained in media/{}. Project update failed. {e}",
                            t.id
                        ),
                    }
                }
                Err(e) => format!("Recording failed. {e} Check disk space or try CPU encoding."),
            };
            drop(journal);
            drop(job.time);
            self.pending = recovery::pending(doc);
            crate::log("recording ended");
        }
        if self.job.is_none()
            && let Some(live) = &self.live
            && let Some(err) = live.error.lock().unwrap().take()
        {
            self.status = format!("{err}   {}", self.status);
        }
        if self.job.is_none() && self.live.as_ref().is_some_and(|l| l.closed()) {
            self.end_preview()
        }
    }
    pub fn show(&mut self, ui: &mut Ui, doc: &mut Document, dirty: &mut bool, letters: [char; 3]) {
        self.poll(doc, dirty);
        if !self.initialized {
            self.pending = recovery::pending(doc);
            self.refresh()
        }
        if self.scan.as_ref().is_some_and(|t| t.is_finished()) {
            match self.scan.take().unwrap().join() {
                Ok((cams, mics)) => {
                    self.cams = cams;
                    self.mics = mics;
                }
                Err(_) => self.status = "Device enumeration failed. Try refreshing sources.".into(),
            }
        }
        let scanning = self.scan.is_some();
        let active = self.live.is_some();
        let recording = self.job.is_some();
        if active && self.keys.as_ref().is_none_or(|k| k.requested != letters) {
            self.keys.take();
            self.keys = Some(Keys::register(letters));
        }
        let ready = self.ready();
        if let Some(id) = self.pending.first().cloned() {
            ui.colored_label(
                Color32::LIGHT_YELLOW,
                format!("Interrupted recording found   ·   {id}"),
            );
            if self.restoring.is_some() {
                ui.label("Recovering readable media...");
            } else {
                ui.horizontal(|ui| {
                    if ui.button("Recover a copy").clicked() {
                        let root = doc.path().parent().unwrap().join("media");
                        self.restoring = Some((
                            id.clone(),
                            thread::spawn(move || {
                                recovery::restore(&root, &id).map_err(|e| e.to_string())
                            }),
                        ));
                    }
                    if ui.button("Skip for now").clicked() {
                        self.pending.remove(0);
                    }
                });
            }
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Recording").size(21.).strong());
            let n = doc.takes().count();
            ui.label(format!("{n} {}", if n == 1 { "take" } else { "takes" }));
            if scanning {
                ui.spinner();
                ui.label("Finding devices…");
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            } else if !active && ui.button("Refresh sources").clicked() {
                self.refresh()
            }
        });
        ui.columns(2, |cols| {
            let left = &mut cols[0];
            let size = egui::vec2(left.available_width(), 185.);
            let (rect, _) = left.allocate_exact_size(size, egui::Sense::hover());
            let p = left.painter();
            p.rect_filled(rect, 9, Color32::from_rgb(10, 15, 21));
            if let Some(l) = &self.live {
                let interval = Duration::from_millis(if recording { 330 } else { 115 });
                ui_repaint(left, interval);
                if self.last.is_none_or(|t| t.elapsed() >= interval) {
                    for (i, slot) in [&l.screen, &l.camera].iter().enumerate() {
                        let frame = slot.lock().unwrap().clone();
                        if let Some(f) = frame {
                            if self.uploaded[i] == Some(f.at) {
                                continue;
                            }
                            self.uploaded[i] = Some(f.at);
                            let step = f.w.div_ceil(480).max(f.h.div_ceil(270));
                            let mut pixels =
                                Vec::with_capacity(f.w.div_ceil(step) * f.h.div_ceil(step));
                            for y in (0..f.h).step_by(step) {
                                for x in (0..f.w).step_by(step) {
                                    pixels.push(f.pixel(x, y));
                                }
                            }
                            let image = egui::ColorImage::new(
                                [f.w.div_ceil(step), f.h.div_ceil(step)],
                                pixels,
                            );
                            if let Some(tex) = &mut self.textures[i] {
                                tex.set(image, Default::default());
                            } else {
                                self.textures[i] = Some(left.ctx().load_texture(
                                    format!("feed-{i}"),
                                    image,
                                    Default::default(),
                                ));
                            }
                        }
                    }
                    self.last = Some(Instant::now());
                }
                for (i, tex) in self.textures.iter().enumerate() {
                    if let Some(tex) = tex {
                        let s = tex.size_vec2();
                        let s = s * (rect.width() / s.x).min(rect.height() / s.y);
                        let area = if i == 0 {
                            egui::Rect::from_center_size(rect.center(), s)
                        } else {
                            egui::Rect::from_min_size(
                                rect.right_bottom() - egui::vec2(104., 80.),
                                egui::vec2(96., 72.),
                            )
                        };
                        p.image(
                            tex.id(),
                            area,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    }
                }
                if self.mic > 0 {
                    left.add(
                        egui::ProgressBar::new(
                            (l.level.load(Ordering::Relaxed).saturating_sub(1) as f32 / 1000.)
                                .sqrt()
                                .min(1.),
                        )
                        .text("Microphone"),
                    );
                }
            } else {
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Preview is off",
                    egui::FontId::proportional(16.),
                    Color32::GRAY,
                );
            }
            let right = &mut cols[1];
            right.add_enabled_ui(!active, |ui| {
                picker(
                    ui,
                    "Screen or window",
                    &mut self.selected,
                    self.targets.iter().map(|t| t.name.as_str()),
                );
                picker(
                    ui,
                    "Camera",
                    &mut self.cam,
                    std::iter::once("Off").chain(self.cams.iter().map(String::as_str)),
                );
                picker(
                    ui,
                    "Microphone",
                    &mut self.mic,
                    std::iter::once("Off").chain(self.mics.iter().map(String::as_str)),
                );
                ui.checkbox(&mut self.software, "Force CPU encoding")
                    .on_hover_text("Use libx264 if the hardware encoder is unreliable.");
            });
        });
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(job) = &self.job {
                if job.stopping {
                    ui.label(if job.pause {
                        "Saving before pause..."
                    } else {
                        "Finishing recording..."
                    });
                } else {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Stop").color(Color32::WHITE))
                                .fill(Color32::from_rgb(192, 45, 65)),
                        )
                        .clicked()
                    {
                        action = Some(Action::Record)
                    }
                    if ui.button("Pause").clicked() {
                        action = Some(Action::Pause)
                    }
                    if ui.button("Add marker").clicked() {
                        action = Some(Action::Mark)
                    }
                    let seconds = self.elapsed / 1_000_000 + job.time.start.elapsed().as_secs();
                    ui.label(format!(
                        "REC   {:02}:{:02}    ·    {} markers",
                        seconds / 60,
                        seconds % 60,
                        self.marks
                    ));
                }
            } else if self.paused {
                ui.label(format!("Paused   ·   {:.1} s", self.elapsed as f64 / 1e6));
                if ui
                    .add_enabled(ready.is_some(), super::studio::button("Resume", true))
                    .clicked()
                {
                    action = Some(Action::Pause)
                }
                if ui.button("Stop recording").clicked() {
                    action = Some(Action::Record)
                }
            } else if active {
                if ui.button("Close preview").clicked() {
                    self.end_preview();
                    return;
                }
                if let Some(hw) = ready {
                    if ui
                        .add(super::studio::button("Start recording", true))
                        .clicked()
                    {
                        action = Some(Action::Record)
                    }
                    ui.label(if hw { "Hardware H.264" } else { "CPU H.264" });
                } else {
                    ui.label("Preparing sources…");
                }
            } else if ui
                .add_enabled(
                    !scanning && !self.targets.is_empty() && self.pending.is_empty(),
                    super::studio::button("Preview sources", true),
                )
                .clicked()
            {
                self.preview()
            }
        });
        if let Some(action) = action {
            self.shortcut(doc, action, Instant::now())
        }
        if let Some(l) = &self.live {
            if l.camera_lost.load(Ordering::Acquire) {
                ui.colored_label(
                    Color32::LIGHT_YELLOW,
                    "Camera disconnected. Current take continues with a black camera track.",
                );
            }
            if l.mic_lost.load(Ordering::Acquire) {
                ui.colored_label(
                    Color32::LIGHT_YELLOW,
                    "Microphone disconnected. Current take continues with silence.",
                );
            }
            let free = l.available.load(Ordering::Relaxed);
            if recording && free > 0 && free < 1024 * 1024 * 1024 {
                ui.colored_label(
                    Color32::LIGHT_YELLOW,
                    format!(
                        "Low disk space · {} MiB left. Auto-stop at 256 MiB.",
                        free / 1048576
                    ),
                );
            }
        }
        if let Some(keys) = &self.keys {
            ui.horizontal_wrapped(|ui| {
                for (i, name) in ["Record", "Pause", "Marker"].into_iter().enumerate() {
                    let text = format!("{name}  Ctrl+Alt+{}", keys.letters[i]);
                    if keys.letters[i] != keys.requested[i] {
                        ui.colored_label(Color32::LIGHT_YELLOW, format!("{text} (M busy)"));
                    } else if keys.active[i] {
                        ui.weak(text);
                    } else {
                        ui.colored_label(Color32::LIGHT_YELLOW, format!("{text} unavailable"));
                    }
                }
            });
        }
        if !self.status.is_empty() {
            ui.label(&self.status);
        }
        if doc.takes().next().is_some() {
            ui.collapsing("Recorded files", |ui| {
                for (id, d) in doc.takes() {
                    ui.label(format!("media/{id}    ·    {:.1} s", d as f64 / 1e6));
                    let times = doc
                        .markers()
                        .filter_map(|(source, t)| (source == id).then_some(t))
                        .collect::<Vec<_>>();
                    if !times.is_empty() {
                        let (r, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 16.),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(r, 4, Color32::from_rgb(35, 51, 64));
                        for t in &times {
                            let x =
                                r.left() + r.width() * (*t as f32 / d.max(1) as f32).clamp(0., 1.);
                            ui.painter().vline(
                                x,
                                r.y_range(),
                                egui::Stroke::new(3., Color32::LIGHT_YELLOW),
                            );
                        }
                        ui.horizontal_wrapped(|ui| {
                            for t in times {
                                ui.colored_label(
                                    Color32::LIGHT_YELLOW,
                                    format!("Mistake  {:.2} s", t as f64 / 1e6),
                                );
                            }
                        });
                    }
                }
            });
        }
    }
}
fn ui_repaint(ui: &Ui, delay: Duration) {
    ui.ctx().request_repaint_after(delay);
}
fn picker<'a>(ui: &mut Ui, label: &str, index: &mut usize, values: impl Iterator<Item = &'a str>) {
    let list = values.collect::<Vec<_>>();
    ui.label(label);
    ComboBox::from_id_salt(label)
        .width(ui.available_width())
        .truncate()
        .selected_text(list.get(*index).copied().unwrap_or("Unavailable"))
        .show_ui(ui, |ui| {
            for (i, s) in list.iter().enumerate() {
                ui.selectable_value(index, i, *s);
            }
        });
}

#[cfg(test)]
pub(crate) mod tests;
