//! SYSTEM ONE SysEx framing, fragment assembly, and the protobuf fields used by djay.
//! Protocol reference: https://github.com/kyleawayan/djay-pro-bridge/tree/poc/system-one-telemetry
use std::{collections::BTreeMap, sync::Arc, time::Instant};

const PREFIX: [u8; 6] = [0xF0, 0x70, 0, 0, 1, 0];
const MAX_FRAME: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub struct SysExFramer {
    partial: Vec<u8>,
}

impl SysExFramer {
    pub fn consume(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        for &byte in bytes {
            if byte >= 0xF8 {
                continue;
            }
            if byte == 0xF0 {
                self.partial.clear();
                self.partial.push(byte);
                continue;
            }
            if self.partial.is_empty() {
                continue;
            }
            if byte >= 0x80 && byte != 0xF7 {
                self.partial.clear();
                continue;
            }
            self.partial.push(byte);
            if self.partial.len() > MAX_FRAME {
                self.partial.clear();
            } else if byte == 0xF7 {
                messages.push(std::mem::take(&mut self.partial));
            }
        }
        messages
    }
}

#[derive(Default)]
pub struct FragmentAssembler {
    bytes: Vec<u8>,
    next_index: usize,
    expected_count: usize,
    last_at: Option<Instant>,
}

impl FragmentAssembler {
    pub fn consume(&mut self, frame: &[u8], now: Instant) -> Option<Vec<u8>> {
        if frame.len() < 7
            || frame[0] != 0xF0
            || frame[1] != 0x70
            || frame.last() != Some(&0xF7)
            || frame[2..frame.len() - 1].iter().any(|b| *b >= 0x80)
        {
            self.reset();
            return None;
        }
        let index = usize::from(frame[2]) | (usize::from(frame[3]) << 7);
        let count = usize::from(frame[4]) | (usize::from(frame[5]) << 7);
        if count == 0 || count > 1024 || index >= count {
            self.reset();
            return None;
        }
        if self
            .last_at
            .is_some_and(|last| now < last || now.duration_since(last).as_secs() > 10)
        {
            self.reset();
        }
        if index == 0 {
            self.reset();
            self.expected_count = count;
        }
        if index != self.next_index
            || count != self.expected_count
            || self.bytes.len() + frame.len() - 7 > MAX_FRAME
        {
            self.reset();
            return None;
        }
        self.bytes.extend_from_slice(&frame[6..frame.len() - 1]);
        self.next_index += 1;
        self.last_at = Some(now);
        if self.next_index != count {
            return None;
        }
        let payload = std::mem::take(&mut self.bytes);
        self.next_index = 0;
        self.expected_count = 0;
        self.last_at = None;
        Some([PREFIX.as_slice(), payload.as_slice(), &[0xF7]].concat())
    }

    fn reset(&mut self) {
        self.bytes.clear();
        self.next_index = 0;
        self.expected_count = 0;
        self.last_at = None;
    }
}

/// SYSTEM ONE keepalive peer identification. Send once after djay's identification frame.
pub fn startup_keepalive() -> Vec<u8> {
    fn string_field(field: u8, value: &str) -> Vec<u8> {
        let bytes = value.as_bytes();
        let mut result = vec![(field << 3) | 2, bytes.len() as u8];
        result.extend_from_slice(bytes);
        result
    }
    let mut body = string_field(1, "djay-s8-bridge");
    body.extend(string_field(2, env!("CARGO_PKG_VERSION")));
    let mut proto = vec![0x0A, body.len() as u8];
    proto.extend(body);
    let mut framed = PREFIX.to_vec();
    framed.extend(pack_7bit(&proto));
    framed.push(0xF7);
    framed
}

pub fn needle_drop(deck: u8, position: f64) -> Vec<u8> {
    // Envelope field 72 (DeckNeedleDrop), followed by deckIndex and a fixed64 position.
    let mut proto = vec![0xc2, 0x04, 11, 0x08, deck, 0x11];
    proto.extend_from_slice(&position.to_le_bytes());
    let mut frame = PREFIX.to_vec();
    frame.extend(pack_7bit(&proto));
    frame.push(0xf7);
    frame
}

