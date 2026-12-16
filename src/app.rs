//! The collage editor window. Interaction follows PIC's collage editor: settings sidebar on
//! the left, live canvas on the right, drag a photo onto another to swap them, right-click a
//! photo for Rotate / Remove, Ctrl+Z / Ctrl+Shift+Z for undo / redo.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use eframe::egui::{
    self, epaint, pos2, vec2, Align, Color32, CursorIcon, Key, Layout, Modifiers, PointerButton, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use rayon::prelude::*;

use crate::export::{self, ExportFormat, ExportSettings, PrintUnit, SizeChoice, PRESETS};
use crate::geometry::{self, RectF, TileGeometry};
use crate::history::History;
use crate::imaging::{self, LoadedPhoto};
use crate::model::*;
use crate::render;

const ACCENT: Color32 = Color32::from_rgb(0x35, 0x84, 0xe4);
const DROP_TARGET: Color32 = Color32::from_rgb(0x4d, 0x9f, 0xdb);
const DRAG_OPACITY: f32 = 0.62;
const SETTINGS_KEY: &str = "collage-export-choice";
const LAST_DIR_KEY: &str = "collage-last-dir";
const PROJECT_EXTENSION: &str = "collage.json";
const MAX_VIEW_ZOOM: f32 = 6.0;
/// Space around the canvas in the preview.
const VIEW_MARGIN: f32 = 24.0;

enum Purpose {
    Add,
    Refresh(Vec<u64>),
    Replace(u64),
}

struct LoadJob {
    purpose: Purpose,
    paths: Vec<PathBuf>,
    results: Vec<Option<Result<LoadedPhoto, String>>>,
    received: usize,
    rx: mpsc::Receiver<(usize, Result<LoadedPhoto, String>)>,
}

#[derive(Clone, Copy, PartialEq)]
enum DragMode {
    Swap,
    Pan,
}

struct DragState {
    index: usize,
    mode: DragMode,
    origin: Pos2,
    target: Option<usize>,
}

enum ExportState {
    Idle,
    Dialog,
    Running { progress: Arc<AtomicUsize>, total: usize, rx: mpsc::Receiver<Result<PathBuf, String>> },
    Done(PathBuf),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Effect {
    Redraw,
    Spacing,
    Relayout,
}

/// A settings change: what to recompute and which undo burst it belongs to.
struct Edit {
    effect: Effect,
    burst: Option<&'static str>,
}

enum Command {
    Undo,
    Redo,
    Reset,
    Shuffle,
    AddPhotos,
    AddFolder,
    OpenProject,
    SaveProject,
    Export,
    Exit,
}

enum TileAction {
    BringToFront,
    RotateRight,
    RotateLeft,
    ResetCrop,
    Replace,
    Remove,
}

pub struct CollageApp {
    project: CollageProject,
    history: History,
    textures: HashMap<u64, egui::TextureHandle>,
    offline: HashSet<u64>,
    jobs: Vec<LoadJob>,
    messages: Vec<String>,
    next_photo_id: u64,
    drag: Option<DragState>,
    /// Photo whose right-click menu is open.
    menu_tile: Option<usize>,
    /// Preview zoom (1 = fit to the window) and the scroll position of the zoomed view.
    view_zoom: f32,
    view_offset: Vec2,
    view_size: Vec2,
    pending_view_offset: Option<Vec2>,
    export_settings: ExportSettings,
    export_state: ExportState,
    last_dir: Option<PathBuf>,
    /// Developer aid: `COLLAGE_SCREENSHOT=out.png` saves the window once loaded, then exits.
    screenshot: Option<(PathBuf, u32)>,
}

impl CollageApp {
    pub fn new(cc: &eframe::CreationContext<'_>, startup: Vec<PathBuf>) -> Self {
        let (export_settings, last_dir) = match cc.storage {
            Some(storage) => (
                eframe::get_value(storage, SETTINGS_KEY).unwrap_or_default(),
                eframe::get_value::<PathBuf>(storage, LAST_DIR_KEY),
            ),
            None => (ExportSettings::default(), None),
        };
        let mut app = Self {
            project: CollageProject::default(),
            history: History::default(),
            textures: HashMap::new(),
            offline: HashSet::new(),
            jobs: Vec::new(),
            messages: Vec::new(),
            next_photo_id: 1,
            drag: None,
            menu_tile: None,
            // Developer aid for screenshots: COLLAGE_SCREENSHOT_ZOOM=2.5 starts zoomed in.
            view_zoom: std::env::var("COLLAGE_SCREENSHOT_ZOOM").ok().and_then(|z| z.parse().ok()).unwrap_or(1.0f32).clamp(1.0, MAX_VIEW_ZOOM),
            view_offset: Vec2::ZERO,
            view_size: Vec2::ZERO,
            pending_view_offset: None,
            export_settings,
            export_state: if std::env::var_os("COLLAGE_SCREENSHOT_EXPORT").is_some() { ExportState::Dialog } else { ExportState::Idle },
            last_dir,
            screenshot: std::env::var_os("COLLAGE_SCREENSHOT").map(|p| (PathBuf::from(p), 0)),
        };
        app.open_paths(&cc.egui_ctx, startup);
        app
    }

    // ----------------------------------------------------------------- loading

    /// Open whatever was given: folders (their images), image files, or a saved project.
    fn open_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let mut images = Vec::new();
        for path in paths {
            if path.is_dir() {
                match imaging::images_in_folder(&path) {
                    Ok(found) if found.is_empty() => self.messages.push(format!("No images found in {}", path.display())),
                    Ok(found) => images.extend(found),
                    Err(e) => self.messages.push(format!("Cannot read {}: {e}", path.display())),
                }
                self.last_dir = Some(path);
            } else if path.to_string_lossy().to_lowercase().ends_with(".json") {
                self.load_project(ctx, &path);
            } else if imaging::is_image(&path) {
                images.push(path);
            }
        }
        if !images.is_empty() {
            self.spawn_load(ctx, Purpose::Add, images);
        }
    }

