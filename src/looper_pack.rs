//! Reads djay's active Looper pack so the S8 can show its pack and loop names.
//!
//! djay keeps the active pack id in its preferences (`DJLooperPackIdentifier`). Downloaded
//! packs live in its container's `Content Packs/<id>/index.json`; built-in packs ship inside
//! the app bundle. A background thread polls the preference and sends each newly loaded pack.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

const CONTAINER: &str = "Library/Containers/com.algoriddim.djay-iphone-free/Data/Library";
const APP_BUNDLE: &str = "/Applications/djay Pro.app";
const POLL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default)]
pub struct LooperPack {
    pub id: String,
    pub name: String,
    /// Per track: the six loop names, e.g. "Kicks 1". For a pack whose loops Looper Pack
    /// Maker replaced: djay's name, a colon and the user's loop ("Kicks 1: My Kick").
    pub loops: Vec<Vec<String>>,
    /// Per track: the label djay shows ("Kicks").
    pub labels: Vec<String>,
    /// The pack's picture (JPEG), as djay shows it.
    pub image: Option<Vec<u8>>,
}

impl LooperPack {
    /// The loop's name, if the pack has it.
    pub fn loop_name(&self, track: usize, sample: usize) -> Option<&str> {
        self.loops.get(track)?.get(sample).map(String::as_str)
    }

    /// The track label djay shows ("Kicks").
    pub fn track_name(&self, track: usize) -> Option<String> {
        self.labels.get(track).cloned()
    }
}

#[derive(Deserialize)]
struct Index {
    name: String,
    id: Option<String>,
    tracks: Vec<IndexTrack>,
}

#[derive(Deserialize)]
struct IndexTrack {
    samples: Vec<IndexSample>,
}

#[derive(Deserialize)]
struct IndexSample {
    #[serde(rename = "fileName")]
    file_name: String,
}

/// Starts the polling thread. The receiver gets a pack each time djay's active pack changes.
pub fn watch() -> Receiver<LooperPack> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let mut current: Option<String> = None;
        let mut current_stamp = None;
        loop {
            let id = active_pack_id(&home);
            // Looper Pack Maker rewrites a pack in place, so reload when its index changes too.
            let stamp = id.as_deref().and_then(|id| index_stamp(&home, id));
            if let Some(id) = id
                && (current.as_deref() != Some(id.as_str()) || stamp != current_stamp)
            {
                current_stamp = stamp;
                match load_pack(&home, &id) {
                    Some(pack) => {
                        eprintln!("djay Looper pack: {} ({id})", pack.name);
                        if tx.send(pack).is_err() {
                            return;
                        }
                    }
                    None => eprintln!("djay Looper pack {id}: index.json not found"),
                }
                current = Some(id);
            }
            std::thread::sleep(POLL);
        }
    });
    rx
}

/// A Looper pack djay can load: its id and display name.
#[derive(Debug, Clone)]
pub struct PackEntry {
    pub id: String,
    pub name: String,
    /// The pack's picture (JPEG).
    pub image: Option<Vec<u8>>,
}

/// Every Looper pack on this Mac: downloaded packs and those built into djay, sorted by name.
pub fn available_packs() -> Vec<PackEntry> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let downloaded = home
        .join(CONTAINER)
        .join("Application Support/djay Pro/Content Packs");
    let built_in = Path::new(APP_BUNDLE).join("Contents/Resources");
    let mut packs = Vec::new();
    for dir in [downloaded.as_path(), built_in.as_path()] {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("Looper packs: cannot read {}: {error}", dir.display());
                continue;
            }
        };
        for entry in entries.flatten() {
            let id = entry.file_name().to_string_lossy().to_string();
            if !id.starts_with("looper-pack-") || packs.iter().any(|pack: &PackEntry| pack.id == id)
            {
                continue;
            }
            if let Ok(bytes) = std::fs::read(entry.path().join("index.json"))
                && let Ok(index) = serde_json::from_slice::<Index>(&bytes)
            {
                let name = match read_index(&custom_index(&home, &id)) {
                    // A pack Looper Pack Maker filled: your name first, then djay's.
                    Some(custom) if custom.name != index.name => {
                        format!("{} · {}", custom.name, index.name)
                    }
                    _ => index.name,
                };
                let image = std::fs::read(entry.path().join("image.jpg")).ok();
                packs.push(PackEntry { id, name, image });
            }
        }
    }
    packs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    packs
}

/// Asks djay to switch its Looper to `id`. djay picks up the preference change while running.
pub fn set_active_pack(id: &str) {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return;
    };
    let domain = home
        .join(CONTAINER)
        .join("Preferences/com.algoriddim.djay-iphone-free");
    let id = id.to_string();
    std::thread::spawn(move || {
        let status = std::process::Command::new("/usr/bin/defaults")
            .arg("write")
            .arg(domain)
            .arg("DJLooperPackIdentifier")
            .arg(&id)
            .status();
        if !status.is_ok_and(|status| status.success()) {
            eprintln!("Could not switch the djay Looper pack to {id}");
        }
    });
}