pub fn library_viewport(first_row: u32) -> Vec<u8> {
    // Envelope field 81 is SetLibraryViewportPosition. Its body holds the row index.
    library_row_message(0x8a, first_row)
}

// Field 82 sets the current library row in either direction.
pub fn library_current_row(row: u32) -> Vec<u8> {
    library_row_message(0x92, row)
}

fn library_row_message(tag: u8, mut row: u32) -> Vec<u8> {
    let mut body = vec![0x08];
    while row >= 128 {
        body.push((row as u8 & 0x7f) | 0x80);
        row >>= 7;
    }
    body.push(row as u8);
    let mut payload = vec![tag, 0x05, body.len() as u8];
    payload.extend(body);
    let mut frame = PREFIX.to_vec();
    frame.extend(pack_7bit(&payload));
    frame.push(0xf7);
    frame
}

pub fn library_change_level(enter: bool) -> Vec<u8> {
    // LibraryAction (88), currentLevel (2), levelDirection (1).
    let payload = [0xc2, 0x05, 0x04, 0x12, 0x02, 0x08, u8::from(enter)];
    let mut frame = PREFIX.to_vec();
    frame.extend(pack_7bit(&payload));
    frame.push(0xf7);
    frame
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibrarySort {
    pub kind: u8,
    pub ascending: bool,
}

impl Default for LibrarySort {
    fn default() -> Self {
        Self { kind: 10, ascending: true }
    }
}

impl LibrarySort {
    const OPTIONS: [&str; 11] = [
        "Title", "BPM", "Artist", "Key", "Rating", "Length",
        "Year", "Date added", "Genre", "Comment", "#",
    ];

    pub fn label(self) -> &'static str {
        Self::OPTIONS.get(usize::from(self.kind)).copied().unwrap_or("Custom")
    }

    pub fn step(&mut self, direction: i8) {
        let count = Self::OPTIONS.len() as i16;
        let current = i16::from(self.kind).min(count - 1);
        self.kind = (current + i16::from(direction)).rem_euclid(count) as u8;
    }
}

pub fn library_sort(sort: LibrarySort) -> Vec<u8> {
    // SetTracklistSortMode (106), with the sort type and ascending flag.
    let payload = [0xd2, 0x06, 4, 0x08, sort.kind, 0x10, u8::from(sort.ascending)];
    let mut frame = PREFIX.to_vec();
    frame.extend(pack_7bit(&payload));
    frame.push(0xf7);
    frame
}

pub(crate) fn pack_7bit(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((bytes.len() * 8 + 6) / 7);
    let mut accumulator = 0u64;
    let mut bits = 0;
    for &byte in bytes {
        accumulator |= u64::from(byte) << bits;
        bits += 8;
        while bits >= 7 {
            out.push((accumulator & 0x7F) as u8);
            accumulator >>= 7;
            bits -= 7;
        }
    }
    if bits > 0 {
        out.push((accumulator & 0x7F) as u8);
    }
    out
}