    fn spawn_load(&mut self, ctx: &egui::Context, purpose: Purpose, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let job_paths = paths.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            job_paths.into_par_iter().enumerate().for_each_with(tx, |tx, (i, path)| {
                let _ = tx.send((i, imaging::load_photo(&path)));
                ctx.request_repaint();
            });
        });
        let results = paths.iter().map(|_| None).collect();
        self.jobs.push(LoadJob { purpose, paths, results, received: 0, rx });
    }

    fn poll_jobs(&mut self, ctx: &egui::Context) {
        let mut finished = Vec::new();
        for (index, job) in self.jobs.iter_mut().enumerate() {
            while let Ok((i, result)) = job.rx.try_recv() {
                if job.results[i].is_none() {
                    job.received += 1;
                }
                job.results[i] = Some(result);
            }
            if job.received == job.paths.len() {
                finished.push(index);
            }
        }
        for index in finished.into_iter().rev() {
            let job = self.jobs.remove(index);
            self.finish_job(ctx, job);
        }
    }

    fn install_texture(&mut self, ctx: &egui::Context, id: u64, loaded: &LoadedPhoto) {
        let size = [loaded.preview.width() as usize, loaded.preview.height() as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, loaded.preview.as_raw());
        let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
        self.textures.insert(id, ctx.load_texture(format!("photo-{id}"), image, options));
        self.offline.remove(&id);
    }

    fn new_photo(&mut self, path: PathBuf, loaded: &LoadedPhoto) -> CollagePhoto {
        let id = self.next_photo_id;
        self.next_photo_id += 1;
        CollagePhoto {
            id,
            path,
            width: loaded.width,
            height: loaded.height,
            aspect_ratio: loaded.width as f32 / loaded.height as f32,
            visual_weight: loaded.visual_weight,
        }
    }

    fn finish_job(&mut self, ctx: &egui::Context, job: LoadJob) {
        let results = job.paths.into_iter().zip(job.results.into_iter().map(|r| r.expect("all results received")));
        match job.purpose {
            Purpose::Add => {
                let before = self.project.clone();
                let was_empty = self.project.items.is_empty();
                let known: HashSet<PathBuf> = self.project.items.iter().map(|i| i.photo.path.clone()).collect();
                let mut added = 0;
                for (path, result) in results {
                    if known.contains(&path) {
                        continue;
                    }
                    match result {
                        Ok(loaded) => {
                            let photo = self.new_photo(path, &loaded);
                            self.install_texture(ctx, photo.id, &loaded);
                            self.project.items.push(CollageItem::new(photo));
                            added += 1;
                        }
                        Err(e) => self.messages.push(format!("{}: {e}", file_name(&path))),
                    }
                }
                if added > 0 {
                    self.history.record(&before, None);
                    if was_empty {
                        self.project.choose_smart_canvas();
                    }
                    self.project.relayout();
                }
            }
            Purpose::Refresh(ids) => {
                for ((path, result), id) in results.zip(ids) {
                    match result {
                        Ok(loaded) => self.install_texture(ctx, id, &loaded),
                        Err(e) => {
                            self.offline.insert(id);
                            self.messages.push(format!("{}: {e}", file_name(&path)));
                        }
                    }
                }
            }
            Purpose::Replace(old_id) => {
                for (path, result) in results {
                    match result {
                        Ok(loaded) => {
                            let Some(index) = self.project.items.iter().position(|i| i.photo.id == old_id) else { return };
                            let photo = self.new_photo(path, &loaded);
                            self.install_texture(ctx, photo.id, &loaded);
                            self.history.record(&self.project, None);
                            let item = &mut self.project.items[index];
                            item.photo = photo;
                            item.rotation = 0.0;
                            item.reset_crop();
                            if self.project.fits_photos() {
                                self.project.relayout();
                            }
                        }
                        Err(e) => self.messages.push(format!("{}: {e}", file_name(&path))),
                    }
                }
            }
        }
    }

    fn loading_count(&self) -> (usize, usize) {
        self.jobs.iter().fold((0, 0), |(done, total), j| (done + j.received, total + j.paths.len()))
    }

    // ----------------------------------------------------------------- project files

    fn load_project(&mut self, ctx: &egui::Context, path: &Path) {
        let parsed = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str::<CollageProject>(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string()));
        match parsed {
            Ok(mut project) => {
                if project.arrangement.as_ref().is_none_or(|a| a.photo_count() != project.items.len()) {
                    project.relayout();
                }
                // Give photos fresh ids for this session.
                let mut ids = Vec::new();
                let mut paths = Vec::new();
                for item in &mut project.items {
                    item.photo.id = self.next_photo_id;
                    self.next_photo_id += 1;
                    ids.push(item.photo.id);
                    paths.push(item.photo.path.clone());
                }
                self.history.record(&self.project, None);
                self.project = project;
                self.spawn_load(ctx, Purpose::Refresh(ids), paths);
                self.last_dir = path.parent().map(Path::to_path_buf);
            }
            Err(e) => self.messages.push(format!("Could not open {}: {e}", path.display())),
        }
    }

    fn save_project_to(&mut self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(&self.project).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    // ----------------------------------------------------------------- commands

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        match command {
            Command::Undo => {
                if let Some(p) = self.history.undo(&self.project) {
                    self.project = p;
                }
            }
            Command::Redo => {
                if let Some(p) = self.history.redo(&self.project) {
                    self.project = p;
                }
            }
            Command::Reset => {
                self.history.record(&self.project, None);
                self.project.reset_settings();
            }
            Command::Shuffle => {
                if self.project.items.len() >= 2 {
                    self.history.record(&self.project, None);
                    self.project.shuffle();
                }
            }
            Command::AddPhotos => {
                let mut dialog = rfd::FileDialog::new().set_title("Add Photos").add_filter("Images", &imaging::IMAGE_EXTENSIONS);
                if let Some(dir) = &self.last_dir {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(files) = dialog.pick_files() {
                    self.last_dir = files.first().and_then(|f| f.parent()).map(Path::to_path_buf);
                    self.open_paths(ctx, files);
                }
            }
            Command::AddFolder => {
                let mut dialog = rfd::FileDialog::new().set_title("Choose a folder of photos");
                if let Some(dir) = &self.last_dir {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(folder) = dialog.pick_folder() {
                    self.open_paths(ctx, vec![folder]);
                }
            }
            Command::OpenProject => {
                let mut dialog = rfd::FileDialog::new().set_title("Open Collage Project").add_filter("Collage project", &["json"]);
                if let Some(dir) = &self.last_dir {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(file) = dialog.pick_file() {
                    self.load_project(ctx, &file);
                }
            }
            Command::SaveProject => {
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Save Collage Project")
                    .add_filter("Collage project", &["json"])
                    .set_file_name(format!("{}.{PROJECT_EXTENSION}", timestamp_name()));
                if let Some(dir) = &self.last_dir {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(file) = dialog.save_file() {
                    if let Err(e) = self.save_project_to(&file) {
                        self.messages.push(format!("Could not save project: {e}"));
                    }
                }
            }
            Command::Export => self.export_state = ExportState::Dialog,
            Command::Exit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if !matches!(self.export_state, ExportState::Idle) {
            return;
        }
        let redo = ctx.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
        if redo {
            self.run(ctx, Command::Redo);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
            self.run(ctx, Command::Undo);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.open_paths(ctx, dropped);
        }
    }

    // ----------------------------------------------------------------- sidebar

    fn sidebar(&mut self, ui: &mut Ui) -> Option<Command> {
        let mut command = None;
        egui::TopBottomPanel::bottom("collage-footer").show_inside(ui, |ui| {
            ui.add_space(8.0);
            ui.columns(3, |cols| {
                let size = vec2(cols[0].available_width(), 28.0);
                if cols[0].add_sized(size, egui::Button::new("Add Photos")).on_hover_text("Add image files").clicked() {
                    command = Some(Command::AddPhotos);
                }
                if cols[1].add_sized(size, egui::Button::new("Add Folder…")).on_hover_text("Add every image of a folder").clicked() {
                    command = Some(Command::AddFolder);
                }
                if cols[2].add_sized(size, egui::Button::new("Exit")).on_hover_text("Exit collage").clicked() {
                    command = Some(Command::Exit);
                }
            });
            ui.columns(2, |cols| {
                let size = vec2(cols[0].available_width(), 24.0);
                if cols[0].add_sized(size, egui::Button::new("Open Project…")).clicked() {
                    command = Some(Command::OpenProject);
                }
                let has_items = !self.project.items.is_empty();
                if cols[1].add_enabled(has_items, egui::Button::new("Save Project…").min_size(size)).clicked() {
                    command = Some(Command::SaveProject);
                }
            });
            ui.add_space(4.0);
            let button = egui::Button::new(RichText::new("Create Collage…").strong().color(Color32::WHITE))
                .fill(ACCENT)
                .min_size(vec2(ui.available_width(), 34.0));
            if ui
                .add_enabled(!self.project.items.is_empty(), button)
                .on_hover_text("Render and export the collage as a JPEG or PNG")
                .clicked()
            {
                command = Some(Command::Export);
            }
            ui.add_space(8.0);
        });

        egui::CentralPanel::default().show_inside(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                self.header_ui(ui, &mut command);
                let before = self.project.clone();
                if let Some(edit) = self.settings_ui(ui, &mut command) {
                    self.history.record(&before, edit.burst);
                    match edit.effect {
                        Effect::Relayout => self.project.relayout(),
                        Effect::Spacing => self.project.relayout_spacing(),
                        Effect::Redraw => {}
                    }
                }
                self.messages_ui(ui);
            });
        });
        command
    }

    fn header_ui(&mut self, ui: &mut Ui, command: &mut Option<Command>) {
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Collage").strong());
            let n = self.project.items.len();
            ui.label(RichText::new(if n == 1 { "1 photo".to_string() } else { format!("{n} photos") }).weak());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Reset").on_hover_text("Restore default collage settings").clicked() {
                    *command = Some(Command::Reset);
                }
                if ui.add_enabled(self.history.can_redo(), egui::Button::new("Redo")).on_hover_text("Redo (Ctrl+Shift+Z)").clicked() {
                    *command = Some(Command::Redo);
                }
                if ui.add_enabled(self.history.can_undo(), egui::Button::new("Undo")).on_hover_text("Undo (Ctrl+Z)").clicked() {
                    *command = Some(Command::Undo);
                }
            });
        });
        let (done, total) = self.loading_count();
        if total > 0 {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(format!("Loading photos… {done} / {total}"));
            });
        }
    }

    fn settings_ui(&mut self, ui: &mut Ui, command: &mut Option<Command>) -> Option<Edit> {
        let mut edit: Option<Edit> = None;
        let mut set = |effect: Effect, burst: Option<&'static str>| {
            let effect = edit.as_ref().map_or(effect, |e| if e.effect > effect { e.effect } else { effect });
            edit = Some(Edit { effect, burst });
        };
        let p = &mut self.project;

        // LAYOUT
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            section_label(ui, "LAYOUT");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled(p.items.len() >= 2, egui::Button::new("Shuffle").frame(false)).on_hover_text("Shuffle photo order").clicked() {
                    *command = Some(Command::Shuffle);
                }
            });
        });
        let mut chosen = None;
        ui.columns(4, |cols| {
            let tiles = [
                (LayoutKind::Mosaic, "Mosaic", "Mosaic: varied tile sizes, no dominant photo"),
                (LayoutKind::SmartMosaic, "Smart AI", "Smart AI: analyses the photos for the strongest focal layout"),
                (LayoutKind::Grid, "Grid", "Grid: uniform tiles, photos crop to fill"),
                (LayoutKind::Overlap, "Overlap", "Overlap: photos slightly overlap and tilt, with borders and shadows"),
            ];
            for (col, (kind, label, tip)) in cols.iter_mut().zip(tiles) {
                if layout_tile(col, kind, label, p.layout == kind).on_hover_text(tip).clicked() {
                    chosen = Some(kind);
                }
            }
        });
        if let Some(kind) = chosen.filter(|k| *k != p.layout) {
            p.layout = kind;
            // Overlapping photos read best as prints with a white border.
            if kind == LayoutKind::Overlap && p.border == PhotoBorder::None {
                p.border = PhotoBorder::White;
                p.border_width = p.border_width.max(0.02);
            }
            set(Effect::Relayout, None);
        }
        if p.layout == LayoutKind::Overlap {
            ui.spacing_mut().slider_width = (ui.available_width() - 130.0).max(100.0);
            egui::Grid::new("overlap-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("Overlap");
                if ui
                    .add(egui::Slider::new(&mut p.overlap, 0.0..=MAX_OVERLAP).step_by(0.005).show_value(false))
                    .on_hover_text("How far photos reach over their neighbours")
                    .changed()
                {
                    set(Effect::Spacing, Some("overlap"));
                }
                ui.end_row();
                ui.label("Tilt");
                if ui
                    .add(egui::Slider::new(&mut p.tilt_degrees, 0.0..=MAX_TILT).step_by(0.5).show_value(false))
                    .on_hover_text("Largest tilt of a photo")
                    .changed()
                {
                    set(Effect::Spacing, Some("tilt"));
                }
                ui.end_row();
                ui.label("Shadow");
                if ui.checkbox(&mut p.shadow, "").on_hover_text("Soft shadow under each photo").changed() {
                    set(Effect::Redraw, None);
                }
                ui.end_row();
            });
        }

        // CANVAS
        ui.add_space(6.0);
        section_label(ui, "CANVAS");
        egui::Grid::new("canvas-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Orientation");
            ui.horizontal(|ui| {
                for (o, label, tip) in [(Orientation::Portrait, "Portrait", "Portrait canvas"), (Orientation::Landscape, "Landscape", "Landscape canvas")] {
                    if ui.selectable_label(p.orientation == o, label).on_hover_text(tip).clicked() && p.orientation != o {
                        p.orientation = o;
                        set(Effect::Relayout, None);
                    }
                }
            });
            ui.end_row();

            ui.label("Photo scaling");
            ui.add_enabled_ui(p.layout != LayoutKind::Grid, |ui| {
                ui.horizontal(|ui| {
                    for (keep, label, tip) in [
                        (true, "Fit", "Fit photos inside their tiles (keep aspect ratio)"),
                        (false, "Fill", "Fill tiles completely (photos are cropped)"),
                    ] {
                        if ui.selectable_label(p.keep_photo_aspect == keep, label).on_hover_text(tip).clicked() && p.keep_photo_aspect != keep {
                            p.keep_photo_aspect = keep;
                            set(Effect::Relayout, None);
                        }
                    }
                });
            });
            ui.end_row();

            ui.label("Aspect ratio");
            egui::ComboBox::from_id_salt("aspect-ratio").selected_text(p.aspect.label()).width(190.0).show_ui(ui, |ui| {
                for choice in AspectRatio::CHOICES {
                    if ui.selectable_label(p.aspect == choice, choice.label()).clicked() && p.aspect != choice {
                        p.aspect = choice;
                        set(Effect::Relayout, None);
                    }
                }
            });
            ui.end_row();

            if p.aspect == AspectRatio::Custom {
                ui.label("Custom ratio");
                ui.horizontal(|ui| {
                    let w = ui.add(egui::DragValue::new(&mut p.custom_w).range(1..=10_000)).on_hover_text("Custom aspect width");
                    ui.label(":");
                    let h = ui.add(egui::DragValue::new(&mut p.custom_h).range(1..=10_000)).on_hover_text("Custom aspect height");
                    if w.changed() || h.changed() {
                        set(Effect::Relayout, Some("custom-ratio"));
                    }
                });
                ui.end_row();
            }

            ui.label("Background");
            ui.horizontal(|ui| {
                for (bg, tip) in [(Background::White, "White background"), (Background::Black, "Black background"), (Background::LightGray, "Light grey background")] {
                    if swatch(ui, Some(rgb(bg.rgb())), p.background == bg).on_hover_text(tip).clicked() && p.background != bg {
                        p.background = bg;
                        set(Effect::Redraw, None);
                    }
                }
            });
            ui.end_row();
        });

        // APPEARANCE
        ui.add_space(6.0);
        section_label(ui, "APPEARANCE");
        let full_width = ui.available_width();
        ui.spacing_mut().slider_width = (full_width - 8.0).max(120.0);
        ui.label(RichText::new("Round corners").weak());
        if ui
            .add(egui::Slider::new(&mut p.corner_radius, 0.0..=MAX_CORNER_RADIUS).step_by(0.005).show_value(false))
            .on_hover_text("0% is square; 50% produces a true circular crop for every photo")
            .changed()
        {
            set(Effect::Redraw, Some("corners"));
        }
        ui.label(RichText::new("Spacing").weak());
        if ui.add(egui::Slider::new(&mut p.spacing, 0.0..=MAX_SPACING).step_by(0.002).show_value(false)).changed() {
            set(Effect::Spacing, Some("spacing"));
        }

        ui.spacing_mut().slider_width = (full_width - 130.0).max(100.0);
        egui::Grid::new("border-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label("Photo border");
            ui.horizontal(|ui| {
                for (border, tip) in [
                    (PhotoBorder::None, "No border"),
                    (PhotoBorder::White, "White border"),
                    (PhotoBorder::Black, "Black border"),
                    (PhotoBorder::Grey, "Grey border"),
                ] {
                    if swatch(ui, border.rgb().map(rgb), p.border == border).on_hover_text(tip).clicked() && p.border != border {
                        p.border = border;
                        set(Effect::Redraw, None);
                    }
                }
            });
            ui.end_row();
            let has_border = p.border != PhotoBorder::None;
            let sliders: [(&str, &mut f32, f32, f32, f32, &str, &'static str); 3] = [
                ("Thickness", &mut p.border_width, MIN_BORDER_WIDTH, MAX_BORDER_WIDTH, 0.001, "Border thickness relative to the collage size", "thickness"),
                ("Gap", &mut p.border_gap, 0.0, MAX_BORDER_GAP, 0.001, "Clear space between the border and the photo; the background shows through", "gap"),
                ("Opacity", &mut p.border_opacity, MIN_BORDER_OPACITY, 1.0, 0.05, "How solid the border is", "opacity"),
            ];
            for (label, value, min, max, step, tip, burst) in sliders {
                ui.label(label);
                if ui
                    .add_enabled(has_border, egui::Slider::new(value, min..=max).step_by(step as f64).show_value(false))
                    .on_hover_text(tip)
                    .changed()
                {
                    set(Effect::Redraw, Some(burst));
                }
                ui.end_row();
            }
        });

        ui.add_space(10.0);
        ui.label(
            RichText::new(
                "Drag a photo onto another to swap them. Scroll over a photo to zoom, Shift+drag (or middle-drag) to move it inside its tile, double-click to reset. Right-click for more.",
            )
            .weak()
            .small(),
        );
        edit
    }

    fn messages_ui(&mut self, ui: &mut Ui) {
        if self.messages.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Some files could not be loaded").strong());
                if ui.small_button("Dismiss").clicked() {
                    self.messages.clear();
                }
            });
            for m in self.messages.iter().rev().take(8) {
                ui.label(RichText::new(m).small());
            }
        });
    }

    // ----------------------------------------------------------------- canvas

    /// The preview area: a zoomable, scrollable view of the canvas with the zoom bar below.
    fn canvas_ui(&mut self, ui: &mut Ui) {
        egui::TopBottomPanel::bottom("view-bar").frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 6))).show_inside(ui, |ui| {
            self.view_bar(ui);
        });

        let viewport = ui.available_rect_before_wrap();
        // Ctrl+scroll (or a pinch) zooms the view around the pointer.
        let pinch = ui.input(|i| i.zoom_delta());
        if pinch != 1.0 {
            if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| viewport.contains(*p)) {
                self.set_view_zoom(self.view_zoom * pinch, Some(p - viewport.min));
            }
        }

        let area = viewport.shrink(VIEW_MARGIN);
        let ratio = self.project.effective_aspect_ratio();
        let (fw, fh) = if area.width() / area.height().max(1.0) > ratio {
            (area.height() * ratio, area.height())
        } else {
            (area.width(), area.width() / ratio)
        };
        let size = vec2((fw * self.view_zoom).max(1.0), (fh * self.view_zoom).max(1.0));
        // Solid scrollbars, always shown when the zoomed collage is larger than the window.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let mut scroll = egui::ScrollArea::both()
            .id_salt("canvas-view")
            .auto_shrink([false, false])
            .scroll_source(egui::scroll_area::ScrollSource::SCROLL_BAR);
        if let Some(offset) = self.pending_view_offset.take() {
            scroll = scroll.scroll_offset(offset);
        }
        let output = scroll.show(ui, |ui| {
            let available = ui.available_size();
            let content = vec2((size.x + 2.0 * VIEW_MARGIN).max(available.x), (size.y + 2.0 * VIEW_MARGIN).max(available.y));
            let (rect, _) = ui.allocate_exact_size(content, Sense::hover());
            self.canvas_contents(ui, Rect::from_center_size(rect.center(), size));
        });
        self.view_offset = output.state.offset;
        self.view_size = output.inner_rect.size();
    }

    /// Zoom the view, keeping the content point under `anchor` (viewport coordinates, the
    /// centre if `None`) where it is.
    fn set_view_zoom(&mut self, zoom: f32, anchor: Option<Vec2>) {
        let zoom = zoom.clamp(1.0, MAX_VIEW_ZOOM);
        if (zoom - self.view_zoom).abs() < 1e-4 {
            return;
        }
        let anchor = anchor.unwrap_or(self.view_size / 2.0);
        let k = zoom / self.view_zoom;
        let point = self.view_offset + anchor - Vec2::splat(VIEW_MARGIN);
        let offset = point * k + Vec2::splat(VIEW_MARGIN) - anchor;
        self.pending_view_offset = Some(offset.max(Vec2::ZERO));
        self.view_zoom = zoom;
    }

    fn view_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}  ·  {} photos", self.project.ratio_label(), self.project.items.len()))
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut zoom = self.view_zoom;
                ui.add_sized([42.0, 18.0], egui::Label::new(RichText::new(format!("{:.0}%", zoom * 100.0)).small()));
                if magnifier_button(ui, true).on_hover_text("Zoom in (Ctrl+scroll)").clicked() {
                    zoom *= 1.25;
                }
                ui.spacing_mut().slider_width = 160.0;
                ui.add(egui::Slider::new(&mut zoom, 1.0..=MAX_VIEW_ZOOM).logarithmic(true).show_value(false))
                    .on_hover_text("Zoom the preview");
                if magnifier_button(ui, false).on_hover_text("Zoom out (Ctrl+scroll)").clicked() {
                    zoom /= 1.25;
                }
                if ui.add_enabled(self.view_zoom > 1.0, egui::Button::new(RichText::new("Fit").small())).on_hover_text("Fit the whole collage in the window").clicked() {
                    zoom = 1.0;
                }
                if zoom != self.view_zoom {
                    self.set_view_zoom(zoom, None);
                }
            });
        });
    }

    fn canvas_contents(&mut self, ui: &mut Ui, canvas: Rect) {
        let (w, h) = (canvas.width(), canvas.height());
        let painter = ui.painter().clone();
        let background = rgb(self.project.background.rgb());
        painter.rect_filled(canvas, 0.0, background);
        painter.rect_stroke(canvas, 0.0, Stroke::new(1.0_f32, ui.visuals().text_color().gamma_multiply(0.28)), StrokeKind::Outside);

        let files_hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        if self.project.items.is_empty() {
            self.empty_canvas_ui(ui, canvas, background);
        }
        if files_hovering {
            painter.rect_filled(canvas, 0.0, ACCENT.gamma_multiply(0.15));
            painter.rect_stroke(canvas, 0.0, Stroke::new(3.0_f32, ACCENT), StrokeKind::Inside);
        }
        if self.project.items.is_empty() {
            return;
        }

        let geoms: Vec<TileGeometry> = self.project.items.iter().map(|item| geometry::tile_geometry(&self.project, item, w, h)).collect();
        let overlap = self.project.layout == LayoutKind::Overlap;
        let origin = canvas.min.to_vec2();
        let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
        let mut order: Vec<usize> = (0..self.project.items.len()).collect();
        order.sort_by_key(|&i| self.project.items[i].z);
        // The topmost photo under a screen point (tilt and stacking taken into account).
        let hit_shape = |g: &TileGeometry| if overlap { g.frame } else { g.slot };
        let hit = |p: Pos2, exclude: Option<usize>| -> Option<usize> {
            if !canvas.contains(p) {
                return None;
            }
            order.iter().rev().copied().find(|&i| {
                let (lx, ly) = geoms[i].to_local(p.x - canvas.min.x, p.y - canvas.min.y);
                Some(i) != exclude && hit_shape(&geoms[i]).contains(lx, ly)
            })
        };

        let response = ui.interact(canvas, ui.id().with("collage-canvas"), Sense::click_and_drag());
        let hovered = pointer.and_then(|p| hit(p, None));
        let mut pending: Option<(usize, TileAction)> = None;

        if response.drag_started() && !response.dragged_by(PointerButton::Secondary) {
            let start = ui.input(|i| i.pointer.press_origin()).or(pointer);
            if let Some((start, index)) = start.and_then(|s| hit(s, None).map(|i| (s, i))) {
                let pan = response.dragged_by(PointerButton::Middle) || ui.input(|i| i.modifiers.shift);
                if pan {
                    self.history.record(&self.project, None);
                }
                self.drag = Some(DragState { index, mode: if pan { DragMode::Pan } else { DragMode::Swap }, origin: start, target: None });
            }
        }
        if response.dragged() {
            if let Some(drag) = self.drag.as_mut() {
                match drag.mode {
                    DragMode::Swap => drag.target = pointer.and_then(|p| hit(p, Some(drag.index))),
                    DragMode::Pan => {
                        let g = &geoms[drag.index];
                        let d = response.drag_delta();
                        let (dx, dy) = geometry::rotate_about(d.x, d.y, (0.0, 0.0), -g.angle);
                        pan_item(&mut self.project.items[drag.index], g, vec2(dx, dy));
                    }
                }
            }
        }
        if response.drag_stopped() {
            if let Some(drag) = self.drag.take() {
                if let (DragMode::Swap, Some(target)) = (drag.mode, drag.target) {
                    self.history.record(&self.project, None);
                    self.project.swap_item_positions(drag.index, target);
                }
            }
        }
        if let Some(i) = hovered {
            if response.double_clicked() {
                self.history.record(&self.project, None);
                self.project.items[i].reset_crop();
            }
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if self.drag.is_none() && scroll != 0.0 {
                self.history.record(&self.project, Some("zoom"));
                let item = &mut self.project.items[i];
                item.zoom = (item.zoom * (scroll * 0.003).exp()).clamp(1.0, MAX_ZOOM);
            }
        }
        if response.secondary_clicked() {
            self.menu_tile = hovered;
        }
        let cursor = match &self.drag {
            Some(d) if d.mode == DragMode::Pan => Some(CursorIcon::AllScroll),
            Some(_) => Some(CursorIcon::Grabbing),
            None => hovered.map(|_| CursorIcon::Grab),
        };
        if let Some(cursor) = cursor {
            ui.ctx().set_cursor_icon(cursor);
        }
        let menu_tile = self.menu_tile;
        response.context_menu(|ui| {
            let Some(i) = menu_tile else {
                ui.close();
                return;
            };
            let mut choose = |ui: &mut Ui, label: &str, action: TileAction| {
                if ui.button(label).clicked() {
                    pending = Some((i, action));
                    ui.close();
                }
            };
            if overlap {
                choose(ui, "Bring to Front", TileAction::BringToFront);
                ui.separator();
            }
            choose(ui, "Rotate Right", TileAction::RotateRight);
            choose(ui, "Rotate Left", TileAction::RotateLeft);
            choose(ui, "Reset Zoom / Position", TileAction::ResetCrop);
            ui.separator();
            choose(ui, "Replace Photo…", TileAction::Replace);
            choose(ui, "Remove", TileAction::Remove);
        });

        // Draw in stacking order, then the drop-target outline, then the dragged photo on top.
        let canvas_painter = ui.painter_at(canvas);
        let swapping = self.drag.as_ref().filter(|d| d.mode == DragMode::Swap).map(|d| d.index);
        for &i in &order {
            if Some(i) != swapping {
                self.draw_tile(&canvas_painter, origin, &geoms[i], &self.project.items[i], 1.0);
            }
        }
        if let Some(drag) = self.drag.as_ref().filter(|d| d.mode == DragMode::Swap) {
            if let Some(target) = drag.target {
                let g = &geoms[target];
                let outline = |r: RectF| -> Vec<Pos2> {
                    [(r.x, r.y), (r.x + r.w, r.y), (r.x + r.w, r.y + r.h), (r.x, r.y + r.h)]
                        .map(|(x, y)| {
                            let (cx, cy) = g.to_canvas(x, y);
                            pos2(cx + origin.x, cy + origin.y)
                        })
                        .to_vec()
                };
                let r = hit_shape(g);
                painter.add(egui::Shape::closed_line(outline(r.expand(3.0)), Stroke::new(3.0_f32, DROP_TARGET.gamma_multiply(0.45))));
                painter.add(egui::Shape::closed_line(outline(r.inset(1.5)), Stroke::new(3.0_f32, DROP_TARGET)));
            }
            if let Some(p) = pointer {
                let offset = origin + (p - drag.origin);
                self.draw_tile(&painter, offset, &geoms[drag.index], &self.project.items[drag.index], DRAG_OPACITY);
            }
        }

        if let Some((i, action)) = pending {
            self.apply_tile_action(ui.ctx(), i, action);
        }
    }

    fn empty_canvas_ui(&mut self, ui: &mut Ui, canvas: Rect, background: Color32) {
        let text = if background.r() < 128 { Color32::from_gray(220) } else { Color32::from_gray(60) };
        let inner = Rect::from_center_size(canvas.center(), vec2(canvas.width().min(360.0), 150.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Center)));
        child.label(RichText::new("Start a collage").size(20.0).color(text));
        child.label(RichText::new("Choose a folder of photos, add image files,\nor drop them (or a folder) here.").color(text));
        child.add_space(8.0);
        child.horizontal(|ui| {
            ui.add_space((inner.width() - 260.0).max(0.0) / 2.0);
            if ui.add(egui::Button::new(RichText::new("Choose Folder…").color(Color32::WHITE)).fill(ACCENT)).clicked() {
                self.run(ui.ctx(), Command::AddFolder);
            }
            if ui.button("Add Photos…").clicked() {
                self.run(ui.ctx(), Command::AddPhotos);
            }
        });
    }

    fn apply_tile_action(&mut self, ctx: &egui::Context, index: usize, action: TileAction) {
        if index >= self.project.items.len() {
            return;
        }
        match action {
            TileAction::Replace => {
                let mut dialog = rfd::FileDialog::new().set_title("Replace Photo").add_filter("Images", &imaging::IMAGE_EXTENSIONS);
                if let Some(dir) = &self.last_dir {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(file) = dialog.pick_file() {
                    let id = self.project.items[index].photo.id;
                    self.spawn_load(ctx, Purpose::Replace(id), vec![file]);
                }
            }
            other => {
                self.history.record(&self.project, None);
                match other {
                    TileAction::BringToFront => self.project.bring_to_front(index),
                    TileAction::RotateRight => self.project.rotate(index, 1),
                    TileAction::RotateLeft => self.project.rotate(index, -1),
                    TileAction::ResetCrop => self.project.items[index].reset_crop(),
                    TileAction::Remove => self.project.remove(index),
                    TileAction::Replace => {}
                }
            }
        }
    }

    fn draw_tile(&self, painter: &egui::Painter, origin: egui::Vec2, g: &TileGeometry, item: &CollageItem, opacity: f32) {
        // Shapes are built in tile space, then tilted and moved onto the screen.
        let place = |p: Pos2| {
            let (x, y) = g.to_canvas(p.x, p.y);
            pos2(x + origin.x, y + origin.y)
        };
        let centre_of = |r: RectF| pos2(r.x + r.w / 2.0, r.y + r.h / 2.0);

        if let Some(s) = g.shadow {
            let half = s.blur * 0.5;
            let inner = rounded_polygon(g.frame.inset(half), (g.radius - half).max(0.0));
            let outer = rounded_polygon(g.frame.expand(half), g.radius + half);
            let color = Color32::from_black_alpha((255.0 * s.opacity * opacity).round() as u8);
            let offset = vec2(s.dx, s.dy);
            let mut mesh = epaint::Mesh::default();
            mesh.colored_vertex(place(centre_of(g.frame)) + offset, color);
            for p in &inner {
                mesh.colored_vertex(place(*p) + offset, color);
            }
            let n = inner.len() as u32;
            for k in 0..n {
                mesh.add_triangle(0, 1 + k, 1 + (k + 1) % n);
            }
            let base = mesh.vertices.len() as u32;
            for (i, o) in inner.iter().zip(&outer) {
                mesh.colored_vertex(place(*i) + offset, color);
                mesh.colored_vertex(place(*o) + offset, Color32::TRANSPARENT);
            }
            for k in 0..n {
                let (a, b) = (base + 2 * k, base + 2 * ((k + 1) % n));
                mesh.add_triangle(a, a + 1, b);
                mesh.add_triangle(a + 1, b + 1, b);
            }
            painter.add(egui::Shape::mesh(mesh));
        }

        let photo = g.photo;
        match self.textures.get(&item.photo.id) {
            Some(texture) if photo.w > 0.5 && photo.h > 0.5 => {
                let (sw, sh) = item.shown_size();
                let crop = geometry::crop_rect(sw, sh, photo.w, photo.h, item.zoom, item.pan_x, item.pan_y);
                let turns = item.quarter_turns();
                let tint = Color32::WHITE.gamma_multiply(opacity);
                let points = rounded_polygon(photo, g.photo_radius);
                let mut mesh = epaint::Mesh::with_texture(texture.id());
                let uv_of = |p: Pos2| {
                    let s = (p.x - photo.x) / photo.w;
                    let t = (p.y - photo.y) / photo.h;
                    let (u, v) = geometry::unrotate_uv((crop.x + s * crop.w) / sw, (crop.y + t * crop.h) / sh, turns);
                    pos2(u, v)
                };
                let centre = centre_of(photo);
                mesh.vertices.push(epaint::Vertex { pos: place(centre), uv: uv_of(centre), color: tint });
                for p in &points {
                    mesh.vertices.push(epaint::Vertex { pos: place(*p), uv: uv_of(*p), color: tint });
                }
                let n = points.len() as u32;
                for k in 0..n {
                    mesh.add_triangle(0, 1 + k, 1 + (k + 1) % n);
                }
                painter.add(egui::Shape::mesh(mesh));
            }
            _ => {
                let fill = Color32::from_gray(128).gamma_multiply(0.35 * opacity);
                let points = rounded_polygon(photo, g.photo_radius).into_iter().map(place).collect();
                painter.add(egui::Shape::convex_polygon(points, fill, Stroke::NONE));
            }
        }
        if let Some(border) = g.border {
            let width = border.width.max(1.0);
            let outer = rounded_polygon(g.frame, g.radius);
            let inner = rounded_polygon(g.frame.inset(width), (g.radius - width).max(0.0));
            let color = rgb(border.rgb).gamma_multiply(border.opacity * opacity);
            let mut mesh = epaint::Mesh::default();
            for (o, i) in outer.iter().zip(&inner) {
                mesh.colored_vertex(place(*o), color);
                mesh.colored_vertex(place(*i), color);
            }
            let n = outer.len() as u32;
            for k in 0..n {
                let (a, b) = (2 * k, 2 * ((k + 1) % n));
                mesh.add_triangle(a, a + 1, b);
                mesh.add_triangle(a + 1, b + 1, b);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        if self.offline.contains(&item.photo.id) {
            let at = place(pos2(photo.x + 14.0, photo.y + 14.0));
            painter.circle_filled(at, 10.0, Color32::from_rgb(0xe0, 0x1b, 0x24));
            painter.text(at, egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(14.0), Color32::WHITE);
        }
    }

    // ----------------------------------------------------------------- export

    fn export_ui(&mut self, ctx: &egui::Context) {
        let state = std::mem::replace(&mut self.export_state, ExportState::Idle);
        self.export_state = match state {
            ExportState::Idle => ExportState::Idle,
            ExportState::Dialog => self.export_dialog(ctx),
            ExportState::Running { progress, total, rx } => match rx.try_recv() {
                Ok(Ok(path)) => ExportState::Done(path),
                Ok(Err(e)) => ExportState::Failed(e),
                Err(mpsc::TryRecvError::Disconnected) => ExportState::Failed("The export stopped unexpectedly.".into()),
                Err(mpsc::TryRecvError::Empty) => {
                    let done = progress.load(Ordering::Relaxed);
                    egui::Modal::new(egui::Id::new("export-progress")).show(ctx, |ui| {
                        ui.set_width(380.0);
                        ui.heading("Saving collage…");
                        ui.add_space(6.0);
                        ui.label(if done < total {
                            format!("Rendering photo {} of {total}…", done + 1)
                        } else {
                            "Compositing and saving the image…".to_string()
                        });
                        ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32).animate(true));
                    });
                    ctx.request_repaint_after(Duration::from_millis(50));
                    ExportState::Running { progress, total, rx }
                }
            },
            ExportState::Done(path) => {
                let mut keep = true;
                egui::Modal::new(egui::Id::new("export-done")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.heading("Collage exported");
                    ui.add_space(4.0);
                    ui.label(path.display().to_string());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Show in Folder").clicked() {
                            reveal_in_explorer(&path);
                        }
                        if ui.add(egui::Button::new(RichText::new("Open").color(Color32::WHITE)).fill(ACCENT)).clicked() {
                            open_with_default_app(&path);
                        }
                        if ui.button("Close").clicked() {
                            keep = false;
                        }
                    });
                });
                if keep {
                    ExportState::Done(path)
                } else {
                    ExportState::Idle
                }
            }
            ExportState::Failed(error) => {
                let mut next = None;
                egui::Modal::new(egui::Id::new("export-failed")).show(ctx, |ui| {
                    ui.set_width(420.0);
                    ui.heading("Could not export collage");
                    ui.add_space(4.0);
                    ui.label(&error);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Close").clicked() {
                            next = Some(ExportState::Idle);
                        }
                        if ui.button("Choose another filename…").clicked() {
                            next = Some(ExportState::Dialog);
                        }
                    });
                });
                next.unwrap_or(ExportState::Failed(error))
            }
        };
    }

    fn export_dialog(&mut self, ctx: &egui::Context) -> ExportState {
        let mut result = None;
        let project = &self.project;
        let s = &mut self.export_settings;
        let modal = egui::Modal::new(egui::Id::new("export-dialog")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading("Export Collage");
            ui.add_space(8.0);
            egui::Grid::new("export-grid").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
                ui.label("Format");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut s.format, ExportFormat::Jpeg, "JPEG");
                    ui.selectable_value(&mut s.format, ExportFormat::Png, "PNG");
                });
                ui.end_row();

                ui.label("Quality");
                ui.add_enabled(s.format == ExportFormat::Jpeg, egui::Slider::new(&mut s.jpeg_quality, 60..=100));
                ui.end_row();

                ui.label("Size");
                egui::ComboBox::from_id_salt("export-size").selected_text(s.size_label(project)).width(240.0).show_ui(ui, |ui| {
                    if let Some(_) = project.aspect.paper_inches() {
                        let label = format!("{} at {} DPI", project.aspect.short_name(), s.dpi);
                        ui.selectable_value(&mut s.size, SizeChoice::Paper, label);
                    }
                    for (label, px) in PRESETS {
                        ui.selectable_value(&mut s.size, SizeChoice::Preset(px), label);
                    }
                    ui.separator();
                    ui.selectable_value(&mut s.size, SizeChoice::LongEdge, "Custom long edge…");
                    ui.selectable_value(&mut s.size, SizeChoice::Megapixels, "Megapixels…");
                    ui.selectable_value(&mut s.size, SizeChoice::PrintSize, "Print size…");
                });
                ui.end_row();

                match s.size {
                    SizeChoice::LongEdge => {
                        ui.label("Long edge");
                        ui.add(egui::DragValue::new(&mut s.long_edge).range(export::MIN_EDGE..=export::MAX_EDGE).speed(10.0).suffix(" px"));
                        ui.end_row();
                    }
                    SizeChoice::Megapixels => {
                        ui.label("Megapixels");
                        ui.add(egui::DragValue::new(&mut s.megapixels).range(0.1..=900.0).speed(0.5).suffix(" MP"));
                        ui.end_row();
                    }
                    SizeChoice::PrintSize => {
                        ui.label("Long side");
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut s.print_long).range(1.0..=1000.0).speed(0.2).max_decimals(1));
                            ui.selectable_value(&mut s.print_unit, PrintUnit::Cm, "cm");
                            ui.selectable_value(&mut s.print_unit, PrintUnit::Inch, "in");
                        });
                        ui.end_row();
                    }
                    _ => {}
                }

                if s.uses_dpi() {
                    ui.label("Resolution");
                    ui.add(egui::DragValue::new(&mut s.dpi).range(72..=1200).suffix(" DPI"))
                        .on_hover_text("Sets the pixel size from the paper or print size; also written into the file");
                    ui.end_row();
                }
            });

            let (w, h) = s.dimensions(project);
            let mp = w as f64 * h as f64 / 1e6;
            let dpi = s.file_dpi();
            let (cm_w, cm_h) = (w as f64 / dpi as f64 * 2.54, h as f64 / dpi as f64 * 2.54);
            ui.add_space(10.0);
            ui.label(RichText::new(format!("{w} × {h} px")).size(20.0).strong());
            ui.label(
                RichText::new(format!("{mp:.1} MP  ·  {}  ·  prints {cm_w:.1} × {cm_h:.1} cm at {dpi} DPI", project.ratio_label()))
                    .weak(),
            );
            let (upscaled, worst) = export::upscale_report(project, w, h);
            if upscaled > 0 {
                ui.colored_label(
                    Color32::from_rgb(0xc6, 0x46, 0x00),
                    format!("{upscaled} photo(s) will be enlarged beyond their resolution (up to ×{worst:.1}); they may look soft."),
                );
            }
            if mp > export::LARGE_MEGAPIXELS {
                ui.colored_label(
                    Color32::from_rgb(0xc6, 0x46, 0x00),
                    format!("Very large image: about {:.1} GB of memory is needed.", mp * 4.0 * 2.2 / 1000.0),
                );
            }
            ui.add_space(6.0);
            ui.checkbox(&mut s.save_project, "Also save the editable project (.collage.json)");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Export").color(Color32::WHITE)).fill(ACCENT)).clicked() {
                        result = Some(true);
                    }
                    if ui.button("Cancel").clicked() {
                        result = Some(false);
                    }
                });
            });
        });
        if modal.should_close() && result.is_none() {
            result = Some(false);
        }
        match result {
            Some(true) => self.start_export(),
            Some(false) => ExportState::Idle,
            None => ExportState::Dialog,
        }
    }

    fn start_export(&mut self) -> ExportState {
        let settings = self.export_settings.clone();
        let extension = settings.format.extension();
        let mut dialog = rfd::FileDialog::new()
            .set_title("Export Collage")
            .set_file_name(format!("{}.{extension}", timestamp_name()))
            .add_filter(if extension == "jpg" { "JPEG image" } else { "PNG image" }, &[extension]);
        if let Some(dir) = &self.last_dir {
            dialog = dialog.set_directory(dir);
        }
        let Some(mut path) = dialog.save_file() else { return ExportState::Dialog };
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case(extension) && !(extension == "jpg" && e.eq_ignore_ascii_case("jpeg"))) {
            path.set_extension(extension);
        }
        self.last_dir = path.parent().map(Path::to_path_buf);

        let project = self.project.clone();
        let (width, height) = settings.dimensions(&project);
        let progress = Arc::new(AtomicUsize::new(0));
        let total = project.items.len();
        let (tx, rx) = mpsc::channel();
        let counter = progress.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let image = render::render_collage(&project, width, height, &counter)?;
                export::save_image(&image, &path, settings.format, settings.jpeg_quality, settings.file_dpi())?;
                if settings.save_project {
                    let mut project_path = path.clone();
                    project_path.set_extension(PROJECT_EXTENSION);
                    let json = serde_json::to_string_pretty(&project).map_err(|e| e.to_string())?;
                    std::fs::write(&project_path, json).map_err(|e| format!("Image saved, but the project could not be: {e}"))?;
                }
                Ok(path)
            })();
            let _ = tx.send(result);
        });
        ExportState::Running { progress, total, rx }
    }
}

