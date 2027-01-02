//! djay Pro Looper pack format: a folder named after the pack id with 8 tracks × up to
//! 6 loops (FLAC), `image.jpg` (512×512) and `index.json`.

use crate::audio::{self, Audio};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const TRACKS: usize = 8;
pub const SLOTS: usize = 6;
/// Lengths djay's own packs use, in bars of 4/4.
pub const BAR_CHOICES: [u32; 5] = [1, 2, 4, 8, 16];
/// How far (as a fraction) a loop may be from a whole bar length and still pass.
pub const TOLERANCE: f64 = 0.02;
pub const CATEGORIES: [&str; 6] = ["Drums", "Percussion", "Bass", "Melody", "Vocals", "FX"];
/// Marks packs made by this app, so only those can be deleted from it.
/// What djay shows on a pad with no loop of yours.
pub const EMPTY_NAME: &str = "—";
const MARKER: &str = ".looper-pack-maker";
const CONTENT_PACKS: &str = "Library/Containers/com.algoriddim.djay-iphone-free/Data/Library/Application Support/djay Pro/Content Packs";

#[derive(Clone)]
pub struct Loop {
    /// File name without extension, as imported.
    pub name: String,
    pub audio: Arc<Audio>,
}

impl Loop {
    pub fn seconds(&self) -> f64 {
        self.audio.seconds()
    }
}

/// Result of checking a loop against the pack tempo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit {
    /// Close enough to `bars` whole bars.
    Bars(u32),
    /// A whole number of bars at the loop's own tempo (`from_bpm`): stretched to the pack's.
    Stretch { bars: u32, from_bpm: f64 },
    /// Not a whole bar length at this tempo; `measured` is in bars.
    OffTempo { measured: f64 },
}

/// The furthest a loop is stretched (faster or slower) to reach the pack tempo.
pub const MAX_STRETCH: f64 = 0.3;

/// How a loop goes into a pack at `bpm`: as it is, stretched to the pack tempo (when
/// `stretch` is on and its own tempo is known well enough), or not at all.
pub fn fit_loop(l: &Loop, bpm: f64, stretch: bool) -> Fit {
    let direct = fit(l.seconds(), bpm);
    if !stretch || matches!(direct, Fit::Bars(_)) {
        return direct;
    }
    // A tempo guessed only from the length could be wrong, so it gets a much smaller range.
    let (tempo, limit) = match l.stated_tempo() {
        Some(tempo) => (tempo, MAX_STRETCH),
        None => (l.tempo(bpm), 0.08),
    };
    match fit(l.seconds(), tempo) {
        Fit::Bars(bars) if (bpm / tempo - 1.0).abs() <= limit => Fit::Stretch { bars, from_bpm: tempo },
        _ => direct,
    }
}

/// The loop's audio at exactly its length in the pack, or `None` when it doesn't fit.
pub fn render(l: &Loop, bpm: f64, stretch: bool) -> Option<(Audio, usize)> {
    match fit_loop(l, bpm, stretch) {
        Fit::Bars(bars) => {
            let frames = bar_frames(bars, bpm);
            Some((l.audio.fit(frames), frames))
        }
        Fit::Stretch { bars, .. } => {
            let frames = bar_frames(bars, bpm);
            Some((audio::stretch(&l.audio, frames), frames))
        }
        Fit::OffTempo { .. } => None,
    }
}

pub fn fit(seconds: f64, bpm: f64) -> Fit {
    let measured = seconds * bpm / 240.0;
    for bars in BAR_CHOICES {
        if ((measured - f64::from(bars)) / f64::from(bars)).abs() <= TOLERANCE {
            return Fit::Bars(bars);
        }
    }
    Fit::OffTempo { measured }
}

/// Tempo written in a file name, such as "Bass_128bpm", "Kick 124 BPM" or "bpm95_Drums".
pub fn name_bpm(name: &str) -> Option<f64> {
    let lower = name.to_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let number = &lower[start..i];
            let after = lower[i..].trim_start_matches([' ', '_', '-']);
            let before = lower[..start].trim_end_matches([' ', '_', '-']);
            if (after.starts_with("bpm") || before.ends_with("bpm"))
                && let Ok(bpm) = number.trim_end_matches('.').parse::<f64>()
                && (40.0..=250.0).contains(&bpm)
            {
                return Some(bpm);
            }
        } else {
            i += 1;
        }
    }
    None
}

impl Loop {
    /// The loop's tempo: from its tags, else its file name, else its length (whole bars
    /// nearest `reference`).
    pub fn tempo(&self, reference: f64) -> f64 {
        self.stated_tempo().unwrap_or_else(|| loop_bpm(self.seconds(), reference))
    }

    /// A loop as imported. A tempo written in its file name is kept with the audio, so
    /// renaming the loop later doesn't change its tempo.
    pub fn new(name: String, mut audio: Audio) -> Loop {
        if audio.tag_bpm.is_none() {
            audio.tag_bpm = name_bpm(&name);
        }
        Loop { name, audio: Arc::new(audio) }
    }

    /// The tempo written in the file's tags or name, if any.
    pub fn stated_tempo(&self) -> Option<f64> {
        self.audio.tag_bpm.or_else(|| name_bpm(&self.name))
    }
}

/// The tempo a loop most likely has: the whole-bar length nearest the pack tempo.
pub fn loop_bpm(seconds: f64, pack_bpm: f64) -> f64 {
    BAR_CHOICES
        .iter()
        .map(|&bars| f64::from(bars) * 240.0 / seconds)
        .min_by(|a, b| (a - pack_bpm).abs().total_cmp(&(b - pack_bpm).abs()))
        .unwrap_or(pack_bpm)
}

