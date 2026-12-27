//! S8 Panel: one window with buttons for the S8 bridge's tasks.
//!
//! Scripts run inside the panel, without Terminal windows: each writes its output to a log
//! file in `~/s8-djay-bridge/logs/`, which the panel shows. They run in their own process
//! group, so closing the panel doesn't stop them and Stop ends the whole script. A script
//! that asks for the Mac's password (sudo) still opens in Terminal, where it can be typed.

use eframe::egui::{self, Color32, RichText, Vec2};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BUTTON: Vec2 = Vec2::new(250.0, 32.0);
const LOG_LINES: usize = 400;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("S8 Panel")
            .with_inner_size([1060.0, 640.0])
            .with_min_inner_size([900.0, 480.0]),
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

fn logs_dir() -> PathBuf {
    bridge_dir().join("logs")
}

fn running(pattern: &str) -> bool {
    Command::new("/usr/bin/pgrep").arg("-f").arg(pattern).output().is_ok_and(|o| o.status.success())
}

/// Runs a script in a new Terminal window (for scripts that ask for a password).
fn in_terminal(script: PathBuf) -> Result<(), String> {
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

/// Apps opened from the Finder don't get the Terminal's PATH; add where cargo and Homebrew live.
fn path_env() -> String {
    let home = home();
    let mut parts = vec![
        home.join(".cargo/bin").display().to_string(),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
    ];
    parts.push(std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into()));
    parts.join(":")
}

/// A script started from the panel.
struct Task {
    name: String,
    log: PathBuf,
    child: Child,
    started: Instant,
    finished: Option<String>,
}

impl Task {
    fn start(name: &str, script: &PathBuf) -> Result<Task, String> {
        std::fs::create_dir_all(logs_dir()).map_err(|e| e.to_string())?;
        let log = logs_dir().join(format!("{name}.log"));
        let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        use std::os::unix::process::CommandExt;
        let child = Command::new("/bin/bash")
            .arg(script)
            .current_dir(script.parent().unwrap_or(&bridge_dir()))
            .env("PATH", path_env())
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err)
            .process_group(0)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(Task { name: name.into(), log, child, started: Instant::now(), finished: None })
    }

    fn poll(&mut self) {
        if self.finished.is_none()
            && let Ok(Some(status)) = self.child.try_wait()
        {
            self.finished = Some(if status.success() { "terminó".into() } else { "terminó con error".into() });
        }
    }

    /// Like Control+C in Terminal, for the script and everything it started.
    /// If it is still running after a few seconds, it is ended for good.
    fn stop(&mut self) {
        let group = format!("-{}", self.child.id());
        let _ = Command::new("/bin/kill").args(["-INT", "--", &group]).status();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let _ = Command::new("/bin/kill").args(["-TERM", "--", &group]).status();
        });
    }

    fn tail(&self) -> String {
        let text = std::fs::read(&self.log).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        // Drop terminal colour codes.
        let mut clean = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' {
                for d in chars.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else if c != '\r' {
                clean.push(c);
            }
        }
        let lines: Vec<&str> = clean.lines().collect();
        lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
    }
}

struct Panel {
    bridge: bool,
    djay: bool,
    checked: Option<Instant>,
    status: String,
    /// Every .command script in the bridge folder, so new ones show up by themselves.
    scripts: Vec<PathBuf>,
    tasks: Vec<Task>,
    shown: Option<usize>,
}

impl Default for Panel {
    fn default() -> Self {
        Self { bridge: false, djay: false, checked: None, status: "Listo.".into(), scripts: Vec::new(), tasks: Vec::new(), shown: None }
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

fn needs_password(script: &PathBuf) -> bool {
    std::fs::read_to_string(script).is_ok_and(|text| text.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("sudo ")))
}

impl Panel {
    fn refresh(&mut self) {
        if self.checked.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.bridge = running("target/release/s8-djay-bridge");
            self.djay = running("djay Pro.app/Contents/MacOS");
            self.scripts = find_scripts();
            self.checked = Some(Instant::now());
        }
        for task in &mut self.tasks {
            task.poll();
        }
    }