impl CollageApp {
    fn screenshot_hook(&mut self, ctx: &egui::Context) {
        let Some((path, frames)) = self.screenshot.as_mut() else { return };
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(image) = image {
            let [w, h] = image.size;
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buffer) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                let _ = buffer.save(&*path);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.jobs.is_empty() {
            *frames += 1;
            if *frames == 20 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
        }
        ctx.request_repaint();
    }
}

impl eframe::App for CollageApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_jobs(ctx);
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);

        let mut command = None;
        egui::SidePanel::left("collage-settings")
            .resizable(true)
            .default_width(360.0)
            .min_width(320.0)
            .show(ctx, |ui| command = self.sidebar(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.canvas_ui(ui));
        if let Some(command) = command {
            self.run(ctx, command);
        }
        self.export_ui(ctx);
        if !self.jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        self.screenshot_hook(ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.export_settings);
        if let Some(dir) = &self.last_dir {
            eframe::set_value(storage, LAST_DIR_KEY, dir);
        }
    }
}

// --------------------------------------------------------------------- helpers

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

fn timestamp_name() -> String {
    chrono::Local::now().format("collage-%Y-%m-%d-%H%M%S").to_string()
}

fn section_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().strong().color(ui.visuals().weak_text_color()));
}

/// Move the photo inside its tile by a screen-space drag delta.
fn pan_item(item: &mut CollageItem, g: &TileGeometry, delta: egui::Vec2) {
    let (sw, sh) = item.shown_size();
    let crop = geometry::crop_rect(sw, sh, g.photo.w, g.photo.h, item.zoom, item.pan_x, item.pan_y);
    let scale = g.photo.w / crop.w.max(1e-3);
    let (slack_x, slack_y) = ((sw - crop.w) / 2.0, (sh - crop.h) / 2.0);
    if slack_x > 0.5 {
        item.pan_x = (item.pan_x - delta.x / scale / slack_x).clamp(-1.0, 1.0);
    }
    if slack_y > 0.5 {
        item.pan_y = (item.pan_y - delta.y / scale / slack_y).clamp(-1.0, 1.0);
    }
}

