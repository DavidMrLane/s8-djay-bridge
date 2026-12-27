//! Audio import (any common format → stereo 44.1 kHz f32) and FLAC export.

use anyhow::{Context, Result, bail};
use rubato::{FftFixedIn, Resampler};
use std::path::Path;
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    errors::Error,
    formats::FormatOptions,
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
};

/// djay's own Looper packs are FLAC, stereo, 16-bit, 44.1 kHz.
pub const RATE: u32 = 44_100;

/// Interleaved stereo samples at [`RATE`].
#[derive(Clone, Default)]
pub struct Audio {
    pub samples: Vec<f32>,
    /// Tempo written in the file's tags (ID3 TBPM, MP4 tmpo, Vorbis BPM), if any.
    pub tag_bpm: Option<f64>,
}

impl Audio {
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(RATE)
    }

    /// Cuts or pads (with silence) to exactly `frames`.
    pub fn fit(&self, frames: usize) -> Audio {
        let mut samples = self.samples.clone();
        samples.resize(frames * 2, 0.0);
        Audio { samples, tag_bpm: self.tag_bpm }
    }
}

pub fn decode(path: &Path) -> Result<Audio> {
    let file = std::fs::File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &options, &MetadataOptions::default())
        .map_err(|e| anyhow::anyhow!("unrecognised audio format ({e})"))?;
    let mut probed = probed;
    let mut tag_bpm = None;
    let mut read_bpm = |revision: Option<&symphonia::core::meta::MetadataRevision>| {
        for tag in revision.into_iter().flat_map(|r| r.tags()) {
            if tag.std_key == Some(symphonia::core::meta::StandardTagKey::Bpm)
                && let Some(bpm) = tag.value.to_string().trim().replace(',', ".").parse::<f64>().ok().filter(|b| (40.0..=250.0).contains(b))
            {
                tag_bpm = Some(bpm);
            }
        }
    };
    read_bpm(probed.metadata.get().as_ref().and_then(|m| m.current()));
    read_bpm(probed.format.metadata().current());
    let mut format = probed.format;
    let track = format.default_track().context("the file has no audio")?;
    let track_id = track.id;
    let mut rate = track.codec_params.sample_rate.unwrap_or(RATE);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .context("unsupported codec")?;

    let mut left = Vec::new();
    let mut right = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let channels = spec.channels.count().max(1);
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        for frame in buffer.samples().chunks(channels) {
            left.push(frame[0]);
            right.push(*frame.get(1).unwrap_or(&frame[0]));
        }
    }
    if left.is_empty() {
        bail!("the file is empty");
    }
    let (left, right) = if rate == RATE {
        (left, right)
    } else {
        resample(left, right, rate)?
    };
    let mut samples = Vec::with_capacity(left.len() * 2);
    for (l, r) in left.into_iter().zip(right) {
        samples.push(l);
        samples.push(r);
    }
    Ok(Audio { samples, tag_bpm })
}

fn resample(left: Vec<f32>, right: Vec<f32>, from: u32) -> Result<(Vec<f32>, Vec<f32>)> {
    const CHUNK: usize = 1024;
    let mut resampler = FftFixedIn::<f32>::new(from as usize, RATE as usize, CHUNK, 2, 2)?;
    let wanted = (left.len() as f64 * f64::from(RATE) / f64::from(from)).round() as usize;
    let delay = resampler.output_delay();
    let mut out = [Vec::new(), Vec::new()];
    let mut pos = 0;
    while pos < left.len() {
        let need = resampler.input_frames_next();
        let end = (pos + need).min(left.len());
        let input = [&left[pos..end], &right[pos..end]];
        let chunk = if end - pos == need {
            resampler.process(&input, None)?
        } else {
            resampler.process_partial(Some(&input), None)?
        };
        out[0].extend_from_slice(&chunk[0]);
        out[1].extend_from_slice(&chunk[1]);
        pos = end;
    }
    while out[0].len() < wanted + delay {
        let chunk = resampler.process_partial::<&[f32]>(None, None)?;
        if chunk[0].is_empty() {
            break;
        }
        out[0].extend_from_slice(&chunk[0]);
        out[1].extend_from_slice(&chunk[1]);
    }
    let [mut l, mut r] = out;
    l.drain(..delay.min(l.len()));
    r.drain(..delay.min(r.len()));
    l.resize(wanted, 0.0);
    r.resize(wanted, 0.0);
    Ok((l, r))
}

