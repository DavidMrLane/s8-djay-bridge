//! Looper Pack Maker: builds custom djay Pro Looper packs and installs them where djay
//! keeps its downloaded packs.

mod audio;
mod djaydb;
mod pack;

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Sense, Stroke, Vec2};
use pack::{CATEGORIES, Fit, Loop, SLOTS, TRACKS, Track};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

/// Loop cell height; the width follows the window so the 8 tracks fill it.
const CELL_H: f32 = 52.0;
const GAP: f32 = 10.0;
/// Window edge margin.
const MARGIN: f32 = 20.0;
/// Height of push buttons and fields.
const ROW: f32 = 28.0;

/// macOS dark appearance colours.
mod theme {
    use eframe::egui::Color32;
    pub const WINDOW: Color32 = Color32::from_rgb(30, 30, 32);
    pub const BAR: Color32 = Color32::from_rgb(38, 38, 41);
    pub const CARD: Color32 = Color32::from_rgb(40, 40, 43);
    pub const CARD_STROKE: Color32 = Color32::from_rgb(56, 56, 60);
    pub const CONTROL: Color32 = Color32::from_rgb(64, 64, 68);
    pub const CONTROL_HOVER: Color32 = Color32::from_rgb(76, 76, 80);
    pub const CONTROL_ACTIVE: Color32 = Color32::from_rgb(92, 92, 97);
    pub const FIELD: Color32 = Color32::from_rgb(24, 24, 26);
    pub const TEXT: Color32 = Color32::from_rgb(236, 236, 241);
    pub const SECONDARY: Color32 = Color32::from_rgb(150, 150, 157);
    pub const ACCENT: Color32 = Color32::from_rgb(10, 132, 255);
    pub const EMPTY: Color32 = Color32::from_rgb(36, 36, 39);
    pub const EMPTY_STROKE: Color32 = Color32::from_rgb(50, 50, 54);
}

/// System font (SF Pro) where available, macOS-like dark visuals and spacing.
fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for path in ["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNSText.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert("system".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "system".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
    ctx.style_mut(|style| {
        use egui::{FontFamily::Proportional, TextStyle};
        style.text_styles = [
            (TextStyle::Small, FontId::new(11.0, Proportional)),
            (TextStyle::Body, FontId::new(13.0, Proportional)),
            (TextStyle::Button, FontId::new(13.0, Proportional)),
            (TextStyle::Heading, FontId::new(15.0, Proportional)),
            (TextStyle::Monospace, FontId::new(12.0, egui::FontFamily::Monospace)),
        ]
        .into();
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = theme::WINDOW;
        v.window_fill = theme::CARD;
        v.window_stroke = Stroke::new(1.0_f32, theme::CARD_STROKE);
        v.window_corner_radius = CornerRadius::same(10);
        v.extreme_bg_color = theme::FIELD;
        v.override_text_color = Some(theme::TEXT);
        v.selection.bg_fill = theme::ACCENT;
        v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
        v.hyperlink_color = theme::ACCENT;
        let radius = CornerRadius::same(6);
        for (w, fill) in [
            (&mut v.widgets.inactive, theme::CONTROL),
            (&mut v.widgets.hovered, theme::CONTROL_HOVER),
            (&mut v.widgets.active, theme::CONTROL_ACTIVE),
            (&mut v.widgets.open, theme::CONTROL_HOVER),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = radius;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.0_f32, theme::TEXT);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, theme::CARD_STROKE);
        v.widgets.noninteractive.corner_radius = radius;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, theme::TEXT);
        v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(74, 74, 78));
        v.text_cursor.stroke = Stroke::new(2.0_f32, theme::ACCENT);
        let sp = &mut style.spacing;
        sp.item_spacing = Vec2::new(8.0, 8.0);
        sp.button_padding = Vec2::new(12.0, 5.0);
        sp.interact_size = Vec2::new(40.0, 24.0);
        sp.combo_height = 400.0;
        sp.window_margin = egui::Margin::same(16);
    });
}

/// A regular-size toolbar push button.
fn toolbar_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(text).min_size(Vec2::new(0.0, ROW)))
}

/// A rounded group box of a fixed size.
fn card(ui: &mut egui::Ui, width: f32, height: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(theme::CARD)
        .stroke(Stroke::new(1.0_f32, theme::CARD_STROKE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            let inner = Vec2::new(width - 30.0, height - 30.0);
            let (rect, _) = ui.allocate_exact_size(inner, Sense::hover());
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
            add(&mut child);
        });
}

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(15.0).strong());
}

/// A pack picture with rounded corners, or a placeholder.
fn cover(ui: &mut egui::Ui, side: f32, cover: &Option<(PathBuf, Option<egui::TextureHandle>)>, empty: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    match cover {
        Some((_, Some(texture))) => {
            egui::Image::new(texture).corner_radius(CornerRadius::same(8)).paint_at(ui, rect);
        }
        _ => {
            ui.painter().rect_filled(rect, CornerRadius::same(8), theme::EMPTY);
            ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, theme::EMPTY_STROKE), egui::StrokeKind::Inside);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, empty, FontId::proportional(11.0), theme::SECONDARY);
        }
    }
}
/// Same track colours the S8 bridge uses for the Looper pads.
const TRACK_COLORS: [[u8; 3]; TRACKS] =
    [[0, 0, 255], [32, 0, 255], [80, 0, 140], [255, 0, 192], [255, 0, 0], [255, 64, 0], [255, 224, 0], [0, 255, 0]];
const AUDIO_EXTENSIONS: [&str; 7] = ["wav", "aif", "aiff", "mp3", "flac", "m4a", "ogg"];

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Looper Pack Maker")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1040.0, 680.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // Files passed on the command line (or via "Open With") are imported at start.
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    eframe::run_native(
        "Looper Pack Maker",
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx);
            let mut app = App::new();
            app.refresh_packs();
            app.import(files);
            Ok(Box::new(app))
        }),
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Grid(usize, usize),
    Tray(usize),
}