fn active_pack_id(home: &Path) -> Option<String> {
    // `defaults` goes through cfprefsd, so it sees changes before djay writes the plist file.
    let domain = home
        .join(CONTAINER)
        .join("Preferences/com.algoriddim.djay-iphone-free");
    let output = std::process::Command::new("/usr/bin/defaults")
        .arg("read")
        .arg(domain)
        .arg("DJLooperPackIdentifier")
        .output()
        .ok()?;
    let id = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (output.status.success() && !id.is_empty()).then_some(id)
}

fn downloaded_index(home: &Path, id: &str) -> PathBuf {
    home.join(CONTAINER)
        .join("Application Support/djay Pro/Content Packs")
        .join(id)
        .join("index.json")
}

/// Where Looper Pack Maker keeps the original of a pack whose loops it replaced.
fn original_index(home: &Path, id: &str) -> PathBuf {
    home.join("Library/Application Support/Looper Pack Maker/originals")
        .join(id)
        .join("index.json")
}

/// Your names for a pack's loops, saved by Looper Pack Maker.
fn custom_index(home: &Path, id: &str) -> PathBuf {
    home.join("Library/Application Support/Looper Pack Maker/custom")
        .join(format!("{id}.json"))
}

/// A pack's picture: downloaded packs keep it next to their index, built-in ones in the app.
fn pack_image(home: &Path, id: &str) -> Option<Vec<u8>> {
    let downloaded = downloaded_index(home, id).with_file_name("image.jpg");
    std::fs::read(downloaded)
        .or_else(|_| std::fs::read(Path::new(APP_BUNDLE).join("Contents/Resources").join(id).join("image.jpg")))
        .ok()
}

fn index_stamp(home: &Path, id: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(downloaded_index(home, id))
        .and_then(|m| m.modified())
        .ok()
}

fn read_index(path: &Path) -> Option<Index> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Index>(&bytes).ok())
}

fn loop_names(index: &Index) -> Vec<Vec<String>> {
    index
        .tracks
        .iter()
        .map(|track| {
            track
                .samples
                .iter()
                .map(|sample| {
                    sample
                        .file_name
                        .rsplit_once('.')
                        .map_or(sample.file_name.clone(), |(stem, _)| stem.to_string())
                        // Looper Pack Maker makes free pads' names ("—") unique with invisible characters.
                        .replace('\u{200B}', "")
                })
                .collect()
        })
        .collect()
}

fn label(first_loop: &str) -> String {
    let trimmed = first_loop
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .trim_end();
    if trimmed.is_empty() {
        first_loop
    } else {
        trimmed
    }
    .to_string()
}

fn load_pack(home: &Path, id: &str) -> Option<LooperPack> {
    let index = read_index(&downloaded_index(home, id))
        .or_else(|| find_in_bundle(Path::new(APP_BUNDLE), id, 0))?;
    // Newer Looper Pack Maker versions keep djay's file names (djay looks loops up by them)
    // and save your names apart; older ones renamed the files.
    let installed = loop_names(&index);
    let image = pack_image(home, id);
    let index = read_index(&custom_index(home, id)).unwrap_or(index);
    let current = loop_names(&index);
    // djay keeps showing its own pack and loop names after Looper Pack Maker replaces
    // the loops, so show both: "djay name: your name".
    let Some(original) = read_index(&original_index(home, id)) else {
        let labels = current
            .iter()
            .map(|loops| loops.first().map(|l| label(l)).unwrap_or_default())
            .collect();
        return Some(LooperPack {
            id: id.to_string(),
            name: index.name,
            loops: current,
            labels,
            image,
        });
    };
    let djay = loop_names(&original);
    let loops = djay
        .iter()
        .enumerate()
        .map(|(t, names)| {
            names
                .iter()
                .enumerate()
                .map(|(s, djay_name)| {
                    // Looper Pack Maker renamed the loop in djay too: show what djay shows.
                    if let Some(shown) = installed.get(t).and_then(|l| l.get(s))
                        && shown != djay_name
                    {
                        return shown.clone();
                    }
                    match current.get(t).and_then(|l| l.get(s)) {
                        Some(mine) if mine.contains(" vacio ") => format!("{djay_name}: —"),
                        Some(mine) if mine != djay_name => format!("{djay_name}: {mine}"),
                        _ => djay_name.clone(),
                    }
                })
                .collect()
        })
        .collect();
    let labels = djay
        .iter()
        .map(|loops| loops.first().map(|l| label(l)).unwrap_or_default())
        .collect();
    let name = if index.name == original.name {
        index.name
    } else {
        format!("{} · {}", index.name, original.name)
    };
    Some(LooperPack {
        id: id.to_string(),
        name,
        loops,
        labels,
        image,
    })
}

/// Looks for a built-in pack's index.json inside the app bundle.
fn find_in_bundle(dir: &Path, id: &str, depth: usize) -> Option<Index> {
    if depth > 8 {
        return None;
    }
    let candidate = dir.join("index.json");
    if let Ok(bytes) = std::fs::read(&candidate)
        && let Ok(index) = serde_json::from_slice::<Index>(&bytes)
        && (index.id.as_deref() == Some(id) || dir.file_name().is_some_and(|name| name == id))
    {
        return Some(index);
    }
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Some(index) = find_in_bundle(&path, id, depth + 1)
        {
            return Some(index);
        }
    }
    None
}
