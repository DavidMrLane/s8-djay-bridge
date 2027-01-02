use crate::telemetry::{
    self, DeckUpdate, Decoded, FragmentAssembler, LibraryUpdate, SysExFramer,
};
use anyhow::bail;
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, unbounded};
use encdr::LedValue;
#[cfg(unix)]
use midir::os::unix::{VirtualInput, VirtualOutput};
use midir::{MidiInput, MidiOutput};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub enum Feedback {
    Led {
        deck: usize,
        name: &'static str,
        value: LedValue,
    },
    Deck(DeckUpdate),
    Library(LibraryUpdate),
    TrackLoaded { deck: usize },
    /// djay named the track on deck A/B, which it does on every load.
    TrackNamed { deck: usize },
    DeckProgress { deck: usize, position: f64 },
    Performer { deck: usize, update: crate::performer::Update },
    HotCue { deck: usize, pad: u8, active: bool },
    ScheduledHotCue { deck: usize, pad: usize, active: bool },
    StemSolo { deck: usize, stem: usize, enabled: bool },
    Artwork { index: u32, bytes: Arc<Vec<u8>> },
    MixerCue { channel: usize, enabled: bool },
    MixerFilter { channel: usize, enabled: bool },
    Meter {
        deck: u8,
        value: u8,
    },
    /// djay Looper track volume feedback: track 0–7, value 0–1.
    LooperVolume { track: usize, value: f32 },
    /// djay Looper loop state: track 0–7, sample 0–5.
    LooperSample { track: usize, sample: usize, playing: bool },
}

fn cue_seconds_for_log(deck: &DeckUpdate, position: f64) -> Option<f64> {
    if !position.is_finite() || position < 0.0 {
        return None;
    }
    if let Some(rate) = deck.sample_rate.filter(|rate| *rate > 0.0) {
        Some(position / rate)
    } else if let (Some(length), Some(duration)) = (
        deck.length_samples.filter(|length| *length > 0),
        deck.duration,
    ) {
        Some(position / length as f64 * duration)
    } else {
        None
    }
}