enum Job {
    Imported(Result<Loop, String>),
    ImportDone,
    Installed(Result<(String, String), String>),
}

struct Viewing {
    name: String,
    bpm: f64,
    modified: bool,
    tracks: Vec<(String, Vec<(String, PathBuf)>)>,
}

struct Preview {
    _stream: rodio::OutputStream,
    sink: rodio::Sink,
}

struct App {
    name: String,
    author: String,
    bpm: f64,
    image: Option<PathBuf>,
    /// Pictures shown at the top: djay's pack (left) and yours (right).
    djay_cover: Option<(PathBuf, Option<egui::TextureHandle>)>,
    own_cover: Option<(PathBuf, Option<egui::TextureHandle>)>,
    /// Asking whether djay may be closed for the install.
    confirm_close: bool,
    /// Loop column width, set from the window width each frame.
    cell_w: f32,
    /// Stretch loops at another tempo to the pack's.
    stretch: bool,
    tracks: Vec<Track>,
    tray: Vec<Loop>,
    selected: Option<Place>,
    playing: Option<Place>,
    preview: Option<Preview>,
    /// Set once the user moves a loop by hand; stops automatic re-ordering after imports.
    manual: bool,
    pending: usize,
    busy: bool,
    status: String,
    jobs_tx: mpsc::Sender<Job>,
    jobs_rx: mpsc::Receiver<Job>,
    packs_open: bool,
    packs: Vec<pack::Installed>,
    /// Every Looper pack in djay's catalogue, downloaded or not.
    catalog: Vec<pack::CatalogPack>,
    /// The djay pack whose loops get replaced.
    target: Option<String>,
    confirm_delete: Option<String>,
    /// The pack shown in the loops window, to listen before replacing it.
    viewing: Option<Viewing>,
    /// File of the pack loop being previewed.
    playing_file: Option<PathBuf>,
}