pub fn bar_frames(bars: u32, bpm: f64) -> usize {
    (f64::from(bars) * 240.0 / bpm * f64::from(audio::RATE)).round() as usize
}

/// Track label and djay category guessed from a file name.
pub fn classify(name: &str) -> (&'static str, &'static str) {
    const RULES: &[(&[&str], &str, &str)] = &[
        (&["kick", "kik", "bd "], "Kicks", "Drums"),
        (&["clap", "snare", "snr"], "Claps", "Percussion"),
        (&["hat", "hh", "top", "shaker", "ride", "cymbal", "crash"], "Hats", "Drums"),
        (&["perc", "conga", "bongo", "tom", "rim", "cowbell"], "Percs", "Percussion"),
        (&["drum", "beat", "groove"], "Drums", "Drums"),
        (&["bass", "sub", "808"], "Bass", "Bass"),
        (&["arp"], "Arp", "Melody"),
        (&["pad", "string", "atmo"], "Pad", "Melody"),
        (&["lead", "pluck", "stab"], "Lead", "Melody"),
        (&["chord", "keys", "piano", "organ", "rhodes"], "Keys", "Melody"),
        (&["guitar", "gtr"], "Guitar", "Melody"),
        (&["sax", "horn", "brass", "trumpet", "flute"], "Horns", "Melody"),
        (&["synth", "melod", "seq"], "Synth", "Melody"),
        (&["vox", "vocal", "voice", "chant", "acapella", "acappella"], "Vocals", "Vocals"),
        (&["fx", "riser", "rise", "sweep", "impact", "noise", "drop", "uplifter", "downlifter"], "Fx", "FX"),
    ];
    let lower = format!("{} ", name.to_lowercase().replace(['_', '-', '.'], " "));
    for (keys, label, category) in RULES {
        if keys.iter().any(|k| lower.contains(k)) {
            return (label, category);
        }
    }
    ("Loops", "Melody")
}

/// Canonical left-to-right order of track labels, like djay's own packs.
pub fn label_rank(label: &str) -> usize {
    const ORDER: [&str; 17] = [
        "Kicks", "Claps", "Hats", "Percs", "Drums", "Bass", "Arp", "Lead", "Synth", "Keys", "Pad", "Guitar", "Horns", "Loops", "Vocals",
        "Fx", "",
    ];
    ORDER.iter().position(|l| *l == label).unwrap_or(ORDER.len())
}

#[derive(Serialize, Deserialize)]
pub struct Index {
    pub name: String,
    pub summary: String,
    #[serde(serialize_with = "whole_number")]
    pub bpm: f64,
    #[serde(rename = "keySignatureIndex")]
    pub key_signature_index: u32,
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub tracks: Vec<IndexTrack>,
}

/// djay writes the pack tempo as an integer ("bpm": 124).
fn whole_number<S: serde::Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u32(value.round() as u32)
}

#[derive(Serialize, Deserialize)]
pub struct IndexTrack {
    pub category: String,
    pub samples: Vec<IndexSample>,
}

#[derive(Serialize, Deserialize)]
pub struct IndexSample {
    #[serde(rename = "fileName")]
    pub file_name: String,
    pub duration: f64,
}

pub struct Track {
    pub label: String,
    pub category: String,
    pub slots: [Option<Loop>; SLOTS],
}

pub struct Draft {
    pub name: String,
    pub author: String,
    pub bpm: f64,
    /// Stretch loops recorded at another tempo to the pack's.
    pub stretch: bool,
    pub image: Option<PathBuf>,
    pub tracks: Vec<Track>,
}

const DJAY_CACHE: &str =
    "Library/Containers/com.algoriddim.djay-iphone-free/Data/Library/Caches/com.algoriddim.djay-iphone-free/fsCachedData";

pub fn content_packs_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("no home folder")?;
    Ok(PathBuf::from(home).join(CONTENT_PACKS))
}

/// A Looper pack in djay's online catalogue, as djay last cached it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPack {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub bpm: f64,
    /// "free" or "subscription".
    #[serde(default)]
    pub access: String,
    #[serde(rename = "type", default)]
    kind: String,
}

impl CatalogPack {
    pub fn is_free(&self) -> bool {
        self.access == "free"
    }
}

#[derive(Deserialize)]
struct Catalog {
    packs: Vec<serde_json::Value>,
}

/// Looper packs from a djay catalogue JSON (other pack types are skipped).
pub fn parse_catalog(bytes: &[u8]) -> Option<Vec<CatalogPack>> {
    let catalog: Catalog = serde_json::from_slice(bytes).ok()?;
    let packs: Vec<CatalogPack> = catalog
        .packs
        .into_iter()
        .filter_map(|value| serde_json::from_value::<CatalogPack>(value).ok())
        .filter(|pack| pack.kind == "looperPack")
        .collect();
    (!packs.is_empty()).then_some(packs)
}

/// djay keeps its downloaded content catalogue in its URL cache. This reads it (never writes)
/// so the app can show every Looper pack, including the ones not downloaded yet.
pub fn read_catalog() -> Vec<CatalogPack> {
    let Some(home) = std::env::var_os("HOME") else { return Vec::new() };
    let dir = PathBuf::from(home).join(DJAY_CACHE);
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut best: Option<(std::time::SystemTime, Vec<CatalogPack>)> = None;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        // The catalogue is a few tens of KB; skip anything large (cached images, audio).
        if !meta.is_file() || meta.len() > 2_000_000 {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path()) else { continue };
        let Some(packs) = parse_catalog(&bytes) else { continue };
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(time, _)| modified > *time) {
            best = Some((modified, packs));
        }
    }
    best.map(|(_, packs)| packs).unwrap_or_default()
}

