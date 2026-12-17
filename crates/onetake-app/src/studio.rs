use crate::log;
use egui::*;
use onetake_core::{Clock, Document, Preset, Settings};
use std::path::PathBuf;
const BG: Color32 = Color32::from_rgb(12, 16, 23);
const CARD: Color32 = Color32::from_rgb(22, 29, 39);
const LINE: Color32 = Color32::from_rgb(42, 54, 67);
const TEXT: Color32 = Color32::from_rgb(239, 245, 251);
const MUTED: Color32 = Color32::from_rgb(159, 175, 194);
const MINT: Color32 = Color32::from_rgb(80, 230, 193);

fn label(ui: &mut Ui, s: &str) -> Response {
    ui.label(RichText::new(s).size(15.).color(MUTED))
}
pub(crate) fn button(s: &str, primary: bool) -> Button<'static> {
    Button::new(
        RichText::new(s.to_owned())
            .size(15.)
            .strong()
            .color(if primary { BG } else { TEXT }),
    )
    .fill(if primary {
        MINT
    } else {
        Color32::from_rgb(35, 46, 60)
    })
    .stroke(Stroke::NONE)
    .corner_radius(8)
    .min_size(vec2(122., 40.))
}
fn choice(ui: &mut Ui, preset: &mut Preset) -> bool {
    let old = *preset;
    ui.horizontal(|ui| {
        ui.selectable_value(preset, Preset::Standard, "Standard    1080p");
        ui.selectable_value(preset, Preset::Compact, "Compact    720p");
    });
    old != *preset
}
fn card() -> Frame {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1., LINE))
        .corner_radius(14)
        .inner_margin(24)
}
fn mark(p: &Painter, c: Pos2) {
    p.rect_filled(Rect::from_center_size(c, vec2(34., 34.)), 10, MINT);
    for (i, h) in [7., 18., 12., 6.].iter().enumerate() {
        p.rect_filled(
            Rect::from_center_size(c + vec2(i as f32 * 5. - 7.5, 0.), vec2(3., *h)),
            2,
            BG,
        );
    }
}
fn artwork(p: &Painter, r: Rect) {
    let p = p.with_clip_rect(r);
    let center = r.center().y;
    for i in 0..(r.width() / 16.) as i32 {
        for j in -6..=6 {
            p.circle_filled(
                pos2(r.left() + i as f32 * 16., center + j as f32 * 16.),
                1.,
                Color32::from_rgb(43, 65, 78),
            );
        }
    }
    let n = (r.width() / 6.) as i32;
    for i in 0..n {
        let x = i as f32 / n as f32;
        let peak = |a: f32, b: f32| (-((x - a) / b).powi(2)).exp();
        let h = 3.
            + (46. * peak(0.21, 0.07)
                + 91. * peak(0.45, 0.12)
                + 58. * peak(0.73, 0.09)
                + 16. * peak(0.92, 0.04))
                * (0.62 + 0.24 * (x * 112.).sin() + 0.14 * (x * 241.).cos());
        let col = Color32::from_rgb(
            (64. + 50. * x) as u8,
            (234. - 79. * x) as u8,
            (182. + 73. * x) as u8,
        );
        let c = pos2(r.left() + 6. * i as f32, center);
        p.rect_filled(Rect::from_center_size(c, vec2(3.5, h * 2.)), 2, col);
    }
}
pub struct Studio {
    edit: Option<crate::edit::Editor>,
    pub overlay: crate::overlay::Overlays,
    recorder: crate::capture::Recorder,
    home: PathBuf,
    prefs: Settings,
    settings_valid: bool,
    doc: Option<Document>,
    dirty: bool,
    name: String,
    folder: PathBuf,
    creating: bool,
    settings: bool,
    error: Option<String>,
    clock: Clock,
    saved: Option<u64>,
    interrupted: Vec<PathBuf>,
}
impl Studio {
    pub fn new(home: PathBuf) -> Self {
        let loaded = Settings::load(&home.join("settings.json"));
        let error = loaded
            .as_ref()
            .err()
            .map(|e| format!("Cannot read settings.json. Preferences will remain temporary. {e}"));
        let prefs = loaded.unwrap_or_default();
        let folder = prefs
            .folder
            .clone()
            .unwrap_or_else(|| home.join("Projects"));
        let interrupted = prefs
            .recent
            .iter()
            .map(|rel| home.join(rel))
            .filter(|path| {
                Document::open(path).is_ok_and(|doc| crate::capture::Recorder::interrupted(&doc))
            })
            .collect();
        Self {
            edit: None,
            overlay: Default::default(),
            interrupted,
            recorder: Default::default(),
            home,
            prefs,
            settings_valid: error.is_none(),
            doc: None,
            dirty: false,
            name: String::new(),
            folder,
            creating: false,
            settings: false,
            error,
            clock: Clock::start(),
            saved: None,
        }
    }
    fn fail(&mut self, e: std::io::Error) {
        self.error = Some(e.to_string());
        log("file operation failed");
    }
    fn persist(&mut self) {
        if self.settings_valid
            && let Err(e) = self.prefs.save(&self.home.join("settings.json"))
        {
            self.fail(e)
        }
    }
    fn load(&mut self, result: std::io::Result<Document>) {
        match result {
            Ok(doc) => {
                self.prefs.remember(
                    doc.path()
                        .strip_prefix(&self.home)
                        .unwrap_or(doc.path())
                        .to_path_buf(),
                );
                self.interrupted.retain(|p| p != doc.path());
                self.recorder = Default::default();
                self.doc = Some(doc);
                self.dirty = false;
                self.creating = false;
                self.saved = None;
                self.persist();
                log("project opened");
            }
            Err(e) => self.fail(e),
        }
    }
    fn save(&mut self) {
        if let Some(doc) = &mut self.doc {
            match doc.save() {
                Ok(()) => {
                    self.dirty = false;
                    self.saved = Some(self.clock.micros());
                    log("project saved")
                }
                Err(e) => self.fail(e),
            }
        }
    }
    pub fn background(&mut self) -> (bool, bool) {
        if let Some(doc) = &mut self.doc {
            let running = self.recorder.busy();
            self.recorder.poll(doc, &mut self.dirty);
            let done = self
                .edit
                .as_mut()
                .is_some_and(crate::edit::Editor::poll_jobs);
            let exporting = self
                .edit
                .as_ref()
                .is_some_and(crate::edit::Editor::processing);
            return (
                self.recorder.busy() || exporting,
                done || running && !self.recorder.busy(),
            );
        }
        (false, false)
    }
    pub fn floating(
        &mut self,
        events: &winit::event_loop::ActiveEventLoop,
    ) -> (Option<std::time::Instant>, bool) {
        match self
            .overlay
            .sync(events, self.prefs.reading, self.recorder.bar())
        {
            Ok(next) => (next, false),
            Err(e) => {
                self.error = Some(e);
                (None, true)
            }
        }
    }
    pub fn floating_event(
        &mut self,
        id: winit::window::WindowId,
        event: &winit::event::WindowEvent,
    ) -> bool {
        if let Some(a) = self.overlay.event(id, event, &mut self.prefs.reading) {
            self.shortcut(a, std::time::Instant::now());
            return true;
        }
        false
    }
    pub fn shortcut(&mut self, action: crate::shortcuts::Action, at: std::time::Instant) {
        if let Some(doc) = &self.doc {
            self.overlay.shortcut(action);
            self.recorder.shortcut(doc, action, at)
        }
    }
    pub fn exclude_window(&self) -> bool {
        self.recorder.exclude_window()
    }
    pub fn can_close(&mut self) -> bool {
        if self
            .edit
            .as_ref()
            .is_some_and(crate::edit::Editor::exporting)
        {
            self.error = Some("Wait for the export to finish or cancel it before closing.".into());
            return false;
        }
        if !self.recorder.can_edit() {
            self.error = Some(
                "Stop the recording and wait for saving or recovery to finish before closing."
                    .into(),
            );
            return false;
        }
        self.recorder.leave();
        if !self.dirty {
            return true;
        }
        match rfd::MessageDialog::new()
            .set_title("Unsaved changes")
            .set_description("Save changes to this project before closing?")
            .set_buttons(rfd::MessageButtons::YesNoCancel)
            .show()
        {
            rfd::MessageDialogResult::Yes => {
                self.save();
                !self.dirty
            }
            rfd::MessageDialogResult::No => true,
            _ => false,
        }
    }
    fn root(&self) -> PathBuf {
        self.prefs
            .folder
            .clone()
            .unwrap_or_else(|| self.home.join("Projects"))
    }
    pub fn open_path(&mut self, path: PathBuf) {
        if self.doc.is_some() || self.creating || self.settings || self.error.is_some() {
            return;
        }
        let result = std::path::absolute(path).and_then(|mut path| {
            if path.is_dir() {
                path.push("project.json");
            }
            Document::open(&path)
        });
        self.load(result);
    }
    fn open(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Open project.json")
            .set_directory(self.root())
            .add_filter("OneTake project", &["json"])
            .pick_file()
        {
            self.load(Document::open(&path));
        }
    }
    fn start(&mut self) {
        self.name.clear();
        self.folder = self.root();
        self.creating = true;
    }
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let style = ui.style_mut();
        style.spacing.item_spacing = vec2(10., 10.);
        style.spacing.button_padding = vec2(14., 9.);
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.selection.bg_fill = Color32::from_rgb(23, 100, 94);
        style.visuals.extreme_bg_color = BG;
        style.visuals.window_fill = CARD;
        style.visuals.panel_fill = BG;
        let blocked =
            self.overlay.editing || self.creating || self.settings || self.error.is_some();
        if !blocked {
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) && self.dirty {
                self.save()
            }
            if self.doc.is_none() {
                if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
                    self.start()
                }
                if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
                    self.open()
                }
            }
        }
        CentralPanel::default()
            .frame(Frame::new().fill(BG))
            .show(ui, |ui| {
                let bounds = ui.max_rect();
                let width = (bounds.width() - 88.).min(1040.);
                let x = bounds.center().x - width / 2.;
                let y = bounds.top();
                let p = ui.painter().clone();
                mark(&p, pos2(x + 17., y + 37.));
                p.text(
                    pos2(x + 46., y + 37.),
                    Align2::LEFT_CENTER,
                    "OneTake",
                    FontId::proportional(24.),
                    TEXT,
                );
                p.hline(bounds.x_range(), y + 74., Stroke::new(1., LINE));
                if ui
                    .place(
                        Rect::from_min_size(pos2(x + width - 122., y + 17.), vec2(122., 40.)),
                        button("Preferences", false),
                    )
                    .clicked()
                {
                    self.settings = true
                }
                if self.doc.is_some()
                    && ui
                        .place(
                            Rect::from_min_size(pos2(x + width - 268., y + 17.), vec2(136., 40.)),
                            button("Teleprompter", false),
                        )
                        .clicked()
                {
                    self.overlay.editing = true;
                }
                let bottom = bounds.bottom() - 40.;
                p.hline(bounds.x_range(), bottom, Stroke::new(1., LINE));
                p.circle_filled(pos2(x + 5., bottom + 20.), 4., MINT);
                p.text(
                    pos2(x + 18., bottom + 20.),
                    Align2::LEFT_CENTER,
                    "Local workspace",
                    FontId::proportional(13.),
                    MUTED,
                );
                p.text(
                    pos2(x + width, bottom + 20.),
                    Align2::RIGHT_CENTER,
                    "OneTake   /   0.9.0",
                    FontId::monospace(12.),
                    MUTED,
                );
                let mut page = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_max(
                    pos2(x, y + 100.),
                    pos2(x + width, bottom - 12.),
                )));
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(&mut page, |ui| {
                        ui.set_width(ui.available_width());
                        if self.doc.is_some() {
                            self.editor(ui)
                        } else {
                            self.library(ui)
                        }
                        ui.add_space(12.);
                    });
            });
        if self.creating {
            self.create_dialog(&ctx);
        }
        if self.settings {
            self.preferences(&ctx);
        }
        if self.overlay.editing {
            let preview = self.recorder.bar().is_some();
            let dialog = Modal::new(Id::new("reader"))
                .frame(card())
                .show(&ctx, |ui| {
                    self.overlay.dialog(ui, &mut self.prefs.reading, preview)
                });
            if dialog.inner || dialog.should_close() {
                self.overlay.editing = false;
                self.persist();
            }
        }
        if let Some(error) = self.error.clone() {
            Modal::new(Id::new("error")).frame(card()).show(&ctx, |ui| {
                ui.set_width(400.);
                ui.heading("OneTake");
                ui.label(error);
                if ui.button("Dismiss").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.error = None
                }
            });
        }
    }
    fn library(&mut self, ui: &mut Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 218.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 16, Color32::from_rgb(19, 33, 45));
        p.rect_stroke(
            r,
            16,
            Stroke::new(1., Color32::from_rgb(37, 60, 74)),
            StrokeKind::Inside,
        );
        artwork(
            p,
            Rect::from_min_max(r.min + vec2(350., 4.), r.max - vec2(22., 4.)),
        );
        let a = r.min + vec2(30., 28.);
        p.text(
            a,
            Align2::LEFT_TOP,
            "DEMO STUDIO",
            FontId::monospace(13.),
            MINT,
        );
        p.text(
            a + vec2(0., 29.),
            Align2::LEFT_TOP,
            "Your projects",
            FontId::proportional(38.),
            TEXT,
        );
        let b = a + vec2(0., 112.);
        if ui
            .place(
                Rect::from_min_size(b, vec2(147., 42.)),
                button("+  New project", true),
            )
            .on_hover_text("Ctrl+N")
            .clicked()
        {
            self.start()
        }
        if ui
            .place(
                Rect::from_min_size(b + vec2(158., 0.), vec2(130., 42.)),
                button("Open project", false),
            )
            .on_hover_text("Ctrl+O or drop a project folder here")
            .clicked()
        {
            self.open()
        }
        ui.add_space(18.);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Recent projects").size(21.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.prefs.recent.is_empty()
                    && ui
                        .add(Button::new(RichText::new("Clear list").color(MUTED)).frame(false))
                        .clicked()
                {
                    self.prefs.recent.clear();
                    self.persist()
                }
            });
        });
        if self.prefs.recent.is_empty() {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.add_space(4.);
                    ui.label(RichText::new("No recent projects").size(18.));
                    label(
                        ui,
                        "Create a project or open a project.json file to get started.",
                    );
                    ui.add_space(4.);
                });
            });
        }
        for rel in self.prefs.recent.clone() {
            let path = self.home.join(rel);
            let interrupted = self.interrupted.contains(&path);
            let title = path
                .parent()
                .and_then(|p| p.file_name())
                .unwrap_or_default()
                .to_string_lossy();
            let (r, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 74.), Sense::click());
            let p = ui.painter().with_clip_rect(r.shrink2(vec2(0., 0.)));
            p.rect_filled(r, 10, if response.hovered() { LINE } else { CARD });
            let c = r.left_center() + vec2(36., 0.);
            p.rect_filled(
                Rect::from_center_size(c, vec2(40., 40.)),
                9,
                Color32::from_rgb(23, 61, 64),
            );
            p.add(Shape::convex_polygon(
                vec![c + vec2(-5., -8.), c + vec2(8., 0.), c + vec2(-5., 8.)],
                MINT,
                Stroke::NONE,
            ));
            let text_p = p.with_clip_rect(Rect::from_min_max(r.min, r.max - vec2(74., 0.)));
            text_p.text(
                r.min + vec2(74., 13.),
                Align2::LEFT_TOP,
                if interrupted {
                    format!("{title}    ·    Interrupted recording")
                } else {
                    title.to_string()
                },
                FontId::proportional(18.),
                TEXT,
            );
            text_p.text(
                r.min + vec2(74., 40.),
                Align2::LEFT_TOP,
                path.display(),
                FontId::proportional(13.),
                MUTED,
            );
            p.text(
                r.right_center() - vec2(24., 0.),
                Align2::RIGHT_CENTER,
                "Open",
                FontId::proportional(14.),
                MINT,
            );
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.load(Document::open(&path));
                break;
            }
        }
    }
    fn editor(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let available = self.recorder.can_edit()
                && !self
                    .edit
                    .as_ref()
                    .is_some_and(crate::edit::Editor::exporting);
            if ui
                .add_enabled(available, button("All projects", false))
                .on_disabled_hover_text("Finish recording, recovery or export first.")
                .clicked()
                && self.can_close()
            {
                ui.ctx().data_mut(|data| {
                    data.remove::<egui::text_edit::TextEditState>(Id::new("temporary-script"))
                });
                self.edit = None;
                self.overlay = Default::default();
                self.doc = None;
                self.dirty = false;
            }
            if let Some(edit) = self.edit.as_mut() {
                edit.export_button(ui);
                if ui
                    .add_enabled(!edit.exporting(), button("Recorder", false))
                    .clicked()
                {
                    self.edit = None;
                }
            } else if let Some(doc) = &self.doc {
                let ready = self.recorder.can_edit() && doc.takes().next().is_some();
                if ui
                    .add_enabled(ready, button("Edit timeline", true))
                    .on_disabled_hover_text("Finish and save a take first.")
                    .on_hover_text("Close preview and open the timeline.")
                    .clicked()
                {
                    match crate::edit::Editor::open(doc) {
                        Ok(editor) => {
                            self.recorder.leave();
                            self.edit = Some(editor)
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.dirty, button("Save project", true))
                    .on_hover_text("Ctrl+S")
                    .clicked()
                {
                    self.save()
                }
                let just_saved = self
                    .saved
                    .is_some_and(|t| self.clock.micros() - t < 2_000_000);
                if just_saved {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs(2))
                }
                label(
                    ui,
                    if self.dirty {
                        "Unsaved changes"
                    } else if just_saved {
                        "Saved"
                    } else {
                        "Up to date"
                    },
                );
            });
        });
        let Some(doc) = &mut self.doc else { return };
        if let Some(edit) = &mut self.edit {
            edit.show(
                ui,
                doc,
                &mut self.dirty,
                self.settings || self.overlay.editing || self.error.is_some(),
            );
            return;
        }
        ui.add_space(10.);
        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&doc.project.name).size(27.).strong());
            ui.add(Label::new(RichText::new(doc.path().display().to_string()).color(MUTED)).wrap());
            ui.separator();
            self.recorder
                .show(ui, doc, &mut self.dirty, self.prefs.shortcuts);
            ui.separator();
            ui.collapsing("Project notes and export preset", |ui| {
                label(ui, "Project notes");
                self.dirty |= ui
                    .add(
                        TextEdit::multiline(&mut doc.project.notes)
                            .font(FontId::proportional(16.))
                            .hint_text("What will you demonstrate?")
                            .desired_width(f32::INFINITY)
                            .desired_rows(5)
                            .margin(12),
                    )
                    .changed();
                label(ui, "Export preset");
                self.dirty |= choice(ui, &mut doc.project.export.preset);
            });
        });
    }
    fn create_dialog(&mut self, ctx: &Context) {
        let result = Modal::new(Id::new("new")).frame(card()).show(ctx, |ui| {
            ui.set_width(440.);
            ui.heading("New project");
            ui.add_space(8.);
            ui.label("Project name");
            let edit = ui.add(
                TextEdit::singleline(&mut self.name)
                    .desired_width(f32::INFINITY)
                    .margin(9)
                    .hint_text("Product walkthrough"),
            );
            if !ui.memory(|m| m.has_focus(edit.id)) && self.name.is_empty() {
                edit.request_focus()
            }
            ui.label("Save in");
            ui.label(self.folder.display().to_string());
            if ui.button("Choose folder…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .set_directory(&self.folder)
                    .pick_folder()
            {
                self.folder = p
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.name.trim().is_empty(), button("Create project", true))
                    .clicked()
                    || (edit.lost_focus()
                        && ui.input(|i| i.key_pressed(Key::Enter))
                        && !self.name.trim().is_empty())
                {
                    self.load(Document::create(
                        &self.folder,
                        self.name.trim(),
                        self.prefs.preset,
                    ));
                }
                if ui.add(button("Cancel", false)).clicked() {
                    self.creating = false
                }
            });
        });
        if result.should_close() {
            self.creating = false
        }
    }
    fn preferences(&mut self, ctx: &Context) {
        let result = Modal::new(Id::new("settings"))
            .frame(card())
            .show(ctx, |ui| {
                ui.set_width(435.);
                ui.heading("Preferences");
                ui.add_space(8.);
                ui.label("Default project folder");
                ui.label(self.root().display().to_string());
                ui.horizontal(|ui| {
                    if ui.button("Choose folder…").clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .set_directory(self.root())
                            .pick_folder()
                    {
                        self.prefs.folder = Some(p);
                        self.persist()
                    }
                    if ui.button("Use portable folder").clicked() {
                        self.prefs.folder = None;
                        self.persist()
                    }
                });
                ui.separator();
                ui.label("Default preset for new projects");
                if choice(ui, &mut self.prefs.preset) {
                    self.persist()
                }
                ui.separator();
                ui.label("Global shortcuts during preview");
                for (i, title) in ["Start / stop", "Pause / resume", "Mistake marker"]
                    .iter()
                    .enumerate()
                {
                    ui.horizontal(|ui| {
                        ui.label(*title);
                        ui.label("Ctrl + Alt +");
                        egui::ComboBox::from_id_salt(("shortcut", i))
                            .width(60.)
                            .selected_text(self.prefs.shortcuts[i].to_string())
                            .show_ui(ui, |ui| {
                                for key in 'A'..='Z' {
                                    if !matches!(key, 'L' | 'T')
                                        && !self.prefs.shortcuts.contains(&key)
                                        && ui.selectable_label(false, key.to_string()).clicked()
                                    {
                                        self.prefs.shortcuts[i] = key;
                                        self.persist()
                                    }
                                }
                            });
                    });
                }
                ui.label("Settings are stored beside OneTake.exe.");
                if ui.add(button("Done", true)).clicked() {
                    self.settings = false
                }
            });
        if result.should_close() {
            self.settings = false
        }
    }
}

#[test]
fn open_only_from_library() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "onetake-library-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let first = Document::create(&dir, "First project", Preset::Standard)?;
    let second = Document::create(&dir, "Other", Preset::Compact)?;
    let mut studio = Studio::new(dir.clone());
    studio.open_path(first.path().parent().unwrap().into());
    assert_eq!(studio.doc.as_ref().unwrap().path(), first.path());
    studio.dirty = true;
    studio.open_path(second.path().into());
    assert!(studio.dirty);
    assert_eq!(studio.doc.as_ref().unwrap().path(), first.path());
    let mut studio = Studio::new(dir.clone());
    studio.open_path(second.path().into());
    assert_eq!(studio.doc.as_ref().unwrap().path(), second.path());
    std::fs::remove_dir_all(dir)
}
