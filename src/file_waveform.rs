//! Whole-track overviews for decks C/D, computed from the track's audio file.
//!
//! djay's PERFORMER feed often sends C/D a blank or partial overview, and since djay 6 its
//! analysis files are no longer readable. When the track is a file on disk (found through djay's
//! media library, like the cover art), the bridge decodes it once and keeps, for each screen
//! column, the loudest peak and the average level. Streamed tracks (Apple Music) can't be read.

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

/// Starts the worker thread. Replies carry the deck, the title asked for and the columns.
pub fn spawn() -> (Sender<Request>, Receiver<(usize, String, Vec<(u8, u8)>)>) {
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
                continue;
            };
            match overview(&path) {
                Some(columns) => {
                    eprintln!(
                        "Deck {} waveform from {} in {:.1} s",
                        request.deck + 1,
                        path.display(),
                        started.elapsed().as_secs_f32()
                    );
                    if reply_tx.send((request.deck, request.title, columns)).is_err() {
                        return;
                    }
                }
                None => eprintln!("Deck {} waveform: could not decode {}", request.deck + 1, path.display()),
            }
        }
    });
    (request_tx, reply_rx)
}

/// Peak and RMS (as 0–255) of every audio frame, summed down to [`OVERVIEW_COLUMNS`].
fn overview(path: &Path) -> Option<Vec<(u8, u8)>> {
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
    Some(columns(&blocks)).filter(|c| !c.is_empty())
}

fn columns(blocks: &[(f32, f32)]) -> Vec<(u8, u8)> {
    if blocks.is_empty() {
        return Vec::new();
    }
    let level = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    (0..OVERVIEW_COLUMNS)
        .map(|x| {
            let from = x * blocks.len() / OVERVIEW_COLUMNS;
            let to = ((x + 1) * blocks.len() / OVERVIEW_COLUMNS).max(from + 1).min(blocks.len());
            let slice = &blocks[from..to];
            let peak = slice.iter().map(|b| b.0).fold(0f32, f32::max);
            let rms = (slice.iter().map(|b| b.1).sum::<f32>() / slice.len() as f32).sqrt();
            // RMS sits well below the peak; lift it so the inner shape reads on the screen.
            (level(peak), level(rms * 1.6))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