#[derive(Default, Clone, Debug)]
pub struct DeckUpdate {
    pub deck: u32,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub bpm: Option<f64>,
    pub speed_state: Option<f64>,
    pub key: Option<String>,
    pub key_offset: Option<i32>,
    pub position: Option<f64>,
    pub velocity: Option<f64>,
    pub duration: Option<f64>,
    pub sample_rate: Option<f64>,
    pub length_samples: Option<u64>,
    pub art_index: Option<u32>,
    pub artwork: Option<Arc<Vec<u8>>>,
    pub overview_waveform: Option<Arc<Vec<u8>>>,
    pub track_start: Option<f64>,
    pub beat_grid: Vec<BeatAnchor>,
    pub waveform_chunk: Option<(u64, Arc<Vec<u8>>)>,
    pub waveform_chunks: BTreeMap<u64, Arc<Vec<u8>>>,
    pub waveform_bins: Vec<WaveformBin>,
    pub clear: bool,
    pub cue_change: Option<(u32, bool)>,
    pub cue_position: Option<f64>,
    pub temp_cue_position: Option<f64>,
    pub cue_color: Option<u32>,
    /// Cue name, e.g. djay's phrase names ("Intro", "Drop", "Breakdown").
    pub cue_name: Option<String>,
    pub loop_region: Option<(f64, f64, u64)>,
    pub loop_regions: BTreeMap<u32, (f64, f64, u64)>,
    pub loop_change: Option<(u32, bool)>,
    pub loop_enabled: Option<bool>,
    pub loop_label: Option<String>,
    pub cues: Vec<u32>,
    pub cue_positions: BTreeMap<u32, f64>,
    pub cue_colors: BTreeMap<u32, u32>,
    pub cue_names: BTreeMap<u32, String>,
    pub loops: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BeatAnchor {
    pub sample: f64,
    pub beat: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WaveformBin {
    pub red: u64,
    pub green: u64,
    pub blue: u64,
    pub count: u32,
    pub peak: u8,
}

impl DeckUpdate {
    pub fn add_waveform_chunk(&mut self, offset: u64, data: Arc<Vec<u8>>) {
        const MAX_CHUNKS: usize = 512;
        const MAX_BYTES: usize = 4 * 1024 * 1024;
        if data.len() % 4 != 0 || data.len() > MAX_BYTES {
            return;
        }
        let previous = self.waveform_chunks.get(&offset).map_or(0, |v| v.len());
        let total: usize = self.waveform_chunks.values().map(|v| v.len()).sum();
        if !self.waveform_chunks.contains_key(&offset)
            && (self.waveform_chunks.len() >= MAX_CHUNKS
                || total.saturating_add(data.len()) > MAX_BYTES)
        {
            return;
        }
        self.waveform_chunks.insert(offset, data.clone());
        if previous != 0 || self.length_samples.is_none() || self.waveform_bins.len() != 480 {
            self.rebuild_waveform_bins();
            return;
        }
        let Some(length) = self.length_samples.filter(|n| *n > 0) else {
            return;
        };
        for (i, sample) in data.chunks_exact(4).enumerate() {
            let position = offset.saturating_add(i as u64);
            if position >= length {
                break;
            }
            let bin = (position.saturating_mul(480) / length) as usize;
            let Some(bin) = self.waveform_bins.get_mut(bin) else {
                continue;
            };
            bin.red += u64::from(sample[0]);
            bin.green += u64::from(sample[1]);
            bin.blue += u64::from(sample[2]);
            bin.peak = bin.peak.max(sample[3]);
            bin.count = bin.count.saturating_add(1);
        }
    }

    pub fn rebuild_waveform_bins(&mut self) {
        const BIN_COUNT: usize = 480;
        self.waveform_bins = vec![WaveformBin::default(); BIN_COUNT];
        let Some(length) = self.length_samples.filter(|n| *n > 0) else {
            return;
        };
        for (&offset, chunk) in &self.waveform_chunks {
            for (i, sample) in chunk.chunks_exact(4).enumerate() {
                let position = offset.saturating_add(i as u64);
                if position >= length {
                    break;
                }
                let bin = (position.saturating_mul(BIN_COUNT as u64) / length) as usize;
                let Some(bin) = self.waveform_bins.get_mut(bin) else {
                    continue;
                };
                bin.red += u64::from(sample[0]);
                bin.green += u64::from(sample[1]);
                bin.blue += u64::from(sample[2]);
                bin.peak = bin.peak.max(sample[3]);
                bin.count = bin.count.saturating_add(1);
            }
        }
    }
}

#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct LibraryRow {
    pub id: u32,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub duration: Option<f64>,
    pub art_index: Option<u32>,
}

#[derive(Default, Clone, Debug)]
pub struct LibraryUpdate {
    pub title: Option<String>,
    pub row_count: Option<u64>,
    pub selected: Option<u32>,
    pub sort: Option<LibrarySort>,
    pub rows: Vec<LibraryRow>,
}

#[derive(Default, Clone, Debug)]
pub struct LibrarySnapshot {
    pub title: String,
    pub row_count: Option<u64>,
    pub selected: Option<u32>,
    pub rows: Vec<LibraryRow>,
}

impl LibrarySnapshot {
    pub fn is_current_folder_header(&self, id: u32) -> bool {
        let edge = id == 0 || self.row_count == Some(u64::from(id) + 1);
        let title = self.title.trim();
        edge && !title.is_empty() && self.row(id).is_some_and(|row| {
            row.kind != "Track" && row.title.trim().eq_ignore_ascii_case(title)
        })
    }

