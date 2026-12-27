//! Looper Pack Maker: builds custom djay Pro Looper packs and installs them where djay
//! keeps its downloaded packs.

mod audio;
mod pack;

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Sense, Stroke, Vec2};
use pack::{CATEGORIES, Fit, Loop, SLOTS, TRACKS, Track};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

const CELL: Vec2 = Vec2::new(132.0, 46.0);
const GAP: f32 = 8.0;
/// Same track colours the S8 bridge uses for the Looper pads.
const TRACK_COLORS: [[u8; 3]; TRACKS] = [
    [0, 0, 255],
    [32, 0, 255],
    [80, 0, 140],
    [255, 0, 192],
    [255, 0, 0],
    [255, 64, 0],
    [255, 224, 0],
    [0, 255, 0],
];
const AUDIO_EXTENSIONS: [&str; 7] = ["wav", "aif", "aiff", "mp3", "flac", "m4a", "ogg"];

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Looper Pack Maker")
            .with_inner_size([1188.0, 760.0])
            .with_min_inner_size([1188.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    // Files passed on the command line (or via "Open With") are imported at start.
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    eframe::run_native(
        "Looper Pack Maker",
        options,
        Box::new(move |_| {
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
            tracks: empty_tracks(),
            tray: Vec::new(),
            selected: None,
            playing: None,
            preview,
            manual: false,
            pending: 0,
            busy: false,
            status: "Arrastra tus loops a la ventana o usa «Agregar loops».".into(),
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
        self.status = format!("Leyendo {} archivo(s)…", self.pending);
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            for path in paths {
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let result = audio::decode(&path)
                    .map(|audio| Loop { name: name.clone(), audio: Arc::new(audio) })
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
            self.status = "No hay salida de audio disponible para escuchar.".into();
            return;
        };
        use rodio::Source;
        let audio = match pack::fit(entry.seconds(), self.bpm) {
            Fit::Bars(bars) => entry.audio.fit(pack::bar_frames(bars, self.bpm)),
            Fit::OffTempo { .. } => (*entry.audio).clone(),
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
        let Some(target) = self.target.as_ref().and_then(|id| self.packs.iter().find(|p| &p.id == id)).cloned() else {
            self.status = "Elige primero el pack de djay donde van tus loops (Pack destino).".into();
            return;
        };
        let draft = pack::Draft {
            name: self.name.clone(),
            author: self.author.clone(),
            bpm: self.bpm,
            image: self.image.clone(),
            tracks: self
                .tracks
                .iter()
                .map(|t| Track { label: t.label.clone(), category: t.category.clone(), slots: t.slots.clone() })
                .collect(),
        };
        self.busy = true;
        self.status = format!("Instalando sobre «{}»…", target.name);
        let tx = self.jobs_tx.clone();
        std::thread::spawn(move || {
            let result = pack::backups_dir()
                .and_then(|backups| pack::install_over(&draft, &target, &backups))
                .map(|summary| {
                    let mut message = format!(
                        "Listo: {} loop(s) dentro del pack «{}». En djay carga otro pack y vuelve a este (o reinicia djay) para oírlos.",
                        summary.included, target.name
                    );
                    if !summary.skipped.is_empty() {
                        message.push_str(&format!(" Fuera de tempo, no incluidos: {}.", summary.skipped.join(", ")));
                    }
                    (target.id.clone(), message)
                })
                .map_err(|e| format!("No se pudo instalar: {e:#}"));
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
                self.status = format!("Pack abierto ({} BPM). Elige el pack destino e instálalo.", opened.bpm);
            }
            Err(e) => self.status = format!("No se pudo abrir: {e:#}"),
        }
    }

    fn view_pack(&mut self, id: &str) {
        let Some(pack) = self.packs.iter().find(|p| p.id == id) else { return };
        match pack::pack_loops(&pack.dir) {
            Ok(tracks) => {
                self.viewing = Some(Viewing { name: pack.name.clone(), bpm: pack.bpm, modified: pack.modified, tracks });
            }
            Err(e) => self.status = format!("No se pudo leer el pack: {e:#}"),
        }
    }

    fn toggle_play_file(&mut self, path: &std::path::Path) {
        if self.playing_file.as_deref() == Some(path) {
            self.stop();
            return;
        }
        self.stop();
        let Some(preview) = &self.preview else {
            self.status = "No hay salida de audio disponible para escuchar.".into();
            return;
        };
        match audio::decode(path) {
            Ok(audio) => {
                use rodio::Source;
                preview.sink.append(rodio::buffer::SamplesBuffer::new(2, audio::RATE, audio.samples).repeat_infinite());
                preview.sink.play();
                self.playing_file = Some(path.to_path_buf());
            }
            Err(e) => self.status = format!("No se pudo escuchar: {e:#}"),
        }
    }

    fn viewing_window(&mut self, ctx: &egui::Context) {
        let Some(view) = &self.viewing else { return };
        let mut open = true;
        let mut clicked: Option<PathBuf> = None;
        let title = format!(
            "Loops de «{}» · {} BPM{}",
            view.name,
            view.bpm.round(),
            if view.modified { " · con tus loops" } else { "" }
        );
        egui::Window::new(title)
            .id(egui::Id::new("viewing"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label("Clic en un loop para escucharlo; otro clic lo para.");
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

    fn refresh_packs(&mut self) {
        self.catalog = pack::read_catalog();
        match pack::list_installed() {
            Ok(packs) => self.packs = packs,
            Err(e) => self.status = format!("{e:#}. Si macOS lo bloquea, dale a esta app «Acceso total al disco»."),
        }
    }

    fn poll_jobs(&mut self) {
        while let Ok(job) = self.jobs_rx.try_recv() {
            match job {
                Job::Imported(result) => {
                    self.pending = self.pending.saturating_sub(1);
                    match result {
                        Ok(entry) => self.auto_place(entry),
                        Err(e) => self.status = format!("No se pudo leer {e}"),
                    }
                }
                Job::ImportDone => {
                    if !self.manual {
                        self.reorder();
                    }
                    if self.pending == 0 {
                        let off = self.count_off_tempo();
                        self.status = if off == 0 {
                            "Loops cargados. Todos cuadran con el BPM.".into()
                        } else {
                            format!("Loops cargados. {off} en rojo no cuadran con {} BPM y no se incluirán.", self.bpm)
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
            .filter(|l| matches!(pack::fit(l.seconds(), self.bpm), Fit::OffTempo { .. }))
            .count()
    }

    /// One loop cell: drag source, drop target, click to select, double-click to listen.
    fn cell(&mut self, ui: &mut egui::Ui, place: Place, color: [u8; 3]) {
        let (rect, response) = ui.allocate_exact_size(CELL, Sense::click_and_drag());
        let entry = self.get(place).cloned();
        if entry.is_some() {
            response.dnd_set_drag_payload(place);
        }
        if let Some(from) = response.dnd_release_payload::<Place>() {
            self.move_loop(*from, place);
            return;
        }
        if response.double_clicked() && entry.is_some() {
            self.toggle_play(place);
        } else if response.clicked() {
            self.selected = entry.is_some().then_some(place);
        }
        let painter = ui.painter_at(rect);
        let hovered_drop = response.dnd_hover_payload::<Place>().is_some();
        let radius = CornerRadius::same(6);
        match &entry {
            None => {
                painter.rect_filled(rect, radius, Color32::from_gray(38));
                painter.text(rect.center(), Align2::CENTER_CENTER, "vacío", FontId::proportional(12.0), Color32::from_gray(90));
            }
            Some(entry) => {
                let fit = pack::fit(entry.seconds(), self.bpm);
                let fill = match fit {
                    Fit::Bars(_) => Color32::from_rgb(color[0] / 3 + 20, color[1] / 3 + 20, color[2] / 3 + 20),
                    Fit::OffTempo { .. } => Color32::from_gray(48),
                };
                painter.rect_filled(rect, radius, fill);
                if matches!(fit, Fit::OffTempo { .. }) {
                    painter.rect_stroke(rect.shrink(1.0), radius, Stroke::new(2.0_f32, Color32::from_rgb(230, 50, 50)), egui::StrokeKind::Inside);
                }
                let name = truncate(&entry.name, 18);
                painter.text(rect.left_top() + Vec2::new(8.0, 7.0), Align2::LEFT_TOP, name, FontId::proportional(13.0), Color32::WHITE);
                let (detail, detail_color) = match fit {
                    Fit::Bars(bars) => (
                        format!("{bars} {}", if bars == 1 { "compás" } else { "compases" }),
                        Color32::from_gray(215),
                    ),
                    Fit::OffTempo { .. } => (
                        format!("Está a {:.1} BPM", pack::loop_bpm(entry.seconds(), self.bpm)),
                        Color32::from_rgb(255, 120, 120),
                    ),
                };
                painter.text(rect.left_bottom() + Vec2::new(8.0, -7.0), Align2::LEFT_BOTTOM, detail, FontId::proportional(11.0), detail_color);
                if self.playing == Some(place) {
                    painter.text(rect.right_top() + Vec2::new(-8.0, 7.0), Align2::RIGHT_TOP, "▶", FontId::proportional(13.0), Color32::WHITE);
                }
            }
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
        egui::Window::new("Mis packs").open(&mut open).resizable(false).collapsible(false).show(ctx, |ui| {
            if self.packs.is_empty() {
                ui.label("No se encontraron packs del Looper descargados.");
            }
            egui::Grid::new("packs").num_columns(6).spacing([12.0, 8.0]).striped(true).show(ui, |ui| {
                ui.strong("Pack");
                ui.strong("BPM");
                ui.strong("Estado");
                ui.label("");
                ui.label("");
                ui.label("");
                ui.end_row();
                let size = [96.0, 24.0];
                for p in &self.packs {
                    ui.label(&p.name);
                    ui.label(format!("{}", p.bpm.round()));
                    ui.label(if p.own {
                        "Carpeta aparte (djay no la usa)"
                    } else if p.modified {
                        "Con tus loops"
                    } else {
                        "Original"
                    });
                    if ui.add_enabled_ui(!p.own, |ui| ui.add_sized(size, egui::Button::new("Activar"))).inner.clicked() {
                        action = Some((p.id.clone(), "activate"));
                    }
                    if ui.add_sized(size, egui::Button::new("Exportar…")).clicked() {
                        action = Some((p.id.clone(), "export"));
                    }
                    let confirming = self.confirm_delete.as_deref() == Some(p.id.as_str());
                    let (label, enabled, what) = if p.own {
                        (if confirming { "¿Seguro?" } else { "Borrar" }, true, if confirming { "delete" } else { "confirm" })
                    } else {
                        (if confirming { "¿Seguro?" } else { "Restaurar" }, p.modified, if confirming { "restore" } else { "confirm" })
                    };
                    if ui.add_enabled_ui(enabled, |ui| ui.add_sized(size, egui::Button::new(label))).inner.clicked() {
                        action = Some((p.id.clone(), what));
                    }
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            if ui.add_sized([120.0, 24.0], egui::Button::new("Actualizar lista")).clicked() {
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
                if let Some(target) = rfd::FileDialog::new()
                    .set_file_name(format!("{}.zip", pack.name))
                    .add_filter("Pack", &["zip"])
                    .save_file()
                {
                    self.status = match pack::export_zip(&pack.dir, &target) {
                        Ok(()) => format!("Exportado en {}.", target.display()),
                        Err(e) => format!("No se pudo exportar: {e:#}"),
                    };
                }
            }
            "confirm" => self.confirm_delete = Some(id),
            "delete" => {
                self.confirm_delete = None;
                self.status = match pack::delete(&pack) {
                    Ok(()) => format!("«{}» se movió a la Papelera.", pack.name),
                    Err(e) => format!("{e:#}"),
                };
                self.refresh_packs();
            }
            "restore" => {
                self.confirm_delete = None;
                self.status = match pack::backups_dir().and_then(|b| pack::restore(&pack, &b)) {
                    Ok(()) => format!("«{}» volvió a sus loops originales. Recárgalo en djay.", pack.id),
                    Err(e) => format!("No se pudo restaurar: {e:#}"),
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

        egui::TopBottomPanel::top("pack").show(ctx, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Nombre");
                ui.add_sized([170.0, 24.0], egui::TextEdit::singleline(&mut self.name).hint_text("Mi pack"));
                ui.add_space(12.0);
                ui.label("Pack destino");
                let targets: Vec<(String, String, f64)> =
                    self.packs.iter().filter(|p| !p.own).map(|p| (p.id.clone(), p.name.clone(), p.bpm)).collect();
                let current = self
                    .target
                    .as_ref()
                    .and_then(|id| targets.iter().find(|t| &t.0 == id))
                    .map(|t| t.1.clone())
                    .unwrap_or_else(|| "Elegir…".into());
                egui::ComboBox::from_id_salt("target").width(170.0).selected_text(current).show_ui(ui, |ui| {
                    for (id, name, bpm) in &targets {
                        let modified = self.packs.iter().any(|p| &p.id == id && p.modified);
                        let label = if modified { format!("{name} · {bpm} BPM · cambiado") } else { format!("{name} · {bpm} BPM") };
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
                        ui.label(egui::RichText::new("Sin bajar · bájalos en djay para usarlos").small().weak());
                        for c in missing {
                            let access = if c.is_free() { "gratis" } else { "suscripción" };
                            ui.add_enabled(false, egui::Label::new(format!("{} · {} BPM · {access}", c.name, c.bpm)));
                        }
                    }
                });
                if !self.catalog.is_empty() {
                    let installed = self.catalog.iter().filter(|c| self.packs.iter().any(|p| p.id == c.id)).count();
                    ui.label(egui::RichText::new(format!("{installed} de {} bajados", self.catalog.len())).small().weak());
                }
                if ui.add_enabled_ui(self.target.is_some(), |ui| ui.add_sized([90.0, 24.0], egui::Button::new("Escuchar…"))).inner.clicked()
                    && let Some(id) = self.target.clone()
                {
                    self.view_pack(&id);
                }
                ui.add_space(12.0);
                ui.label(format!("BPM {}", self.bpm.round()));
                ui.add_space(12.0);
                ui.label("Autor");
                ui.add_sized([110.0, 24.0], egui::TextEdit::singleline(&mut self.author));
                ui.add_space(12.0);
                if ui.add_sized([110.0, 24.0], egui::Button::new("Imagen…")).clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("Imagen", &["jpg", "jpeg", "png"]).pick_file()
                {
                    self.image = Some(path);
                }
                let image = self.image.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string());
                ui.label(image.unwrap_or_else(|| "(sin imagen: queda la del pack)".into()));
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let button = |ui: &mut egui::Ui, text: &str| ui.add_sized([150.0, 28.0], egui::Button::new(text)).clicked();
                if button(ui, "Agregar loops…")
                    && let Some(paths) = rfd::FileDialog::new().add_filter("Audio", &AUDIO_EXTENSIONS).pick_files()
                {
                    self.import(paths);
                }
                if button(ui, "Reordenar por nombre") {
                    self.reorder();
                }
                if button(ui, "Vaciar") {
                    self.stop();
                    self.tracks = empty_tracks();
                    self.tray.clear();
                    self.selected = None;
                    self.manual = false;
                }
                ui.add_space(24.0);
                if ui.add_enabled_ui(!self.busy, |ui| button(ui, "Instalar en el pack")).inner {
                    self.install();
                }
                if button(ui, "Abrir pack (.zip)…")
                    && let Some(path) = rfd::FileDialog::new().add_filter("Pack", &["zip"]).pick_file()
                {
                    self.open_pack(&path);
                }
                if button(ui, "Mis packs") {
                    self.packs_open = true;
                    self.refresh_packs();
                }
            });
            ui.add_space(8.0);
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let selected = self.selected.and_then(|p| self.get(p).map(|l| (p, l.name.clone(), l.seconds())));
                let enabled = selected.is_some();
                let playing = selected.as_ref().is_some_and(|(p, ..)| self.playing == Some(*p));
                if ui.add_enabled_ui(enabled, |ui| ui.add_sized([110.0, 26.0], egui::Button::new(if playing { "■ Parar" } else { "▶ Escuchar" }))).inner.clicked()
                    && let Some((place, ..)) = &selected
                {
                    self.toggle_play(*place);
                }
                if ui.add_enabled_ui(enabled, |ui| ui.add_sized([110.0, 26.0], egui::Button::new("Quitar"))).inner.clicked()
                    && let Some((place, ..)) = &selected
                {
                    self.remove(*place);
                }
                if let Some((_, name, seconds)) = &selected {
                    ui.label(format!("{name} · {seconds:.3} s"));
                }
            });
            ui.add_space(4.0);
            ui.label(&self.status);
            ui.add_space(6.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                ui.horizontal(|ui| {
                    for t in 0..TRACKS {
                        ui.vertical(|ui| {
                            ui.set_width(CELL.x);
                            let [r, g, b] = TRACK_COLORS[t];
                            let (strip, _) = ui.allocate_exact_size(Vec2::new(CELL.x, 4.0), Sense::hover());
                            ui.painter().rect_filled(strip, CornerRadius::same(2), Color32::from_rgb(r, g, b));
                            ui.add_sized([CELL.x, 24.0], egui::TextEdit::singleline(&mut self.tracks[t].label).hint_text(format!("Pista {}", t + 1)));
                            egui::ComboBox::from_id_salt(("category", t))
                                .width(CELL.x)
                                .selected_text(self.tracks[t].category.clone())
                                .show_ui(ui, |ui| {
                                    for category in CATEGORIES {
                                        ui.selectable_value(&mut self.tracks[t].category, category.to_string(), category);
                                    }
                                });
                            for s in 0..SLOTS {
                                self.cell(ui, Place::Grid(t, s), TRACK_COLORS[t]);
                            }
                        });
                    }
                });
                ui.add_space(12.0);
                ui.separator();
                ui.label(format!("Sin asignar ({}) — arrastra aquí para sacar un loop de la grilla", self.tray.len()));
                let width = ui.available_width();
                let per_row = ((width + GAP) / (CELL.x + GAP)).floor().max(1.0) as usize;
                let count = self.tray.len() + 1;
                for row in 0..count.div_ceil(per_row) {
                    ui.horizontal(|ui| {
                        for i in row * per_row..((row + 1) * per_row).min(count) {
                            self.cell(ui, Place::Tray(i), [90, 90, 90]);
                        }
                    });
                }
            });
        });

        if self.packs_open {
            self.packs_window(ctx);
        }
        if self.viewing.is_some() {
            self.viewing_window(ctx);
        }
    }
}

fn empty_tracks() -> Vec<Track> {
    (0..TRACKS)
        .map(|_| Track { label: String::new(), category: "Melody".into(), slots: Default::default() })
        .collect()
}

/// Folders dropped on the window import every audio file inside them.
fn expand(path: PathBuf) -> Vec<PathBuf> {
    if path.is_dir() {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|e| expand(e.path()))
            .collect();
        files.sort();
        files
    } else if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
    {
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
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max - 1).collect::<String>())
    }
}

/// Switches djay's Looper to the pack, the same way the S8 bridge does.
fn activate(id: &str) -> String {
    let Some(home) = std::env::var_os("HOME") else { return "No hay carpeta de usuario.".into() };
    let domain = PathBuf::from(home)
        .join("Library/Containers/com.algoriddim.djay-iphone-free/Data/Library/Preferences/com.algoriddim.djay-iphone-free");
    match std::process::Command::new("/usr/bin/defaults")
        .arg("write")
        .arg(domain)
        .arg("DJLooperPackIdentifier")
        .arg(id)
        .status()
    {
        Ok(status) if status.success() => format!("djay cambió el Looper a {id}."),
        _ => "No se pudo cambiar el pack en djay.".into(),
    }
}