impl App {
    fn new() -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel();
        let preview = rodio::OutputStream::try_default()
            .ok()
            .and_then(|(stream, handle)| rodio::Sink::try_new(&handle).ok().map(|sink| Preview { _stream: stream, sink }));
        Self {
            name: String::new(),
            author: "Custom".into(),
            bpm: 124.0,
            image: None,
            djay_cover: None,
            own_cover: None,
            confirm_close: false,
            cell_w: 140.0,
            stretch: true,
            tracks: empty_tracks(),
            tray: Vec::new(),
            selected: None,
            playing: None,
            preview,
            manual: false,
            pending: 0,
            busy: false,
            status: "Drag your loops onto the window or use “Add loops…”.".into(),
            jobs_tx,
            jobs_rx,
            packs_open: false,
            packs: Vec::new(),
            catalog: Vec::new(),
            target: None,
            confirm_delete: None,
            viewing: None,
            playing_file: None,
        }
    }

    fn get(&self, place: Place) -> Option<&Loop> {
        match place {
            Place::Grid(t, s) => self.tracks[t].slots[s].as_ref(),
            Place::Tray(i) => self.tray.get(i),
        }
    }

    fn get_mut(&mut self, place: Place) -> Option<&mut Loop> {
        match place {
            Place::Grid(t, s) => self.tracks[t].slots[s].as_mut(),
            Place::Tray(i) => self.tray.get_mut(i),
        }
    }

    fn take(&mut self, place: Place) -> Option<Loop> {
        match place {
            Place::Grid(t, s) => self.tracks[t].slots[s].take(),
            Place::Tray(i) => (i < self.tray.len()).then(|| self.tray.remove(i)),
        }
    }

    fn import(&mut self, paths: Vec<PathBuf>) {
        let paths: Vec<PathBuf> = paths.into_iter().flat_map(expand).collect();
        if paths.is_empty() {
            return;
        }
        self.pending += paths.len();
        self.status = format!("Reading {} file(s)…", self.pending);
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            for path in paths {
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let result = audio::decode(&path)
                    .map(|audio| Loop::new(name.clone(), audio))
                    .map_err(|e| format!("{name}: {e}"));
                let _ = tx.send(Job::Imported(result));
            }
            let _ = tx.send(Job::ImportDone);
        });
    }

    /// Puts a loop in the column of its kind, a free column, or the tray.
    fn auto_place(&mut self, entry: Loop) {
        let (label, category) = pack::classify(&entry.name);
        let column = self
            .tracks
            .iter()
            .position(|t| t.label == label && t.slots.iter().any(Option::is_none))
            .or_else(|| self.tracks.iter().position(|t| t.slots.iter().all(Option::is_none)));
        match column {
            Some(c) => {
                let track = &mut self.tracks[c];
                if track.slots.iter().all(Option::is_none) {
                    track.label = label.into();
                    track.category = category.into();
                }
                let slot = track.slots.iter().position(Option::is_none).unwrap_or(0);
                track.slots[slot] = Some(entry);
            }
            None => self.tray.push(entry),
        }
    }

    /// Lays every loop out again by name, in djay's usual track order.
    fn reorder(&mut self) {
        self.stop();
        let mut all: Vec<Loop> = self.tray.drain(..).collect();
        for track in &mut self.tracks {
            all.extend(track.slots.iter_mut().filter_map(Option::take));
        }
        all.sort_by(|a, b| {
            let (la, lb) = (pack::classify(&a.name).0, pack::classify(&b.name).0);
            pack::label_rank(la).cmp(&pack::label_rank(lb)).then_with(|| natural(&a.name).cmp(&natural(&b.name)))
        });
        self.tracks = empty_tracks();
        for entry in all {
            self.auto_place(entry);
        }
        self.selected = None;
        self.manual = false;
    }

    fn move_loop(&mut self, from: Place, to: Place) {
        if from == to {
            return;
        }
        self.stop();
        self.manual = true;
        match (from, to) {
            (Place::Grid(..), Place::Grid(t, s)) => {
                let moving = self.take(from);
                let other = self.tracks[t].slots[s].take();
                self.tracks[t].slots[s] = moving;
                if let Place::Grid(ft, fs) = from {
                    self.tracks[ft].slots[fs] = other;
                }
                if self.tracks[t].label.is_empty()
                    && let Some(entry) = &self.tracks[t].slots[s]
                {
                    let (label, category) = pack::classify(&entry.name);
                    self.tracks[t].label = label.into();
                    self.tracks[t].category = category.into();
                }
            }
            (Place::Tray(_), Place::Grid(t, s)) => {
                if let Some(moving) = self.take(from) {
                    if let Some(other) = self.tracks[t].slots[s].replace(moving) {
                        self.tray.push(other);
                    }
                    if self.tracks[t].label.is_empty()
                        && let Some(entry) = &self.tracks[t].slots[s]
                    {
                        let (label, category) = pack::classify(&entry.name);
                        self.tracks[t].label = label.into();
                        self.tracks[t].category = category.into();
                    }
                }
            }
            (_, Place::Tray(_)) => {
                if let Some(moving) = self.take(from) {
                    self.tray.push(moving);
                }
            }
        }
        self.selected = None;
    }

    fn remove(&mut self, place: Place) {
        self.stop();
        self.take(place);
        self.selected = None;
    }

    fn stop(&mut self) {
        if let Some(preview) = &self.preview {
            preview.sink.stop();
        }
        self.playing = None;
        self.playing_file = None;
    }

    fn toggle_play(&mut self, place: Place) {
        if self.playing == Some(place) {
            self.stop();
            return;
        }
        self.stop();
        let Some(entry) = self.get(place).cloned() else { return };
        let Some(preview) = &self.preview else {
            self.status = "No audio output available for listening.".into();
            return;
        };
        use rodio::Source;
        // Preview what will go into the pack: trimmed or stretched to its length.
        let audio = match pack::render(&entry, self.bpm, self.stretch) {
            Some((audio, _)) => audio,
            None => (*entry.audio).clone(),
        };
        let source = rodio::buffer::SamplesBuffer::new(2, audio::RATE, audio.samples).repeat_infinite();
        preview.sink.append(source);
        preview.sink.play();
        self.playing = Some(place);
    }

    fn install(&mut self) {
        if self.busy {
            return;
        }
        // djay reads a pack's loops when it loads it, so it is closed during the install
        // and opened again afterwards. It asks first: djay may be playing.
        if djay_running() && !self.confirm_close {
            self.confirm_close = true;
            return;
        }
        let close_djay = std::mem::take(&mut self.confirm_close);
        let Some(target) = self.target.as_ref().and_then(|id| self.packs.iter().find(|p| &p.id == id)).cloned() else {
            self.status = "First choose the djay pack your loops go into (Target pack).".into();
            return;
        };
        let draft = pack::Draft {
            name: self.name.clone(),
            author: self.author.clone(),
            bpm: self.bpm,
            stretch: self.stretch,
            image: self.image.clone(),
            tracks: self
                .tracks
                .iter()
                .map(|t| Track { label: t.label.clone(), category: t.category.clone(), slots: t.slots.clone() })
                .collect(),
        };
        self.busy = true;
        self.status = format!("Installing over “{}”…", target.name);
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            if close_djay && let Err(e) = quit_djay() {
                let _ = tx.send(Job::Installed(Err(e)));
                return;
            }
            // djay keeps its library in memory and writes it back, so the loop names in it
            // are changed only while djay is closed.
            let library = djaydb::library().ok().filter(|_| !djay_running());
            let result = pack::backups_dir()
                .and_then(|backups| pack::install_over(&draft, &target, &backups, library.as_deref()))
                .map(|summary| {
                    let mut message = if close_djay {
                        format!("Done: {} loop(s) inside the “{}” pack. djay is opening again with them.", summary.included, target.name)
                    } else {
                        format!("Done: {} loop(s) inside the “{}” pack. Open djay and load it to hear them.", summary.included, target.name)
                    };
                    if !summary.skipped.is_empty() {
                        message.push_str(&format!(" Off tempo, left out: {}.", summary.skipped.join(", ")));
                    }
                    if summary.stretched > 0 {
                        message.push_str(&format!(" {} stretched to {} BPM.", summary.stretched, target.bpm));
                    }
                    match &summary.renamed {
                        Ok(_) => message.push_str(" djay shows your loop names."),
                        Err(why) => message.push_str(&format!(" djay keeps its loop names ({why}).")),
                    }
                    (target.id.clone(), message)
                })
                .map_err(|e| format!("Could not install: {e:#}"));
            if close_djay {
                let _ = std::process::Command::new("/usr/bin/open").args(["-a", "djay Pro"]).status();
            }
            let _ = tx.send(Job::Installed(result));
        });
    }

    fn open_pack(&mut self, path: &std::path::Path) {
        match pack::open_zip(path) {
            Ok(opened) => {
                self.stop();
                self.tracks = empty_tracks();
                self.tray.clear();
                self.selected = None;
                self.manual = true;
                self.name = opened.name;
                self.author = opened.author;
                if self.target.is_none() {
                    self.bpm = opened.bpm;
                }
                for (t, (label, category, loops)) in opened.tracks.into_iter().take(TRACKS).enumerate() {
                    self.tracks[t].label = label;
                    self.tracks[t].category = category;
                    for (slot, entry) in loops {
                        self.tracks[t].slots[slot] = Some(entry);
                    }
                }
                self.status = format!("Pack opened ({} BPM). Choose the target pack and install it.", opened.bpm);
            }
            Err(e) => self.status = format!("Could not open: {e:#}"),
        }
    }

    fn view_pack(&mut self, id: &str) {
        let Some(pack) = self.packs.iter().find(|p| p.id == id) else { return };
        match pack::pack_loops(&pack.dir) {
            Ok(tracks) => {
                self.viewing = Some(Viewing { name: pack.name.clone(), bpm: pack.bpm, modified: pack.modified, tracks });
            }
            Err(e) => self.status = format!("Could not read the pack: {e:#}"),
        }
    }

    fn toggle_play_file(&mut self, path: &std::path::Path) {
        if self.playing_file.as_deref() == Some(path) {
            self.stop();
            return;
        }
        self.stop();
        let Some(preview) = &self.preview else {
            self.status = "No audio output available for listening.".into();
            return;
        };
        match audio::decode(path) {
            Ok(audio) => {
                use rodio::Source;
                preview.sink.append(rodio::buffer::SamplesBuffer::new(2, audio::RATE, audio.samples).repeat_infinite());
                preview.sink.play();
                self.playing_file = Some(path.to_path_buf());
            }
            Err(e) => self.status = format!("Could not play: {e:#}"),
        }
    }

    fn viewing_window(&mut self, ctx: &egui::Context) {
        let Some(view) = &self.viewing else { return };
        let mut open = true;
        let mut clicked: Option<PathBuf> = None;
        let title = format!("Loops in “{}” · {} BPM{}", view.name, view.bpm.round(), if view.modified { " · with your loops" } else { "" });
        egui::Window::new(title).id(egui::Id::new("viewing")).open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            ui.label("Click a loop to hear it; click again to stop.");
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                for (t, (category, loops)) in view.tracks.iter().enumerate().take(TRACKS) {
                    ui.vertical(|ui| {
                        ui.set_width(120.0);
                        let [r, g, b] = TRACK_COLORS[t];
                        let (strip, _) = ui.allocate_exact_size(Vec2::new(120.0, 4.0), Sense::hover());
                        ui.painter().rect_filled(strip, CornerRadius::same(2), Color32::from_rgb(r, g, b));
                        ui.label(category);
                        for (name, path) in loops {
                            let playing = self.playing_file.as_deref() == Some(path.as_path());
                            let text = if playing { format!("▶ {}", truncate(name, 14)) } else { truncate(name, 16) };
                            if ui.add_sized([120.0, 28.0], egui::Button::new(text).selected(playing)).clicked() {
                                clicked = Some(path.clone());
                            }
                        }
                    });
                }
            });
        });
        if let Some(path) = clicked {
            self.toggle_play_file(&path);
        }
        if !open {
            self.viewing = None;
            self.stop();
        }
    }

    /// Loads the two pictures when the target pack or the chosen image changes.
    fn update_covers(&mut self, ctx: &egui::Context) {
        let target = self.target.as_ref().and_then(|id| self.packs.iter().find(|p| &p.id == id));
        // djay's own picture: from the backup once this app has replaced the pack.
        let djay = target.map(|p| {
            pack::backups_dir()
                .ok()
                .map(|b| b.join(&p.id).join("image.jpg"))
                .filter(|path| path.exists())
                .unwrap_or_else(|| p.dir.join("image.jpg"))
        });
        // Yours: the chosen image, else djay's stays.
        let own = self.image.clone().or_else(|| djay.clone());
        load_cover(ctx, &mut self.djay_cover, djay, "djay-cover");
        load_cover(ctx, &mut self.own_cover, own, "own-cover");
    }

    fn refresh_packs(&mut self) {
        self.catalog = pack::read_catalog();
        match pack::list_installed() {
            Ok(packs) => self.packs = packs,
            Err(e) => self.status = format!("{e:#}. If macOS blocks it, give this app “Full Disk Access”."),
        }
    }

    fn poll_jobs(&mut self) {
        while let Ok(job) = self.jobs_rx.try_recv() {
            match job {
                Job::Imported(result) => {
                    self.pending = self.pending.saturating_sub(1);
                    match result {
                        Ok(entry) => self.auto_place(entry),
                        Err(e) => self.status = format!("Could not read {e}"),
                    }
                }
                Job::ImportDone => {
                    if !self.manual {
                        self.reorder();
                    }
                    if self.pending == 0 {
                        let off = self.count_off_tempo();
                        self.status = if off == 0 {
                            "Loops loaded. All of them fit the BPM.".into()
                        } else {
                            format!("Loops loaded. {off} in red don't fit {} BPM and will be left out.", self.bpm)
                        };
                    }
                }
                Job::Installed(result) => {
                    self.busy = false;
                    match result {
                        Ok((_, message)) => {
                            self.status = message;
                            self.refresh_packs();
                        }
                        Err(message) => self.status = message,
                    }
                }
            }
        }
    }

    fn count_off_tempo(&self) -> usize {
        self.tracks
            .iter()
            .flat_map(|t| t.slots.iter().flatten())
            .chain(self.tray.iter())
            .filter(|l| matches!(pack::fit_loop(l, self.bpm, self.stretch), Fit::OffTempo { .. }))
            .count()
    }

    /// One loop cell: drag source, drop target, click to select, double-click to listen.
    fn cell(&mut self, ui: &mut egui::Ui, place: Place, color: [u8; 3]) {
        let (rect, response) = ui.allocate_exact_size(Vec2::new(self.cell_w, CELL_H), Sense::click_and_drag());
        let entry = self.get(place).cloned();
        if entry.is_some() {
            response.dnd_set_drag_payload(place);
        }
        if let Some(from) = response.dnd_release_payload::<Place>() {
            self.move_loop(*from, place);
            return;
        }
        // Hovering a loop shows an X in its corner that removes it.
        let close = egui::Rect::from_center_size(rect.right_top() + Vec2::new(-13.0, 13.0), Vec2::splat(18.0));
        let pointer = ui.ctx().pointer_hover_pos();
        let show_close = entry.is_some() && response.hovered() && ui.ctx().dragged_id().is_none();
        let on_close = show_close && pointer.is_some_and(|p| close.contains(p));
        if response.clicked() && on_close {
            self.remove(place);
            return;
        }
        if response.double_clicked() && entry.is_some() {
            self.toggle_play(place);
        } else if response.clicked() {
            self.selected = entry.is_some().then_some(place);
        }
        let painter = ui.painter_at(rect);
        let hovered_drop = response.dnd_hover_payload::<Place>().is_some();
        let radius = CornerRadius::same(8);
        match &entry {
            None => {
                painter.rect_filled(rect, radius, theme::EMPTY);
                painter.rect_stroke(rect, radius, Stroke::new(1.0_f32, theme::EMPTY_STROKE), egui::StrokeKind::Inside);
            }
            Some(entry) => {
                let fit = pack::fit_loop(entry, self.bpm, self.stretch);
                let fill = match fit {
                    Fit::Bars(_) | Fit::Stretch { .. } => Color32::from_rgb(color[0] / 3 + 20, color[1] / 3 + 20, color[2] / 3 + 20),
                    Fit::OffTempo { .. } => Color32::from_gray(48),
                };
                painter.rect_filled(rect, radius, fill);
                if matches!(fit, Fit::OffTempo { .. }) {
                    painter.rect_stroke(
                        rect.shrink(1.0),
                        radius,
                        Stroke::new(2.0_f32, Color32::from_rgb(230, 50, 50)),
                        egui::StrokeKind::Inside,
                    );
                }
                let name = truncate(&entry.name, 18);
                painter.text(rect.left_top() + Vec2::new(8.0, 7.0), Align2::LEFT_TOP, name, FontId::proportional(13.0), Color32::WHITE);
                let (detail, detail_color) = match fit {
                    Fit::Bars(bars) => (format!("{bars} {}", if bars == 1 { "bar" } else { "bars" }), Color32::from_gray(215)),
                    Fit::Stretch { bars, from_bpm } => (
                        format!("{bars} {} · {:.0} to {:.0} BPM", if bars == 1 { "bar" } else { "bars" }, from_bpm, self.bpm),
                        Color32::from_rgb(255, 210, 110),
                    ),
                    Fit::OffTempo { .. } => (format!("At {:.1} BPM", entry.tempo(self.bpm)), Color32::from_rgb(255, 120, 120)),
                };
                painter.text(
                    rect.left_bottom() + Vec2::new(8.0, -7.0),
                    Align2::LEFT_BOTTOM,
                    detail,
                    FontId::proportional(11.0),
                    detail_color,
                );
                if self.playing == Some(place) {
                    painter.text(
                        rect.right_top() + Vec2::new(-8.0, 7.0),
                        Align2::RIGHT_TOP,
                        "▶",
                        FontId::proportional(13.0),
                        Color32::WHITE,
                    );
                }
            }
        }
        if show_close {
            let bg = if on_close { Color32::from_rgb(200, 60, 60) } else { Color32::from_black_alpha(160) };
            painter.circle_filled(close.center(), 9.0, bg);
            let d = 4.0;
            let stroke = Stroke::new(1.6_f32, Color32::WHITE);
            painter.line_segment([close.center() + Vec2::new(-d, -d), close.center() + Vec2::new(d, d)], stroke);
            painter.line_segment([close.center() + Vec2::new(-d, d), close.center() + Vec2::new(d, -d)], stroke);
        }
        if self.selected == Some(place) {
            painter.rect_stroke(rect.shrink(1.0), radius, Stroke::new(2.0_f32, Color32::WHITE), egui::StrokeKind::Inside);
        } else if hovered_drop {
            painter.rect_stroke(rect.shrink(1.0), radius, Stroke::new(2.0_f32, Color32::from_rgb(120, 200, 255)), egui::StrokeKind::Inside);
        }
    }

    fn packs_window(&mut self, ctx: &egui::Context) {
        let mut open = self.packs_open;
        let mut action: Option<(String, &'static str)> = None;
        // Sized to the app window; the list scrolls when there are more packs than fit.
        let screen = ctx.screen_rect();
        let list_height = (screen.height() - 190.0).max(120.0);
        egui::Window::new("My packs")
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .max_height(screen.height() - 60.0)
            .show(ctx, |ui| {
                if self.packs.is_empty() {
                    ui.label("No downloaded Looper packs found.");
                }
                egui::ScrollArea::vertical().max_height(list_height).auto_shrink([true, true]).show(ui, |ui| {
                    egui::Grid::new("packs").num_columns(6).spacing([12.0, 8.0]).striped(true).show(ui, |ui| {
                        ui.strong("Pack");
                        ui.strong("BPM");
                        ui.strong("Status");
                        ui.label("");
                        ui.label("");
                        ui.label("");
                        ui.end_row();
                        let size = [96.0, 24.0];
                        for p in &self.packs {
                            ui.label(&p.name);
                            ui.label(format!("{}", p.bpm.round()));
                            ui.label(if p.own {
                                "Separate folder (djay ignores it)"
                            } else if p.modified {
                                "With your loops"
                            } else {
                                "Original"
                            });
                            if ui.add_enabled_ui(!p.own, |ui| ui.add_sized(size, egui::Button::new("Activate"))).inner.clicked() {
                                action = Some((p.id.clone(), "activate"));
                            }
                            if ui.add_sized(size, egui::Button::new("Export…")).clicked() {
                                action = Some((p.id.clone(), "export"));
                            }
                            let confirming = self.confirm_delete.as_deref() == Some(p.id.as_str());
                            let (label, enabled, what) = if p.own {
                                (if confirming { "Sure?" } else { "Delete" }, true, if confirming { "delete" } else { "confirm" })
                            } else {
                                (if confirming { "Sure?" } else { "Restore" }, p.modified, if confirming { "restore" } else { "confirm" })
                            };
                            if ui.add_enabled_ui(enabled, |ui| ui.add_sized(size, egui::Button::new(label))).inner.clicked() {
                                action = Some((p.id.clone(), what));
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(8.0);
                if ui.add_sized([120.0, 24.0], egui::Button::new("Refresh list")).clicked() {
                    action = Some((String::new(), "refresh"));
                }
            });
        self.packs_open = open;
        let Some((id, what)) = action else { return };
        if what == "refresh" {
            self.refresh_packs();
            return;
        }
        let Some(pack) = self.packs.iter().find(|p| p.id == id).cloned() else { return };
        match what {
            "activate" => self.status = activate(&id),
            "export" => {
                if let Some(target) =
                    rfd::FileDialog::new().set_file_name(format!("{}.zip", pack.name)).add_filter("Pack", &["zip"]).save_file()
                {
                    self.status = match pack::backups_dir().and_then(|b| pack::export_zip(&pack.dir, &target, &b)) {
                        Ok(()) => format!("Exported to {}.", target.display()),
                        Err(e) => format!("Could not export: {e:#}"),
                    };
                }
            }
            "confirm" => self.confirm_delete = Some(id),
            "delete" => {
                self.confirm_delete = None;
                self.status = match pack::delete(&pack) {
                    Ok(()) => format!("“{}” was moved to the Trash.", pack.name),
                    Err(e) => format!("{e:#}"),
                };
                self.refresh_packs();
            }
            "restore" => {
                self.confirm_delete = None;
                let library = djaydb::library().ok().filter(|_| !djay_running());
                self.status = match pack::backups_dir().and_then(|b| pack::restore(&pack, &b, library.as_deref())) {
                    Ok(()) => format!("“{}” is back to its original loops. Reload it in djay.", pack.id),
                    Err(e) => format!("Could not restore: {e:#}"),
                };
                self.refresh_packs();
            }
            _ => {}
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_jobs();
        if self.pending > 0 || self.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if !dropped.is_empty() {
            self.import(dropped);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Space))
            && !ctx.wants_keyboard_input()
            && let Some(place) = self.selected
        {
            self.toggle_play(place);
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace))
            && !ctx.wants_keyboard_input()
            && let Some(place) = self.selected
        {
            self.remove(place);
        }

        // The 8 track columns fill the window width.
        self.cell_w = ((ctx.screen_rect().width() - 2.0 * MARGIN - 7.0 * GAP) / 8.0).max(110.0).floor();
        let cw = self.cell_w;
        let span = |n: f32| n * cw + (n - 1.0) * GAP;
        let target = self.target.as_ref().and_then(|id| self.packs.iter().find(|p| &p.id == id)).cloned();
        self.update_covers(ctx);

        egui::TopBottomPanel::top("pack")
            .frame(egui::Frame::NONE.fill(theme::WINDOW).inner_margin(egui::Margin { left: MARGIN as i8, right: MARGIN as i8, top: 14, bottom: 16 }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                // Toolbar: what you do with loops on the left, pack files on the right.
                ui.horizontal(|ui| {
                    if toolbar_button(ui, "Add Loops…").clicked()
                        && let Some(paths) = rfd::FileDialog::new().add_filter("Audio", &AUDIO_EXTENSIONS).pick_files()
                    {
                        self.import(paths);
                    }
                    if toolbar_button(ui, "Sort by Name").clicked() {
                        self.reorder();
                    }
                    if toolbar_button(ui, "Clear").clicked() {
                        self.stop();
                        self.tracks = empty_tracks();
                        self.tray.clear();
                        self.selected = None;
                        self.manual = false;
                    }
                    // Pack files on the right.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toolbar_button(ui, "My Packs…").clicked() {
                            self.packs_open = true;
                            self.refresh_packs();
                        }
                        if toolbar_button(ui, "Open Pack…").on_hover_text("Open a pack exported as .zip").clicked()
                            && let Some(path) = rfd::FileDialog::new().add_filter("Pack", &["zip"]).pick_file()
                        {
                            self.open_pack(&path);
                        }
                    });
                });
                ui.add_space(4.0);
                let card_height = 158.0;
                ui.horizontal_top(|ui| {
                    // djay's pack: the one your loops go into.
                    card(ui, span(4.0), card_height, |ui| {
                        ui.horizontal_top(|ui| {
                            cover(ui, 118.0, &self.djay_cover, "No pack");
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                section_title(ui, "djay Pack");
                                let width = ui.available_width();
                                let current = target.as_ref().map(|t| t.name.clone()).unwrap_or_else(|| "Choose a pack…".into());
                                let targets: Vec<(String, String, f64, bool)> = self
                                    .packs
                                    .iter()
                                    .filter(|p| !p.own)
                                    .map(|p| (p.id.clone(), p.name.clone(), p.bpm, p.modified))
                                    .collect();
                                egui::ComboBox::from_id_salt("target").width(width).height(480.0).selected_text(current).show_ui(ui, |ui| {
                                    for (id, name, bpm, modified) in &targets {
                                        let label = if *modified { format!("{name} · {bpm} BPM · changed") } else { format!("{name} · {bpm} BPM") };
                                        if ui.selectable_label(self.target.as_ref() == Some(id), label).clicked() {
                                            self.target = Some(id.clone());
                                            self.bpm = *bpm;
                                        }
                                    }
                                    // The rest of djay's catalogue: shown so you know what exists. djay only plays
                                    // packs it has installed, so these have to be downloaded in djay first.
                                    let missing: Vec<&pack::CatalogPack> =
                                        self.catalog.iter().filter(|c| !self.packs.iter().any(|p| p.id == c.id)).collect();
                                    if !missing.is_empty() {
                                        ui.separator();
                                        ui.label(egui::RichText::new("Not downloaded · get them in djay first").small().color(theme::SECONDARY));
                                        for c in missing {
                                            let access = if c.is_free() { "free" } else { "subscription" };
                                            ui.add_enabled(false, egui::Label::new(format!("{} · {} BPM · {access}", c.name, c.bpm)));
                                        }
                                    }
                                });
                                match &target {
                                    Some(t) => {
                                        ui.label(egui::RichText::new(format!("{} BPM", t.bpm)).size(15.0));
                                        let mut info = Vec::new();
                                        if t.modified {
                                            info.push("Has your loops".to_string());
                                        }
                                        if !self.catalog.is_empty() {
                                            let installed = self.catalog.iter().filter(|c| self.packs.iter().any(|p| p.id == c.id)).count();
                                            info.push(format!("{installed} of {} packs downloaded", self.catalog.len()));
                                        }
                                        ui.label(egui::RichText::new(info.join(" · ")).small().color(theme::SECONDARY));
                                    }
                                    None => {
                                        ui.label(egui::RichText::new("Your loops replace the loops of one of djay's packs.").small().color(theme::SECONDARY));
                                    }
                                }
                                if ui.add_enabled(target.is_some(), egui::Button::new("Listen…")).clicked()
                                    && let Some(id) = self.target.clone()
                                {
                                    self.view_pack(&id);
                                }
                            });
                        });
                    });
                    // Your pack: what djay's pack will hold.
                    card(ui, span(4.0), card_height, |ui| {
                        ui.horizontal_top(|ui| {
                            let width = ui.available_width() - 118.0 - GAP;
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                section_title(ui, "Your Pack");
                                ui.add_sized([width, 26.0], egui::TextEdit::singleline(&mut self.name).hint_text("Pack name").margin(egui::vec2(8.0, 5.0)));
                                ui.horizontal(|ui| {
                                    let bpm = if target.is_some() { format!("{} BPM", self.bpm.round()) } else { "— BPM".into() };
                                    ui.label(egui::RichText::new(bpm).size(15.0));
                                    ui.checkbox(&mut self.stretch, "Stretch loops to this tempo")
                                        .on_hover_text("Loops at another tempo (from their tags, file name or length) are sped up or slowed down to the pack's tempo, keeping their pitch.");
                                });
                                ui.horizontal(|ui| {
                                    if ui.button("Choose Image…").clicked()
                                        && let Some(path) = rfd::FileDialog::new().add_filter("Image", &["jpg", "jpeg", "png"]).pick_file()
                                    {
                                        self.image = Some(path);
                                    }
                                    if self.image.is_some() && ui.button("Use djay's").clicked() {
                                        self.image = None;
                                    }
                                    // The default action at the right, like a dialog's default button.
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let install = egui::Button::new(egui::RichText::new("Install in djay").strong().color(Color32::WHITE))
                                            .fill(theme::ACCENT);
                                        if ui.add_enabled_ui(!self.busy, |ui| ui.add_sized([128.0, ROW], install)).inner.clicked() {
                                            self.install();
                                        }
                                        let image = self.image.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string());
                                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                            ui.add(egui::Label::new(egui::RichText::new(image.unwrap_or_else(|| "djay's picture".into())).small().color(theme::SECONDARY)).truncate());
                                        });
                                    });
                                });
                            });
                            cover(ui, 118.0, &self.own_cover, "No image");
                        });
                    });
                });
            });

        egui::TopBottomPanel::bottom("status")
            .frame(egui::Frame::NONE.fill(theme::BAR).inner_margin(egui::Margin {
                left: MARGIN as i8,
                right: MARGIN as i8,
                top: 8,
                bottom: 8,
            }))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let selected = self.selected.and_then(|p| self.get(p).map(|l| (p, l.name.clone(), l.seconds())));
                    let enabled = selected.is_some();
                    let playing = selected.as_ref().is_some_and(|(p, ..)| self.playing == Some(*p));
                    if ui
                        .add_enabled(enabled, egui::Button::new(if playing { "Stop" } else { "Play" }).min_size(Vec2::new(72.0, 24.0)))
                        .clicked()
                        && let Some((place, ..)) = &selected
                    {
                        self.toggle_play(*place);
                    }
                    if ui.add_enabled(enabled, egui::Button::new("Remove").min_size(Vec2::new(72.0, 24.0))).clicked()
                        && let Some((place, ..)) = &selected
                    {
                        self.remove(*place);
                    }
                    match &selected {
                        // The selected loop's name, editable: it is what djay and the S8 show.
                        Some((place, name, seconds)) => {
                            ui.add_space(8.0);
                            ui.label("Name");
                            let mut edited = name.clone();
                            let response = ui.add(egui::TextEdit::singleline(&mut edited).desired_width(260.0));
                            if response.changed()
                                && let Some(entry) = self.get_mut(*place)
                            {
                                entry.name = edited.replace(['/', ':'], "-");
                            }
                            ui.label(egui::RichText::new(format!("{seconds:.2} s")).color(theme::SECONDARY));
                        }
                        None => {
                            ui.label(egui::RichText::new("Select a loop to rename it, play it (Space) or remove it (Delete)").color(theme::SECONDARY));
                        }
                    }
                });
                if !self.status.is_empty() {
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(egui::RichText::new(&self.status).small()).wrap());
                }
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::WINDOW).inner_margin(egui::Margin {
                left: MARGIN as i8,
                right: MARGIN as i8,
                top: 4,
                bottom: 12,
            }))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                    ui.horizontal(|ui| {
                        for t in 0..TRACKS {
                            ui.vertical(|ui| {
                                ui.set_width(cw);
                                ui.spacing_mut().item_spacing.y = 6.0;
                                let [r, g, b] = TRACK_COLORS[t];
                                let (strip, _) = ui.allocate_exact_size(Vec2::new(cw, 3.0), Sense::hover());
                                ui.painter().rect_filled(strip, CornerRadius::same(2), Color32::from_rgb(r, g, b));
                                ui.add_sized(
                                    [cw, 24.0],
                                    egui::TextEdit::singleline(&mut self.tracks[t].label)
                                        .hint_text(format!("Track {}", t + 1))
                                        .margin(egui::vec2(6.0, 4.0)),
                                );
                                egui::ComboBox::from_id_salt(("category", t))
                                    .width(cw)
                                    .selected_text(self.tracks[t].category.clone())
                                    .show_ui(ui, |ui| {
                                        for category in CATEGORIES {
                                            ui.selectable_value(&mut self.tracks[t].category, category.to_string(), category);
                                        }
                                    });
                                ui.add_space(2.0);
                                ui.spacing_mut().item_spacing.y = GAP;
                                for s in 0..SLOTS {
                                    self.cell(ui, Place::Grid(t, s), TRACK_COLORS[t]);
                                }
                            });
                        }
                    });
                    // Loops that didn't fit on the grid (more than 48, or too many for one kind of
                    // track) wait here; the row only shows while there are any.
                    if !self.tray.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(format!("Not on the grid ({}) — drag them into a slot", self.tray.len()))
                                .color(theme::SECONDARY),
                        );
                    }
                    let width = ui.available_width();
                    let per_row = ((width + GAP) / (cw + GAP)).floor().max(1.0) as usize;
                    let count = if self.tray.is_empty() { 0 } else { self.tray.len() + 1 };
                    for row in 0..count.div_ceil(per_row) {
                        ui.horizontal(|ui| {
                            for i in row * per_row..((row + 1) * per_row).min(count) {
                                self.cell(ui, Place::Tray(i), [90, 90, 90]);
                            }
                        });
                    }
                });
            });

        if self.confirm_close && !self.busy {
            let mut choice = None;
            egui::Window::new("Close djay?").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(
                ctx,
                |ui| {
                    ui.label("djay Pro has to close while the pack is installed. It opens again when it's done.");
                    ui.label(egui::RichText::new("If djay is playing, the music stops.").weak());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add_sized([150.0, ROW], egui::Button::new("Cancel")).clicked() {
                            choice = Some(false);
                        }
                        if ui
                            .add_sized(
                                [150.0, ROW],
                                egui::Button::new(egui::RichText::new("Close djay and install").strong())
                                    .fill(Color32::from_rgb(40, 110, 200)),
                            )
                            .clicked()
                        {
                            choice = Some(true);
                        }
                    });
                },
            );
            match choice {
                Some(true) => self.install(),
                Some(false) => self.confirm_close = false,
                None => {}
            }
        }
        if self.packs_open {
            self.packs_window(ctx);
        }
        if self.viewing.is_some() {
            self.viewing_window(ctx);
        }
    }
}