pub struct Summary {
    pub included: usize,
    /// Of those, how many were stretched to the pack tempo.
    pub stretched: usize,
    pub skipped: Vec<String>,
    /// How many loops now show your name in djay, or why djay's library was left alone.
    pub renamed: std::result::Result<usize, String>,
}

/// Where the untouched copy of each pack is kept before its loops are replaced.
pub fn backups_dir() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("no home folder")?;
    Ok(PathBuf::from(home).join("Library/Application Support/Looper Pack Maker/originals"))
}

/// Your names for the loops of a pack whose audio this app replaced. djay keeps looking
/// for its own file names, so the files keep them and your names live here.
pub fn custom_names_file(backups: &Path, id: &str) -> PathBuf {
    backups.parent().unwrap_or(backups).join("custom").join(format!("{id}.json"))
}

/// Fills `staging` with `backup` (djay's original pack) carrying your audio: every file keeps
/// djay's name, because djay looks loops up by the names in its own catalogue. Returns your
/// names for the loops, laid out like the pack, for the S8 to show.
fn build_over(draft: &Draft, staging: &Path, backup: &Path, cover: &[u8]) -> Result<(Summary, Index)> {
    let mut original: serde_json::Value =
        serde_json::from_slice(&std::fs::read(backup.join("index.json")).context("the backup has no index.json")?)
            .context("invalid index.json in the backup")?;
    // Copy everything else djay shipped with the pack untouched.
    for entry in std::fs::read_dir(backup)?.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.path().is_file() && name != "index.json" && name != "image.jpg" && !name.ends_with(".flac") {
            std::fs::copy(entry.path(), staging.join(&name))?;
        }
    }
    let mut summary = Summary { included: 0, stretched: 0, skipped: Vec::new(), renamed: Ok(0) };
    let mut names = Vec::new();
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    let tracks = original.get_mut("tracks").and_then(|t| t.as_array_mut()).context("the backup's index.json has no tracks")?;
    for (t, track) in tracks.iter_mut().enumerate() {
        let draft_track = draft.tracks.get(t);
        let label = draft_track.map(|d| d.label.trim().to_string()).filter(|l| !l.is_empty()).unwrap_or_else(|| format!("Track {}", t + 1));
        let category = track.get("category").and_then(|c| c.as_str()).unwrap_or("Melody").to_string();
        let mut samples = Vec::new();
        let Some(list) = track.get_mut("samples").and_then(|s| s.as_array_mut()) else { continue };
        for (slot, sample) in list.iter_mut().enumerate() {
            let file_name = sample.get("fileName").and_then(|f| f.as_str()).context("a loop in the backup has no fileName")?.to_string();
            let entry = draft_track.and_then(|d| d.slots.get(slot)).and_then(|e| e.as_ref());
            let fitted = entry.and_then(|e| match render(e, draft.bpm, draft.stretch) {
                Some((audio, frames)) => Some((e, audio, frames)),
                None => {
                    summary.skipped.push(e.name.clone());
                    None
                }
            });
            let (audio, frames, mine) = match fitted {
                Some((e, audio, frames)) => {
                    summary.included += 1;
                    if matches!(fit_loop(e, draft.bpm, draft.stretch), Fit::Stretch { .. }) {
                        summary.stretched += 1;
                    }
                    (audio, frames, clean_file_name(e.name.trim()))
                }
                // A free slot plays one silent bar; the S8 shows it as "—".
                None => {
                    let frames = bar_frames(1, draft.bpm);
                    (
                        Audio { samples: vec![0.0; frames * 2], ..Default::default() },
                        frames,
                        format!("{} vacio {}", clean_file_name(&label), slot + 1),
                    )
                }
            };
            // Your names must be unique too: they become file names when the pack is exported.
            let mut unique = mine.clone();
            let mut copy = 2;
            while !used.insert(unique.to_lowercase()) {
                unique = format!("{mine} {copy}");
                copy += 1;
            }
            let mine = unique;
            std::fs::write(staging.join(&file_name), audio::encode_flac(&audio)?)?;
            sample["duration"] = serde_json::json!(rounded(frames));
            samples.push(IndexSample { file_name: format!("{mine}.flac"), duration: rounded(frames) });
        }
        names.push(IndexTrack { category, samples });
    }
    // Loops placed beyond djay's grid have nowhere to go.
    for (t, track) in draft.tracks.iter().enumerate() {
        let slots = original["tracks"].get(t).and_then(|tr| tr["samples"].as_array()).map_or(0, |s| s.len());
        summary.skipped.extend(track.slots.iter().skip(slots).flatten().map(|e| e.name.clone()));
    }
    if summary.included == 0 {
        bail!("no on-tempo loops to save");
    }
    std::fs::write(staging.join("index.json"), serde_json::to_vec_pretty(&original)?)?;
    std::fs::write(staging.join("image.jpg"), cover)?;
    let custom = Index {
        name: draft.name.trim().to_string(),
        summary: if draft.author.trim().is_empty() { "Custom".into() } else { draft.author.trim().into() },
        bpm: draft.bpm.round(),
        key_signature_index: 0,
        id: original["id"].as_str().unwrap_or_default().to_string(),
        kind: "looperPack".into(),
        tracks: names,
    };
    Ok((summary, custom))
}

