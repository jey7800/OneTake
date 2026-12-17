use super::*;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
#[derive(Default)]
struct Sound {
    pcm: VecDeque<i16>,
    frames: u64,
    phase: u64,
    failed: bool,
}
impl Sound {
    fn fill(&mut self, out: &mut [f32], channels: usize, rate: u64) {
        for frame in out.chunks_mut(channels) {
            if let Some(&v) = self.pcm.front() {
                frame.fill(v as f32 / 32768.);
                self.phase += 48000;
                while self.phase >= rate {
                    self.phase -= rate;
                    if self.pcm.pop_front().is_some() {
                        self.frames += 1
                    }
                }
            } else {
                frame.fill(0.)
            }
        }
    }
}
fn output(buffer: Arc<Mutex<Sound>>) -> Option<cpal::Stream> {
    let device = cpal::default_host().default_output_device()?;
    let config: cpal::StreamConfig = device.default_output_config().ok()?.into();
    let rate = config.sample_rate.0 as u64;
    let channels = config.channels as usize;
    let fault = buffer.clone();
    let stream = device
        .build_output_stream(
            &config,
            move |out: &mut [f32], _| {
                if let Ok(mut b) = buffer.try_lock() {
                    b.fill(out, channels, rate)
                } else {
                    out.fill(0.)
                }
            },
            move |_| fault.lock().unwrap().failed = true,
            None,
        )
        .ok()?;
    stream.play().ok()?;
    Some(stream)
}
#[derive(Default)]
pub struct Player {
    pub playing: bool,
    pub message: String,
    pub muted: bool,
    feed: Option<decode::Feed>,
    pending: VecDeque<decode::Frame>,
    stream: Option<cpal::Stream>,
    sound: Arc<Mutex<Sound>>,
    begin: u64,
    epoch: Option<Instant>,
    request: Option<Instant>,
    screen: Option<egui::TextureHandle>,
    cam: Option<egui::TextureHandle>,
    aspect: f32,
}
impl Player {
    pub fn stop(&mut self) {
        self.stream = None;
        self.feed = None;
        self.playing = false;
        self.pending.clear();
        self.request = None;
        self.epoch = None;
    }
    pub fn seek(&mut self, play: bool) {
        self.stop();
        self.message.clear();
        self.playing = play;
        self.request = Some(Instant::now() + Duration::from_millis(if play { 0 } else { 75 }));
    }
    pub fn wake_delay(&self) -> Option<Duration> {
        self.request
            .map(|t| t.saturating_duration_since(Instant::now()))
    }
    fn upload(&mut self, ctx: &egui::Context, f: decode::Frame) {
        let set = |tex: &mut Option<egui::TextureHandle>, size, bytes: &[u8]| {
            let img = egui::ColorImage::from_rgba_unmultiplied(size, bytes);
            if let Some(t) = tex {
                t.set(img, Default::default())
            } else {
                *tex = Some(ctx.load_texture("preview", img, Default::default()))
            }
        };
        set(&mut self.screen, [640, 360], &f.screen);
        self.aspect = f.aspect;
        if let Some(cam) = f.camera {
            set(&mut self.cam, [192, 192], &cam)
        } else {
            self.cam = None;
        }
    }
    pub fn change_blur(&mut self) {
        self.cam = None;
        self.seek(self.playing);
        // Coalesce slider movement before creating another decoder and ML session.
        self.request = Some(Instant::now() + Duration::from_millis(120));
    }
    pub fn tick(
        &mut self,
        ctx: &egui::Context,
        seq: &Sequence,
        sources: &HashMap<String, Source>,
        at: &mut u64,
        clean: Option<Arc<export::voice::Track>>,
        blur_strength: f32,
    ) {
        if seq.0.is_empty() {
            self.stop();
            self.screen = None;
            self.cam = None;
            return;
        }
        if self.request.is_none() && self.feed.is_none() && !self.playing {
            return;
        }
        if let Some(delay) = self.wake_delay().filter(|d| !d.is_zero()) {
            ctx.request_repaint_after(delay);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(12));
        if self.request.take().is_some() {
            self.begin = (*at).min(seq.duration() - 1);
            self.sound = Default::default();
            let mut media = sources.clone();
            if self.muted {
                for source in media.values_mut() {
                    source.mic = false;
                }
            }
            self.feed = Some(decode::start_with_voice(
                seq.clone(),
                media,
                self.begin,
                self.playing,
                if self.muted { None } else { clean },
                blur_strength,
            ));
        }
        while self.pending.len() < 4 {
            let Some(feed) = &self.feed else { break };
            match feed.try_recv() {
                Ok(Ok(mut f)) => {
                    if !self.playing {
                        self.upload(ctx, f);
                        self.stop();
                        return;
                    }
                    self.sound.lock().unwrap().pcm.extend(f.audio.drain(..));
                    self.pending.push_back(f);
                }
                Ok(Err(e)) => {
                    self.stop();
                    self.message = e;
                    self.screen = None;
                    self.cam = None;
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.feed = None;
                    break;
                }
                Err(_) => break,
            }
        }
        if self.epoch.is_none() {
            if self.pending.is_empty() {
                if self.feed.is_none() {
                    self.stop();
                    self.message = "Preview unavailable.".into();
                }
                return;
            }
            if !self.muted && seq.0.iter().any(|c| sources[&c.source_id].mic) {
                self.stream = output(self.sound.clone());
                if self.stream.is_none() {
                    self.message = "Audio output unavailable. Playing muted.".into();
                }
            }
            self.epoch = Some(Instant::now());
        }
        let elapsed = if self.stream.is_some() {
            let b = self.sound.lock().unwrap();
            if b.failed {
                drop(b);
                self.stop();
                self.message = "Audio device lost. Try muted playback.".into();
                return;
            }
            b.frames * 1000 / 48
        } else {
            self.sound.lock().unwrap().pcm.clear();
            self.epoch.unwrap().elapsed().as_micros() as u64
        };
        let now = self.begin + elapsed;
        while self.pending.get(1).is_some_and(|f| f.at <= now + 20) {
            self.pending.pop_front();
        }
        if self.pending.front().is_some_and(|f| f.at <= now + 20) {
            let f = self.pending.pop_front().unwrap();
            self.upload(ctx, f);
        }
        let total = seq.duration();
        *at = now.min(total - 1);
        if now + 21 >= total && self.pending.is_empty() && self.feed.is_none() {
            self.stop();
            *at = total;
        }
    }
    pub fn draw(&self, ui: &mut egui::Ui, bubble: Option<&onetake_core::Bubble>) {
        use egui::*;
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, (w * 0.48).min(257.)), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 8, Color32::BLACK);
        let Some(screen) = &self.screen else {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                if self.feed.is_some() {
                    "Opening media…"
                } else {
                    "No preview"
                },
                FontId::proportional(14.),
                Color32::GRAY,
            );
            return;
        };
        let h = r.height().min(w / self.aspect);
        let view = Rect::from_center_size(r.center(), vec2(h * self.aspect, h));
        p.image(
            screen.id(),
            view,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        if let (Some(tex), Some(b)) = (&self.cam, bubble)
            && b.visible
        {
            let size = view.height().min(view.width()) * b.size;
            let center = view
                .shrink(size / 2.)
                .clamp(view.lerp_inside(vec2(b.center_x, b.center_y)));
            let cam = Rect::from_center_size(center, Vec2::splat(size));
            let radius = if b.shape == "circle" {
                size / 2.
            } else {
                size * 0.16
            };
            let mut mesh = Mesh::with_texture(tex.id());
            let mut add = |pt: Pos2| {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: pt,
                    uv: ((pt - cam.min) / size).to_pos2(),
                    color: Color32::WHITE,
                })
            };
            add(center);
            for (i, c) in [
                cam.right_bottom(),
                cam.left_bottom(),
                cam.left_top(),
                cam.right_top(),
            ]
            .iter()
            .enumerate()
            {
                let inner = cam.shrink(radius).clamp(*c);
                for j in 0..=12 {
                    add(inner
                        + Vec2::angled((i as f32 + j as f32 / 12.) * std::f32::consts::FRAC_PI_2)
                            * radius)
                }
            }
            for i in 0..52 {
                mesh.add_triangle(0, i + 1, (i + 1) % 52 + 1)
            }
            p.add(Shape::mesh(mesh));
        }
    }
}
#[test]
fn sound_clock() {
    let mut s = Sound::default();
    s.pcm.extend(vec![1024; 48000]);
    let mut buf = vec![0.; 88200];
    s.fill(&mut buf, 2, 44100);
    assert_eq!(s.frames, 48000);
    assert_eq!(buf[0], 0.03125);
    s.fill(&mut buf, 2, 44100);
    assert_eq!(s.frames, 48000);
    assert_eq!(buf[0], 0.);
}