/// Keeps `slot` showing the picture at `wanted`. A picture that can't be read is remembered
/// as missing, so it isn't retried every frame.
fn load_cover(ctx: &egui::Context, slot: &mut Option<(PathBuf, Option<egui::TextureHandle>)>, wanted: Option<PathBuf>, name: &str) {
    if slot.as_ref().map(|(path, _)| path) == wanted.as_ref() {
        return;
    }
    *slot = wanted.map(|path| {
        let texture = image::open(&path).ok().map(|picture| {
            let picture = picture.thumbnail(144, 144).to_rgba8();
            let size = [picture.width() as usize, picture.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw());
            ctx.load_texture(name, pixels, egui::TextureOptions::LINEAR)
        });
        (path, texture)
    });
}

fn djay_running() -> bool {
    std::process::Command::new("/usr/bin/pgrep").args(["-x", "djay Pro"]).output().is_ok_and(|o| o.status.success())
}

/// Asks djay to quit and waits (up to 20 s) until it has.
fn quit_djay() -> Result<(), String> {
    let _ = std::process::Command::new("/usr/bin/osascript").args(["-e", "quit app \"djay Pro\""]).status();
    for _ in 0..80 {
        if !djay_running() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    Err("djay Pro did not close, so nothing was installed. Close it and try again.".into())
}

fn empty_tracks() -> Vec<Track> {
    (0..TRACKS).map(|_| Track { label: String::new(), category: "Melody".into(), slots: Default::default() }).collect()
}

/// Folders dropped on the window import every audio file inside them.
fn expand(path: PathBuf) -> Vec<PathBuf> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&path).into_iter().flatten().flatten().flat_map(|e| expand(e.path())).collect();
        files.sort();
        files
    } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_lowercase().as_str())) {
        vec![path]
    } else {
        Vec::new()
    }
}

/// Sort key that puts "Loop 2" before "Loop 10".
fn natural(name: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut digits = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push((std::mem::take(&mut text), digits.parse().unwrap_or(0)));
                digits.clear();
            }
            text.push(c);
        }
    }
    out.push((text, digits.parse().unwrap_or(0)));
    out
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max { text.to_string() } else { format!("{}…", text.chars().take(max - 1).collect::<String>()) }
}

/// Switches djay's Looper to the pack, the same way the S8 bridge does.
fn activate(id: &str) -> String {
    let Some(home) = std::env::var_os("HOME") else { return "No home folder.".into() };
    let domain = PathBuf::from(home)
        .join("Library/Containers/com.algoriddim.djay-iphone-free/Data/Library/Preferences/com.algoriddim.djay-iphone-free");
    match std::process::Command::new("/usr/bin/defaults").arg("write").arg(domain).arg("DJLooperPackIdentifier").arg(id).status() {
        Ok(status) if status.success() => format!("djay switched the Looper to {id}."),
        _ => "Could not switch the pack in djay.".into(),
    }
}
