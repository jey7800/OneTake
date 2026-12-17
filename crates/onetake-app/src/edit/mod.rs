mod blur;
mod decode;
mod export;
mod player;
mod strip;
mod wave;
use egui::*;
use onetake_core::{Document, Sequence, Source};
use std::collections::HashMap;
use std::sync::mpsc;
const MINT: Color32 = Color32::from_rgb(80, 230, 193);
const GOLD: Color32 = Color32::from_rgb(255, 195, 95);
const MUTED: Color32 = Color32::from_rgb(159, 175, 194);
fn stamp(t: u64) -> String {
    format!(
        "{:02}:{:02}.{:03}",
        t / 60_000_000,
        t / 1_000_000 % 60,
        t / 1000 % 1000
    )
}
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
struct Scan {
    rx: mpsc::Receiver<(String, Result<Vec<u16>, String>)>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
pub struct Editor {
    export: export::Export,
    voice: export::voice::Cleanup,
    seq: Sequence,
    sources: HashMap<String, Source>,
    at: u64,
    undo: Vec<(Sequence, u64)>,
    redo: Vec<(Sequence, u64)>,
    peaks: wave::Waves,
    scan: Option<Scan>,
    warning: String,
    db: i32,
    min_ms: u64,
    gaps: Vec<(u64, u64)>,
    marks: Vec<u64>,
    zoom: f32,
    player: player::Player,
    dragging: bool,
}
impl Editor {
    pub fn exporting(&self) -> bool {
        self.export.busy()
    }
    pub fn processing(&self) -> bool {
        self.export.busy() || self.voice.busy()
    }
    pub fn poll_jobs(&mut self) -> bool {
        self.export.poll() | self.voice.poll()
    }
    pub fn export_button(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                !self.seq.0.is_empty() && self.voice.ready(),
                crate::studio::button("Export MP4", true),
            )
            .clicked()
        {
            self.player.stop();
            self.export.open = true;
        }
    }