/// Outline of a rounded rectangle; always the same number of points so rings can be built.
fn rounded_polygon(r: RectF, radius: f32) -> Vec<Pos2> {
    const SEGMENTS: usize = 16;
    let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
    let corners = [
        (r.x + radius, r.y + radius, std::f32::consts::PI),
        (r.x + r.w - radius, r.y + radius, 1.5 * std::f32::consts::PI),
        (r.x + r.w - radius, r.y + r.h - radius, 0.0),
        (r.x + radius, r.y + r.h - radius, 0.5 * std::f32::consts::PI),
    ];
    let mut points = Vec::with_capacity(4 * (SEGMENTS + 1));
    for (cx, cy, start) in corners {
        for k in 0..=SEGMENTS {
            let a = start + std::f32::consts::FRAC_PI_2 * k as f32 / SEGMENTS as f32;
            points.push(pos2(cx + radius * a.cos(), cy + radius * a.sin()));
        }
    }
    points
}

/// PIC-style layout tile: pictogram plus caption, blue outline when selected.
fn layout_tile(ui: &mut Ui, kind: LayoutKind, label: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::click());
    let painter = ui.painter();
    let visuals = ui.visuals();
    if selected {
        painter.rect_filled(rect, 8.0, ACCENT.gamma_multiply(0.08));
        painter.rect_stroke(rect, 8.0, Stroke::new(2.0_f32, ACCENT), StrokeKind::Inside);
    } else {
        let stroke = if response.hovered() { visuals.widgets.hovered.bg_stroke } else { visuals.widgets.inactive.bg_stroke };
        painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, stroke.color), StrokeKind::Inside);
    }
    let icon = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 30.0), vec2(rect.width().min(82.0) - 12.0, 40.0));
    let cells: &[(f32, f32, f32, f32)] = match kind {
        LayoutKind::Mosaic => &[(0.0, 0.0, 0.55, 1.0), (0.58, 0.0, 0.42, 0.46), (0.58, 0.54, 0.19, 0.46), (0.81, 0.54, 0.19, 0.46)],
        LayoutKind::SmartMosaic => &[(0.0, 0.0, 0.64, 0.64), (0.0, 0.7, 0.3, 0.3), (0.34, 0.7, 0.3, 0.3), (0.68, 0.0, 0.32, 1.0)],
        LayoutKind::Overlap => &[],
        LayoutKind::Grid => &[
            (0.0, 0.0, 0.31, 0.46),
            (0.345, 0.0, 0.31, 0.46),
            (0.69, 0.0, 0.31, 0.46),
            (0.0, 0.54, 0.31, 0.46),
            (0.345, 0.54, 0.31, 0.46),
            (0.69, 0.54, 0.31, 0.46),
        ],
    };
    let fill = if selected { ACCENT.gamma_multiply(0.7) } else { visuals.text_color().gamma_multiply(0.35) };
    if kind == LayoutKind::Overlap {
        let prints = [(0.02, 0.08, 0.5, 0.6, -0.14), (0.46, 0.02, 0.5, 0.58, 0.12), (0.22, 0.38, 0.52, 0.6, -0.05)];
        for (x, y, w, h, angle) in prints {
            let r = Rect::from_min_size(icon.min + vec2(x * icon.width(), y * icon.height()), vec2(w * icon.width(), h * icon.height()));
            let c = r.center();
            let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| {
                let (px, py) = geometry::rotate_about(p.x, p.y, (c.x, c.y), angle);
                pos2(px, py)
            });
            painter.add(egui::Shape::convex_polygon(corners.to_vec(), fill, Stroke::new(1.5_f32, visuals.panel_fill)));
        }
    }
    for (x, y, w, h) in cells {
        let r = Rect::from_min_size(icon.min + vec2(x * icon.width(), y * icon.height()), vec2(w * icon.width(), h * icon.height()));
        painter.rect_filled(r, 2.0, fill);
    }
    painter.text(
        pos2(rect.center().x, rect.max.y - 12.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(11.0),
        visuals.text_color(),
    );
    response
}