pub fn run_ports(
    outgoing: Receiver<Vec<u8>>,
    feedback: Sender<Feedback>,
    ready: Sender<Result<(), String>>,
) -> Result<()> {
    const CONTROL_PORT_NAME: &str = "Kontrol S8 Bridge";
    let control_in = MidiInput::new(CONTROL_PORT_NAME)?;
    let control_out = MidiOutput::new(CONTROL_PORT_NAME)?;
    let sink = feedback.clone();
    let _control_input = control_in.create_virtual(
        CONTROL_PORT_NAME,
        move |_stamp, bytes, _| {
            if matches!(bytes, [0x82 | 0x83 | 0x92 | 0x93 | 0xb2 | 0xb3, 0..=2 | 45 | 115 | 116, _]) {
                tracing::trace!(target: "s8_layers", ?bytes, "djay alternate-deck MIDI feedback");
            }
            if let Some(feedback) = decode_feedback(bytes) {
                let _ = sink.send(feedback);
            }
        },
        (),
    )?;
    let mut control_output = control_out.create_virtual(CONTROL_PORT_NAME)?;

    // The upstream proof of concept uses this CoreMIDI identity for the display telemetry pair.
    let (sysex_tx, sysex_rx) = unbounded::<(Vec<u8>, Option<Instant>)>();
    let telemetry_in = MidiInput::new("Rane SYSTEM ONE Port 2")?;
    let telemetry_out = MidiOutput::new("Rane SYSTEM ONE Port 2")?;
    ensure_system_one_endpoints_available(&telemetry_in, &telemetry_out)?;
    let _telemetry_input = telemetry_in.create_virtual(
        "Rane SYSTEM ONE Port 2",
        move |_stamp, bytes, _| {
            let received_at = tracing::enabled!(target: "s8_browse", tracing::Level::DEBUG)
                .then(Instant::now);
            let _ = sysex_tx.send((bytes.to_vec(), received_at));
        },
        (),
    )?;
    let mut telemetry_output = telemetry_out.create_virtual("Rane SYSTEM ONE Port 2")?;

    let mut _performer_ports = Vec::new();
    if std::env::var_os("S8_PERFORMER_DISPLAY").is_some() {
        for name in ["Rane PERFORMER LCD Left", "Rane PERFORMER LCD Right"] {
            let input = MidiInput::new(name)?;
            let output = MidiOutput::new(name)?;
            if input.ports().iter().any(|port| input.port_name(port).is_ok_and(|port_name| port_name == name))
                || output.ports().iter().any(|port| output.port_name(port).is_ok_and(|port_name| port_name == name))
            {
                bail!("MIDI endpoint '{name}' already exists");
            }
            let sink = feedback.clone();
            let input = input.create_virtual(name, move |_, bytes, _| {
                if tracing::enabled!(target: "s8_performer", tracing::Level::TRACE)
                    && bytes.starts_with(&[0xf0, 0, 0, 0x17, 0, 0, 5])
                    && let (Some(&kind), Some(payload)) =
                        (bytes.get(7), bytes.get(12..bytes.len().saturating_sub(1)))
                    && let Some(header) = telemetry::unpack_7bit(&payload[..payload.len().min(24)])
                    && matches!(header.first(), Some(2 | 3))
                {
                    tracing::trace!(target: "s8_performer", kind, ?header, port = name, "PERFORMER deck packet");
                }
                // Full payloads of the rarer PERFORMER packets, for decoding C/D details.
                if tracing::enabled!(target: "s8_performer_full", tracing::Level::TRACE)
                    && bytes.starts_with(&[0xf0, 0, 0, 0x17, 0, 0, 5])
                    && let (Some(&kind), Some(payload)) =
                        (bytes.get(7), bytes.get(12..bytes.len().saturating_sub(1)))
                    && !matches!(kind, 5 | 7 | 9)
                    && let Some(body) = telemetry::unpack_7bit(payload)
                    && matches!(body.first(), Some(2 | 3))
                {
                    tracing::trace!(target: "s8_performer_full", kind, len = body.len(), ?body, port = name, "PERFORMER full packet");
                }
                if let Some((deck, update)) = crate::performer::decode(bytes) {
                    let _ = sink.send(Feedback::Performer { deck, update });
                }
            }, ())?;
            _performer_ports.push((input, output.create_virtual(name)?));
        }
        eprintln!("PERFORMER LCD telemetry enabled for C/D.");
        crate::djay_lcd::keep_right_display();
    }

    ready
        .send(Ok(()))
        .context("reporting CoreMIDI port readiness")?;
    let mut framer = SysExFramer::default();
    let mut assembler = FragmentAssembler::default();
    let mut keepalive_sent = false;
    // djay identifies itself again when it is reopened and then sends nothing until answered.
    // It also does so every few seconds while nothing plays, so an answer that changes nothing
    // doubles the wait for the next one.
    const SILENCE: Duration = Duration::from_secs(3);
    const LONGEST_SILENCE: Duration = Duration::from_secs(60);
    let mut heard_at = Instant::now();
    let mut silence = SILENCE;
    let trace_bpm = std::env::var_os("S8_TRACE_BPM").is_some();
    let mut decks: HashMap<u32, DeckUpdate> = HashMap::new();
    let mut seen_deck_telemetry = std::collections::HashSet::new();
    let mut image_cache: HashMap<u32, Arc<Vec<u8>>> = HashMap::new();
    let mut image_cache_bytes = 0usize;
    loop {
        crossbeam_channel::select! {
            recv(outgoing) -> item => match item {
                Ok(message) if message.starts_with(&[0xf0, 0x70]) => {
                    if keepalive_sent {
                        if let Err(error) = telemetry_output.send(&message) {
                            eprintln!("Sending SYSTEM ONE control message failed: {error}");
                        }
                    }
                }
                Ok(message) => {
                    control_output.send(&message).context("sending S8 control MIDI")?;
                    if matches!(message.as_slice(), [0xb2 | 0xb3, 0..=2 | 122, _]) {
                        tracing::debug!(target: "s8_layers", ?message, "Sent alternate-deck control");
                    }
                    if matches!(message.as_slice(), [0xb0 | 0xb1, 76 | 120, 127]) {
                        tracing::debug!(target: "s8_browse", cc = message[1], "Browse MIDI sent");
                    } else if matches!(message.as_slice(), [0xb0..=0xb3, 121 | 122, 127]) {
                        tracing::debug!(
                            target: "s8_browse", channel = (message[0] & 0x0f) + 1,
                            cc = message[1], "Browse click MIDI sent"
                        );
                    }
                }
                Err(_) => break,
            },
            recv(sysex_rx) -> item => if let Ok((bytes, received_at)) = item {
                for frame in framer.consume(&bytes) {
                    if let Some(assembled) = assembler.consume(&frame, Instant::now()) {
                        match telemetry::decode(&assembled) {
                            Some(Decoded::Identification)
                                if !keepalive_sent || heard_at.elapsed() >= silence =>
                            {
                                heard_at = Instant::now();
                                if keepalive_sent {
                                    silence = (silence * 2).min(LONGEST_SILENCE);
                                }
                                telemetry_output.send(&telemetry::startup_keepalive()).context("sending SYSTEM ONE peer identification")?;
                                keepalive_sent = true;
                                eprintln!("djay identified the SYSTEM ONE endpoint; sent one telemetry keepalive.");
                            }
                            Some(Decoded::Deck(update)) => {
                                heard_at = Instant::now();
                                silence = SILENCE;
                                if seen_deck_telemetry.insert(update.deck) {
                                    tracing::debug!(target: "s8_layers", deck = update.deck + 1, "First SYSTEM ONE deck update");
                                }
                                if update.title.is_some() || update.artist.is_some() {
                                    eprintln!(
                                        "Deck metadata received: deck={} title={:?} artist={:?}",
                                        update.deck, update.title, update.artist
                                    );
                                }
                                let deck = decks.entry(update.deck).or_insert_with(|| DeckUpdate { deck: update.deck, ..DeckUpdate::default() });
                                let previous_elapsed = deck.position.zip(deck.duration).map(|(p, d)| p * d);
                                let title_changed = update.title.as_ref().is_some_and(|title| {
                                    !title.trim().is_empty()
                                        && deck.title.as_ref().is_some_and(|current| current != title)
                                });
                                let artist_changed = update.artist.as_ref().is_some_and(|artist| {
                                    !artist.trim().is_empty()
                                        && deck.artist.as_ref().is_some_and(|current| current != artist)
                                });
                                if update.clear || title_changed || artist_changed {
                                    *deck = DeckUpdate { deck: update.deck, ..DeckUpdate::default() };
                                }
                                if update.title.is_some() {
                                    let _ = feedback.send(Feedback::TrackNamed { deck: update.deck as usize });
                                    deck.title = update.title;
                                }
                                if update.artist.is_some() { deck.artist = update.artist; }
                                if let Some(speed) = update.speed_state {
                                    if trace_bpm && deck.speed_state != Some(speed) {
                                        eprintln!("S8 BPM telemetry: deck={} speed_state={speed:.6}", deck.deck + 1);
                                    }
                                    deck.speed_state = Some(speed);
                                }
                                if let Some(bpm) = update.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0) {
                                    if trace_bpm && deck.bpm != Some(bpm) {
                                        eprintln!(
                                            "S8 BPM telemetry: deck={} title={:?} tempo={bpm:.3}",
                                            deck.deck + 1, deck.title,
                                        );
                                    }
                                    deck.bpm = Some(bpm);
                                }
                                if update.key.is_some() {
                                    deck.key = update.key;
                                    deck.key_offset = update.key_offset;
                                }
                                if update.position.is_some() { deck.position = update.position; }
                                if update.velocity.is_some() { deck.velocity = update.velocity; }
                                if update.duration.is_some() { deck.duration = update.duration; }
                                let length_changed = update.length_samples.is_some_and(|n| deck.length_samples != Some(n));
                                if update.sample_rate.is_some() { deck.sample_rate = update.sample_rate; }
                                if update.length_samples.is_some() { deck.length_samples = update.length_samples; }
                                if length_changed { deck.rebuild_waveform_bins(); }
                                if update.art_index.is_some() {
                                    deck.art_index = update.art_index;
                                    deck.artwork = deck.art_index.and_then(|index| image_cache.get(&index).cloned());
                                }
                                if update.overview_waveform.is_some() { deck.overview_waveform = update.overview_waveform; }
                                if update.track_start.is_some() {
                                    deck.track_start = update.track_start;
                                    deck.beat_grid = update.beat_grid;
                                }
                                if let Some((offset, data)) = update.waveform_chunk {
                                    deck.add_waveform_chunk(offset, data);
                                }
                                if let Some((cue, present)) = update.cue_change {
                                    if present && !deck.cues.contains(&cue) { deck.cues.push(cue); }
                                    if present {
                                        if let Some(position) = update.cue_position {
                                            deck.cue_positions.insert(cue, position);
                                            eprintln!(
                                                "Cue telemetry: deck={} id={} raw_position={} seconds={:?} duration={:?} length_samples={:?} sample_rate={:?}",
                                                deck.deck,
                                                cue,
                                                position,
                                                cue_seconds_for_log(deck, position),
                                                deck.duration,
                                                deck.length_samples,
                                                deck.sample_rate
                                            );
                                        }
                                        if let Some(color) = update.cue_color {
                                            deck.cue_colors.insert(cue, color);
                                        }
                                        if let Some(name) = update.cue_name.clone() {
                                            deck.cue_names.insert(cue, name);
                                        }
                                    }
                                    if !present {
                                        deck.cues.retain(|value| *value != cue);
                                        deck.cue_positions.remove(&cue);
                                        deck.cue_colors.remove(&cue);
                                        deck.cue_names.remove(&cue);
                                    }
                                }
                                if update.temp_cue_position.is_some() {
                                    deck.temp_cue_position = update.temp_cue_position;
                                }
                                if let Some((region, present)) = update.loop_change {
                                    if present && !deck.loops.contains(&region) { deck.loops.push(region); }
                                    if present && let Some(bounds) = update.loop_region {
                                        deck.loop_regions.insert(region, bounds);
                                    } else {
                                        deck.loop_regions.remove(&region);
                                    }
                                    if !present { deck.loops.retain(|value| *value != region); }
                                }
                                if update.loop_enabled.is_some() { deck.loop_enabled = update.loop_enabled; }
                                if update.loop_label.is_some() { deck.loop_label = update.loop_label; }
                                let current_elapsed = deck.position.zip(deck.duration).map(|(p, d)| p * d);
                                if let (Some(previous), Some(current)) = (previous_elapsed, current_elapsed)
                                    && (current - previous).abs() > 0.5
                                {
                                    let cues: Vec<_> = deck
                                        .cue_positions
                                        .iter()
                                        .map(|(id, raw)| (*id, *raw, cue_seconds_for_log(deck, *raw)))
                                        .collect();
                                    eprintln!(
                                        "Playhead seek telemetry: deck={} from={:.3}s to={:.3}s cues(id,raw,seconds)={:?}",
                                        deck.deck, previous, current, cues
                                    );
                                }
                                let _ = feedback.send(Feedback::Deck(deck.clone()));
                            }
                            Some(Decoded::Image { index, bytes }) => {
                                if image_cache.get(&index).is_some_and(|image| image.as_slice() == bytes.as_slice()) {
                                    continue;
                                }
                                let previous = image_cache.get(&index).map_or(0, |data| data.len());
                                let next_bytes = image_cache_bytes.saturating_sub(previous).saturating_add(bytes.len());
                                if (image_cache.contains_key(&index) || image_cache.len() < 128)
                                    && bytes.len() <= 4 * 1024 * 1024 && next_bytes <= 16 * 1024 * 1024
                                {
                                    image_cache_bytes = next_bytes;
                                    image_cache.insert(index, bytes.clone());
                                    for deck in decks.values_mut().filter(|deck| deck.art_index == Some(index)) {
                                        deck.artwork = Some(bytes.clone());
                                        let _ = feedback.send(Feedback::Deck(deck.clone()));
                                    }
                                    let _ = feedback.send(Feedback::Artwork { index, bytes });
                                }
                            }
                            Some(Decoded::Library(update)) => {
                                heard_at = Instant::now();
                                silence = SILENCE;
                                if let Some(row) = update.selected {
                                    tracing::debug!(
                                        target: "s8_browse",
                                        row,
                                        callback_to_decode_us = ?received_at.map(|at| at.elapsed().as_micros()),
                                        "djay selection received"
                                    );
                                }
                                let _ = feedback.send(Feedback::Library(update));
                            }
                            _ => {}
                        }
                    }
                }
            },
            default(Duration::from_millis(10)) => (),
        }
    }
    Ok(())
}

