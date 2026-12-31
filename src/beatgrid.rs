//! Beat grids for decks C/D, read from djay's own analysis files.
//!
//! The PERFORMER feed that drives decks C/D carries no beat grid, but djay stores each track's
//! analysis as a binary plist in its group container (`Metadata/xx/<hash>.djayMetadata`). Its
//! `deepBeatTrackerInfo.compressedBeats` is a zlib-compressed list of big-endian f32 beat times
//! in seconds, and `firstDownBeatIndex` marks the first bar line.

use flate2::read::ZlibDecoder;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

const METADATA: &str = "Library/Group Containers/VJXTL73S8G.com.algoriddim.userdata/Library/Application Support/Algoriddim/Metadata";
/// A missed track triggers a rescan at most this often, so newly analysed tracks are found.
const RESCAN_INTERVAL: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub struct Grid {
    pub title: String,
    /// Beat times in seconds.
    pub beats: Vec<f32>,
    pub first_downbeat: usize,
    pub beats_per_bar: usize,
    /// The whole-track waveform from djay's analysis (`waveInfoCompact`): per column, the peak
    /// and the average level, 0–255. Empty when the file has none.
    pub overview: Vec<(u8, u8)>,
    /// The same levels at full resolution, and how many there are per second.
    pub levels: Vec<(u8, u8)>,
    pub levels_rate: f64,
}

impl Grid {
    pub fn is_bar(&self, index: usize) -> bool {
        index >= self.first_downbeat
            && (index - self.first_downbeat) % self.beats_per_bar.max(1) == 0
            || index < self.first_downbeat
                && (self.first_downbeat - index) % self.beats_per_bar.max(1) == 0
    }
}

pub struct Request {
    pub deck: usize,
    pub title: String,
    pub artist: Option<String>,
}

/// Starts the lookup thread. Send a request when a C/D deck's track changes; the grid comes back
/// on the receiver with the deck index.
pub fn spawn() -> (Sender<Request>, Receiver<(usize, Arc<Grid>)>) {
    let (request_tx, request_rx) = channel::<Request>();
    let (grid_tx, grid_rx) = channel();
    std::thread::spawn(move || {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let root = home.join(METADATA);
        let mut index: Option<Index> = None;
        let mut scanned_at: Option<Instant> = None;
        while let Ok(request) = request_rx.recv() {
            let mut path = None;
            for attempt in 0..2 {
                if index.is_none()
                    || (attempt == 1 && scanned_at.is_none_or(|at| at.elapsed() > RESCAN_INTERVAL))
                {
                    index = Some(Index::scan(&root));
                    scanned_at = Some(Instant::now());
                } else if attempt == 1 {
                    break;
                }
                path = index
                    .as_ref()
                    .and_then(|index| index.find(&request.title, request.artist.as_deref()));
                if path.is_some() {
                    break;
                }
            }
            match path.and_then(|path| load(&path, &request.title)) {
                Some(grid) => {
                    eprintln!("djay analysis for deck {}: {} ({} beats, overview: {})", request.deck + 1, request.title, grid.beats.len(), if grid.overview.is_empty() { "none" } else { "yes" });
                    if grid_tx.send((request.deck, Arc::new(grid))).is_err() {
                        return;
                    }
                }
                None => eprintln!(
                    "No djay beat grid found for deck {}: {}",
                    request.deck + 1,
                    request.title
                ),
            }
        }
    });
    (request_tx, grid_rx)
}

fn normalize(value: &str) -> String {
    value.trim().to_lowercase()
}

struct Index {
    by_title_artist: HashMap<(String, String), PathBuf>,
    by_title: HashMap<String, PathBuf>,
}

impl Index {
    fn scan(root: &Path) -> Self {
        let mut index = Index {
            by_title_artist: HashMap::new(),
            by_title: HashMap::new(),
        };
        let Ok(dirs) = std::fs::read_dir(root) else {
            eprintln!(
                "Cannot read djay analysis folder {} (allow Terminal access if macOS asks)",
                root.display()
            );
            return index;
        };
        for dir in dirs.flatten() {
            let Ok(files) = std::fs::read_dir(dir.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().is_none_or(|ext| ext != "djayMetadata") {
                    continue;
                }
                let Ok(value) = plist::Value::from_file(&path) else {
                    continue;
                };
                let Some(info) = value
                    .as_dictionary()
                    .and_then(|d| d.get("info"))
                    .and_then(|v| v.as_dictionary())
                else {
                    continue;
                };
                let Some(name) = info.get("Name").and_then(|v| v.as_string()) else {
                    continue;
                };
                let artist = info.get("Artist").and_then(|v| v.as_string()).unwrap_or("");
                index
                    .by_title_artist
                    .insert((normalize(name), normalize(artist)), path.clone());
                index.by_title.entry(normalize(name)).or_insert(path);
            }
        }
        tracing::debug!(target: "s8_beatgrid", tracks = index.by_title.len(), "Indexed djay analysis files");
        index
    }