/// djay only loads Looper packs it knows, so custom loops go inside one of the user's
/// downloaded packs. The original is copied to `backups` first (once) so it can be restored.
/// With `library` (djay's database; djay must be closed) the loops are renamed there too, so
/// djay shows your names; without it, or if that fails, they keep the names djay has now.
pub fn install_over(draft: &Draft, target: &Installed, backups: &Path, library: Option<&Path>) -> Result<Summary> {
    if draft.name.trim().is_empty() {
        bail!("give the pack a name");
    }
    if target.own {
        bail!("choose one of djay's packs as the target");
    }
    if (draft.bpm - target.bpm).abs() > 0.01 {
        bail!("the BPM must match the target pack ({})", target.bpm);
    }
    let backup = backups.join(&target.id);
    if !backup.exists() {
        std::fs::create_dir_all(backups)?;
        let tmp = backups.join(format!(".{}.tmp", target.id));
        let _ = std::fs::remove_dir_all(&tmp);
        copy_dir(&target.dir, &tmp).context("could not back up the original pack")?;
        std::fs::rename(&tmp, &backup)?;
    }
    let cover = match &draft.image {
        Some(path) => cover(Some(path))?,
        None => std::fs::read(backup.join("image.jpg")).or_else(|_| cover(None))?,
    };
    let parent = target.dir.parent().context("invalid packs folder")?;
    let staging = parent.join(format!(".{}.tmp", target.id));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).with_context(|| format!("could not write to {}", parent.display()))?;
    let (mut summary, custom) = match build_over(draft, &staging, &backup, &cover) {
        Ok(built) => built,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    // The staged files carry djay's original names. Give them the names djay will look for:
    // yours if djay's library could be renamed, otherwise whatever it has now.
    let result = (|| -> Result<()> {
        let original = file_names(&backup.join("index.json"))?;
        let current = file_names(&target.dir.join("index.json")).unwrap_or_else(|_| original.clone());
        let wanted = names_for_djay(&original, &custom);
        let mut chosen = current.clone();
        summary.renamed = match library {
            None => Err("djay was open".into()),
            Some(db) => {
                let pairs = pairs(&current, &wanted);
                match crate::djaydb::rename_loops(db, &target.id, &pairs, &library_backup_dir(backups)) {
                    Ok(_) => {
                        chosen = wanted.clone();
                        Ok(pairs_count(&original, &wanted))
                    }
                    Err(e) => Err(format!("{e:#}")),
                }
            }
        };
        // An index laid out differently from djay's can't be matched slot by slot.
        if chosen.len() != original.len() || chosen.iter().zip(&original).any(|(a, b)| a.len() != b.len()) {
            chosen = original.clone();
        }
        set_file_names(&staging, &original, &chosen)
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    // Your names go in first, so the bridge finds them when it sees the pack change.
    let names = custom_names_file(backups, &target.id);
    if let Some(dir) = names.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&names, serde_json::to_vec_pretty(&custom)?)?;
    swap(&staging, &target.dir)?;
    Ok(summary)
}

/// Puts the backed-up original pack back, with djay's own names in its library.
pub fn restore(target: &Installed, backups: &Path, library: Option<&Path>) -> Result<()> {
    let backup = backups.join(&target.id);
    if !backup.exists() {
        bail!("there is no backup of this pack");
    }
    let original = file_names(&backup.join("index.json"))?;
    if let Ok(current) = file_names(&target.dir.join("index.json")) {
        let pairs = pairs(&current, &original);
        if !pairs.is_empty() {
            let db = library.context("close djay first: its library still has your loop names")?;
            crate::djaydb::rename_loops(db, &target.id, &pairs, &library_backup_dir(backups))?;
        }
    }
    let parent = target.dir.parent().context("invalid packs folder")?;
    let staging = parent.join(format!(".{}.tmp", target.id));
    let _ = std::fs::remove_dir_all(&staging);
    copy_dir(&backup, &staging)?;
    swap(&staging, &target.dir)?;
    std::fs::remove_dir_all(&backup)?;
    let _ = std::fs::remove_file(custom_names_file(backups, &target.id));
    Ok(())
}

/// A new folder for a copy of djay's library, next to the pack backups.
fn library_backup_dir(backups: &Path) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    backups.parent().unwrap_or(backups).join("djay-library-backups").join(stamp.to_string())
}

/// A pack's loop file names, by track.
fn file_names(index: &Path) -> Result<Vec<Vec<String>>> {
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(index)?)?;
    Ok(value["tracks"]
        .as_array()
        .context("index.json has no tracks")?
        .iter()
        .map(|t| {
            t["samples"]
                .as_array()
                .map(|s| s.iter().map(|x| x["fileName"].as_str().unwrap_or_default().to_string()).collect())
                .unwrap_or_default()
        })
        .collect())
}

/// The names djay should show: yours, ending in djay's loop number ("Kick 1"); a dash for
/// free slots (made unique with invisible characters, since every file needs its own name).
/// A name that would repeat keeps djay's.
fn names_for_djay(original: &[Vec<String>], custom: &Index) -> Vec<Vec<String>> {
    let mut free = 0;
    let mut out: Vec<Vec<String>> = original
        .iter()
        .enumerate()
        .map(|(t, names)| {
            names
                .iter()
                .enumerate()
                .map(|(s, djay)| {
                    let Some(mine) = custom.tracks.get(t).and_then(|tr| tr.samples.get(s)).map(|m| m.file_name.as_str()) else {
                        return djay.clone();
                    };
                    if mine.contains(" vacio ") {
                        free += 1;
                        return format!("{EMPTY_NAME}{}.flac", "\u{200B}".repeat(free - 1));
                    }
                    let stem = mine.trim_end_matches(".flac");
                    let number = djay.trim_end_matches(".flac").rsplit_once(' ').map(|(_, n)| n).filter(|n| n.chars().all(|c| c.is_ascii_digit()));
                    match number {
                        Some(n) if !stem.ends_with(&format!(" {n}")) => format!("{stem} {n}.flac"),
                        _ => format!("{stem}.flac"),
                    }
                })
                .collect()
        })
        .collect();
    // A repeated name falls back to djay's.
    let mut seen = std::collections::HashSet::new();
    for (t, names) in out.iter_mut().enumerate() {
        for (s, name) in names.iter_mut().enumerate() {
            if !seen.insert(name.to_lowercase()) {
                *name = original[t][s].clone();
            }
        }
    }
    out
}