/// Encodes 16-bit stereo FLAC at [`RATE`].
pub fn encode_flac(audio: &Audio) -> Result<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let ints: Vec<i32> = audio
        .samples
        .iter()
        .map(|s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i32)
        .collect();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|e| anyhow::anyhow!("FLAC settings: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(&ints, 2, 16, RATE as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow::anyhow!("could not create the FLAC: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| anyhow::anyhow!("could not write the FLAC: {e:?}"))?;
    let mut bytes = sink.as_slice().to_vec();
    // flacenc stores the (shorter) last block as the minimum block size. The FLAC spec
    // excludes the last block from that field, and some decoders reject the file
    // otherwise, so make it a plain fixed-block-size stream: min = max.
    if bytes.len() > 12 && &bytes[..4] == b"fLaC" {
        let (min, max) = bytes.split_at_mut(10);
        min[8..10].copy_from_slice(&max[..2]);
    }
    Ok(bytes)
}
/// Changes a loop's length to exactly `out_frames` without changing its pitch (WSOLA:
/// windowed pieces of the input, each shifted a little to line up with the last one, then
/// overlap-added). The loop is read and written as a circle, so the end joins the start
/// without a click when djay repeats it.
pub fn stretch(audio: &Audio, out_frames: usize) -> Audio {
    const WINDOW: usize = 2048;
    const HOP: usize = WINDOW / 2;
    const SEEK: usize = 512;
    let input = audio.frames();
    if input == 0 || out_frames == 0 {
        return Audio { samples: vec![0.0; out_frames * 2], tag_bpm: audio.tag_bpm };
    }
    if input == out_frames {
        return audio.clone();
    }
    let at = |i: usize, ch: usize| audio.samples[(i % input) * 2 + ch];
    let mono = |i: usize| (at(i, 0) + at(i, 1)) * 0.5;
    let window: Vec<f32> = (0..WINDOW)
        .map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / WINDOW as f64).cos()) as f32)
        .collect();
    let mut out = vec![0.0f32; out_frames * 2];
    let mut weight = vec![0.0f32; out_frames];
    let step_in = HOP as f64 * input as f64 / out_frames as f64;
    let frames = out_frames.div_ceil(HOP);
    // Input position of the previous piece; the next should continue it naturally.
    let mut previous = 0usize;
    for k in 0..frames {
        let nominal = (k as f64 * step_in).round() as usize + input * 4;
        let position = if k == 0 {
            nominal
        } else {
            // Pick the offset whose start best matches what follows the previous piece.
            let natural = previous + HOP;
            let mut best = (f32::MIN, nominal);
            for offset in (0..=2 * SEEK).step_by(4) {
                let candidate = nominal + offset - SEEK;
                let mut score = 0.0f32;
                for i in (0..WINDOW - HOP).step_by(4) {
                    score += mono(candidate + i) * mono(natural + i);
                }
                if score > best.0 {
                    best = (score, candidate);
                }
            }
            best.1
        };
        previous = position;
        for i in 0..WINDOW {
            let o = (k * HOP + i) % out_frames;
            let w = window[i];
            out[o * 2] += at(position + i, 0) * w;
            out[o * 2 + 1] += at(position + i, 1) * w;
            weight[o] += w;
        }
    }
    for (o, w) in weight.iter().enumerate() {
        if *w > 1e-3 {
            out[o * 2] /= w;
            out[o * 2 + 1] /= w;
        }
    }
    Audio { samples: out, tag_bpm: audio.tag_bpm }
}

#[cfg(test)]
mod tests {
    fn sine(freq: f64, frames: usize) -> super::Audio {
        let samples = (0..frames)
            .flat_map(|i| {
                let v = (2.0 * std::f64::consts::PI * freq * i as f64 / 44_100.0).sin() as f32 * 0.5;
                [v, v]
            })
            .collect();
        super::Audio { samples, ..Default::default() }
    }

    fn crossings(audio: &super::Audio) -> usize {
        audio.samples.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn stretch_keeps_pitch_and_hits_the_length() {
        // 2 bars at 128 BPM stretched to 2 bars at 124 BPM.
        let input = sine(440.0, 165_375);
        let out = super::stretch(&input, 170_710);
        assert_eq!(out.frames(), 170_710);
        let rate_in = crossings(&input) as f64 / input.seconds();
        let rate_out = crossings(&out) as f64 / out.seconds();
        assert!((rate_in - rate_out).abs() / rate_in < 0.02, "{rate_in} vs {rate_out}");
        assert!(out.samples.iter().all(|s| s.is_finite() && s.abs() <= 0.75));
    }

    #[test]
    fn flac_with_short_last_block_decodes() {
        // 85 355 frames = 1 bar at 124 BPM; the last FLAC block is shorter than the rest.
        let audio = super::Audio { samples: vec![0.1; 85_355 * 2], ..Default::default() };
        let path = std::env::temp_dir().join("lpm-short-block.flac");
        std::fs::write(&path, super::encode_flac(&audio).unwrap()).unwrap();
        assert_eq!(super::decode(&path).unwrap().frames(), 85_355);
    }
}
