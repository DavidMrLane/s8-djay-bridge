use anyhow::{Context, Result};
use controller::Controller;
use crossbeam_channel::{bounded, unbounded};
use encdr::{Encdr, EncdrConfig, Event, LedValue};
use std::{thread, time::Duration};

const HOT_CUE_HOLD: Duration = Duration::from_millis(500);
use crate::{
    controller::{self, PadMode},
    mapping, midi, performer, skia_screen, telemetry, track_comments,
};
mod feedback;
pub(crate) mod mixer;
mod pads;
mod playback;
mod state;
mod touch_strip;
use feedback::*;
use mixer::*;
use pads::*;
use playback::*;
use state::*;
use touch_strip::TouchStrip;

use std::{collections::HashMap, time::Instant};
mod browser;
mod decks_cd;
mod incoming;
mod input;
mod looper;
use decks_cd::DecksCdState;
use looper::LooperState;
const MIXER_CUES: [&str; 4] = ["mixer_cue_a", "mixer_cue_b", "mixer_cue_c", "mixer_cue_d"];
const MIXER_FILTERS: [&str; 4] = [
    "mixer_filter_on_a",
    "mixer_filter_on_b",
    "mixer_filter_on_c",
    "mixer_filter_on_d",
];
const MIXER_FADERS: [&str; 4] = [
    "mixer_fader_a",
    "mixer_fader_b",
    "mixer_fader_c",
    "mixer_fader_d",
];
struct Bridge {
    sides: [SideState; 2],
    decks: [DeckState; 4],
    channels: [MixerChannelState; 4],
    trace_needle_drop: bool,
    held_deck_buttons: HeldButtons,
    shifted_hot_cues: HashMap<&'static str, (u8, usize, Option<Instant>)>,
    deck_leds: [HashMap<&'static str, LedValue>; 4],
    pending_track_load: [Option<(telemetry::LibraryRow, Option<encdr_skia::Image>)>; 4],
    mixer_vu_payload: [u8; 73],
    last_control: Option<[bool; 2]>,
    mixer_ready_at: Instant,
    mixer_dirty: bool,
    mixer_mode_initialized: bool,
    last_browse_frame: Option<(Option<u32>, Option<u32>)>,
    last_library_viewport: Option<(u32, Instant)>,
    sort_refresh: bool,
    pending_folder_entry: Option<(usize, u32, Instant)>,
    folder_scroll_side: u8,
    trace_preview_scrub: bool,
    trace_channel_b: bool,
    trace_crossfader: bool,
    last_crossfader_cc: Option<u8>,
    last_channel_b_trace: Option<Instant>,
    channel_b_peak: u8,
    channel_b_samples: u32,
    ui: skia_screen::ScreenState,
    tx: crossbeam_channel::Sender<Vec<u8>>,
    devices: [encdr::DeviceId; 2],
    controller: Controller,
    encdr: Encdr,
    deleted_hot_cues: [u8; 4],
    looper: LooperState,
    decks_cd: DecksCdState,
}
pub(crate) fn run() -> Result<()> {
    // The stock mapping has Up/Down buttons. CC71 is only available
    // on the rotary-enabled mappings used by the controller launcher.
    let rotary_fallback = std::env::args_os().any(|arg| arg == "--system-one-browse");
    let direct_browse = !rotary_fallback
        && (std::env::args_os().any(|arg| arg == "--direct-browse")
            || std::env::var("S8_DIRECT_BROWSE").as_deref() == Ok("1"));
    let legacy_rotary = !rotary_fallback
        && !direct_browse
        && std::env::var("S8_ROTARY_BROWSE").as_deref() == Ok("1");
    let rotary_browse = rotary_fallback || legacy_rotary;
    let system_one_browse = !direct_browse && !legacy_rotary;
    if std::env::args_os().any(|arg| arg == "--check-browse-mode") {
        eprintln!(
            "SYSTEM ONE selection={system_one_browse}, CC71={rotary_browse}, single buttons={direct_browse}"
        );
        return Ok(());
    }
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let (tx, rx) = unbounded::<Vec<u8>>();
    let (state_tx, state_rx) = unbounded::<midi::Feedback>();
    let (ready_tx, ready_rx) = bounded::<Result<(), String>>(1);

    // MIDI connection objects remain on their owning threads: CoreMIDI handles are !Sync.
    let midi_tx = rx.clone();
    let worker_ready = ready_tx.clone();
    thread::Builder::new()
        .name("midi-ports".into())
        .spawn(move || {
            if let Err(error) = midi::run_ports(midi_tx, state_tx, worker_ready.clone()) {
                eprintln!("MIDI bridge stopped: {error:#}");
                let _ = worker_ready.send(Err(format!("{error:#}")));
            }
        })?;

    ready_rx
        .recv()
        .context("waiting for MIDI virtual ports")?
        .map_err(anyhow::Error::msg)
        .context("initializing CoreMIDI virtual ports")?;

    let mut encdr = Encdr::new(EncdrConfig {
        descriptor_dirs: vec![format!("{}/descriptors", env!("CARGO_MANIFEST_DIR"))],
        supported_controllers: Some(Controller::filter()),
        ..EncdrConfig::default()
    })
    .context("initializing encdr")?;
    let mut device = encdr
        .wait_for_controller(Controller::filter())
        .context("waiting for a Kontrol S8, S5, or D2")?;
    let mut controller = Controller::from_device(device);
    let mut devices = [device; 2];
    if controller == Controller::D2 {
        encdr.scan().context("checking for a second Kontrol D2")?;
        let mut d2s: Vec<_> = encdr
            .connected_devices()
            .into_iter()
            .filter(|id| id.vendor_id() == 0x17cc && id.product_id() == 0x1400)
            .collect();
        d2s.sort_by_key(|id| id.to_string());
        if let [left, right, ..] = d2s.as_slice() {
            devices = [*left, *right];
            if std::env::var_os("S8_SWAP_D2_SIDES").as_deref() == Some(std::ffi::OsStr::new("1")) {
                devices.swap(0, 1);
            }
            device = devices[0];
            controller = Controller::D2Pair;
        }
    }

    let mut views = skia_screen::ScreenState::create_views(&encdr, devices, controller)
        .map_err(anyhow::Error::msg)
        .context("creating controller screen views")?;
    let events = encdr.events().clone();
    let mut ui = skia_screen::ScreenState::default();
    ui.system_one_browse = system_one_browse;
    ui.direct_browse = direct_browse;
    ui.rotary_browse = rotary_browse;
    let (comments_tx, comments_rx) = bounded(1);
    thread::spawn(move || {
        let _ = comments_tx.send(track_comments::load());
    });
    let sides: [SideState; 2] = Default::default();
    let decks: [DeckState; 4] = Default::default();
    let channels: [MixerChannelState; 4] = std::array::from_fn(|_| MixerChannelState {
        software: true,
        ..Default::default()
    });
    let trace_needle_drop = std::env::var_os("S8_TRACE_NEEDLE_DROP").is_some();
    let held_deck_buttons = HeldButtons::default();
    let shifted_hot_cues =
        std::collections::HashMap::<&str, (u8, usize, Option<std::time::Instant>)>::new();
    let deck_leds = std::array::from_fn::<_, 4, _>(|_| std::collections::HashMap::new());
    let pending_track_load = std::array::from_fn::<_, 4, _>(|_| None);
    let mut mixer_vu_payload = [0u8; 73];
    // Traktor's captured 74-byte 0x82 reports use this trailer byte as part of
    // the frame accepted by the S8 mixer LED controller.
    mixer_vu_payload[72] = 0x7f;
    // Diagnostic comparison with the captured mixer report that lit channel B.
    // These bytes control the FX, Snap and Quantize indicators.
    if std::env::var_os("S8_VU_CAPTURE_BASELINE").is_some() {
        mixer_vu_payload[44..54]
            .copy_from_slice(&[0x14, 0x14, 0x14, 0x14, 0x14, 0x7f, 0x14, 0x14, 0x14, 0x14]);
        eprintln!("Using captured mixer FX/Snap/Quantize bytes for VU diagnosis.");
    }
    let last_control = None;
    let mixer_ready_at = std::time::Instant::now();
    let mixer_dirty = true;
    let mixer_mode_initialized = false;
    let last_browse_frame = None;
    let last_library_viewport: Option<(u32, std::time::Instant)> = None;
    let sort_refresh = false;
    let pending_folder_entry: Option<(usize, u32, std::time::Instant)> = None;
    let folder_scroll_side = 0;
    let trace_preview_scrub = std::env::var_os("S8_TRACE_PREVIEW_SCRUB").is_some();

    let trace_channel_b = std::env::var_os("S8_TRACE_CHANNEL_B").is_some();
    let trace_crossfader = std::env::var_os("S8_TRACE_CROSSFADER").is_some();
    let last_crossfader_cc = None;
    let last_channel_b_trace = None;
    let channel_b_peak = 0;
    let channel_b_samples = 0;
    eprintln!(
        "Connected to {} ({device:?}); MIDI ports are active.",
        controller.name()
    );
    if controller == Controller::D2Pair {
        eprintln!("D2 left A/C: {}. D2 right B/D: {}.", devices[0], devices[1]);
    }
    let mut bridge = Bridge {
        sides,
        decks,
        channels,
        trace_needle_drop,
        held_deck_buttons,
        shifted_hot_cues,
        deck_leds,
        pending_track_load,
        mixer_vu_payload,
        last_control,
        mixer_ready_at,
        mixer_dirty,
        mixer_mode_initialized,
        last_browse_frame,
        last_library_viewport,
        sort_refresh,
        pending_folder_entry,
        folder_scroll_side,
        trace_preview_scrub,
        trace_channel_b,
        trace_crossfader,
        last_crossfader_cc,
        last_channel_b_trace,
        channel_b_peak,
        channel_b_samples,
        ui,
        tx,
        devices,
        controller,
        encdr,
        deleted_hot_cues: [0; 4],
        looper: LooperState::default(),
        decks_cd: DecksCdState::default(),
    };
    loop {
        let tick_started = std::time::Instant::now();
        bridge.deleted_hot_cues = [0_u8; 4];
        if let Ok(comments) = comments_rx.try_recv() {
            bridge.ui.track_comments = comments;
        }
        let side_control = bridge.devices.map(|id| bridge.encdr.has_control(id));
        let has_control = side_control[0] || side_control[1];

        bridge.sync_control(side_control, has_control);
        bridge.process_input(&events, side_control);
        bridge.tick_controls();
        bridge.tick_looper();
        bridge.tick_decks_cd();
        bridge.process_feedback(&state_rx, has_control);
        bridge.tick_browser();
        bridge.refresh_leds(side_control, has_control);
        bridge.draw(&mut views, tick_started)?;
        thread::sleep(Duration::from_micros(16_667).saturating_sub(tick_started.elapsed()));
    }
}
impl Bridge {
    fn sync_control(&mut self, side_control: [bool; 2], has_control: bool) {
        let device = self.devices[0];
        let screen_count = self.controller.screen_count();
        if self.last_control != Some(side_control) {
            eprintln!(
                "Encdr {} control ownership: {side_control:?}",
                self.controller.name()
            );
            for side in 0..screen_count {
                if !side_control[side] {
                    self.sides[side].shift = false;
                    self.sides[side].bpm_steps = None;
                    self.shifted_hot_cues
                        .retain(|_, (_, held_side, _)| *held_side != side);
                }
            }
            for item in &mut self.channels {
                item.mode_pressed = false;
            }
            for item in &mut self.channels {
                item.shifted_filter_pressed = false;
            }
            for item in &mut self.sides {
                item.dismissed_load_warning = false;
            }
            for item in &mut self.sides {
                item.retry_load_after_pause = false;
            }
            if has_control {
                if self.controller == Controller::S8 && !self.mixer_mode_initialized {
                    self.encdr
                        .set_led(device, "mixer_software_channels", LedValue::Bright);
                    self.mixer_mode_initialized = true;
                }
                for item in &mut self.sides {
                    item.loop_led_steps = None;
                }
                for item in &mut self.sides {
                    item.touchstrip_led_positions = None;
                }
                for item in &mut self.sides {
                    item.browser_exit_leds = None;
                }
                for item in &mut self.sides {
                    item.sort_leds = None;
                }
                for item in &mut self.sides {
                    item.displayed_pads = None;
                }
                if self.controller == Controller::S8
                    && std::env::var_os("S8_VU_STARTUP_CAPTURE").is_some()
                {
                    self.encdr
                        .set_led(device, "mixer_startup_capture", LedValue::Single(1));
                }
                // The per-channel mode report enables the meters. The global
                // F3 01 report reverses the hardware Cue and Filter indicators.
                self.mixer_ready_at = std::time::Instant::now() + Duration::from_millis(500);
                self.mixer_dirty = true;
                for (channel, &name) in MIXER_FILTERS.iter().enumerate() {
                    if self.channels[channel].software
                        && let Some(value) = self.channels[channel].filter_leds
                    {
                        self.encdr.reassert_led(device, name, value);
                    }
                }
                for (index, &active) in self.ui.active_decks[..screen_count].iter().enumerate() {
                    if !side_control[index] {
                        continue;
                    }
                    let device = self.devices[index];
                    let group = self.controller.deck_led_group(index);
                    update_pad_mode_leds(&self.encdr, device, group, self.decks[active].pad_mode);
                    update_deck_layer_led(&self.encdr, device, self.controller, index, active);
                    self.encdr.set_led_in_group(
                        device,
                        group,
                        "shift",
                        if self.sides[index].shift {
                            LedValue::Bright
                        } else {
                            LedValue::Dim
                        },
                    );
                }
            }
            self.last_control = Some(side_control);
        }
    }
    fn tick_controls(&mut self) {
        for (cc, side, started) in self.shifted_hot_cues.values_mut() {
            if started.is_some_and(|time| time.elapsed() >= HOT_CUE_HOLD) {
                if self.sides[*side].shift {
                    send_hot_cue_action(&self.tx, *cc + 32);
                    let pad = *cc - 48;
                    self.deleted_hot_cues[usize::from(pad / 8)] |= 1 << (pad % 8);
                }
                *started = None;
            }
        }

        // Send one fine action per tick so djay can process each shifted step.
        for (side, pending) in self
            .sides
            .iter_mut()
            .map(|side| &mut side.bpm_steps)
            .enumerate()
        {
            if let Some((deck, note, count)) = *pending {
                *pending = None;
                if self.ui.active_decks[side] == deck
                    && self.ui.deck_adjustment[side] == Some(skia_screen::DeckAdjustment::Bpm)
                {
                    tracing::trace!(target: "s8_bpm", deck = deck + 1, note, remaining = count, "Sending fine tempo action");
                    let _ = self.tx.send(vec![0x9f, note, 127]);
                    let _ = self.tx.send(vec![0x8f, note, 0]);
                    if count > 1 {
                        *pending = Some((deck, note, count - 1));
                    }
                }
            }
        }

        for (index, strip) in self
            .sides
            .iter_mut()
            .map(|side| &mut side.strip)
            .enumerate()
        {
            if let Some(message) = strip.midi_message(
                self.ui.active_decks[index] as u8,
                &self.ui.decks[self.ui.active_decks[index]],
            ) {
                if self.trace_needle_drop && strip.needle_drop {
                    eprintln!(
                        "S8 needle drop: deck={} strip={}/{} target={:.3}%",
                        index + 1,
                        strip.position,
                        TouchStrip::POSITION_MAX,
                        strip.needle_drop_position() * 100.0,
                    );
                }
                let _ = self.tx.send(message);
            }
        }
    }
    fn refresh_leds(&mut self, side_control: [bool; 2], has_control: bool) {
        let device = self.devices[0];
        if has_control {
            feedback::refresh(
                &self.encdr,
                self.controller,
                &self.ui,
                &mut self.sides,
                &mut self.decks,
                self.devices,
                side_control,
                self.trace_needle_drop,
                self.looper.page,
            );
            for side in 0..self.controller.screen_count() {
                if side_control[side]
                    && let Some(value) = self.looper_freeze_led(side)
                {
                    self.encdr.set_led_in_group(
                        self.devices[side],
                        self.controller.deck_led_group(side),
                        "freeze_blue",
                        value,
                    );
                }
            }
        }

        // Both mixers use C/A/B/D order. Only send the 44 meter bytes to
        // the S5, preserving its cue and filter LEDs in the same report.
        if self.controller == Controller::S5 && has_control && self.mixer_dirty {
            self.encdr.set_led_strip_in_group(
                device,
                "mixer",
                "channel_meters",
                &self.mixer_vu_payload[..44],
            );
            self.mixer_dirty = false;
        }
        // The hardware-confirmed replay waits after enabling mixer mode.
        if self.controller == Controller::S8
            && has_control
            && self.mixer_dirty
            && std::time::Instant::now() >= self.mixer_ready_at
        {
            let mut payload = self.mixer_vu_payload;
            for (deck, software) in self
                .channels
                .iter()
                .map(|channel| channel.software)
                .enumerate()
            {
                if !software {
                    update_mixer_vu_payload(&mut payload, deck as u8, 0);
                }
            }
            self.encdr.set_led_strip_in_group(
                device,
                "mixer_vu_runtime",
                "mixer_vu_payload",
                &payload,
            );
            self.mixer_dirty = false;
        }
    }
    fn draw(
        &mut self,
        views: &mut skia_screen::ControllerScreens,
        tick_started: Instant,
    ) -> Result<()> {
        let screen_count = self.controller.screen_count();

        // Avoid queuing stale selection highlights behind the frame being sent.
        let backlog_limit = usize::from(!self.ui.browser_screens.contains(&true));
        if self.devices[..screen_count]
            .iter()
            .any(|&id| self.encdr.screen_backlog(id) <= backlog_limit)
        {
            for index in 0..2 {
                self.ui.loop_overlays[index] = !self.sides[index].shift
                    && (self.sides[index].loop_touched
                        || self.sides[index]
                            .loop_adjusted_at
                            .is_some_and(|time| time.elapsed() < Duration::from_millis(850)));
            }
            self.ui
                .draw(views, &self.encdr, backlog_limit)
                .map_err(anyhow::Error::msg)
                .context("drawing controller screens")?;
            if self.ui.browser_screens.contains(&true) {
                let highlight = self.ui.browser_highlight();
                let frame = (self.ui.library.selected, highlight);
                if self.last_browse_frame != Some(frame) {
                    tracing::debug!(
                        target: "s8_browse", confirmed = ?frame.0, ?highlight,
                        total_rows = ?self.ui.library.row_count,
                        cached_rows = self.ui.library.rows.len(),
                        last_cached_row = ?self.ui.library.rows.last().map(|row| row.id),
                        tick_ms = tick_started.elapsed().as_millis(), "Browse frame submitted"
                    );
                    self.last_browse_frame = Some(frame);
                }
            } else {
                self.last_browse_frame = None;
            }
        }
        Ok(())
    }
}