fn pairs(from: &[Vec<String>], to: &[Vec<String>]) -> Vec<(String, String)> {
    from.iter()
        .zip(to)
        .flat_map(|(a, b)| a.iter().zip(b))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect()
}

fn pairs_count(original: &[Vec<String>], wanted: &[Vec<String>]) -> usize {
    pairs(original, wanted).len()
}

/// Renames the staged files from djay's original names to `names`, and the index to match.
fn set_file_names(staging: &Path, original: &[Vec<String>], names: &[Vec<String>]) -> Result<()> {
    let path = staging.join("index.json");
    let mut index: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    // Two steps, through temporary names, so swapping names between loops can't clobber one.
    let mut moves = Vec::new();
    for (t, (from, to)) in original.iter().zip(names).enumerate() {
        for (s, (a, b)) in from.iter().zip(to).enumerate() {
            index["tracks"][t]["samples"][s]["fileName"] = serde_json::json!(b);
            if a != b {
                let tmp = format!(".rename-{t}-{s}.flac");
                std::fs::rename(staging.join(a), staging.join(&tmp))?;
                moves.push((tmp, b.clone()));
            }
        }
    }
    for (tmp, b) in moves {
        std::fs::rename(staging.join(tmp), staging.join(b))?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&index)?)?;
    Ok(())
}