    pub fn open(doc: &Document) -> std::io::Result<Self> {
        let (seq, sources) = doc.sequence()?;
        let (tx, rx) = mpsc::channel();
        let work = sources.clone();
        let scan = Scan {
            rx,
            cancel: Default::default(),
        };
        let cancel = scan.cancel.clone();
        std::thread::spawn(move || {
            for (id, s) in work {
                if s.mic
                    && tx
                        .send((id, wave::analyze(&s, &cancel).map_err(|e| e.to_string())))
                        .is_err()
                {
                    break;
                }
            }
        });
        let mut player = player::Player::default();
        player.seek(false);
        let marks = seq.marks(&sources);
        let mut voice = export::voice::Cleanup::default();
        voice.update(doc, &seq, &sources);
        Ok(Self {
            export: Default::default(),
            voice,
            seq,
            sources,
            at: 0,
            undo: vec![],
            redo: vec![],
            peaks: HashMap::new(),
            scan: Some(scan),
            warning: String::new(),
            db: -40,
            min_ms: 700,
            gaps: vec![],
            marks,
            zoom: 1.,
            player,
            dragging: false,
        })
    }
    fn refresh(&mut self) {
        self.gaps = wave::silences(&self.seq, &self.peaks, self.db, self.min_ms);
        self.marks = self.seq.marks(&self.sources);
    }
    fn seek(&mut self, t: u64) {
        self.at = t.min(self.seq.duration());
        self.player.seek(false)
    }
    fn apply(
        &mut self,
        doc: &mut Document,
        dirty: &mut bool,
        next: Sequence,
        at: u64,
        history: i32,
    ) {
        if let Err(e) = doc.set_sequence(&next) {
            self.warning = e.to_string();
            return;
        }
        let changed = self.seq.0.len() != next.0.len()
            || self.seq.0.iter().zip(&next.0).any(|(a, b)| {
                a.source_id != b.source_id
                    || a.source_in != b.source_in
                    || a.source_out != b.source_out
            });
        if changed {
            self.voice.reset();
        }
        let prev = (std::mem::replace(&mut self.seq, next), self.at);
        if history < 0 {
            self.redo.push(prev)
        } else {
            if history == 0 {
                self.redo.clear()
            }
            self.undo.push(prev);
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
        *dirty = true;
        if changed {
            self.refresh();
        }
        self.seek(at);
    }
    fn history(&mut self, doc: &mut Document, dirty: &mut bool, undo: bool) {
        if let Some((seq, t)) = if undo {
            self.undo.pop()
        } else {
            self.redo.pop()
        } {
            self.apply(doc, dirty, seq, t, if undo { -1 } else { 1 });
        }
    }
    fn toggle(&mut self) {
        if self.player.playing {
            self.player.stop()
        } else {
            if self.at >= self.seq.duration() {
                self.at = 0
            }
            self.player.seek(true)
        }
    }
    fn step(&mut self, forward: bool) {
        if let Some(i) = self.selected() {
            let c = &self.seq.0[i];
            let start = self.seq.start(i);
            let local = c.source_in + self.at - start;
            let frame = local * 30 / 1_000_000;
            let target = if forward {
                start + ((frame + 1) * 1_000_000).div_ceil(30).min(c.source_out) - c.source_in
            } else if self.at == start {
                start.saturating_sub(1)
            } else {
                let previous = if local == c.source_out {
                    (local - 1) * 30 / 1_000_000
                } else {
                    frame.saturating_sub(1)
                };
                start
                    + (previous * 1_000_000)
                        .div_ceil(30)
                        .saturating_sub(c.source_in)
            };
            self.seek(target)
        }
    }
    fn selected(&self) -> Option<usize> {
        self.seq
            .locate(self.at.min(self.seq.duration().saturating_sub(1)))
            .map(|x| x.0)
    }
    pub fn show(&mut self, ui: &mut Ui, doc: &mut Document, dirty: &mut bool, blocked: bool) {
        let blocked = blocked || self.export.open;
        if let Some(scan) = &self.scan {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
            match scan.rx.try_recv() {
                Ok((id, Ok(v))) => {
                    self.peaks.insert(id, v);
                    self.refresh();
                }
                Ok((id, Err(e))) => self.warning = format!("{id} audio unavailable. {e}"),
                Err(mpsc::TryRecvError::Disconnected) => self.scan = None,
                Err(_) => {}
            }
        }
        self.voice.update(doc, &self.seq, &self.sources);
        if self.voice.busy() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.player.tick(
            ui.ctx(),
            &self.seq,
            &self.sources,
            &mut self.at,
            self.voice.selected(),
            blur::strength(doc),
        );
        ui.spacing_mut().button_padding = vec2(9., 6.);
        ui.spacing_mut().item_spacing = vec2(7., 7.);
        let key = |key, mods| {
            !blocked
                && ui.memory(|m| m.focused().is_none())
                && ui.input_mut(|i| i.consume_key(mods, key))
        };
        let undo = key(Key::Z, Modifiers::COMMAND);
        let redo = key(Key::Y, Modifiers::COMMAND);
        let play = key(Key::Space, Modifiers::NONE);
        let split = key(Key::S, Modifiers::NONE);
        let delete = key(Key::Delete, Modifiers::NONE);
        if key(Key::ArrowLeft, Modifiers::NONE) {
            self.step(false)
        }
        if key(Key::ArrowRight, Modifiers::NONE) {
            self.step(true)
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                .clicked()
                || undo
            {
                self.history(doc, dirty, true)
            }
            if ui
                .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                .clicked()
                || redo
            {
                self.history(doc, dirty, false)
            }
            if self.seq.0.is_empty() {
                ui.label("Empty timeline. Undo or add a recording.");
            }
            if let Some(i) = self.selected() {
                let start = self.seq.start(i);
                let n = self.seq.0.len();
                let can = self.at > start && self.at < self.seq.duration();
                if ui.add_enabled(can, Button::new("Split  S")).clicked() || split && can {
                    let mut next = self.seq.clone();
                    next.split(self.at);
                    self.apply(doc, dirty, next, self.at, 0);
                } else if ui.button("Delete clip").clicked() || delete {
                    let mut next = self.seq.clone();
                    next.0.remove(i);
                    self.apply(doc, dirty, next, start, 0);
                } else {
                    for (label, to) in [
                        ("Move left", i.checked_sub(1)),
                        ("Move right", (i + 1 < n).then_some(i + 1)),
                    ] {
                        if ui.add_enabled(to.is_some(), Button::new(label)).clicked() {
                            let to = to.unwrap();
                            let mut next = self.seq.clone();
                            next.move_clip(i, to);
                            let at = next.start(to);
                            self.apply(doc, dirty, next, at, 0);
                            break;
                        }
                    }
                }
            }
            ui.menu_button("Add take", |ui| {
                let mut ids = self.sources.keys().cloned().collect::<Vec<_>>();
                ids.sort();
                for id in ids {
                    if ui.button(&id).clicked() {
                        let s = &self.sources[&id];
                        let mut next = self.seq.clone();
                        next.append(&id, s.duration, s.camera);
                        self.apply(doc, dirty, next, self.seq.duration(), 0);
                        ui.close();
                    }
                }
            });
        });
        if self.voice.controls(ui, doc, dirty) {
            let resume = self.player.playing && self.voice.ready();
            self.player.seek(resume);
        }
        let panel = ui.available_width() - 232.;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(panel, 0.), Layout::top_down(Align::Min), |ui| {
                ui.set_width(panel);
                self.player
                    .draw(ui, self.selected().map(|i| &self.seq.0[i].camera));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !self.seq.0.is_empty() && self.voice.ready(),
                            Button::new(
                                RichText::new(if self.player.playing { "Pause" } else { "Play" })
                                    .color(MINT),
                            ),
                        )
                        .on_hover_text("Space")
                        .clicked()
                        || play && self.voice.ready()
                    {
                        self.toggle()
                    }
                    if ui.button("Start").clicked() {
                        self.seek(0)
                    }
                    if ui.checkbox(&mut self.player.muted, "Mute").changed() {
                        self.player.seek(self.player.playing)
                    }
                    ui.monospace(format!(
                        "{} / {}",
                        stamp(self.at),
                        stamp(self.seq.duration())
                    ));
                });
            });
            ui.vertical(|ui| {
                ui.set_width(221.);
                self.inspector(ui, doc, dirty);
            });
        });
        self.timeline(ui, doc, dirty);
        self.export.show(
            ui.ctx(),
            doc,
            dirty,
            &self.seq,
            &self.sources,
            self.voice.selected(),
        );
        if let Some(delay) = self.player.wake_delay() {
            ui.ctx().request_repaint_after(delay);
        }
        if ui.input(|i| i.pointer.any_released()) {
            ui.ctx().request_repaint();
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.dragging = false;
        }
        if !self.player.message.is_empty() {
            ui.colored_label(GOLD, &self.player.message);
        }
        if !self.warning.is_empty() {
            ui.colored_label(GOLD, &self.warning);
        }
    }
    fn inspector(&mut self, ui: &mut Ui, doc: &mut Document, dirty: &mut bool) {
        if let Some(i) = self.selected() {
            let clip = &self.seq.0[i];
            ui.label(
                RichText::new(format!("Clip {}   /   {}", i + 1, self.seq.0.len()))
                    .strong()
                    .color(MINT),
            );
            ui.label(format!(
                "{}   ·   {}",
                clip.source_id,
                stamp(clip.duration())
            ));
            if self.sources[&clip.source_id].camera {
                let mut b = clip.camera.clone();
                let mut drag = false;
                ui.checkbox(&mut b.visible, "Show camera");
                ui.add_enabled_ui(b.visible, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut b.shape, "circle".into(), "Circle");
                        ui.selectable_value(&mut b.shape, "rounded".into(), "Rounded");
                    });
                    ui.spacing_mut().slider_width = 104.;
                    for (value, label, low, high) in [
                        (&mut b.size, "Size", 0.1, 0.65),
                        (&mut b.center_x, "X", 0., 1.),
                        (&mut b.center_y, "Y", 0., 1.),
                    ] {
                        drag |= ui
                            .add(
                                Slider::new(value, low..=high)
                                    .fixed_decimals(2)
                                    .text(label)
                                    .clamping(SliderClamping::Edits),
                            )
                            .dragged();
                    }
                });
                if b != clip.camera {
                    let mut next = self.seq.clone();
                    next.0[i].camera = b;
                    if drag && self.dragging {
                        match doc.set_sequence(&next) {
                            Ok(()) => {
                                self.seq = next;
                                *dirty = true;
                            }
                            Err(e) => self.warning = e.to_string(),
                        }
                    } else {
                        self.apply(doc, dirty, next, self.at, 0);
                    }
                    self.dragging = drag;
                }
            } else {
                ui.colored_label(MUTED, "No camera in this take");
            }
        }
        ui.separator();
        if self.seq.0.iter().any(|c| self.sources[&c.source_id].camera) {
            let (mut enabled, mut amount) = doc.background_blur();
            let toggle = ui
                .checkbox(&mut enabled, "Blur background")
                .on_hover_text("All visible camera clips. Check the edges before sharing.")
                .changed();
            let mut changed = false;
            if enabled {
                ui.spacing_mut().slider_width = 104.;
                changed = ui
                    .add(
                        Slider::new(&mut amount, 0.01..=1.)
                            .fixed_decimals(2)
                            .text("Strength"),
                    )
                    .changed();
            }
            if toggle || changed {
                doc.set_background_blur(enabled, amount);
                *dirty = true;
                self.player.change_blur();
                ui.ctx().request_repaint();
            }
            ui.separator();
        }
        ui.label("Silence detection");
        ui.spacing_mut().slider_width = 104.;
        let threshold = ui
            .add(Slider::new(&mut self.db, -65..=-15).suffix(" dB"))
            .changed();
        let length = ui
            .add(
                Slider::new(&mut self.min_ms, 200..=3000)
                    .step_by(100.)
                    .suffix(" ms"),
            )
            .changed();
        if threshold || length {
            self.refresh()
        }
    }
}

#[cfg(test)]
mod tests;
