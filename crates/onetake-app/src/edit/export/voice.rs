use super::*;
use ebur128::{EbuR128, Mode};
use nnnoiseless::DenoiseState;
use std::fs::File;
use std::io::BufWriter;

const N: usize = DenoiseState::FRAME_SIZE;
pub(in crate::edit) struct Track {
    work: Work,
    pub(super) samples: u64,
    pub(in crate::edit) level: f64,
}
impl Track {
    pub(in crate::edit) fn path(&self) -> PathBuf {
        self.work.0.join("sound.wav")
    }
}
fn spec() -> hound::WavSpec {
    hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    }
}
struct Filter {
    model: Box<DenoiseState<'static>>,
    meter: EbuR128,
    writer: hound::WavWriter<BufWriter<File>>,
    input: [f32; N],
    previous: [f32; N],
    active: [bool; N],
    previous_active: [bool; N],
    pending: usize,
    n: usize,
    last: f32,
    hp: f32,
    envelope: f32,
}
impl Filter {
    fn new(path: &Path) -> Result<Self> {
        Ok(Self {
            model: DenoiseState::new(),
            meter: EbuR128::new(1, 48000, Mode::I | Mode::TRUE_PEAK | Mode::HISTOGRAM)?,
            writer: hound::WavWriter::create(path, spec())?,
            input: [0.; N],
            previous: [0.; N],
            active: [false; N],
            previous_active: [false; N],
            pending: 0,
            n: 0,
            last: 0.,
            hp: 0.,
            envelope: 0.,
        })
    }
    fn push(&mut self, v: i16, active: bool) -> Result<()> {
        // First-order 75 Hz high-pass at 48 kHz, before the neural analysis.
        let x = v as f32;
        self.hp = 0.99023 * (self.hp + x - self.last);
        self.last = x;
        self.input[self.n] = self.hp;
        self.active[self.n] = active;
        self.n += 1;
        if self.n == N {
            self.process()?;
        }
        Ok(())
    }
    fn process(&mut self) -> Result<()> {
        let mut wet = [0.; N];
        self.model.process_frame(&mut wet, &self.input);
        // RNNoise emits the previous 10 ms block. Align the dry blend and trim padding.
        let mut block = [0i16; N];
        for i in 0..self.pending {
            let x = (0.91 * wet[i] + 0.09 * self.previous[i]) / 32768.;
            let coeff = if x.abs() > self.envelope {
                0.97938
            } else {
                0.99979
            };
            self.envelope = coeff * self.envelope + (1. - coeff) * x.abs();
            // Compression above -22 dBFS, roughly 2.5:1.
            let gain = (self.envelope * 12.59).max(1.).powf(-0.6);
            let value = if self.previous_active[i] {
                x * gain
            } else {
                0.
            };
            block[i] = (value.clamp(-0.98, 0.98) * 32767.).round() as i16;
            self.writer.write_sample(block[i])?;
        }
        if self.pending > 0 {
            self.meter.add_frames_i16(&block[..self.pending])?;
        }
        self.previous = self.input;
        self.previous_active = self.active;
        self.input.fill(0.);
        self.pending = self.n;
        self.n = 0;
        Ok(())
    }
    fn finish(mut self, target: i32) -> Result<f64> {
        if self.n != 0 {
            self.process()?;
        }
        self.process()?;
        self.writer.finalize()?;
        let level = self.meter.loudness_global()?;
        let peak = self.meter.true_peak(0)?;
        // Limit makeup gain on noise-only and nearly silent edits.
        let db = if level.is_finite() && level > -50. {
            (target as f64 - level).min(18.)
        } else {
            0.
        };
        Ok(10f64.powf(db / 20.).min(0.82 / peak.max(1e-8)))
    }
}
fn render(plan: Plan, target: i32, p: &Progress) -> Result<Track> {
    p.check()?;
    let total = samples(plan.seq.duration()).max(1);
    if total >= (u32::MAX as u64 - 64) / 2 {
        return Err("This edit exceeds the temporary WAV size limit.".into());
    }
    let work = Work::create(&plan.folder)?;
    reserve(&work.0, total * 4)?;
    let temp = work.0.join("filtered.wav");
    let mut filter = Filter::new(&temp)?;
    visit(&plan, p, total, 800, |v, active| filter.push(v, active))?;
    let gain = filter.finish(target)?;
    p.check()?;
    let mut input = hound::WavReader::open(&temp)?;
    let mut out = hound::WavWriter::create(work.0.join("sound.wav"), spec())?;
    let mut meter = EbuR128::new(1, 48000, Mode::I | Mode::HISTOGRAM)?;
    let mut block = Vec::with_capacity(4800);
    for (i, s) in input.samples::<i16>().enumerate() {
        if i % 16384 == 0 {
            p.check()?;
            p.done
                .store(800 + i as u64 * 200 / total, Ordering::Relaxed);
        }
        let v = (s? as f64 * gain).round() as i16;
        out.write_sample(v)?;
        block.push(v);
        if block.len() == 4800 {
            meter.add_frames_i16(&block)?;
            block.clear();
        }
    }
    if !block.is_empty() {
        meter.add_frames_i16(&block)?;
    }
    if out.duration() as u64 != total {
        return Err("Voice track duration mismatch.".into());
    }
    out.finalize()?;
    drop(input);
    fs::remove_file(temp)?;
    Ok(Track {
        work,
        samples: total,
        level: meter.loudness_global()?,
    })
}