fn ensure_system_one_endpoints_available(input: &MidiInput, output: &MidiOutput) -> Result<()> {
    let names = input
        .ports()
        .into_iter()
        .filter_map(|port| input.port_name(&port).ok())
        .chain(
            output
                .ports()
                .into_iter()
                .filter_map(|port| output.port_name(&port).ok()),
        );
    for name in names {
        let normalized = name.to_ascii_lowercase();
        if normalized == "rane system one port 2"
            || (normalized.starts_with("rane system one ")
                && (normalized.ends_with(" 1") || normalized.ends_with(" 2")))
        {
            bail!(
                "MIDI endpoint '{name}' already exists. Disconnect SYSTEM ONE or close the other bridge before connecting."
            );
        }
    }
    Ok(())
}

fn decode_feedback(bytes: &[u8]) -> Option<Feedback> {
    if bytes.len() < 3 {
        return None;
    }
    let status = bytes[0] & 0xF0;
    let channel = bytes[0] & 0x0F;
    let value = bytes[2];
    let cc = bytes[1];
    let deck = usize::from(channel);
    if status == 0xb0 && channel == 14 && (32..48).contains(&cc) {
        let index = usize::from(cc - 32);
        return Some(Feedback::StemSolo {
            deck: index / 4,
            stem: index % 4,
            enabled: value != 0,
        });
    }
    if status == 0xB0 && channel == 15 && (48..80).contains(&cc) {
        let index = usize::from(cc - 48);
        return Some(Feedback::ScheduledHotCue {
            deck: index / 8,
            pad: index % 8,
            active: value != 0,
        });
    }
    if status == 0xB0 && channel == 15 && (16..=19).contains(&cc) {
        return Some(Feedback::MixerFilter {
            channel: usize::from(cc - 16),
            enabled: value != 0,
        });
    }
    if status == 0xB0 && channel == 0 && (16..=19).contains(&cc) {
        return Some(Feedback::MixerCue {
            channel: usize::from(cc - 16),
            enabled: value != 0,
        });
    }
    if matches!(status, 0x80 | 0x90 | 0xB0) && channel == 4 && cc < 48 {
        return Some(Feedback::LooperSample {
            track: usize::from(cc / 6),
            sample: usize::from(cc % 6),
            playing: status != 0x80 && value != 0,
        });
    }
    if status == 0xB0 && channel == 4 && (48..56).contains(&cc) {
        return Some(Feedback::LooperVolume { track: usize::from(cc - 48), value: f32::from(value) / 127.0 });
    }
    if deck >= 4 {
        return None;
    }
    if status == 0xB0 && deck >= 2 && cc == 29 && value != 0 {
        return Some(Feedback::TrackLoaded { deck });
    }
    if status == 0xB0 && deck >= 2 && cc == 45 {
        return Some(Feedback::DeckProgress { deck, position: f64::from(value) / 127.0 });
    }
    if deck >= 2 && matches!(status, 0x80 | 0x90 | 0xB0) && (8..=15).contains(&cc) {
        return Some(Feedback::HotCue { deck, pad: cc - 8, active: status != 0x80 && value != 0 });
    }
    let bright = |on| if on { LedValue::Single(255) } else { LedValue::Off };
    if status == 0xB0 {
        let (name, value) = match cc {
            115 | 116 if cc == 115 + channel % 2 => return Some(Feedback::Meter { deck: channel, value }),
            64..=67 => (["on_1", "on_2", "on_3", "on_4"][usize::from(cc - 64)], bright(value == 0)),
            83..=85 => (["fx_2", "fx_3", "fx_4"][usize::from(cc - 83)],
                if value == 0 { LedValue::Dim } else { LedValue::Bright }),
            112 => ("flux", bright(value != 0)),
            0..=2 => (["play", "cue", "sync_green"][usize::from(cc)], bright(value != 0)),
            _ => return None,
        };
        return Some(Feedback::Led { deck, name, value });
    }
    if matches!(status, 0x80 | 0x90) && cc <= 2 {
        let name = ["play", "cue", "sync_green"][usize::from(cc)];
        return Some(Feedback::Led { deck, name, value: bright(status == 0x90 && value != 0) });
    }
    None
}