    fn run(&mut self, name: &str, script: PathBuf) {
        if !script.exists() {
            self.status = format!("No encuentro {}", script.display());
            return;
        }
        if needs_password(&script) {
            self.status = match in_terminal(script) {
                Ok(()) => format!("{name}: abierto en Terminal (pide la contraseña de la Mac)."),
                Err(e) => format!("{name}: {e}"),
            };
            return;
        }
        if let Some(i) = self.tasks.iter().position(|t| t.name == name && t.finished.is_none()) {
            self.shown = Some(i);
            self.status = format!("{name} ya está corriendo.");
            return;
        }
        // A finished run of the same script makes room for the new one.
        self.tasks.retain(|t| t.name != name);
        match Task::start(name, &script) {
            Ok(task) => {
                self.tasks.push(task);
                self.shown = Some(self.tasks.len() - 1);
                self.status = format!("{name}: corriendo.");
            }
            Err(e) => self.status = format!("{name}: {e}"),
        }
        self.checked = None;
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
        ctx.request_repaint_after(Duration::from_millis(500));

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.label(&self.status);
            ui.add_space(4.0);
        });

        // Buttons on the left, output of the running scripts on the right.
        egui::SidePanel::left("buttons").resizable(false).exact_width(2.0 * BUTTON.x + 28.0).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                light(ui, self.bridge, "Bridge");
                ui.add_space(24.0);
                light(ui, self.djay, "djay Pro");
            });
            ui.separator();

            let mut clicked: Option<String> = None;
            let mut button = |ui: &mut egui::Ui, text: &str| {
                if ui.add_sized(BUTTON, egui::Button::new(RichText::new(text).size(14.0))).clicked() {
                    clicked = Some(text.to_string());
                }
            };
            egui::ScrollArea::vertical().show(ui, |ui| {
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
                    .filter(|n| n != "Abrir djay + bridge" && n != "Recompilar Looper Pack Maker")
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
                    button(ui, "Abrir carpeta de registros");
                    button(ui, "Abrir carpeta del bridge");
                });
            });

            if let Some(action) = clicked {
                let dir = bridge_dir();
                match action.as_str() {
                    "Cerrar bridge" => {
                        let r = stop_bridge();
                        self.act(&action, r);
                    }
                    "Abrir Looper Pack Maker" => {
                        let r = open(home().join("Applications/Looper Pack Maker.app"));
                        self.act(&action, r);
                    }
                    "Abrir carpeta de registros" => {
                        let _ = std::fs::create_dir_all(logs_dir());
                        let r = open(logs_dir());
                        self.act(&action, r);
                    }
                    "Abrir carpeta del bridge" => {
                        let r = open(dir);
                        self.act(&action, r);
                    }
                    script => self.run(script, dir.join(format!("{script}.command"))),
                }
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            ui.add_space(6.0);
            if self.tasks.is_empty() {
                ui.label(RichText::new("Lo que hagan los scripts aparece aquí, sin abrir Terminal.").color(Color32::GRAY));
                return;
            }
            // One tab per script, with its state.
            let mut stop: Option<usize> = None;
            let mut close: Option<usize> = None;
            ui.horizontal_wrapped(|ui| {
                for (i, task) in self.tasks.iter().enumerate() {
                    // Running scripts in green.
                    let mut label = RichText::new(&task.name);
                    if task.finished.is_none() {
                        label = label.color(Color32::from_rgb(60, 200, 110));
                    }
                    if ui.selectable_label(self.shown == Some(i), label).clicked() {
                        self.shown = Some(i);
                    }
                }
            });
            ui.separator();
            let Some(i) = self.shown.filter(|&i| i < self.tasks.len()) else { return };
            let task = &self.tasks[i];
            ui.horizontal(|ui| {
                let state = match &task.finished {
                    None => format!("Corriendo · {} s", task.started.elapsed().as_secs()),
                    Some(done) => format!("{} · {}", task.name, done),
                };
                ui.label(RichText::new(state).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if task.finished.is_none() {
                        if ui.add_sized([90.0, 26.0], egui::Button::new("Detener")).clicked() {
                            stop = Some(i);
                        }
                    } else if ui.add_sized([90.0, 26.0], egui::Button::new("Cerrar")).clicked() {
                        close = Some(i);
                    }
                    if ui.add_sized([90.0, 26.0], egui::Button::new("Copiar")).clicked() {
                        ui.ctx().copy_text(task.tail());
                    }
                });
            });
            let text = task.tail();
            egui::ScrollArea::both().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(text).monospace().size(12.0)).selectable(true));
            });
            if let Some(i) = stop {
                self.tasks[i].stop();
                self.status = format!("{}: detenido.", self.tasks[i].name);
            }
            if let Some(i) = close {
                self.tasks.remove(i);
                self.shown = (!self.tasks.is_empty()).then(|| i.min(self.tasks.len() - 1));
            }
        });
    }
}
