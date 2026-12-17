use super::*;
use egui::{ScrollArea, Slider, TextEdit, Ui};

impl Overlays {
    pub fn dialog(&mut self, ui: &mut Ui, p: &mut Reading, preview: bool) -> bool {
        ui.set_width(510.);
        ui.heading("Teleprompter");
        if preview {
            ui.label("Close preview to edit your script.");
        } else {
            ui.label("Paste your script   ·   # Heading     **bold**     - bullet");
            ScrollArea::vertical().max_height(122.).show(ui, |ui| {
                if ui
                    .add(
                        TextEdit::multiline(&mut self.script)
                            .id(egui::Id::new("temporary-script"))
                            .desired_rows(5)
                            .desired_width(f32::INFINITY)
                            .char_limit(100_000)
                            .hint_text("Your text stays in memory until you leave the project."),
                    )
                    .changed()
                {
                    self.dirty = true;
                    self.offset = 0.;
                    self.layout = None;
                    self.playing = false;
                    if self.script.trim().is_empty() {
                        self.hide();
                        self.keys = None
                    } else if self.keys.is_none() {
                        self.keys = Some(ReaderKeys::register());
                        self.visible = true;
                    }
                }
            });
        }
        ui.columns(2, |cols| {
            cols[0].add(Slider::new(&mut p.font, 16..=44).text("Font"));
            cols[0].add(Slider::new(&mut p.width, 350..=760).text("Width"));
            cols[1].add(
                Slider::new(&mut p.opacity, 35..=100)
                    .suffix("%")
                    .text("Opacity"),
            );
            cols[1].add(Slider::new(&mut p.speed, 4..=90).text("Speed (px/s)"));
        });
        ui.separator();
        let has_script = self.keys.is_some();
        ui.horizontal(|ui| {
            ui.add_enabled(
                has_script,
                egui::Checkbox::new(&mut self.visible, "Show script"),
            );
            let lock = egui::Checkbox::new(&mut self.pass, "Click through");
            self.dirty |= ui.add_enabled(self.visible, lock).changed();
            if ui.button("Recenter").clicked() {
                self.reader = None;
                self.controls = None;
            }
        });
        if !self.visible {
            self.hide();
        }
        if let Some(keys) = &self.keys {
            let mut missing = Vec::new();
            for (ok, key) in keys.active.iter().zip(["Space / F8", "T", "L"]) {
                if !ok {
                    missing.push(key);
                }
            }
            if !missing.is_empty() {
                let warning = format!(
                    "Unavailable shortcuts ({})  ·  Use on-screen controls.",
                    missing.join(", ")
                );
                ui.colored_label(egui::Color32::LIGHT_RED, warning);
            }
        }
        let play = self.keys.as_ref().map_or("Space", |keys| keys.play);
        ui.label(format!(
            "Ctrl + Alt     ·     {play}   Play / pause      T   Show / hide      L   Lock / unlock"
        ));
        ui.checkbox(&mut p.bar, "Show recording controls during preview");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Only display settings are saved.");
            if ui.button("Done").clicked() {
                self.failed = false;
                return true;
            }
            false
        })
        .inner
    }
}