#[cfg(test)]
mod feedback_tests {
    use super::*;

    #[test]
    fn stem_solo_feedback_routes_to_the_correct_deck_and_stem() {
        assert!(matches!(decode_feedback(&[0xbe, 47, 127]), Some(Feedback::StemSolo {
            deck: 3, stem: 3, enabled: true,
        })));
    }

    #[test]
    fn headphone_cue_and_filter_use_distinct_midi_channels() {
        for (channel, suffix) in ["a", "b", "c", "d"].into_iter().enumerate() {
            for enabled in [true, false] {
                let cue = crate::mapping::button_message(&format!("mixer_cue_{suffix}"), enabled).unwrap();
                let filter = crate::mapping::button_message(&format!("mixer_filter_on_{suffix}"), enabled).unwrap();
                assert!(matches!(decode_feedback(&cue), Some(Feedback::MixerCue {
                    channel: received, enabled: value
                }) if received == channel && value == enabled));
                assert!(matches!(decode_feedback(&filter), Some(Feedback::MixerFilter {
                    channel: received, enabled: value
                }) if received == channel && value == enabled));
            }
        }
    }

    #[test]
    fn scheduled_hot_cue_feedback_keeps_deck_and_pad() {
        assert!(matches!(
            decode_feedback(&[0xbf, 79, 127]),
            Some(Feedback::ScheduledHotCue { deck: 3, pad: 7, active: true })
        ));
        assert!(matches!(
            decode_feedback(&[0xbf, 79, 0]),
            Some(Feedback::ScheduledHotCue { deck: 3, pad: 7, active: false })
        ));
    }

    #[test]
    fn alternate_decks_keep_their_own_feedback_channels() {
        assert!(matches!(decode_feedback(&[0xb2, 115, 63]), Some(Feedback::Meter { deck: 2, value: 63 })));
        assert!(matches!(decode_feedback(&[0xb3, 116, 63]), Some(Feedback::Meter { deck: 3, value: 63 })));
        assert!(matches!(decode_feedback(&[0xb3, 1, 127]), Some(Feedback::Led { deck: 3, name: "cue", value: LedValue::Single(255) })));
    }
}