#[derive(Default)]
pub(in crate::edit) struct Cleanup {
    job: Option<thread::JoinHandle<std::result::Result<Track, String>>>,
    progress: Arc<Progress>,
    track: Option<Arc<Track>>,
    error: Option<String>,
    enabled: bool,
    available: bool,
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
        if let Some(job) = self.job.take() {
            let _ = job.join();
        }
    }
}
impl Cleanup {
    pub(in crate::edit) fn reset(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
        self.track = None;
        self.error = None;
    }
    pub(in crate::edit) fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub(in crate::edit) fn poll(&mut self) -> bool {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            let result = self.job.take().unwrap().join();
            if !self.progress.cancel.load(Ordering::Relaxed) {
                match result {
                    Ok(Ok(track)) => self.track = Some(Arc::new(track)),
                    Ok(Err(e)) => self.error = Some(e),
                    Err(_) => self.error = Some("Voice processing stopped unexpectedly.".into()),
                }
            }
            return true;
        }
        false
    }
    pub(in crate::edit) fn selected(&self) -> Option<Arc<Track>> {
        if self.enabled && self.available {
            self.track.clone()
        } else {
            None
        }
    }
    pub(in crate::edit) fn ready(&self) -> bool {
        !self.enabled || !self.available || self.track.is_some()
    }
    pub(in crate::edit) fn update(
        &mut self,
        doc: &onetake_core::Document,
        seq: &Sequence,
        sources: &HashMap<String, Source>,
    ) {
        self.poll();
        self.enabled = doc.clean_voice();
        self.available = seq.0.iter().any(|c| sources[&c.source_id].mic);
        if !self.enabled || !self.available {
            self.progress.cancel.store(true, Ordering::Relaxed);
            return;
        }
        if self.job.is_none() && self.track.is_none() && self.error.is_none() {
            let plan = Plan {
                seq: seq.clone(),
                sources: sources.clone(),
                preset: doc.project.export.preset,
                folder: doc.path().parent().unwrap().join("cache"),
                cpu: true,
                blur: 0.,
                clean: None,
            };
            let target = doc.voice_target();
            self.progress = Default::default();
            let p = self.progress.clone();
            self.job = Some(thread::spawn(move || {
                render(plan, target, &p).map_err(|e| e.to_string())
            }));
        }
    }
    pub(in crate::edit) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        doc: &mut onetake_core::Document,
        dirty: &mut bool,
    ) -> bool {
        let old = self.enabled;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Voice");
            ui.selectable_value(&mut self.enabled, false, "Original");
            ui.add_enabled_ui(self.available, |ui| {
                ui.selectable_value(&mut self.enabled, true, "Clean");
            });
            if !self.available {
                ui.label("No microphone track");
            } else if self.enabled {
                if let Some(track) = &self.track {
                    if track.level.is_finite() {
                        ui.label(format!("{:.1} LUFS", track.level));
                    } else {
                        ui.label("Silent or too short to measure");
                    }
                } else if self.error.is_none() {
                    ui.add(
                        egui::ProgressBar::new(
                            self.progress.done.load(Ordering::Relaxed) as f32 / 1000.,
                        )
                        .desired_width(110.)
                        .show_percentage(),
                    );
                    ui.label("Preparing audio…");
                    if ui.button("Cancel").clicked() {
                        self.enabled = false;
                    }
                }
            }
        });
        if self.enabled
            && let Some(e) = &self.error
        {
            ui.colored_label(super::super::GOLD, e);
            if ui.button("Retry voice cleanup").clicked() {
                self.error = None;
                ui.ctx().request_repaint();
            }
        }
        if old != self.enabled {
            self.error = None;
            if !self.enabled {
                self.progress.cancel.store(true, Ordering::Relaxed);
            }
            doc.set_clean_voice(self.enabled);
            *dirty = true;
            ui.ctx().request_repaint();
        }
        old != self.enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mic_free_section() {
        let work = Work::create(&std::env::temp_dir()).unwrap();
        let path = work.0.join("filtered.wav");
        let mut f = Filter::new(&path).unwrap();
        for i in 0..8000 {
            f.push(
                if i < 3711 {
                    (12000. * (i as f32 * 0.07).sin()) as i16
                } else {
                    0
                },
                i < 3711,
            )
            .unwrap();
        }
        f.finish(-16).unwrap();
        let mut reader = hound::WavReader::open(path).unwrap();
        assert!(reader.samples::<i16>().skip(3711).all(|s| s.unwrap() == 0));
    }
    #[test]
    fn silent_edges() {
        let work = Work::create(&std::env::temp_dir()).unwrap();
        for length in [1, 479, 480, 481, 960, 19200] {
            let path = work.0.join("filtered.wav");
            let mut f = Filter::new(&path).unwrap();
            for _ in 0..length {
                f.push(0, true).unwrap();
            }
            assert_eq!(f.finish(-16).unwrap(), 1.);
            let mut w = hound::WavReader::open(path).unwrap();
            assert_eq!(w.duration(), length);
            assert!(w.samples::<i16>().all(|v| v.unwrap() == 0));
        }
    }
}