    pub fn missing_browser_row(&self, selected: u32) -> Option<u32> {
        let count = self.row_count?;
        if u64::from(selected) >= count {
            return None;
        }
        let first = u64::from(selected.saturating_sub(3)).min(count.saturating_sub(7));
        let end = (u64::from(selected) + 11).min(count);
        (first..end)
            .filter_map(|row| u32::try_from(row).ok())
            .find(|&row| self.row(row).is_none())
    }

    pub fn row(&self, id: u32) -> Option<&LibraryRow> {
        self.rows.binary_search_by_key(&id, |row| row.id).ok().map(|index| &self.rows[index])
    }

    pub fn apply(&mut self, update: LibraryUpdate) {
        if let Some(title) = update.title {
            if title != self.title {
                self.rows.clear();
                self.selected = None;
                self.row_count = None;
            }
            self.title = title;
        }
        if let Some(count) = update.row_count {
            self.row_count = Some(count);
            self.rows.truncate(self.rows.partition_point(|row| u64::from(row.id) < count));
        }
        if let Some(selected) = update.selected {
            self.selected = Some(selected);
        }
        for row in update.rows {
            match self.rows.binary_search_by_key(&row.id, |existing| existing.id) {
                Ok(index) => self.rows[index] = row,
                Err(index) => self.rows.insert(index, row),
            }
        }
    }
}

#[derive(Debug)]
pub enum Decoded {
    Identification,
    Deck(DeckUpdate),
    Library(LibraryUpdate),
    Image { index: u32, bytes: Arc<Vec<u8>> },
    Other,
}

#[derive(Debug)]
enum Value {
    Varint(u64),
    Bytes(Vec<u8>),
    Fixed64(u64),
    Fixed32(u32),
}

pub fn decode(frame: &[u8]) -> Option<Decoded> {
    if frame.len() < 7 || !frame.starts_with(&PREFIX) || frame.last() != Some(&0xF7) {
        return None;
    }
    let payload = unpack_7bit(&frame[6..frame.len() - 1])?;
    let outer = fields(&payload)?;
    if outer.len() != 1 {
        return None;
    }
    let (family, Value::Bytes(body_bytes)) = &outer[0] else {
        return None;
    };
    let body = fields(body_bytes)?;
    if *family != 90 && tracing::enabled!(target: "s8_sysone_all", tracing::Level::TRACE) {
        tracing::trace!(target: "s8_sysone_all", family, fields = %summarize(&body), "SYSTEM ONE message");
    }
    if *family == 1 {
        return Some(Decoded::Identification);
    }
    if *family == 90 {
        let index = library_row_index(body.iter().rev().find(|(n, _)| *n == 1).map(|(_, v)| v))?;
        let bytes = body
            .iter()
            .rev()
            .find(|(n, _)| *n == 2)
            .and_then(|(_, v)| as_bytes(v))?;
        if bytes.is_empty() || bytes.len() > 4 * 1024 * 1024 {
            return Some(Decoded::Other);
        }
        return Some(Decoded::Image {
            index,
            bytes: Arc::new(bytes),
        });
    }
    if matches!(*family, 10 | 80 | 82 | 85 | 106) {
        return decode_library(*family, &body).map(Decoded::Library);
    }
    let get = |number| {
        body.iter()
            .rev()
            .find(|(n, _)| *n == number)
            .map(|(_, v)| v)
    };
    let deck = get(1).and_then(as_uint).unwrap_or(0) as u32;
    let mut update = DeckUpdate {
        deck,
        ..DeckUpdate::default()
    };
    match *family {
        50 => {
            update.title = get(2).and_then(as_text);
            update.artist = get(3).and_then(as_text);
            if let (Some(rate), Some(samples)) =
                (get(4).and_then(as_number), get(5).and_then(as_uint))
            {
                if rate > 0.0 {
                    update.duration = Some(samples as f64 / rate);
                }
                update.sample_rate = Some(rate);
                update.length_samples = Some(samples);
            }
        }
        51 => {
            update.velocity = Some(get(3).and_then(as_number).unwrap_or(0.0));
            // Protobuf can omit a zero position when the deck seeks to the start.
            update.position = match get(2) {
                Some(value) => as_number(value),
                None => Some(0.0),
            };
        }
        52 => update.bpm = get(2).and_then(as_number),
        53 => {
            let key = get(2).and_then(as_uint).unwrap_or(0);
            update.key_offset = Some(get(5).and_then(as_uint).unwrap_or(0) as i32);
            update.key = Some(camelot_key(key).unwrap_or_else(|| "—".into()));
        }
        55 => update.clear = true,
        56 => update.art_index = get(2).and_then(as_uint).map(|n| n as u32),
        57 => {
            update.speed_state = match get(2) {
                Some(value) => as_number(value),
                None => Some(0.0),
            };
        }
        59 => update.loop_label = get(2).and_then(as_text),
        60 => update.loop_enabled = Some(get(2).and_then(as_uint).unwrap_or(0) != 0),
        62 => {
            let offset = get(2).and_then(as_uint).unwrap_or(0);
            let samples = get(3).and_then(as_bytes).unwrap_or_default();
            if samples.len() % 4 == 0 && samples.len() <= 4 * 1024 * 1024 {
                update.waveform_chunk = Some((offset, Arc::new(samples)));
            }
        }
        63 => {
            update.track_start = Some(get(3).and_then(as_number).unwrap_or(0.0));
            let mut anchors: Vec<BeatAnchor> = body
                .iter()
                .filter(|(field, _)| *field == 2)
                .filter_map(|(_, value)| as_bytes(value))
                .filter_map(|bytes| fields(&bytes))
                .take(10_000)
                .filter_map(|anchor| {
                    let value = |number| {
                        anchor
                            .iter()
                            .rev()
                            .find(|(n, _)| *n == number)
                            .map(|(_, v)| v)
                    };
                    Some(BeatAnchor {
                        // Protobuf can omit an anchor position at sample zero.
                        sample: value(1).map_or(Some(0.0), as_number)?,
                        beat: value(2).and_then(as_uint).unwrap_or(0) as i32,
                    })
                })
                .collect();
            anchors.sort_by(|a, b| a.sample.total_cmp(&b.sample));
            update.beat_grid = anchors;
        }
        64 => {
            update.cue_change = Some((get(2).and_then(as_uint).unwrap_or(0) as u32, true));
            update.cue_position = match get(3) {
                Some(value) => as_number(value),
                None => Some(0.0),
            };
            update.cue_color = get(5).and_then(as_uint).map(|v| v as u32);
            update.cue_name = get(4).and_then(as_text);
        }
        65 => update.cue_change = Some((get(2).and_then(as_uint).unwrap_or(0) as u32, false)),
        66 => {
            update.temp_cue_position = match get(2) {
                Some(value) => as_number(value),
                None => Some(0.0),
            };
        }
        67 => {
            update.loop_change = Some((get(2).and_then(as_uint).unwrap_or(0) as u32, true));
            let start = get(3).and_then(as_number).unwrap_or(0.0);
            let status = get(7).and_then(as_uint).unwrap_or(0);
            if let Some(end) = get(4).and_then(as_number).filter(|end| *end > start) {
                update.loop_region = Some((start, end, status));
            }
        }
        68 => update.loop_change = Some((get(2).and_then(as_uint).unwrap_or(0) as u32, false)),
        69 => {
            update.overview_waveform = get(2)
                .and_then(as_bytes)
                .filter(|b| !b.is_empty())
                .map(Arc::new)
        }
        70 => update.title = get(2).and_then(as_text),
        71 => update.artist = get(2).and_then(as_text),
        _ => {
            // Message families the bridge does not use yet, for decoding more of the feed.
            if tracing::enabled!(target: "s8_sysone_unknown", tracing::Level::TRACE) {
                tracing::trace!(target: "s8_sysone_unknown", family, fields = %summarize(&body), "SYSTEM ONE unused message");
            }
            return Some(Decoded::Other);
        }
    }
    Some(Decoded::Deck(update))
}

/// One line per message for trace logs: field numbers with text, numbers, or the first bytes.
fn summarize(body: &[(u64, Value)]) -> String {
    body.iter()
        .map(|(number, value)| match value {
            Value::Bytes(bytes) => match std::str::from_utf8(bytes) {
                Ok(text) if !text.is_empty() && text.chars().all(|c| !c.is_control()) => {
                    format!("{number}=\"{text}\"")
                }
                _ => format!("{number}=bytes{:?}", &bytes[..bytes.len().min(48)]),
            },
            Value::Varint(n) => format!("{number}={n}"),
            Value::Fixed64(n) => format!("{number}=f64:{}", f64::from_bits(*n)),
            Value::Fixed32(n) => format!("{number}=f32:{}", f32::from_bits(*n)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn as_bytes(value: &Value) -> Option<Vec<u8>> {
    if let Value::Bytes(bytes) = value {
        Some(bytes.clone())
    } else {
        None
    }
}

fn decode_library(family: u64, body: &[(u64, Value)]) -> Option<LibraryUpdate> {
    let get = |number| {
        body.iter()
            .rev()
            .find(|(n, _)| *n == number)
            .map(|(_, value)| value)
    };
    let mut update = LibraryUpdate::default();
    match family {
        10 => update.title = get(1).and_then(as_text),
        80 => update.row_count = Some(get(1).map_or(Some(0), as_uint)?),
        82 => update.selected = library_row_index(get(1)),
        106 => {
            let kind = get(1).map_or(Some(0), as_uint)?;
            update.sort = Some(LibrarySort {
                kind: u8::try_from(kind).ok()?,
                ascending: get(2).and_then(as_uint).unwrap_or(0) != 0,
            });
        }
        85 => {
            for (kind_id, value) in body {
                let Value::Bytes(bytes) = value else { continue };
                let Some(fields) = fields(bytes) else {
                    continue;
                };
                let value = |number| {
                    fields
                        .iter()
                        .rev()
                        .find(|(n, _)| *n == number)
                        .map(|(_, v)| v)
                };
                let Some(id) = library_row_index(value(1)) else {
                    continue;
                };
                let row = match *kind_id {
                    4 => LibraryRow {
                        id,
                        kind: "Track".into(),
                        title: value(2).and_then(as_text).unwrap_or_default(),
                        artist: value(3).and_then(as_text).unwrap_or_default(),
                        bpm: value(6).and_then(as_number),
                        key: camelot_key(value(5).and_then(as_uint).unwrap_or(0)),
                        duration: value(7).and_then(as_uint).map(|seconds| seconds as f64),
                        art_index: value(11).and_then(as_uint).and_then(|id| u32::try_from(id).ok()),
                    },
                    3 => LibraryRow {
                        id,
                        kind: "Playlist".into(),
                        title: value(2).and_then(as_text).unwrap_or_default(),
                        artist: value(5).and_then(as_text).unwrap_or_default(),
                        ..LibraryRow::default()
                    },
                    2 | 5 => LibraryRow {
                        id,
                        kind: if *kind_id == 2 { "Category" } else { "Folder" }.into(),
                        title: value(2).and_then(as_text).unwrap_or_default(),
                        ..LibraryRow::default()
                    },
                    _ => continue,
                };
                update.rows.push(row);
            }
        }
        _ => return None,
    }
    Some(update)
}

fn library_row_index(value: Option<&Value>) -> Option<u32> {
    // djay can omit a zero-valued index in its protobuf messages.
    match value {
        None => Some(0),
        Some(value) => u32::try_from(as_uint(value)?).ok(),
    }
}

#[cfg(test)]
mod cue_tests {
    use super::*;

    #[test]
    fn deleting_the_first_cue_accepts_omitted_zero_fields() {
        let mut frame = PREFIX.to_vec();
        frame.extend(pack_7bit(&[0x8a, 0x04, 0x00]));
        frame.push(0xf7);

        let Some(Decoded::Deck(update)) = decode(&frame) else {
            panic!("expected a deck cue deletion");
        };
        assert_eq!(update.cue_change, Some((0, false)));
    }

    #[test]
    fn beat_grid_retains_the_first_bar_at_sample_zero() {
        let mut frame = PREFIX.to_vec();
        // Family 63 with one empty anchor: both sample and beat default to zero.
        frame.extend(pack_7bit(&[0xfa, 0x03, 0x02, 0x12, 0x00]));
        frame.push(0xf7);

        let Some(Decoded::Deck(update)) = decode(&frame) else {
            panic!("expected a deck beat grid");
        };
        assert_eq!(update.beat_grid.len(), 1);
        assert_eq!(update.beat_grid[0].sample, 0.0);
        assert_eq!(update.beat_grid[0].beat, 0);
    }
}

#[cfg(test)]
mod library_tests {
    use super::*;

    #[test]
    fn track_sort_round_trips_both_directions() {
        let mut sort = LibrarySort::default();
        for ascending in [true, false] {
            sort.ascending = ascending;
            for label in LibrarySort::OPTIONS {
                sort.step(1);
                assert_eq!(sort.label(), label);
                assert_eq!(sort.ascending, ascending);
                let Some(Decoded::Library(update)) = decode(&library_sort(sort)) else {
                    panic!("expected track sort mode");
                };
                assert_eq!(update.sort, Some(sort));
            }
        }
    }

    #[test]
    fn playlist_rows_are_requested_before_crossing_the_initial_batch() {
        let mut library = LibrarySnapshot {
            row_count: Some(92),
            rows: (0..60).map(|id| LibraryRow {
                id,
                kind: "Playlist".into(),
                ..LibraryRow::default()
            }).collect(),
            ..LibrarySnapshot::default()
        };
        assert_eq!(library.missing_browser_row(55), Some(60));
        library.rows.extend((60..92).map(|id| LibraryRow {
            id,
            ..LibraryRow::default()
        }));
        assert_eq!(library.missing_browser_row(91), None);
    }

    #[test]
    fn current_row_round_trips_through_system_one() {
        for row in [0, 1, 22, 127, 128, u32::MAX] {
            let Some(Decoded::Library(update)) = decode(&library_current_row(row)) else {
                panic!("invalid current row frame");
            };
            assert_eq!(update.selected, Some(row));
        }
    }

    #[test]
    fn folder_navigation_encodes_both_current_level_directions() {
        for enter in [false, true] {
            let frame = library_change_level(enter);
            let payload = unpack_7bit(&frame[PREFIX.len()..frame.len() - 1]).unwrap();
            let envelope = fields(&payload).unwrap();
            assert_eq!(envelope[0].0, 88);
            let action = fields(&as_bytes(&envelope[0].1).unwrap()).unwrap();
            assert_eq!(action[0].0, 2);
            let level = fields(&as_bytes(&action[0].1).unwrap()).unwrap();
            assert_eq!(level[0].0, 1);
            assert_eq!(as_uint(&level[0].1), Some(u64::from(enter)));
        }
    }

    #[test]
    fn viewport_frame_encodes_a_multi_byte_row() {
        let frame = library_viewport(300);
        let payload = unpack_7bit(&frame[PREFIX.len()..frame.len() - 1]).unwrap();
        let envelope = fields(&payload).unwrap();
        assert!(matches!(envelope.as_slice(), [(81, Value::Bytes(body))]
            if matches!(fields(body).as_deref(), Some([(1, Value::Varint(300))]))));
    }

    #[test]
    fn omitted_indices_decode_as_first_track_and_selection() {
        let track = Value::Bytes(vec![0x12, 0x01, b'A']);
        let mut library = LibrarySnapshot::default();

        library.apply(decode_library(85, &[(4, track)]).unwrap());
        library.apply(decode_library(82, &[]).unwrap());

        assert_eq!(library.selected, Some(0));
        assert_eq!(library.row(0).unwrap().title, "A");
    }

    #[test]
    fn playlist_tracks_decode_keys_and_optional_artwork_indices() {
        let tracks = [
            (4, Value::Bytes(vec![0x08, 1, 0x28, 9, 0x58, 12])),
            (4, Value::Bytes(vec![0x08, 2, 0x28, 24, 0x58, 0])),
            (4, Value::Bytes(vec![0x08, 3])),
        ];
        let update = decode_library(85, &tracks).unwrap();
        assert_eq!(update.rows[0].key.as_deref(), Some("12A"));
        assert_eq!(update.rows[1].key, None);
        assert_eq!(update.rows[2].key.as_deref(), Some("8B"));
        assert_eq!(update.rows[0].art_index, Some(12));
        assert_eq!(update.rows[1].art_index, Some(0));
        assert_eq!(update.rows[2].art_index, None);
    }
}

fn camelot_key(key: u64) -> Option<String> {
    (key < 24).then(|| {
        format!("{}{}", (key / 2 + 7) % 12 + 1, if key % 2 == 0 { 'B' } else { 'A' })
    })
}

fn as_uint(value: &Value) -> Option<u64> {
    if let Value::Varint(n) = value {
        Some(*n)
    } else {
        None
    }
}
fn as_text(value: &Value) -> Option<String> {
    if let Value::Bytes(b) = value {
        String::from_utf8(b.clone()).ok()
    } else {
        None
    }
}
fn as_number(value: &Value) -> Option<f64> {
    match value {
        Value::Fixed64(bits) => Some(f64::from_bits(*bits)),
        Value::Fixed32(bits) => Some(f32::from_bits(*bits) as f64),
        Value::Varint(number) => Some(*number as f64),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

pub(crate) fn unpack_7bit(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut result = Vec::with_capacity(bytes.len() * 7 / 8);
    let mut acc = 0u64;
    let mut bits = 0;
    for byte in bytes {
        if *byte >= 128 {
            return None;
        }
        acc |= u64::from(*byte) << bits;
        bits += 7;
        while bits >= 8 {
            result.push((acc & 0xFF) as u8);
            acc >>= 8;
            bits -= 8;
        }
    }
    Some(result)
}

fn fields(bytes: &[u8]) -> Option<Vec<(u64, Value)>> {
    let mut i = 0;
    let mut result = Vec::new();
    fn varint(bytes: &[u8], i: &mut usize) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..=63).step_by(7) {
            let byte = *bytes.get(*i)?;
            *i += 1;
            if shift == 63 && byte > 1 {
                return None;
            }
            out |= u64::from(byte & 0x7F) << shift;
            if byte < 128 {
                return Some(out);
            }
        }
        None
    }
    while i < bytes.len() {
        let tag = varint(bytes, &mut i)?;
        let field = tag >> 3;
        if field == 0 {
            return None;
        }
        let value = match tag & 7 {
            0 => Value::Varint(varint(bytes, &mut i)?),
            1 => {
                let b: [u8; 8] = bytes.get(i..i.checked_add(8)?)?.try_into().ok()?;
                i += 8;
                Value::Fixed64(u64::from_le_bytes(b))
            }
            2 => {
                let len = usize::try_from(varint(bytes, &mut i)?).ok()?;
                let end = i.checked_add(len)?;
                let b = bytes.get(i..end)?.to_vec();
                i = end;
                Value::Bytes(b)
            }
            5 => {
                let b: [u8; 4] = bytes.get(i..i.checked_add(4)?)?.try_into().ok()?;
                i += 4;
                Value::Fixed32(u32::from_le_bytes(b))
            }
            _ => return None,
        };
        result.push((field, value));
        if result.len() > 100_000 {
            return None;
        }
    }
    Some(result)
}
