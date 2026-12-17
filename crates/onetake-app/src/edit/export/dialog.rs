use super::*;
use egui::{Context, Id, Modal, ProgressBar};
use std::os::windows::process::CommandExt;

type Job = thread::JoinHandle<std::result::Result<(PathBuf, bool), String>>;
#[derive(Default)]
pub(in crate::edit) struct Export {
    pub(in crate::edit) open: bool,
    cpu: bool,
    job: Option<Job>,
    progress: Arc<Progress>,
    result: Option<std::result::Result<(PathBuf, bool), String>>,
}
impl Drop for Export {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }
}
impl Export {
    pub(in crate::edit) fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub(in crate::edit) fn poll(&mut self) -> bool {
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            self.result = Some(
                self.job
                    .take()
                    .unwrap()
                    .join()
                    .unwrap_or_else(|_| Err("Export stopped unexpectedly.".into())),
            );
            return true;
        }
        false
    }
    pub(in crate::edit) fn show(
        &mut self,
        ctx: &Context,
        doc: &mut onetake_core::Document,
        dirty: &mut bool,
        editor: &Sequence,
        sources: &HashMap<String, Source>,
        clean: Option<Arc<voice::Track>>,
    ) {
        self.poll();
        if !self.open {
            return;
        }
        let folder = doc.path().parent().unwrap().join("exports");
        let modal = Modal::new(Id::new("mp4")).show(ctx, |ui| {
            ui.set_width(424.);
            ui.heading("Export MP4");
            ui.label(format!(
                "{} clips    ·    {}    ·    H.264 + AAC",
                editor.0.len(),
                super::super::stamp(editor.duration())
            ));
            ui.separator();
            if self.busy() {
                ctx.request_repaint_after(Duration::from_millis(100));
                let p = &self.progress;
                let stage = match p.stage.load(Ordering::Relaxed) {
                    0 => "Preparing audio",
                    1 => "Encoding video with Media Foundation",
                    2 => "Encoding video on CPU",
                    _ => "Hardware unavailable. Retrying on CPU.",
                };
                ui.label(stage);
                ui.add(
                    ProgressBar::new(p.done.load(Ordering::Relaxed) as f32 / 1000.)
                        .show_percentage(),
                );
                if p.cancel.load(Ordering::Relaxed) {
                    ui.label("Cancelling…");
                } else if ui.button("Cancel export").clicked() {
                    p.cancel.store(true, Ordering::Relaxed);
                }
            } else if let Some(result) = &self.result {
                match result {
                    Ok((path, hw)) => {
                        ui.colored_label(
                            super::super::MINT,
                            if *hw {
                                "Saved with hardware encoding"
                            } else {
                                "Saved with CPU encoding"
                            },
                        );
                        ui.label(path.display().to_string());
                        if ui.button("Show in folder").clicked() {
                            let _ = std::process::Command::new("explorer.exe")
                                .creation_flags(0x08000000)
                                .arg("/select,")
                                .arg(path)
                                .spawn();
                        }
                    }
                    Err(e) => {
                        ui.colored_label(super::super::GOLD, e);
                    }
                }
                if ui.button("Done").clicked() {
                    self.open = false;
                }
            } else {
                ui.horizontal(|ui| {
                    let preset = &mut doc.project.export.preset;
                    *dirty |= ui
                        .selectable_value(preset, Preset::Standard, "Standard   1080p")
                        .changed();
                    *dirty |= ui
                        .selectable_value(preset, Preset::Compact, "Compact   720p")
                        .changed();
                });
                ui.label(if clean.is_some() {
                    "Audio   ·   Clean voice"
                } else {
                    "Audio   ·   Original"
                });
                if super::super::blur::strength(doc) > 0. {
                    ui.label("Video   ·   Background blur on visible camera clips");
                }
                ui.checkbox(&mut self.cpu, "Force CPU encoding");
                ui.label("The current edit will be saved as a new MP4 in");
                ui.label(folder.display().to_string());
                ui.label("Existing exports and original media stay intact.");
                ui.label("Mute affects playback only. Use Ctrl+S to keep your edits.");
                ui.horizontal(|ui| {
                    if ui.add(crate::studio::button("Export", true)).clicked() {
                        let plan = Plan {
                            seq: editor.clone(),
                            sources: sources.clone(),
                            preset: doc.project.export.preset,
                            folder,
                            cpu: self.cpu,
                            blur: super::super::blur::strength(doc),
                            clean,
                        };
                        self.progress = Default::default();
                        let p = self.progress.clone();
                        self.job = Some(thread::spawn(move || {
                            run(plan, &p).map_err(|e| e.to_string())
                        }));
                        ctx.request_repaint();
                    }
                    if ui.button("Back").clicked() {
                        self.open = false
                    }
                });
            }
        });
        if !self.busy() && modal.should_close() {
            self.open = false;
        }
        if !self.open {
            self.result = None;
        }
    }
}