/// Magnifier icon button with a "+" (zoom in) or "−" (zoom out).
fn magnifier_button(ui: &mut Ui, plus: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let painter = ui.painter();
    let visuals = ui.style().interact(&response);
    if response.hovered() {
        painter.rect_filled(rect, 4.0, visuals.bg_fill);
    }
    let color = visuals.fg_stroke.color;
    let stroke = Stroke::new(1.6_f32, color);
    let centre = rect.center() + vec2(-2.0, -2.0);
    let radius = 6.0;
    painter.circle_stroke(centre, radius, stroke);
    let d = std::f32::consts::FRAC_1_SQRT_2;
    painter.line_segment([centre + vec2(d, d) * radius, centre + vec2(d, d) * (radius + 5.0)], Stroke::new(2.2_f32, color));
    painter.line_segment([centre - vec2(3.0, 0.0), centre + vec2(3.0, 0.0)], stroke);
    if plus {
        painter.line_segment([centre - vec2(0.0, 3.0), centre + vec2(0.0, 3.0)], stroke);
    }
    response
}

/// Colour swatch toggle; `None` draws the "no border" symbol.
fn swatch(ui: &mut Ui, color: Option<Color32>, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
    let painter = ui.painter();
    let inner = rect.shrink(4.0);
    match color {
        Some(c) => {
            painter.rect_filled(inner, 4.0, c);
        }
        None => {
            painter.rect_filled(inner, 4.0, ui.visuals().extreme_bg_color);
            painter.line_segment([inner.left_bottom(), inner.right_top()], Stroke::new(1.5_f32, Color32::from_rgb(0xc0, 0x1c, 0x28)));
        }
    }
    painter.rect_stroke(inner, 4.0, Stroke::new(1.0_f32, Color32::from_gray(140)), StrokeKind::Inside);
    if selected {
        painter.rect_stroke(rect, 6.0, Stroke::new(2.0_f32, ACCENT), StrokeKind::Inside);
    } else if response.hovered() {
        painter.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, ui.visuals().widgets.hovered.bg_stroke.color), StrokeKind::Inside);
    }
    response
}

fn reveal_in_explorer(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = path.parent() {
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    }
}

fn open_with_default_app(path: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("explorer").raw_arg(format!("\"{}\"", path.display())).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}
