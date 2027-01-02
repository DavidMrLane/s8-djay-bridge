//! Whole-track overviews for decks C/D, computed from the track's audio file.
//!
//! djay's PERFORMER feed often sends C/D a blank or partial overview, and since djay 6 its
//! analysis files are no longer readable. When the track is a file on disk (found through djay's
//! media library, like the cover art), the bridge decodes it once and keeps, for each screen
//! column, the loudest peak and the average level. The same levels at a finer step fill the
//! detail waveform where djay has not sent its own. Streamed tracks (Apple Music) can't be read.

use crate::beatgrid::OVERVIEW_COLUMNS;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use symphonia::core::{
    audio::SampleBuffer, codecs::DecoderOptions, errors::Error, formats::FormatOptions,
    io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
};

pub struct Request {
    pub deck: usize,
    pub title: String,
    pub artist: Option<String>,
}

/// Peak and average level (0–255) of a whole track.
pub struct FileWave {
    /// One entry per screen column.
    pub columns: Vec<(u8, u8)>,
    /// [`LEVELS_PER_SECOND`] entries per second.
    pub levels: Vec<(u8, u8)>,
}

/// One level for every four 10 ms blocks.
const BLOCKS_PER_LEVEL: usize = 4;
pub const LEVELS_PER_SECOND: f64 = 100.0 / BLOCKS_PER_LEVEL as f64;

/// Starts the worker thread. Replies carry the deck, the title asked for and the waveform, or
/// `None` when djay's library has no file for it (yet: a track dropped from Finder is added late).
pub fn spawn() -> (Sender<Request>, Receiver<(usize, String, Option<FileWave>)>) {
    let (request_tx, request_rx) = channel::<Request>();
    let (reply_tx, reply_rx) = channel();
    std::thread::spawn(move || {
        while let Ok(request) = request_rx.recv() {
            let started = std::time::Instant::now();
            let Some(path) = crate::cover_art::find_audio_file(&request.title, request.artist.as_deref())
            else {
                eprintln!(
                    "Deck {} waveform: no audio file for {} (streamed tracks can't be read)",
                    request.deck + 1,
                    request.title
                );
                if reply_tx.send((request.deck, request.title, None)).is_err() {
                    return;
                }
                continue;
            };
            match read(&path) {
                Some(wave) => {
                    eprintln!(
                        "Deck {} waveform from {} in {:.1} s",
                        request.deck + 1,
                        path.display(),
                        started.elapsed().as_secs_f32()
                    );
                    if reply_tx.send((request.deck, request.title, Some(wave))).is_err() {
                        return;
                    }
                }
                None => eprintln!("Deck {} waveform: could not decode {}", request.deck + 1, path.display()),
            }
        }
    });
    (request_tx, reply_rx)
}

/// Peak and RMS (as 0–255) of every audio frame, summed down to [`OVERVIEW_COLUMNS`] and levels.
fn read(path: &Path) -> Option<FileWave> {
    let file = std::fs::File::open(path).ok()?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .ok()?
        .format;
    let track = format.default_track()?.clone();
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .ok()?;
    // Blocks of ~10 ms: peak and mean square, folded into columns once the length is known.
    let rate = track.codec_params.sample_rate.unwrap_or(44_100) as usize;
    let block = (rate / 100).max(1);
    let mut blocks: Vec<(f32, f32)> = Vec::new();
    let (mut peak, mut square, mut count) = (0f32, 0f32, 0usize);
    let mut buffer: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(_)) | Err(Error::ResetRequired) => break,
            Err(_) => break,
        };
        if packet.track_id() != track.id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let buf = buffer.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if buf.capacity() < decoded.capacity() * channels {
            *buf = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks(channels) {
            let value = frame.iter().map(|s| s.abs()).fold(0f32, f32::max);
            peak = peak.max(value);
            square += value * value;
            count += 1;
            if count == block {
                blocks.push((peak, square / count as f32));
                (peak, square, count) = (0.0, 0.0, 0);
            }
        }
    }
    if count > 0 {
        blocks.push((peak, square / count as f32));
    }
    let columns = columns(&blocks);
    (!columns.is_empty()).then(|| FileWave {
        columns,
        levels: blocks.chunks(BLOCKS_PER_LEVEL).map(level).collect(),
    })
}

fn columns(blocks: &[(f32, f32)]) -> Vec<(u8, u8)> {
    if blocks.is_empty() {
        return Vec::new();
    }
    (0..OVERVIEW_COLUMNS)
        .map(|x| {
            let from = x * blocks.len() / OVERVIEW_COLUMNS;
            let to = ((x + 1) * blocks.len() / OVERVIEW_COLUMNS).max(from + 1).min(blocks.len());
            level(&blocks[from..to])
        })
        .collect()
}

fn level(blocks: &[(f32, f32)]) -> (u8, u8) {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let peak = blocks.iter().map(|b| b.0).fold(0f32, f32::max);
    let rms = (blocks.iter().map(|b| b.1).sum::<f32>() / blocks.len() as f32).sqrt();
    // RMS sits well below the peak; lift it so the inner shape reads on the screen.
    (byte(peak), byte(rms * 1.6))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_gives_its_columns_and_finer_levels() {
        // Two seconds of 16-bit mono WAV at 8 kHz: silence, then a loud square wave.
        let samples: Vec<u8> = (0..16_000i32)
            .flat_map(|n| {
                let value = if n < 8_000 { 0 } else if n / 20 % 2 == 0 { 30_000 } else { -30_000 };
                (value as i16).to_le_bytes()
            })
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8_000u32.to_le_bytes());
        wav.extend(16_000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        let path = std::env::temp_dir().join(format!("s8-wave-{}.wav", std::process::id()));
        std::fs::write(&path, wav).unwrap();
        let wave = read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(wave.columns.len(), OVERVIEW_COLUMNS);
        assert_eq!(wave.levels.len(), (2.0 * LEVELS_PER_SECOND) as usize);
        assert_eq!(wave.levels[10], (0, 0));
        assert!(wave.levels[40].0 > 220 && wave.levels[40].1 > 220);
    }

    #[test]
    fn columns_follow_the_loud_part() {
        let mut blocks = vec![(0.1, 0.005); 1000];
        blocks.extend(vec![(0.9, 0.3); 1000]);
        let c = columns(&blocks);
        assert_eq!(c.len(), OVERVIEW_COLUMNS);
        assert!(c[10].0 < 40 && c[OVERVIEW_COLUMNS - 10].0 > 220);
        assert!(columns(&[]).is_empty());
    }
}