/// Replaces `dir` with `staging` so djay never sees a half-written pack.
fn swap(staging: &Path, dir: &Path) -> Result<()> {
    let old = dir.with_file_name(format!(".{}.old", dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(dir, &old).with_context(|| format!("could not replace {}", dir.display()))?;
    if let Err(e) = std::fs::rename(staging, dir) {
        let _ = std::fs::rename(&old, dir);
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        if entry.path().is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn rounded(frames: usize) -> f64 {
    (frames as f64 / f64::from(audio::RATE) * 1000.0).round() / 1000.0
}

fn clean_file_name(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '/' | ':' | '\\')).collect()
}

fn cover(path: Option<&Path>) -> Result<Vec<u8>> {
    let image = match path {
        Some(path) => image::open(path)
            .with_context(|| format!("could not open the image {}", path.display()))?
            .resize_to_fill(512, 512, image::imageops::FilterType::Lanczos3)
            .to_rgb8(),
        None => image::RgbImage::from_fn(512, 512, |x, y| {
            let t = (x + y) as f32 / 1022.0;
            image::Rgb([(40.0 + 120.0 * t) as u8, 20, (120.0 - 60.0 * t) as u8])
        }),
    };
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(&image)?;
    Ok(bytes)
}

#[derive(Clone)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub bpm: f64,
    pub dir: PathBuf,
    /// Made as a separate folder by an earlier version of this app (djay ignores these).
    pub own: bool,
    /// One of djay's packs whose loops this app replaced; the original is backed up.
    pub modified: bool,
}

/// Loop names and files of an installed pack, by track, for listening to it.
pub fn pack_loops(dir: &Path) -> Result<Vec<(String, Vec<(String, PathBuf)>)>> {
    let index: Index =
        serde_json::from_slice(&std::fs::read(dir.join("index.json")).context("index.json is missing")?).context("invalid index.json")?;
    // For a pack with your loops, show your names next to the files djay plays.
    let id = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let custom: Option<Index> = backups_dir()
        .ok()
        .and_then(|b| std::fs::read(custom_names_file(&b, &id)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    Ok(index
        .tracks
        .into_iter()
        .enumerate()
        .map(|(t, track)| {
            let loops = track
                .samples
                .into_iter()
                .enumerate()
                .map(|(i, s)| {
                    let djay = s.file_name.trim_end_matches(".flac").to_string();
                    let mine = custom
                        .as_ref()
                        .and_then(|c| c.tracks.get(t)?.samples.get(i))
                        .map(|m| m.file_name.trim_end_matches(".flac").to_string());
                    let name = match mine {
                        Some(m) if m.contains(" vacio ") => format!("{djay}: —"),
                        Some(m) => format!("{djay}: {m}"),
                        None => djay,
                    };
                    (name, dir.join(&s.file_name))
                })
                .collect();
            (track.category, loops)
        })
        .collect())
}

pub fn list_installed() -> Result<Vec<Installed>> {
    let dir = content_packs_dir()?;
    let backups = backups_dir()?;
    let mut packs = Vec::new();
    for entry in std::fs::read_dir(&dir).with_context(|| format!("could not read {}", dir.display()))?.flatten() {
        let id = entry.file_name().to_string_lossy().to_string();
        if !id.starts_with("looper-pack-") {
            continue;
        }
        let Ok(bytes) = std::fs::read(entry.path().join("index.json")) else { continue };
        let Ok(index) = serde_json::from_slice::<Index>(&bytes) else { continue };
        packs.push(Installed {
            name: index.name,
            bpm: index.bpm,
            own: entry.path().join(MARKER).exists(),
            modified: backups.join(&id).exists(),
            dir: entry.path(),
            id,
        });
    }
    packs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(packs)
}

/// Moves a separate-folder pack (which djay ignores) to the Trash.
pub fn delete(pack: &Installed) -> Result<()> {
    if !pack.own {
        bail!("only packs made with this app can be deleted");
    }
    trash::delete(&pack.dir).map_err(|e| anyhow::anyhow!("could not move to the Trash: {e}"))
}

/// Saves a pack folder as a `.zip` (the folder at the root of the archive).
pub fn export_zip(dir: &Path, target: &Path, backups: &Path) -> Result<()> {
    let id = dir.file_name().context("folder without a name")?.to_string_lossy().to_string();
    let file = std::fs::File::create(target)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // A djay pack with your loops: export it under your names, so opening the zip gives
    // back your loops rather than djay's file names.
    let custom: Option<Index> = std::fs::read(custom_names_file(backups, &id)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    if let Some(custom) = custom {
        let installed: Index = serde_json::from_slice(&std::fs::read(dir.join("index.json"))?)?;
        for (t, track) in custom.tracks.iter().enumerate() {
            for (i, mine) in track.samples.iter().enumerate() {
                let Some(djay) = installed.tracks.get(t).and_then(|tr| tr.samples.get(i)) else { continue };
                zip.start_file(format!("{id}/{}", mine.file_name), options)?;
                zip.write_all(&std::fs::read(dir.join(&djay.file_name))?)?;
            }
        }
        zip.start_file(format!("{id}/index.json"), options)?;
        zip.write_all(&serde_json::to_vec_pretty(&custom)?)?;
        if let Ok(image) = std::fs::read(dir.join("image.jpg")) {
            zip.start_file(format!("{id}/image.jpg"), options)?;
            zip.write_all(&image)?;
        }
        zip.finish()?;
        return Ok(());
    }
    let mut names: Vec<_> = std::fs::read_dir(dir)?.flatten().collect();
    names.sort_by_key(|e| e.file_name());
    for entry in names {
        if !entry.path().is_file() || entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        zip.start_file(format!("{id}/{name}"), options)?;
        zip.write_all(&std::fs::read(entry.path())?)?;
    }
    zip.finish()?;
    Ok(())
}

pub struct Opened {
    pub name: String,
    pub author: String,
    pub bpm: f64,
    pub tracks: Vec<(String, String, Vec<(usize, Loop)>)>,
}

/// Reads an exported pack `.zip` back into the editor (silent filler loops are skipped).
pub fn open_zip(source: &Path) -> Result<Opened> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(source)?)?;
    let mut files = std::collections::HashMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())) else {
            continue;
        };
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        files.insert(name, bytes);
    }
    let index: Index =
        serde_json::from_slice(files.get("index.json").context("the .zip has no index.json")?).context("invalid index.json")?;
    let tmp = std::env::temp_dir().join("looper-pack-maker-open");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let mut tracks = Vec::new();
    for track in &index.tracks {
        let mut label = String::new();
        let mut loops = Vec::new();
        for (slot, sample) in track.samples.iter().enumerate() {
            if sample.file_name.contains(" vacio ") {
                continue;
            }
            let Some(bytes) = files.get(&sample.file_name) else { continue };
            let path = tmp.join(&sample.file_name);
            std::fs::write(&path, bytes)?;
            let name = sample.file_name.trim_end_matches(".flac").to_string();
            if label.is_empty() {
                label = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ').to_string();
            }
            loops.push((slot.min(SLOTS - 1), Loop::new(name, audio::decode(&path)?)));
        }
        tracks.push((label, track.category.clone(), loops));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(Opened { name: index.name, author: index.summary, bpm: index.bpm, tracks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_matches_djay_lengths() {
        // Electro Swing, 124 BPM: 1.936 s = 1 bar, 3.871 s = 2 bars, 7.742 s = 4 bars.
        assert_eq!(fit(1.936, 124.0), Fit::Bars(1));
        assert_eq!(fit(3.871, 124.0), Fit::Bars(2));
        assert_eq!(fit(7.742, 124.0), Fit::Bars(4));
        assert!(matches!(fit(7.742, 128.0), Fit::OffTempo { .. }));
        assert_eq!(bar_frames(4, 124.0), 341_419);
        // 4 bars at 118 BPM is 8.136 s; in a 124 BPM pack it shows as ~118 BPM.
        assert!((loop_bpm(8.136, 124.0) - 118.0).abs() < 0.1);
    }

    #[test]
    fn reads_only_looper_packs_from_the_catalog() {
        let json = br#"{"packs":[
            {"access":"free","name":"Deep House","summary":"Loopmasters","bpm":124,"id":"looper-pack-deeper-house-124","type":"looperPack"},
            {"access":"subscription","name":"Trance","bpm":135,"id":"looper-pack-a-w-trance-launch-bounces-135","type":"looperPack"},
            {"access":"free","name":"Essentials","id":"sampler-pack-essentials","type":"samplerPack"},
            {"name":"Lights","id":"visualizer-pack-lights","type":"visualizerPack"}]}"#;
        let packs = parse_catalog(json).unwrap();
        assert_eq!(packs.len(), 2);
        assert!(packs[0].is_free());
        assert_eq!(packs[1].bpm, 135.0);
        assert!(parse_catalog(b"{\"other\":1}").is_none());
    }

    #[test]
    fn renaming_keeps_the_tempo_from_the_file_name() {
        let audio = Audio { samples: vec![0.0; 44_100 * 2], ..Default::default() };
        let mut l = Loop::new("Conga 135 BPM".into(), audio);
        l.name = "Conga".into();
        assert_eq!(l.stated_tempo(), Some(135.0));
    }

    #[test]
    fn tempo_from_file_names() {
        assert_eq!(name_bpm("Bass_128bpm_Am"), Some(128.0));
        assert_eq!(name_bpm("Kick 124 BPM"), Some(124.0));
        assert_eq!(name_bpm("bpm95_Drums"), Some(95.0));
        assert_eq!(name_bpm("Pad 2 Am"), None);
        assert_eq!(name_bpm("Loop 300bpm"), None);
        let l = |name: &str, seconds: f64| Loop {
            name: name.into(),
            audio: Arc::new(Audio { samples: vec![0.0; (seconds * 44_100.0) as usize * 2], ..Default::default() }),
        };
        // 3.75 s = 2 bars at 128.
        let loops = [l("a", 3.75), l("b 128bpm", 1.0), l("c", 7.5)];
        assert_eq!(loops[1].tempo(124.0), 128.0);
        // A 128 BPM loop goes into a 124 BPM pack only when stretching is on.
        assert!(matches!(fit_loop(&loops[0], 124.0, false), Fit::OffTempo { .. }));
        assert!(matches!(fit_loop(&loops[0], 124.0, true), Fit::Stretch { bars: 2, .. }));
        let (_, frames) = render(&loops[0], 124.0, true).unwrap();
        assert_eq!(frames, bar_frames(2, 124.0));
    }

    #[test]
    fn classify_names() {
        assert_eq!(classify("Kicks 1").0, "Kicks");
        assert_eq!(classify("120_Snare_Loop").0, "Claps");
        assert_eq!(classify("OpenHat 3").0, "Hats");
        assert_eq!(classify("Deep Sub Bass").0, "Bass");
        assert_eq!(classify("Vox Chop").0, "Vocals");
        assert_eq!(classify("Riser").0, "Fx");
        assert_eq!(classify("Something").0, "Loops");
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;

    fn tone(seconds: f64) -> Vec<f32> {
        (0..(seconds * f64::from(audio::RATE)) as usize)
            .flat_map(|i| {
                let v = (i as f32 * 440.0 * std::f32::consts::TAU / audio::RATE as f32).sin() * 0.5;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn installs_over_a_pack_and_restores_it() {
        let root = std::env::temp_dir().join("lpm-test");
        let _ = std::fs::remove_dir_all(&root);
        let packs = root.join("Content Packs");
        let pack_dir = packs.join("looper-pack-electro-swing-124");
        std::fs::create_dir_all(&pack_dir).unwrap();
        // djay's pack: 8 tracks × 6 loops, with its own file names and an extra key we must keep.
        let tracks_json: Vec<String> = (0..TRACKS)
            .map(|t| {
                let samples: Vec<String> = (0..SLOTS)
                    .map(|s| {
                        let name = if t == 0 { format!("Kicks {}", s + 1) } else { format!("T{t} {}", s + 1) };
                        format!(r#"{{"fileName":"{name}.flac","duration":3.871}}"#)
                    })
                    .collect();
                format!(r#"{{"category":"Drums","samples":[{}]}}"#, samples.join(","))
            })
            .collect();
        let original = format!(
            r#"{{"name":"Electro Swing","summary":"Loopmasters","bpm":124,"keySignatureIndex":3,"id":"looper-pack-electro-swing-124","type":"looperPack","extra":"keep","tracks":[{}]}}"#,
            tracks_json.join(",")
        );
        std::fs::write(pack_dir.join("index.json"), original).unwrap();
        std::fs::write(pack_dir.join("image.jpg"), b"original image").unwrap();
        for t in 0..TRACKS {
            for s in 0..SLOTS {
                let name = if t == 0 { format!("Kicks {}", s + 1) } else { format!("T{t} {}", s + 1) };
                std::fs::write(pack_dir.join(format!("{name}.flac")), b"original kick").unwrap();
            }
        }
        let target = Installed {
            id: "looper-pack-electro-swing-124".into(),
            name: "Electro Swing".into(),
            bpm: 124.0,
            dir: pack_dir.clone(),
            own: false,
            modified: false,
        };
        let backups = root.join("originals");

        let mut tracks: Vec<Track> =
            (0..TRACKS).map(|_| Track { label: "Kicks".into(), category: "Drums".into(), slots: Default::default() }).collect();
        tracks[0].slots[0] = Some(Loop { name: "a".into(), audio: Arc::new(Audio { samples: tone(1.936), ..Default::default() }) });
        tracks[1].slots[2] = Some(Loop { name: "b".into(), audio: Arc::new(Audio { samples: tone(3.0), ..Default::default() }) });
        let draft = Draft { name: "Mi Pack".into(), author: "".into(), bpm: 124.0, stretch: false, image: None, tracks };

        let summary = install_over(&draft, &target, &backups, None).unwrap();
        assert_eq!(summary.included, 1);
        assert_eq!(summary.skipped, vec!["b".to_string()]);
        let index: Index = serde_json::from_slice(&std::fs::read(pack_dir.join("index.json")).unwrap()).unwrap();
        assert_eq!(index.id, "looper-pack-electro-swing-124");
        assert_eq!(index.tracks.len(), 8);
        assert!(index.tracks.iter().all(|t| t.samples.len() == SLOTS));
        // Files keep djay's names (djay looks them up by those), with your audio and length.
        assert_eq!(index.tracks[0].samples[0].file_name, "Kicks 1.flac");
        assert_eq!(index.tracks[0].samples[0].duration, 1.935);
        assert_eq!(audio::decode(&pack_dir.join("Kicks 1.flac")).unwrap().frames(), bar_frames(1, 124.0));
        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(pack_dir.join("index.json")).unwrap()).unwrap();
        assert_eq!(raw["extra"], "keep");
        assert_eq!(raw["name"], "Electro Swing");
        // Your names are kept apart for the S8 and the Listen window.
        let custom: Index = serde_json::from_slice(&std::fs::read(custom_names_file(&backups, &target.id)).unwrap()).unwrap();
        assert_eq!(custom.name, "Mi Pack");
        assert_eq!(custom.tracks[0].samples[0].file_name, "a.flac");
        assert!(custom.tracks[0].samples[1].file_name.contains(" vacio "));
        assert_eq!(std::fs::read(pack_dir.join("image.jpg")).unwrap(), b"original image");
        assert_eq!(std::fs::read(backups.join(&target.id).join("Kicks 1.flac")).unwrap(), b"original kick");

        // A second install keeps the first backup (the true original).
        install_over(&draft, &target, &backups, None).unwrap();
        assert_eq!(std::fs::read(backups.join(&target.id).join("Kicks 1.flac")).unwrap(), b"original kick");

        // Export, then open the zip back into the editor.
        let zip_path = root.join("p.zip");
        export_zip(&pack_dir, &zip_path, &backups).unwrap();
        let opened = open_zip(&zip_path).unwrap();
        assert_eq!(opened.name, "Mi Pack");
        assert_eq!(opened.tracks[0].2[0].1.name, "a");
        assert_eq!(opened.tracks[0].2.len(), 1);

        restore(&target, &backups, None).unwrap();
        assert_eq!(std::fs::read(pack_dir.join("Kicks 1.flac")).unwrap(), b"original kick");
        assert!(!backups.join(&target.id).exists());
        assert!(!custom_names_file(&backups, &target.id).exists());
        assert!(!packs.join(".looper-pack-electro-swing-124.old").exists());
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;
    use rusqlite::{Connection, params};

    #[test]
    fn install_renames_loops_in_djay_and_restore_puts_them_back() {
        let root = std::env::temp_dir().join("lpm-lib-test");
        let _ = std::fs::remove_dir_all(&root);
        let id = "looper-pack-test-120";
        let pack_dir = root.join("Content Packs").join(id);
        std::fs::create_dir_all(&pack_dir).unwrap();
        let name = |t: usize, s: usize| format!("T{t} {}.flac", s + 1);
        let tracks: Vec<String> = (0..TRACKS)
            .map(|t| {
                let samples: Vec<String> = (0..SLOTS).map(|s| format!(r#"{{"fileName":"{}","duration":2.0}}"#, name(t, s))).collect();
                format!(r#"{{"category":"Drums","samples":[{}]}}"#, samples.join(","))
            })
            .collect();
        std::fs::write(
            pack_dir.join("index.json"),
            format!(r#"{{"name":"Test","summary":"x","bpm":120,"keySignatureIndex":0,"id":"{id}","type":"looperPack","tracks":[{}]}}"#, tracks.join(",")),
        )
        .unwrap();
        let db = root.join("MediaLibrary.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("create table database2 (rowid integer primary key, collection text, key text, data blob, metadata blob)").unwrap();
        for t in 0..TRACKS {
            for s in 0..SLOTS {
                std::fs::write(pack_dir.join(name(t, s)), b"orig").unwrap();
                conn.execute(
                    "insert into database2 (collection, key, data) values ('contentPackMediaItems', ?1, ?2)",
                    params![format!("{t}-{s}"), crate::djaydb::test_record(&name(t, s), id)],
                )
                .unwrap();
            }
        }
        drop(conn);
        let target = Installed { id: id.into(), name: "Test".into(), bpm: 120.0, dir: pack_dir.clone(), own: false, modified: false };
        let backups = root.join("originals");
        let mut tracks: Vec<Track> =
            (0..TRACKS).map(|_| Track { label: "Drums".into(), category: "Drums".into(), slots: Default::default() }).collect();
        let bar = vec![0.1f32; bar_frames(1, 120.0) * 2];
        tracks[0].slots[0] = Some(Loop { name: "Güira".into(), audio: Arc::new(Audio { samples: bar.clone(), ..Default::default() }) });
        let draft = Draft { name: "Mío".into(), author: "".into(), bpm: 120.0, stretch: false, image: None, tracks };

        let summary = install_over(&draft, &target, &backups, Some(&db)).unwrap();
        // Your loop and the 47 free pads ("—", made unique with invisible characters).
        assert_eq!(summary.renamed, Ok(48));
        assert!(pack_dir.join("Güira 1.flac").exists());
        assert!(!pack_dir.join("T0 1.flac").exists());
        assert_eq!(file_names(&pack_dir.join("index.json")).unwrap()[0][0], "Güira 1.flac");
        let rows: Vec<Vec<u8>> = Connection::open(&db)
            .unwrap()
            .prepare("select data from database2 order by rowid")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows[0], crate::djaydb::test_record("Güira 1.flac", id));
        assert_eq!(rows[1], crate::djaydb::test_record("—.flac", id));
        assert_eq!(rows[2], crate::djaydb::test_record("—\u{200B}.flac", id));
        assert!(pack_dir.join("—\u{200B}.flac").exists());

        // Installing again keeps the names; restoring needs djay closed and puts djay's back.
        assert_eq!(install_over(&draft, &target, &backups, Some(&db)).unwrap().renamed, Ok(48));
        assert!(restore(&target, &backups, None).is_err());
        restore(&target, &backups, Some(&db)).unwrap();
        assert!(pack_dir.join("T0 1.flac").exists());
        let first: Vec<u8> = Connection::open(&db).unwrap().query_row("select data from database2 where rowid = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(first, crate::djaydb::test_record(&name(0, 0), id));
    }
}
