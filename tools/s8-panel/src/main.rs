//! S8 Panel: one window with buttons for the S8 bridge's Terminal tasks.

use eframe::egui::{self, Color32, RichText, Vec2};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const BUTTON: Vec2 = Vec2::new(250.0, 34.0);

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("S8 Panel")
            .with_inner_size([540.0, 480.0])
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native("S8 Panel", options, Box::new(|_| Ok(Box::new(Panel::default()))))
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

fn bridge_dir() -> PathBuf {
    home().join("s8-djay-bridge")
}

fn running(pattern: &str) -> bool {
    Command::new("/usr/bin/pgrep").arg("-f").arg(pattern).output().is_ok_and(|o| o.status.success())
}

/// Runs a script in a new Terminal window, so its output stays visible.
fn in_terminal(script: PathBuf) -> Result<(), String> {
    if !script.exists() {
        return Err(format!("No encuentro {}", script.display()));
    }
    Command::new("/usr/bin/open")
        .arg("-a")
        .arg("Terminal")
        .arg(&script)
        .status()
        .map_err(|e| e.to_string())
        .and_then(|s| if s.success() { Ok(()) } else { Err("Terminal no pudo abrirlo".into()) })
}

fn open(path: PathBuf) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("No encuentro {}", path.display()));
    }
    Command::new("/usr/bin/open").arg(&path).status().map(|_| ()).map_err(|e| e.to_string())
}

fn stop_bridge() -> Result<(), String> {
    Command::new("/usr/bin/pkill").arg("-f").arg("target/release/s8-djay-bridge").status().map(|_| ()).map_err(|e| e.to_string())
}

struct Panel {
    bridge: bool,
    djay: bool,
    checked: Option<Instant>,
    status: String,
    /// Every .command script in the bridge folder, so new ones show up by themselves.
    scripts: Vec<PathBuf>,
}

impl Default for Panel {
    fn default() -> Self {
        Self { bridge: false, djay: false, checked: None, status: "Listo.".into(), scripts: Vec::new() }
    }
}

fn find_scripts() -> Vec<PathBuf> {
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(bridge_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "command"))
        .collect();
    scripts.sort();
    scripts
}

impl Panel {
    fn refresh(&mut self) {
        if self.checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.bridge = running("target/release/s8-djay-bridge");
            self.djay = running("djay Pro.app/Contents/MacOS");
            self.scripts = find_scripts();
            self.checked = Some(Instant::now());
        }
    }

    fn act(&mut self, label: &str, result: Result<(), String>) {
        self.status = match result {
            Ok(()) => format!("{label}: hecho."),
            Err(e) => format!("{label}: {e}"),
        };
        self.checked = None;
    }
}

fn light(ui: &mut egui::Ui, on: bool, label: &str) {
    let color = if on { Color32::from_rgb(60, 200, 110) } else { Color32::from_rgb(120, 120, 120) };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 6.0, color);
    ui.label(RichText::new(format!("{label}: {}", if on { "abierto" } else { "cerrado" })).size(15.0));
}

impl eframe::App for Panel {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.refresh();
        ctx.request_repaint_after(Duration::from_secs(1));
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(12.0, 10.0);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                light(ui, self.bridge, "Bridge");
                ui.add_space(24.0);
                light(ui, self.djay, "djay Pro");
            });
            ui.separator();

            let mut clicked: Option<String> = None;
            let mut button = |ui: &mut egui::Ui, text: &str| {
                if ui.add_sized(BUTTON, egui::Button::new(RichText::new(text).size(15.0))).clicked() {
                    clicked = Some(text.to_string());
                }
            };
            egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                ui.label(RichText::new("Bridge").strong());
                ui.horizontal(|ui| {
                    button(ui, "Abrir djay + bridge");
                    button(ui, "Cerrar bridge");
                });
                ui.add_space(4.0);
                ui.label(RichText::new("Looper Pack Maker").strong());
                ui.horizontal(|ui| {
                    button(ui, "Abrir Looper Pack Maker");
                    button(ui, "Recompilar Looper Pack Maker");
                });
                ui.add_space(4.0);
                ui.label(RichText::new("Scripts de la carpeta").strong());
                let names: Vec<String> = self
                    .scripts
                    .iter()
                    .filter_map(|p| p.file_stem().map(|n| n.to_string_lossy().to_string()))
                    .collect();
                for pair in names.chunks(2) {
                    ui.horizontal(|ui| {
                        for name in pair {
                            button(ui, name);
                        }
                    });
                }
                ui.add_space(4.0);
                ui.label(RichText::new("Archivos").strong());
                ui.horizontal(|ui| {
                    button(ui, "Ver registro del navegador");
                    button(ui, "Abrir carpeta del bridge");
                });
            });

            if let Some(action) = clicked {
                let dir = bridge_dir();
                let result = match action.as_str() {
                    "Abrir djay + bridge" => in_terminal(bridge_dir().join("Abrir djay + bridge.command")),
                    "Cerrar bridge" => stop_bridge(),
                    "Abrir Looper Pack Maker" => open(home().join("Applications/Looper Pack Maker.app")),
                    "Recompilar Looper Pack Maker" => in_terminal(dir.join("tools/looper-pack-maker/make-app.sh")),
                    "Ver registro del navegador" => open(dir.join("browse-log.txt")),
                    "Abrir carpeta del bridge" => open(dir),
                    script => in_terminal(dir.join(format!("{script}.command"))),
                };
                self.act(&action, result);
            }

            ui.separator();
            ui.label(&self.status);
        });
    }
}