    fn find(&self, title: &str, artist: Option<&str>) -> Option<PathBuf> {
        artist
            .and_then(|artist| {
                self.by_title_artist
                    .get(&(normalize(title), normalize(artist)))
            })
            .or_else(|| self.by_title.get(&normalize(title)))
            .cloned()
    }
}

fn load(path: &Path, title: &str) -> Option<Grid> {
    let value = plist::Value::from_file(path).ok()?;
    let tracker = value
        .as_dictionary()?
        .get("deepBeatTrackerInfo")?
        .as_dictionary()?;
    let compressed = tracker.get("compressedBeats")?.as_data()?;
    let mut bytes = Vec::new();
    ZlibDecoder::new(compressed).read_to_end(&mut bytes).ok()?;
    let beats: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|chunk| f32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .filter(|time| time.is_finite())
        .collect();
    if beats.is_empty() {
        return None;
    }
    let integer = |key: &str| tracker.get(key).and_then(|v| v.as_signed_integer());
    let mut levels = Vec::new();
    let mut levels_rate = 0.0;
    let overview = value
        .as_dictionary()
        .and_then(|d| d.get("waveInfoCompact"))
        .and_then(|v| v.as_dictionary())
        .map(|wave| {
            let samples = |key: &str| {
                let mut bytes = Vec::new();
                wave.get(&format!("compressed{key}"))
                    .and_then(|v| v.as_data())
                    .and_then(|data| ZlibDecoder::new(data).read_to_end(&mut bytes).ok())
                    .map(|_| bytes)
                    // djay stores them plain when compressing would not save space.
                    .or_else(|| Some(wave.get(&format!("l{}", &key[1..]))?.as_data()?.to_vec()))
                    .unwrap_or_default()
            };
            let peaks = samples("LowRateWaveSamplesMax");
            let averages = samples("LowRateWaveSamples");
            if let Some(rate) = wave
                .get("lowRateWaveFinalSampleRate")
                .and_then(|v| v.as_real())
                .filter(|rate| rate.is_finite() && *rate > 0.0)
                && peaks.len() == averages.len()
            {
                levels_rate = rate;
                levels = peaks.iter().copied().zip(averages.iter().copied()).collect();
            }
            overview_columns(&peaks, &averages)
        })
        .unwrap_or_default();
    Some(Grid {
        title: title.to_string(),
        beats,
        first_downbeat: integer("firstDownBeatIndex").unwrap_or(0).max(0) as usize,
        beats_per_bar: integer("timeSignatureIndex")
            .filter(|n| (2..=8).contains(n))
            .unwrap_or(4) as usize,
        overview,
        levels,
        levels_rate,
    })
}

/// Columns across the S8 screen: the loudest peak and average in each column's samples.
pub const OVERVIEW_COLUMNS: usize = 480;

fn overview_columns(peaks: &[u8], averages: &[u8]) -> Vec<(u8, u8)> {
    if peaks.is_empty() || peaks.len() != averages.len() {
        return Vec::new();
    }
    (0..OVERVIEW_COLUMNS)
        .map(|x| {
            let from = x * peaks.len() / OVERVIEW_COLUMNS;
            let to = ((x + 1) * peaks.len() / OVERVIEW_COLUMNS).max(from + 1).min(peaks.len());
            let peak = peaks[from..to].iter().copied().max().unwrap_or(0);
            let average = averages[from..to].iter().copied().max().unwrap_or(0);
            (peak, average)
        })
        .collect()
}

#[cfg(test)]
mod overview_tests {
    use super::*;

    #[test]
    fn columns_keep_the_loudest_samples() {
        let peaks: Vec<u8> = (0..4096).map(|i| (i % 256) as u8).collect();
        let averages = vec![10u8; 4096];
        let columns = overview_columns(&peaks, &averages);
        assert_eq!(columns.len(), OVERVIEW_COLUMNS);
        assert!(columns.iter().all(|&(peak, average)| peak >= 7 && average == 10));
        assert!(overview_columns(&[], &[]).is_empty());
    }
}
