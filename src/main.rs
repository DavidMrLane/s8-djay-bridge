mod controller;
mod mapping;
mod midi;
mod performer;
mod skia_screen;
mod telemetry;
mod track_comments;

use anyhow::{Context, Result};
use crossbeam_channel::{bounded, unbounded};
use controller::Controller;
use encdr::{Encdr, EncdrConfig, Event, LedValue};
use std::{thread, time::Duration};

const HOT_CUE_HOLD: Duration = Duration::from_millis(500);
const STEM_PAD_MODE: u8 = 4;

fn main() -> Result<()> {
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
        let mut d2s: Vec<_> = encdr.connected_devices().into_iter()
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
    let screen_count = controller.screen_count();
    let mut views = skia_screen::ScreenState::create_views(&encdr, devices, controller)
        .map_err(anyhow::Error::msg)
        .context("creating controller screen views")?;
    let events = encdr.events().clone();
    let mut ui = skia_screen::ScreenState::default();
    let (comments_tx, comments_rx) = bounded(1);
    thread::spawn(move || {
        let _ = comments_tx.send(track_comments::load());
    });
    let mut shift = [false; 2];
    let mut bpm_steps: [Option<(usize, u8, u32)>; 2] = [None; 2];
    let mut loop_touched = [false; 2];
    let mut loop_adjusted_at = [None; 2];
    let mut touch_strips: [TouchStrip; 2] = std::array::from_fn(|_| TouchStrip::default());
    let trace_needle_drop = std::env::var_os("S8_TRACE_NEEDLE_DROP").is_some();
    let mut pad_mode = [0; 4];
    let mut held_deck_buttons = std::collections::HashMap::<&str, Vec<u8>>::new();
    let mut shifted_hot_cues = std::collections::HashMap::<
        &str, (u8, usize, Option<std::time::Instant>),
    >::new();
    let mut deck_leds = std::array::from_fn::<_, 4, _>(|_| std::collections::HashMap::new());
    let mut browse_press_cc = [None; 2];
    let mut deck_playing = [false; 4];
    let mut deck_has_track_telemetry = [false; 4];
    let mut pending_track_load = std::array::from_fn::<_, 4, _>(|_| None);
    let mut hotcue_feedback = [0_u8; 4];
    let mut scheduled_hot_cues = [[None; 8]; 4];
    let mut displayed_pads = [None; 2];
    let mut dismissed_load_warning = [false; 2];
    let mut retry_load_after_pause = [false; 2];
    let mut performer_motion_at = [None; 4];
    let mut deck_titles: [Option<String>; 4] = [None, None, None, None];
    let mut waiting_for_playback = [false; 4];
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
    let mut last_control = None;
    let mut mixer_ready_at = std::time::Instant::now();
    let mut mixer_dirty = true;
    let mut mixer_software = [true; 4];
    let mut mixer_mode_pressed = [false; 4];
    let mut mixer_mode_initialized = false;
    const MIXER_CUES: [&str; 4] = ["mixer_cue_a", "mixer_cue_b", "mixer_cue_c", "mixer_cue_d"];
    let mut mixer_cue_enabled = [None; 4];
    const MIXER_FILTERS: [&str; 4] = [
        "mixer_filter_on_a", "mixer_filter_on_b", "mixer_filter_on_c", "mixer_filter_on_d",
    ];
    let mut mixer_filter_leds = [None; 4];
    let mut shifted_filter_pressed = [false; 4];
    const MIXER_FADERS: [&str; 4] = [
        "mixer_fader_a", "mixer_fader_b", "mixer_fader_c", "mixer_fader_d",
    ];
    let mut software_fader_levels = [None; 4];
    let mut meter_seen = [false; 4];
    let mut loop_led_steps = [None; 2];
    let mut touchstrip_led_positions = [None; 2];
    let mut browser_exit_leds = [None; 2];
    let mut last_browse_frame = None;
    let mut last_library_viewport: Option<(u32, std::time::Instant)> = None;
    let mut sort_knob_touched = [false; 2];
    let mut sort_menu_until = [None; 2];
    let mut sort_knob_delta = [0.0_f32; 2];
    let mut sort_leds = [None; 2];
    let mut sort_refresh = false;
    let mut pending_folder_entry: Option<(usize, u32, std::time::Instant)> = None;
    let mut folder_scroll_side = 0;
    let mut preview_scrub = [0.0_f32; 2];
    let mut preview_scrub_sent_at = [None; 2];
    let trace_preview_scrub = std::env::var_os("S8_TRACE_PREVIEW_SCRUB").is_some();
    let mut stem_leds = [[LedValue::Off; 4]; 4];
    let mut stem_solo_leds = [[false; 4]; 4];
    let trace_channel_b = std::env::var_os("S8_TRACE_CHANNEL_B").is_some();
    let trace_crossfader = std::env::var_os("S8_TRACE_CROSSFADER").is_some();
    let mut last_crossfader_cc = None;
    let mut last_channel_b_trace = None;
    let mut channel_b_peak = 0;
    let mut channel_b_samples = 0;
    eprintln!("Connected to {} ({device:?}); MIDI ports are active.", controller.name());
    if controller == Controller::D2Pair {
        eprintln!("D2 left A/C: {}. D2 right B/D: {}.", devices[0], devices[1]);
    }

    loop {
        let tick_started = std::time::Instant::now();
        let mut deleted_hot_cues = [0_u8; 4];
        if let Ok(comments) = comments_rx.try_recv() {
            ui.track_comments = comments;
        }
        let side_control = devices.map(|id| encdr.has_control(id));
        let has_control = side_control[0] || side_control[1];
        if last_control != Some(side_control) {
            eprintln!("Encdr {} control ownership: {side_control:?}", controller.name());
            for side in 0..screen_count {
                if !side_control[side] {
                    shift[side] = false;
                    bpm_steps[side] = None;
                    shifted_hot_cues.retain(|_, (_, held_side, _)| *held_side != side);
                }
            }
            mixer_mode_pressed = [false; 4];
            shifted_filter_pressed = [false; 4];
            dismissed_load_warning = [false; 2];
            retry_load_after_pause = [false; 2];
            if has_control {
                if controller == Controller::S8 && !mixer_mode_initialized {
                    encdr.set_led(device, "mixer_software_channels", LedValue::Bright);
                    mixer_mode_initialized = true;
                }
                loop_led_steps = [None; 2];
                touchstrip_led_positions = [None; 2];
                browser_exit_leds = [None; 2];
                sort_leds = [None; 2];
                displayed_pads = [None; 2];
                if controller == Controller::S8 && std::env::var_os("S8_VU_STARTUP_CAPTURE").is_some() {
                    encdr.set_led(device, "mixer_startup_capture", LedValue::Single(1));
                }
                // The per-channel mode report enables the meters. The global
                // F3 01 report reverses the hardware Cue and Filter indicators.
                mixer_ready_at = std::time::Instant::now() + Duration::from_millis(500);
                mixer_dirty = true;
                for (channel, &name) in MIXER_FILTERS.iter().enumerate() {
                    if mixer_software[channel] && let Some(value) = mixer_filter_leds[channel] {
                        encdr.reassert_led(device, name, value);
                    }
                }
                for (index, &active) in ui.active_decks[..screen_count].iter().enumerate() {
                    if !side_control[index] {
                        continue;
                    }
                    let device = devices[index];
                    let group = controller.deck_led_group(index);
                    update_pad_mode_leds(&encdr, device, group, pad_mode[active]);
                    update_deck_layer_led(&encdr, device, controller, index, active);
                    encdr.set_led_in_group(
                        device,
                        group,
                        "shift",
                        if shift[index] {
                            LedValue::Bright
                        } else {
                            LedValue::Dim
                        },
                    );
                }
            }
            last_control = Some(side_control);
        }
        while let Ok(event) = events.try_recv() {
            let device = event.device_id();
            let Some(side) = devices[..screen_count].iter().position(|&id| id == device) else {
                continue;
            };
            let has_control = side_control[side];
            // Reconcile Shift from its report byte if encdr missed the button
            // edge. Other controls share the byte, so mask off their bits.
            let event = match event {
                Event::Slider { device, name, value }
                    if matches!(name, "left_shift_report" | "right_shift_report") =>
                {
                    let side = usize::from(name == "right_shift_report");
                    let pressed = value as u8 & 0x80 != 0;
                    tracing::trace!(target: "s8_bpm", side = side + 1, pressed, raw = value as u8, "S8 Shift report");
                    if shift[side] == pressed {
                        continue;
                    }
                    let name = if side == 0 { "left_shift" } else { "right_shift" };
                    Event::Button { device, name, pressed }
                }
                event => event,
            };
            match event {
                Event::Slider { name, value, .. } => {
                    let name = controller.input_name(name, side);
                    if mixer_channel_index(name, "mixer_")
                        .is_some_and(|channel| !mixer_software[channel])
                    {
                        continue;
                    }
                    if let Some(channel) = MIXER_FADERS.iter().position(|&fader| fader == name) {
                        software_fader_levels[channel] = Some(value);
                    }
                    let strip = match name {
                        "left_touchstrip" => Some(0),
                        "right_touchstrip" => Some(1),
                        _ => None,
                    };
                    if let Some(index) = strip {
                        let strip = &mut touch_strips[index];
                        let position = TouchStrip::decode_position(value);
                        let touched = position != 0;
                        if strip.touched != touched {
                            if trace_needle_drop && (shift[index] || strip.needle_drop) {
                                eprintln!(
                                    "S8 needle drop touch: deck={} touched={touched}",
                                    index + 1
                                );
                            }
                            // Flush the last scrub sample before discarding the idle reading.
                            if !touched
                                && strip.scrub_origin.is_some()
                                && let Some(message) =
                                    strip.midi_message(ui.active_decks[index] as u8, &ui.decks[ui.active_decks[index]])
                            {
                                let _ = tx.send(message);
                            }
                            strip.touched = touched;
                            strip.previous = None;
                            strip.scrub_origin = None;
                            strip.needle_drop = touched && shift[index];
                        }
                        strip.position = position;
                        if trace_needle_drop && shift[index] {
                            eprintln!(
                                "S8 strip sample: deck={} raw=0x{position:03x} touched={touched}",
                                index + 1
                            );
                        }
                        if strip.touched
                            && !strip.needle_drop
                            && strip.previous.is_none()
                            && ui.decks[ui.active_decks[index]].velocity == Some(0.0)
                        {
                            if let Some(message) = strip.midi_message(ui.active_decks[index] as u8, &ui.decks[ui.active_decks[index]])
                            {
                                let _ = tx.send(message);
                            }
                        }
                    } else if let Some(mut message) = mapping::slider_message(&name, value) {
                        if controller == Controller::S5 && name == "crossfader" {
                            message[2] = (value.clamp(0.0, 1.0) * 127.0).round() as u8;
                        }
                        if name.starts_with("left_") || name.starts_with("right_") {
                            let active = ui.active_decks[usize::from(message[0] & 1)] as u8;
                            message[0] = 0xb0 | active;
                            if controller == Controller::D2 && name.starts_with("left_fader_") && active % 2 == 1 {
                                message[1] += 4;
                            }
                        }
                        if trace_crossfader && name == "crossfader"
                            && last_crossfader_cc != Some(message[2])
                        {
                            eprintln!("S8 crossfader: raw={value:.0} MIDI CC {}={}", message[1], message[2]);
                            last_crossfader_cc = Some(message[2]);
                        }
                        if matches!(name, "left_fx_dial_1" | "right_fx_dial_1") {
                            // Each djay effect slot gets its own absolute Dry/Wet CC.
                            for cc in [117, 118] {
                                let _ = tx.send(vec![message[0], cc, message[2]]);
                            }
                        }
                        let _ = tx.send(message);
                    }
                }
                Event::Touch { name, touched, .. } => match controller.input_name(name, side) {
                    "left_loop_touch" => loop_touched[0] = touched,
                    "right_loop_touch" => loop_touched[1] = touched,
                    name @ ("left_screen_encoder_touch_1" | "right_screen_encoder_touch_1") => {
                        let side = usize::from(name == "right_screen_encoder_touch_1");
                        sort_knob_touched[side] = touched;
                        if ui.browser_screens[side] && ui.has_track_list() {
                            sort_menu_until[side] = Some(std::time::Instant::now() + Duration::from_millis(1000));
                            ui.browser_sort_menu[side] = true;
                        }
                    }
                    _ => {}
                },
                Event::Button { name, pressed, .. } => {
                    let name = controller.input_name(name, side);
                    let name = match name {
                        "left_screen_left_1" if controller == Controller::S5 && ui.browser_screens[0] => "left_on_1",
                        "right_screen_left_1" if controller == Controller::S5 && ui.browser_screens[1] => "right_on_1",
                        "left_screen_right_4" if controller == Controller::S5 && ui.browser_screens[0] => "left_on_4",
                        "right_screen_right_4" if controller == Controller::S5 && ui.browser_screens[1] => "right_on_4",
                        _ => name,
                    };
                    if let Some((side, selected)) = controller.deck_selection(name, ui.active_decks, side) {
                        if pressed && ui.active_decks[side] != selected {
                            ui.active_decks[side] = selected;
                            displayed_pads[side] = None;
                            let active = ui.active_decks[side];
                            ui.browser_screens[side] = false;
                            ui.load_warnings[side] = false;
                            ui.deck_adjustment[side] = None;
                            retry_load_after_pause[side] = false;
                            loop_adjusted_at[side] = None;
                            loop_led_steps[side] = None;
                            touch_strips[side] = TouchStrip::default();
                            touchstrip_led_positions[side] = None;
                            browser_exit_leds[side] = None;
                            if has_control {
                                let group = controller.deck_led_group(side);
                                update_deck_layer_led(&encdr, device, controller, side, active);
                                for name in ["play", "cue", "sync_green", "flux", "fx_2", "fx_3", "fx_4"] {
                                    let default = if name.starts_with("fx_") { LedValue::Dim } else { LedValue::Off };
                                    encdr.set_led_in_group(device, group, name, deck_leds[active].get(name).copied().unwrap_or(default));
                                }
                                update_pad_mode_leds(&encdr, device, group, pad_mode[active]);
                            }
                        }
                        continue;
                    }
                    if !pressed && let Some((cc, side, started)) = shifted_hot_cues.remove(name) {
                        if let Some(started) = started {
                            if started.elapsed() < HOT_CUE_HOLD {
                                send_hot_cue_action(&tx, cc);
                                let index = usize::from(cc - 48);
                                let pending = &mut scheduled_hot_cues[index / 8][index % 8];
                                *pending = pending.is_none().then(std::time::Instant::now);
                            } else if shift[side] {
                                send_hot_cue_action(&tx, cc + 32);
                                let pad = cc - 48;
                                deleted_hot_cues[usize::from(pad / 8)] |= 1 << (pad % 8);
                            }
                        }
                        continue;
                    }
                    if !pressed && let Some(mut message) = held_deck_buttons.remove(name) {
                        if message[1] == 122 {
                            browse_press_cc[usize::from(name.starts_with("right_"))] = None;
                        }
                        message[2] = 0;
                        let _ = tx.send(message);
                        continue;
                    }
                    let back = match name {
                        "left_back" | "left_screen_right_1" => Some(0),
                        "right_back" | "right_screen_right_1" => Some(1),
                        _ => None,
                    };
                    if let Some(deck) = back {
                        if pressed {
                            retry_load_after_pause[deck] = false;
                        }
                        if pressed && ui.load_warnings[deck] {
                            ui.load_warnings[deck] = false;
                            dismissed_load_warning[deck] = true;
                            continue;
                        }
                        if !pressed && std::mem::take(&mut dismissed_load_warning[deck]) {
                            continue;
                        }
                    }
                    if let Some(channel) = mixer_channel_index(name, "mixer_cue_")
                        .or_else(|| mixer_channel_index(name, "mixer_filter_on_"))
                    {
                        tracing::debug!(
                            target: "s8_mixer",
                            name, pressed, software = mixer_software[channel],
                            "S8 mixer button"
                        );
                    }
                    // Allow a Cue release through if the channel switched modes
                    // while the button was held.
                    if pressed
                        && mixer_channel_index(name, "mixer_cue_")
                            .is_some_and(|channel| !mixer_software[channel])
                    {
                        continue;
                    }
                    if let Some(channel) = mixer_channel_index(name, "mixer_filter_on_") {
                        if mixer_software[channel] {
                            let shifted = if pressed {
                                shifted_filter_pressed[channel] = shift.contains(&true);
                                shifted_filter_pressed[channel]
                            } else {
                                std::mem::take(&mut shifted_filter_pressed[channel])
                            };
                            if shifted {
                                // The S8 can change the LED locally when the
                                // button is pressed. Restore djay's state even
                                // if Shift is released before the Filter button.
                                if has_control && let Some(value) = mixer_filter_leds[channel] {
                                    encdr.reassert_led(device, name, value);
                                }
                            }
                            if pressed && shifted {
                                let cc = 20 + channel as u8;
                                let _ = tx.send(vec![0xbf, cc, 127]);
                                let _ = tx.send(vec![0xbf, cc, 0]);
                            } else if pressed {
                                for pressed in [true, false] {
                                    if let Some(message) = mapping::button_message(name, pressed) {
                                        let _ = tx.send(message);
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    let mixer_channel = match name {
                        "deck_assign_a" => Some((0, "mixer_direct_thru_a")),
                        "deck_assign_b" => Some((1, "mixer_direct_thru_b")),
                        "deck_assign_c" => Some((2, "mixer_direct_thru_c")),
                        "deck_assign_d" => Some((3, "mixer_direct_thru_d")),
                        _ => None,
                    };
                    if let Some((channel, mode_led)) = mixer_channel {
                        if controller != Controller::S8 {
                            continue;
                        }
                        let was_pressed = mixer_mode_pressed[channel];
                        mixer_mode_pressed[channel] = pressed && has_control;
                        if was_pressed && !pressed && has_control {
                            let software = !mixer_software[channel];
                            mixer_software[channel] = software;
                            tracing::debug!(target: "s8_mixer", name, software, "S8 channel mode");
                            let level = if software {
                                software_fader_levels[channel]
                            } else {
                                Some(0.0)
                            };
                            if let Some(message) = level.and_then(|level| {
                                mapping::slider_message(MIXER_FADERS[channel], level)
                            }) {
                                let _ = tx.send(message);
                            }
                            let mode = if software { LedValue::Bright } else { LedValue::Off };
                            encdr.reassert_led(device, mode_led, mode);
                            if software {
                                if let Some(value) = mixer_filter_leds[channel] {
                                    encdr.reassert_led(device, MIXER_FILTERS[channel], value);
                                }
                                if let Some(enabled) = mixer_cue_enabled[channel] {
                                    encdr.reassert_led(
                                        device,
                                        MIXER_CUES[channel],
                                        mixer_cue_led_value(enabled),
                                    );
                                }
                                mixer_ready_at =
                                    std::time::Instant::now() + Duration::from_millis(500);
                            } else if mixer_cue_enabled[channel] == Some(true) {
                                turn_off_mixer_cue(&tx, MIXER_CUES[channel]);
                            }
                            mixer_dirty = true;
                        }
                        continue;
                    }
                    let shift_button = match name {
                        "left_shift" => Some((0, controller.deck_led_group(0))),
                        "right_shift" => Some((1, controller.deck_led_group(1))),
                        _ => None,
                    };
                    if let Some((index, group)) = shift_button {
                        tracing::debug!(target: "s8_bpm", side = index + 1, pressed, "S8 Shift event");
                        if shift[index] && !pressed {
                            // Finish the detent already in flight. Discard any
                            // other coarse detents so fine adjustment can resume.
                            bpm_steps[index] = bpm_steps[index]
                                .map(|(deck, note, count)| (deck, note, count % 10))
                                .filter(|&(_, _, count)| count != 0);
                        }
                        shift[index] = pressed;
                        if has_control {
                            encdr.set_led_in_group(
                                device,
                                group,
                                "shift",
                                if pressed {
                                    LedValue::Bright
                                } else {
                                    LedValue::Dim
                                },
                            );
                        }
                    }
                    if pressed {
                        match name {
                            "left_screen_right_1" => {
                                ui.browser_screens[0] = !ui.browser_screens[0];
                                ui.deck_adjustment[0] = None;
                            }
                            "right_screen_right_1" => {
                                ui.browser_screens[1] = !ui.browser_screens[1];
                                ui.deck_adjustment[1] = None;
                            }
                            "left_screen_left_2" => {
                                ui.toggle_adjustment(0, skia_screen::DeckAdjustment::Bpm)
                            }
                            "left_screen_left_3" => {
                                ui.toggle_adjustment(0, skia_screen::DeckAdjustment::Key)
                            }
                            "right_screen_left_2" => {
                                ui.toggle_adjustment(1, skia_screen::DeckAdjustment::Bpm)
                            }
                            "right_screen_left_3" => {
                                ui.toggle_adjustment(1, skia_screen::DeckAdjustment::Key)
                            }
                            "left_screen_right_2" if !ui.browser_screens[0] => {
                                ui.adjust_detail_zoom(0, -1)
                            }
                            "left_screen_right_3" if !ui.browser_screens[0] => {
                                ui.adjust_detail_zoom(0, 1)
                            }
                            "right_screen_right_2" if !ui.browser_screens[1] => {
                                ui.adjust_detail_zoom(1, -1)
                            }
                            "right_screen_right_3" if !ui.browser_screens[1] => {
                                ui.adjust_detail_zoom(1, 1)
                            }
                            _ => {}
                        }
                    }
                    if let Some(mut message) = mapping::button_message(&name, pressed) {
                        let deck = usize::from(message[0] & 0x0f);
                        if message[1] == 0 && pressed && shift[deck] {
                            let active = ui.active_decks[deck] as u8;
                            let scheduled_play = vec![0xbf, 40 + active, 127];
                            held_deck_buttons.insert(name, scheduled_play.clone());
                            let _ = tx.send(scheduled_play);
                            continue;
                        }
                        if message[1] == 3 && ui.browser_screens[deck] {
                            if pressed {
                                pending_folder_entry = None;
                                ui.await_library_navigation(false);
                                last_library_viewport = None;
                                let _ = tx.send(telemetry::library_change_level(false));
                            }
                            continue;
                        }
                        match message[1] {
                            0 if pressed && deck < ui.load_warnings.len() => {
                                let active = ui.active_decks[deck];
                                // Remember a pause even if no warning was open yet.
                                let was_playing = !retry_load_after_pause[deck]
                                    && (ui.load_warnings[deck] || browse_deck_playing(
                                        deck_playing[active],
                                        ui.decks[active].velocity,
                                        ui.performer_decks[active].playhead_ms.is_some(),
                                        performer_motion_at[active],
                                    ));
                                retry_load_after_pause[deck] = was_playing;
                                ui.load_warnings[deck] = false;
                                if active >= 2 && ui.decks[active].title.is_some() {
                                    deck_playing[active] = !was_playing;
                                }
                            }
                            1 if pressed && ui.active_decks[deck] >= 2 && deck_playing[ui.active_decks[deck]] => {
                                deck_playing[ui.active_decks[deck]] = false;
                            }
                            cc @ 64..=67 if ui.browser_screens[deck] => {
                                if pressed && cc == 64 && ui.browser_sort_menu[deck] {
                                    ui.browser_sort.ascending = !ui.browser_sort.ascending;
                                    let _ = tx.send(telemetry::library_sort(ui.browser_sort));
                                    sort_menu_until[deck] = Some(std::time::Instant::now() + Duration::from_secs(1));
                                    sort_refresh = true;
                                } else if pressed && cc == 67 {
                                    let _ = tx.send(vec![message[0], 69, 127]);
                                    let _ = tx.send(vec![message[0], 69, 0]);
                                }
                                continue;
                            }
                            121 => {
                                if pressed {
                                    tracing::debug!(
                                        target: "s8_browse",
                                        deck = ui.active_decks[deck] + 1,
                                        selected = ?ui.library.selected,
                                        kind = ?ui.library.selected.and_then(|id| ui.library.row(id)).map(|row| row.kind.as_str()),
                                        playing = deck_playing[ui.active_decks[deck]],
                                        adjustment = ui.deck_adjustment[deck].is_some(),
                                        "Browse knob pressed"
                                    );
                                }
                                if pressed && ui.deck_adjustment[deck] == Some(skia_screen::DeckAdjustment::Bpm) {
                                    bpm_steps[deck] = None;
                                    browse_press_cc[deck] = None;
                                    let active = ui.active_decks[deck] as u8;
                                    let reset = vec![0xbf, 44 + active, 127];
                                    held_deck_buttons.insert(name, reset.clone());
                                    let _ = tx.send(reset);
                                    continue;
                                }
                                if pressed && ui.deck_adjustment[deck].take().is_some() {
                                    browse_press_cc[deck] = None;
                                    continue;
                                }
                                if pressed && !ui.browser_screens[deck] {
                                    ui.browser_screens[deck] = true;
                                    browse_press_cc[deck] = None;
                                    continue;
                                }
                                if pressed {
                                    if ui.library.selected.is_some_and(|row| ui.library.is_current_folder_header(row)) {
                                        browse_press_cc[deck] = None;
                                        continue;
                                    }
                                    if let Some(row) = ui.browser_highlight()
                                        && ui.library.selected != Some(row)
                                        && ui.library.row(row).is_some_and(|item| item.kind != "Track")
                                    {
                                        browse_press_cc[deck] = None;
                                        pending_folder_entry = Some((deck, row, std::time::Instant::now()));
                                        tracing::debug!(target: "s8_browse", row, "Waiting for folder selection confirmation");
                                        continue;
                                    }
                                    pending_folder_entry = None;
                                    let track = ui.library.selected.and_then(|id| ui.library.row(id))
                                        .filter(|row| row.kind == "Track");
                                    let track_selected = track.is_some();
                                    let target = ui.active_decks[deck];
                                    let retry = track_selected
                                        && std::mem::take(&mut retry_load_after_pause[deck]);
                                    if track_selected && !retry && browse_deck_playing(
                                        deck_playing[target],
                                        ui.decks[target].velocity,
                                        ui.performer_decks[target].playhead_ms.is_some(),
                                        performer_motion_at[target],
                                    ) {
                                        ui.load_warnings[deck] = true;
                                        browse_press_cc[deck] = None;
                                        continue;
                                    }
                                    ui.load_warnings[deck] = false;
                                    if target >= 2 {
                                        pending_track_load[target] = track.map(|row| {
                                            (row.clone(), ui.browser_cover(row.id))
                                        });
                                    }
                                    if !track_selected {
                                        browse_press_cc[deck] = None;
                                        if let Some(row) = ui.library.selected
                                            && ui.library.row(row).is_some()
                                        {
                                            pending_folder_entry = Some((deck, row, std::time::Instant::now()));
                                        }
                                        continue;
                                    }
                                    browse_press_cc[deck] = Some(122);
                                }
                                let Some(cc) = browse_press_cc[deck] else {
                                    continue;
                                };
                                message[1] = cc;
                                if !pressed {
                                    browse_press_cc[deck] = None;
                                }
                            }
                            cc @ 78..=81 if pressed => {
                                let active = ui.active_decks[deck];
                                pad_mode[active] = selected_pad_mode(controller, cc, shift[deck]);
                                displayed_pads[deck] = None;
                                if has_control {
                                    update_pad_mode_leds(
                                        &encdr,
                                        device,
                                        controller.deck_led_group(deck),
                                        pad_mode[active],
                                    );
                                }
                                eprintln!("S8 pad mode selected: {name}");
                            }
                            cc @ 8..=15 => {
                                if !pressed {
                                    continue;
                                }
                                let active = ui.active_decks[deck];
                                if shift[deck] && pad_mode[active] == 0 {
                                    let schedule_cc = 48 + 8 * active as u8 + (cc - 8);
                                    shifted_hot_cues.entry(name).or_insert((
                                        schedule_cc, deck, Some(std::time::Instant::now()),
                                    ));
                                    continue;
                                }
                                message[1] = match pad_mode[active] {
                                    0 => cc,
                                    STEM_PAD_MODE if cc < 12 => 64 + (cc - 8),
                                    STEM_PAD_MODE => {
                                        let solo = vec![0xbe, 32 + active as u8 * 4 + cc - 12, 127];
                                        held_deck_buttons.insert(name, solo.clone());
                                        let _ = tx.send(solo);
                                        continue;
                                    }
                                    mode => 88 + (mode - 1) * 8 + (cc - 8),
                                };
                            }
                            _ => {}
                        }
                        if (name.starts_with("left_") || name.starts_with("right_"))
                            && !matches!(message[1], 3 | 121)
                        {
                            message[0] = 0xb0 | ui.active_decks[deck] as u8;
                            if pressed {
                                held_deck_buttons.insert(name, message.clone());
                            }
                        }
                        let _ = tx.send(message);
                    }
                }
                Event::Encoder { name, delta, .. } => {
                    let name = controller.input_name(name, side);
                    let loop_deck = match name {
                        "loop_encoder_left" => Some(0),
                        "loop_encoder_right" => Some(1),
                        _ => None,
                    };
                    if let Some(channel) = loop_deck {
                        let index = channel as usize;
                        if controller == Controller::S5 && ui.browser_screens[index] && ui.has_track_list() && delta != 0 {
                            sort_menu_until[index] = Some(std::time::Instant::now() + Duration::from_secs(1));
                            ui.browser_sort_menu[index] = true;
                            ui.browser_sort.step(delta as i8);
                            let _ = tx.send(telemetry::library_sort(ui.browser_sort));
                            sort_refresh = true;
                            continue;
                        }
                        if delta != 0 {
                            if !shift[channel as usize] {
                                loop_adjusted_at[channel as usize] =
                                    Some(std::time::Instant::now());
                            }
                            for _ in 0..delta.unsigned_abs() {
                                let cc = match (shift[channel as usize], delta > 0) {
                                    (true, true) => 86,
                                    (true, false) => 87,
                                    (false, true) => 77,
                                    (false, false) => 113,
                                };
                                let status = 0xb0 | ui.active_decks[channel as usize] as u8;
                                let _ = tx.send(vec![status, cc, 127]);
                                let _ = tx.send(vec![status, cc, 0]);
                            }
                        }
                    } else if delta != 0 {
                        let side = match name {
                            "browse_encoder_left" => Some(0),
                            "browse_encoder_right" => Some(1),
                            _ => None,
                        };
                        if let Some(side) = side {
                            let index = usize::from(side);
                            let (cc, steps) = match ui.deck_adjustment[index] {
                                Some(skia_screen::DeckAdjustment::Bpm) => {
                                    let deck = ui.active_decks[index];
                                    let note = 32 + 2 * deck as u8 + u8::from(delta < 0);
                                    let count = delta.unsigned_abs()
                                        .saturating_mul(if shift[index] { 10 } else { 1 });
                                    tracing::debug!(target: "s8_bpm", deck = deck + 1, shift = shift[index], count, note, "BPM adjustment");
                                    let pending = bpm_steps[index]
                                        .filter(|&(target, pending_note, _)| target == deck && pending_note == note)
                                        .map_or(0, |(_, _, count)| count);
                                    bpm_steps[index] = Some((deck, note, pending.saturating_add(count)));
                                    continue;
                                }
                                Some(skia_screen::DeckAdjustment::Key) => {
                                    (if delta > 0 { 6 } else { 7 }, delta.unsigned_abs())
                                }
                                None => {
                                    ui.browser_screens[index] = true;
                                    pending_folder_entry = None;
                                    let steps = ui.advance_playlist_highlight(delta);
                                    tracing::debug!(
                                        target: "s8_browse", side, delta, steps,
                                        confirmed = ?ui.library.selected,
                                        row_count = ?ui.library.row_count,
                                        highlight = ?ui.browser_highlight(),
                                        "Browse knob turned"
                                    );
                                    if !ui.has_track_list() {
                                        folder_scroll_side = side;
                                        continue;
                                    }
                                    (if delta > 0 { 76 } else { 120 }, steps)
                                }
                            };
                            for _ in 0..steps {
                                let channel = if ui.deck_adjustment[index].is_some() { ui.active_decks[index] as u8 } else { side };
                                let _ = tx.send(vec![0xb0 | channel, cc, 127]);
                                let _ = tx.send(vec![0xb0 | channel, cc, 0]);
                            }
                        }
                    }
                }
                Event::EncoderFine { name, delta, .. } => {
                    if let Some(mut message) = mapping::encoder_fine_message(controller.input_name(name, side), delta) {
                        let deck = usize::from(message[0] & 0x0f);
                        if ui.browser_screens[deck] {
                            if message[1] == 72 && (ui.has_track_list() || ui.browser_sort_menu[deck]) {
                                if delta.is_finite() && delta.abs() <= 0.25 && delta != 0.0 {
                                    sort_menu_until[deck] = Some(std::time::Instant::now() + Duration::from_secs(1));
                                    ui.browser_sort_menu[deck] = true;
                                    const SORT_STEP: f32 = 0.12;
                                    sort_knob_delta[deck] += delta;
                                    let steps = (sort_knob_delta[deck] / SORT_STEP).trunc() as i8;
                                    if steps != 0 {
                                        sort_knob_delta[deck] %= SORT_STEP;
                                        ui.browser_sort.step(steps);
                                        let _ = tx.send(telemetry::library_sort(ui.browser_sort));
                                        sort_refresh = true;
                                    }
                                }
                                continue;
                            }
                            if message[1] != 75 || !delta.is_finite() || delta == 0.0 {
                                continue;
                            }
                            const SCRUB_STEP: f32 = 0.12;
                            // A counter discontinuity can look like a large turn
                            // in the opposite direction. Ignore that sample.
                            const MAX_DELTA_PER_REPORT: f32 = 0.25;
                            if delta.abs() > MAX_DELTA_PER_REPORT {
                                if trace_preview_scrub {
                                    eprintln!(
                                        "Preview scrub deck {}: ignored delta {delta:+.3}",
                                        deck + 1
                                    );
                                }
                                continue;
                            }
                            preview_scrub[deck] -= delta;
                            if preview_scrub[deck].abs() >= SCRUB_STEP {
                                let value = if preview_scrub[deck] > 0.0 { 1 } else { 127 };
                                preview_scrub[deck] %= SCRUB_STEP;
                                let now = std::time::Instant::now();
                                if preview_scrub_sent_at[deck].is_some_and(|last| {
                                    now.duration_since(last) < Duration::from_millis(120)
                                }) {
                                    continue;
                                }
                                preview_scrub_sent_at[deck] = Some(now);
                                if trace_preview_scrub {
                                    eprintln!(
                                        "Preview scrub deck {}: delta={delta:+.3} CC70={value}",
                                        deck + 1
                                    );
                                }
                                let _ = tx.send(vec![message[0], 70, value]);
                            }
                            continue;
                        }
                        message[0] = 0xb0 | ui.active_decks[deck] as u8;
                        let _ = tx.send(message);
                    }
                }
                _ => {}
            }
        }

        for (cc, side, started) in shifted_hot_cues.values_mut() {
            if started.is_some_and(|time| time.elapsed() >= HOT_CUE_HOLD) {
                if shift[*side] {
                    send_hot_cue_action(&tx, *cc + 32);
                    let pad = *cc - 48;
                    deleted_hot_cues[usize::from(pad / 8)] |= 1 << (pad % 8);
                }
                *started = None;
            }
        }

        // Send one fine action per tick so djay can process each shifted step.
        for (side, pending) in bpm_steps.iter_mut().enumerate() {
            if let Some((deck, note, count)) = *pending {
                *pending = None;
                if ui.active_decks[side] == deck
                    && ui.deck_adjustment[side] == Some(skia_screen::DeckAdjustment::Bpm)
                {
                    tracing::trace!(target: "s8_bpm", deck = deck + 1, note, remaining = count, "Sending fine tempo action");
                    let _ = tx.send(vec![0x9f, note, 127]);
                    let _ = tx.send(vec![0x8f, note, 0]);
                    if count > 1 {
                        *pending = Some((deck, note, count - 1));
                    }
                }
            }
        }

        for (index, strip) in touch_strips.iter_mut().enumerate() {
            if let Some(message) = strip.midi_message(ui.active_decks[index] as u8, &ui.decks[ui.active_decks[index]]) {
                if trace_needle_drop && strip.needle_drop {
                    eprintln!(
                        "S8 needle drop: deck={} strip={}/{} target={:.3}%",
                        index + 1,
                        strip.position,
                        TouchStrip::POSITION_MAX,
                        strip.needle_drop_position() * 100.0,
                    );
                }
                let _ = tx.send(message);
            }
        }

        while let Ok(feedback) = state_rx.try_recv() {
            match feedback {
                midi::Feedback::MixerFilter { channel, enabled } => {
                    // The S8 feature report selects active or idle, with the
                    // firmware supplying the dim idle brightness.
                    let value = if enabled { LedValue::Bright } else if controller == Controller::S5 { LedValue::Dim } else { LedValue::Off };
                    mixer_filter_leds[channel] = Some(value);
                    if has_control && mixer_software[channel] {
                        encdr.reassert_led(device, MIXER_FILTERS[channel], value);
                    }
                }
                midi::Feedback::MixerCue { channel, enabled } => {
                    let previous = mixer_cue_enabled[channel].replace(enabled);
                    let name = MIXER_CUES[channel];
                    if mixer_software[channel] {
                        encdr.set_led(
                            device, name, mixer_cue_led_value(enabled),
                        );
                    } else if enabled && previous != Some(true) {
                        turn_off_mixer_cue(&tx, name);
                    }
                }
                midi::Feedback::Led { deck, name, value } => {
                    let side = controller.deck_side(deck);
                    let visible = ui.active_decks[side] == deck;
                    if name == "play" {
                        deck_playing[deck] = !matches!(value, LedValue::Off);
                        if deck >= 2 {
                            tracing::debug!(target: "s8_performer", deck = deck + 1, playing = deck_playing[deck], "Play feedback");
                        }
                        if visible && !deck_playing[deck] {
                            ui.load_warnings[side] = false;
                        }
                    }
                    deck_leds[deck].insert(name, value);
                    let stem = ["on_1", "on_2", "on_3", "on_4"]
                        .iter()
                        .position(|&led| led == name);
                    if let Some(stem) = stem {
                        stem_leds[deck][stem] = value;
                        if ui.browser_screens[side] {
                            continue;
                        }
                    }
                    if visible {
                        encdr.set_led_in_group(devices[side], controller.deck_led_group(side), name, value);
                    }
                }
                midi::Feedback::StemSolo { deck, stem, enabled } => {
                    stem_solo_leds[deck][stem] = enabled;
                }
                midi::Feedback::HotCue { deck, pad, active } => {
                    let bit = 1 << pad;
                    if active {
                        hotcue_feedback[deck] |= bit;
                    } else {
                        hotcue_feedback[deck] &= !bit;
                    }
                    if !active {
                        scheduled_hot_cues[deck][usize::from(pad)] = None;
                    }
                }
                midi::Feedback::ScheduledHotCue { deck, pad, active } => {
                    update_scheduled_cue_feedback(&mut scheduled_hot_cues[deck][pad], active);
                }
                midi::Feedback::TrackLoaded { deck } => {
                    scheduled_hot_cues[deck] = [None; 8];
                    if deck >= 2 {
                        ui.performer_decks[deck].clear_overview();
                    }
                    if let Some((track, cover)) = pending_track_load[deck].take() {
                        if !deck_has_track_telemetry[deck] {
                            deck_playing[deck] = false;
                            ui.deck_covers[deck] = cover;
                            ui.decks[deck] = telemetry::DeckUpdate {
                                deck: deck as u32,
                                title: Some(track.title),
                                artist: Some(track.artist),
                                bpm: track.bpm,
                                key: track.key,
                                duration: track.duration,
                                ..Default::default()
                            };
                        }
                        let side = controller.deck_side(deck);
                        if ui.active_decks[side] == deck {
                            ui.browser_screens[side] = false;
                            ui.load_warnings[side] = false;
                        }
                    }
                }
                midi::Feedback::DeckProgress { deck, position } => {
                    if !deck_has_track_telemetry[deck] && ui.decks[deck].title.is_some() {
                        ui.decks[deck].position = Some(position);
                    }
                }
                midi::Feedback::Performer { deck, update } => {
                    match &update {
                        performer::Update::Playhead { position_ms } => {
                            if ui.performer_decks[deck].playhead_ms.is_some_and(|previous| {
                                previous.abs_diff(*position_ms) > 350
                            }) {
                                scheduled_hot_cues[deck] = [None; 8];
                            }

                            if ui.performer_decks[deck].playhead_ms.is_some_and(|previous| {
                                (1..=250).contains(&previous.abs_diff(*position_ms))
                            }) {
                                performer_motion_at[deck] = Some(std::time::Instant::now());
                            }
                        }
                        performer::Update::ClearDetail => performer_motion_at[deck] = None,
                        _ => {}
                    }
                    if let performer::Update::Palette(palette) = update {
                        if ui.performer_palette.as_ref() != Some(&palette) {
                            for display in &mut ui.performer_decks[2..] {
                                display.refresh_palette(&palette);
                            }
                            ui.performer_palette = Some(palette);
                        }
                    } else {
                        ui.performer_decks[deck].apply(
                            update,
                            ui.performer_palette.as_deref(),
                            ui.decks[deck].duration,
                        );
                    }
                }
                midi::Feedback::Deck(deck) => {
                    let index = deck.deck as usize;
                    if index >= ui.decks.len() {
                        continue;
                    }
                    let side = controller.deck_side(index);
                    let visible = ui.active_decks[side] == index;
                    for &cue in &ui.decks[index].cues {
                        if cue < 8 && !deck.cues.contains(&cue) {
                            hotcue_feedback[index] &= !(1 << cue);
                            scheduled_hot_cues[index][cue as usize] = None;
                        }
                    }
                    // A deck snapshot can repeat the last velocity in unrelated
                    // updates. Only a playback transition supersedes Play feedback.
                    if index < 2 && let Some(playing) = playback_from_velocity(deck.velocity)
                        && Some(playing) != playback_from_velocity(ui.decks[index].velocity)
                    {
                        deck_playing[index] = playing;
                        if visible && !playing {
                            ui.load_warnings[side] = false;
                            retry_load_after_pause[side] = false;
                        }
                    }
                    if let (Some(previous), Some(current), Some(duration)) =
                        (ui.decks[index].position, deck.position, deck.duration)
                    {
                        let advance = (current - previous) * duration;
                        if advance.abs() > 0.35 {
                            scheduled_hot_cues[index] = [None; 8];
                        }
                        if (0.002..=0.5).contains(&advance) {
                            waiting_for_playback[index] = false;
                        }
                    }
                    if let Some(title) = &deck.title {
                        deck_has_track_telemetry[index] = true;
                        ui.deck_covers[index] = None;
                        if deck_titles[index].as_ref() != Some(title) {
                            if visible {
                                ui.browser_screens[side] = false;
                                ui.load_warnings[side] = false;
                                ui.deck_adjustment[side] = None;
                            }
                            scheduled_hot_cues[index] = [None; 8];
                            waiting_for_playback[index] = true;
                            let meter_deck = index as u8;
                            update_mixer_vu_payload(&mut mixer_vu_payload, meter_deck, 0);
                            mixer_dirty = true;
                            deck_titles[index] = Some(title.clone());
                        }
                    }
                    ui.decks[index] = deck;
                }
                midi::Feedback::Meter { deck, value } => {
                    let index = usize::from(deck);
                    if index >= ui.decks.len() {
                        continue;
                    }
                    if value != 0 && !meter_seen[index] {
                        eprintln!(
                            "Received nonzero djay VU feedback for deck {}: {value}",
                            index + 1
                        );
                        meter_seen[index] = true;
                    }
                    // The hardware ladder rounds values 122–127 to all 11 segments.
                    let raw_value = value;
                    let value = if waiting_for_playback[index] && value >= 122 {
                        0
                    } else {
                        value
                    };
                    if trace_channel_b && deck == 1 {
                        channel_b_peak = channel_b_peak.max(raw_value);
                        channel_b_samples += 1;
                        let state = (value, waiting_for_playback[index], has_control);
                        let now = std::time::Instant::now();
                        if last_channel_b_trace
                            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1))
                        {
                            eprintln!(
                                "Channel B VU: raw={raw_value}, peak={channel_b_peak}, samples={channel_b_samples}, filtered={}, waiting_for_playback={}, control={}",
                                state.0, state.1, state.2
                            );
                            last_channel_b_trace = Some(now);
                            channel_b_peak = 0;
                            channel_b_samples = 0;
                        }
                    }
                    update_mixer_vu_payload(&mut mixer_vu_payload, deck, value);
                    mixer_dirty = true;
                }
                midi::Feedback::Library(update) => {
                    if let Some(sort) = update.sort {
                        ui.browser_sort = sort;
                    }
                    if update.title.as_ref().is_some_and(|title| *title != ui.library.title)
                        || update.row_count.is_some_and(|count| Some(count) != ui.library.row_count)
                    {
                        last_library_viewport = None;
                        pending_folder_entry = None;
                    }
                    ui.update_library(update);
                }
                midi::Feedback::Artwork { index, bytes } => {
                    ui.update_browser_artwork(index, &bytes);
                }
            }
        }

        for (deck, deleted) in deleted_hot_cues.into_iter().enumerate() {
            if deleted != 0 {
                hotcue_feedback[deck] &= !deleted;
                for (pad, pending) in scheduled_hot_cues[deck].iter_mut().enumerate() {
                    if deleted & (1 << pad) != 0 {
                        *pending = None;
                    }
                }
            }
        }

        for side in 0..2 {
            ui.browser_sort_menu[side] = ui.browser_screens[side]
                && (ui.has_track_list() || ui.browser_sort_menu[side])
                && (sort_knob_touched[side]
                    || sort_menu_until[side].is_some_and(|until| std::time::Instant::now() < until));
            if !ui.browser_sort_menu[side] {
                sort_knob_delta[side] = 0.0;
            }
        }
        if sort_refresh {
            sort_refresh = false;
            if let Some(row) = ui.browser_highlight() {
                ui.refresh_sorted_library();
                let _ = tx.send(telemetry::library_viewport(row.saturating_sub(3)));
                last_library_viewport = Some((row.saturating_sub(3), std::time::Instant::now()));
            }
        }

        if ui.browser_screens.contains(&true) && !ui.has_track_list()
            && let Some(steps) = ui.next_folder_scroll()
        {
            let status = 0xb0 | folder_scroll_side;
            let cc = if steps > 0 { 76 } else { 120 };
            for _ in 0..steps.unsigned_abs() {
                let _ = tx.send(vec![status, cc, 127]);
                let _ = tx.send(vec![status, cc, 0]);
            }
        }

        if let Some((side, row, started)) = pending_folder_entry {
            if !ui.browser_screens[side] || started.elapsed() >= Duration::from_secs(5) {
                pending_folder_entry = None;
            } else if ui.library.selected == Some(row)
                && let Some(item) = ui.library.row(row).filter(|item| item.kind != "Track")
            {
                let opening_playlist = item.kind == "Playlist";
                pending_folder_entry = None;
                ui.await_library_navigation(opening_playlist);
                last_library_viewport = None;
                // djay's Library Select opens playlist contents as well as folders.
                let status = 0xb0 | side as u8;
                let _ = tx.send(vec![status, 121, 127]);
                let _ = tx.send(vec![status, 121, 0]);
                tracing::debug!(target: "s8_browse", row, "Opening confirmed library item");
            }
        }

        if ui.browser_screens.contains(&true)
            && let Some(row) = ui.browser_highlight().or_else(|| ui.library.row_count.map(|_| 0))
            && let Some(missing) = (!ui.has_track_list()).then(|| ui.next_uncached_folder_row())
                .flatten().or_else(|| ui.library.missing_browser_row(row))
            && last_library_viewport.is_none_or(|(requested, sent_at)| {
                let interval = if requested == missing { 400 } else { 120 };
                sent_at.elapsed() >= Duration::from_millis(interval)
            })
        {
            last_library_viewport = Some((missing, std::time::Instant::now()));
            let _ = tx.send(telemetry::library_viewport(missing));
            tracing::debug!(target: "s8_browse", row, missing, "Requested library viewport");
        }

        if has_control {
            for (index, &active) in ui.active_decks[..screen_count].iter().enumerate() {
                if !side_control[index] {
                    continue;
                }
                let device = devices[index];
                let deck = &ui.decks[active];
                let group = controller.deck_led_group(index);
                let pads = if pad_mode[active] == 0 {
                    let mut flashing_off = 0;
                    let mut flashing = 0;
                    for (pad, pending) in scheduled_hot_cues[active].iter_mut().enumerate() {
                        if let Some(started) = *pending {
                            let elapsed = started.elapsed();
                            if elapsed >= Duration::from_secs(120) {
                                *pending = None;
                            } else {
                                flashing |= 1 << pad;
                                if elapsed.as_millis() / 250 % 2 == 1 {
                                    flashing_off |= 1 << pad;
                                }
                            }
                        }
                    }
                    Some(cue_pad_values(deck, hotcue_feedback[active] | flashing, flashing_off))
                } else if pad_mode[active] == STEM_PAD_MODE {
                    Some(stem_pad_values(stem_leds[active], stem_solo_leds[active]))
                } else {
                    None
                };
                let displayed = pads.map(|values| (active, values));
                if displayed_pads[index] != displayed {
                    displayed_pads[index] = displayed;
                    if let Some(pads) = pads {
                        for (pad, value) in pads.into_iter().enumerate() {
                            encdr.set_led_in_group(device, group, &format!("pad_{}", pad + 1), value);
                        }
                    }
                }
                let browsing = ui.browser_screens[index];
                if !browsing {
                    preview_scrub[index] = 0.0;
                    preview_scrub_sent_at[index] = None;
                }
                if browser_exit_leds[index] != Some(browsing) {
                    browser_exit_leds[index] = Some(browsing);
                    let value = if browsing {
                        LedValue::Bright
                    } else {
                        LedValue::Off
                    };
                    let browse_toggle = if browsing { LedValue::Bright } else { LedValue::Dim };
                    encdr.set_led_in_group(device, group, "screen_right_1", browse_toggle);
                    encdr.set_led_in_group(device, group, "back", value);
                    let deck_button_value = if browsing {
                        LedValue::Off
                    } else {
                        LedValue::Bright
                    };
                    for name in ["screen_left_2", "screen_left_3", "screen_right_2", "screen_right_3"] {
                        encdr.set_led_in_group(device, group, name, deck_button_value);
                    }
                    for (stem, name) in ["on_1", "on_2", "on_3", "on_4"].into_iter().enumerate()
                        .filter(|_| controller != Controller::S5)
                    {
                        let value = if browsing {
                            if stem == 3 {
                                LedValue::Bright
                            } else {
                                LedValue::Off
                            }
                        } else {
                            stem_leds[active][stem]
                        };
                        encdr.set_led_in_group(device, group, name, value);
                    }
                    if controller == Controller::S5 {
                        encdr.set_led_in_group(device, group, "screen_right_4", browse_toggle);
                        encdr.set_led_in_group(device, group, "screen_left_1", LedValue::Dim);
                    }
                    sort_leds[index] = None;
                }
                let sort_open = ui.browser_sort_menu[index];
                if browsing && sort_leds[index] != Some(sort_open) {
                    sort_leds[index] = Some(sort_open);
                    let value = if sort_open { LedValue::Bright } else { LedValue::Off };
                    let led = if controller == Controller::S5 { "screen_left_1" } else { "on_1" };
                    encdr.set_led_in_group(device, group, led, value);
                }
                let strip = &touch_strips[index];
                let needle_drop = strip.touched && strip.needle_drop;
                let position = if needle_drop {
                    Some(strip.needle_drop_position())
                } else {
                    deck.position.filter(|_| deck.duration.is_some())
                };
                let cursor = position.filter(|value| value.is_finite()).map(|value| {
                    let target = value.clamp(0.0, 1.0);
                    if needle_drop && target == 1.0 && strip.position < TouchStrip::POSITION_MAX {
                        return 23;
                    }
                    if needle_drop && target > 0.0 && target < 1.0 {
                        // LED 22 was observed with a finger below LED 21.
                        let offset = if target > 0.5 {
                            ((target - 0.5) / 0.375).min((1.0 - target) / 0.125)
                        } else {
                            0.0
                        };
                        let left_inset = if target < 0.25 {
                            (target / (2.0 / 24.0)).min((0.25 - target) / (4.0 / 24.0))
                        } else {
                            0.0
                        };
                        let segment = (target * 24.0 + left_inset - offset).round() as usize;
                        segment.clamp(1, 23)
                    } else {
                        (target * 24.0).round() as usize
                    }
                });
                let track_loaded = deck.title.is_some() || deck.duration.is_some();
                let marker = (cursor, needle_drop, track_loaded);
                if touchstrip_led_positions[index] != Some(marker) {
                    touchstrip_led_positions[index] = Some(marker);
                    if trace_needle_drop
                        && needle_drop
                        && let Some(cursor) = cursor
                    {
                        eprintln!(
                            "S8 strip LED: deck={} raw={} led={}/25",
                            index + 1,
                            strip.position,
                            cursor + 1,
                        );
                    }
                    let mut leds = [0; 25];
                    if let Some(cursor) = cursor {
                        if needle_drop {
                            if cursor > 0 {
                                leds[cursor - 1] = 0x14;
                            }
                            if cursor + 1 < leds.len() {
                                leds[cursor + 1] = 0x14;
                            }
                        }
                        leds[cursor] = 0x7f;
                    }
                    let blue =
                        leds.map(|orange| if track_loaded && orange == 0 { 0x14 } else { 0 });
                    encdr.set_led_strip_in_group(device, group, "touchstrip_blue", &blue);
                    encdr.set_led_strip_in_group(device, group, "touchstrip_orange", &leds);
                }

                let step = loop_led_step(deck);
                if loop_led_steps[index] == Some(step) {
                    continue;
                }
                loop_led_steps[index] = Some(step);
                if controller == Controller::S5 {
                    let value = if step.is_some() { LedValue::Bright } else { LedValue::Dim };
                    encdr.set_led_in_group(device, group, "loop_white", value);
                    continue;
                }
                for segment in 0..4 {
                    let white = if step.is_none() {
                        LedValue::Dim
                    } else {
                        LedValue::Off
                    };
                    let blue = if step == Some(segment) {
                        LedValue::Bright
                    } else {
                        LedValue::Off
                    };
                    encdr.set_led_in_group(
                        device,
                        group,
                        &format!("loop_circle_{}_white", segment + 1),
                        white,
                    );
                    encdr.set_led_in_group(
                        device,
                        group,
                        &format!("loop_circle_{}_blue", segment + 1),
                        blue,
                    );
                }
            }
        }

        // Both mixers use C/A/B/D order. Only send the 44 meter bytes to
        // the S5, preserving its cue and filter LEDs in the same report.
        if controller == Controller::S5 && has_control && mixer_dirty {
            encdr.set_led_strip_in_group(device, "mixer", "channel_meters", &mixer_vu_payload[..44]);
            mixer_dirty = false;
        }
        // The hardware-confirmed replay waits after enabling mixer mode.
        if controller == Controller::S8 && has_control && mixer_dirty && std::time::Instant::now() >= mixer_ready_at {
            let mut payload = mixer_vu_payload;
            for (deck, software) in mixer_software.iter().enumerate() {
                if !software {
                    update_mixer_vu_payload(&mut payload, deck as u8, 0);
                }
            }
            encdr.set_led_strip_in_group(
                device,
                "mixer_vu_runtime",
                "mixer_vu_payload",
                &payload,
            );
            mixer_dirty = false;
        }

        // Avoid queuing stale selection highlights behind the frame being sent.
        let backlog_limit = usize::from(!ui.browser_screens.contains(&true));
        if devices[..screen_count].iter().any(|&id| encdr.screen_backlog(id) <= backlog_limit) {
            for index in 0..2 {
                ui.loop_overlays[index] = !shift[index]
                    && (loop_touched[index]
                        || loop_adjusted_at[index]
                            .is_some_and(|time| time.elapsed() < Duration::from_millis(850)));
            }
            ui.draw(&mut views, &encdr, backlog_limit)
                .map_err(anyhow::Error::msg)
                .context("drawing controller screens")?;
            if ui.browser_screens.contains(&true) {
                let highlight = ui.browser_highlight();
                let frame = (ui.library.selected, highlight);
                if last_browse_frame != Some(frame) {
                    tracing::debug!(
                        target: "s8_browse", confirmed = ?frame.0, ?highlight,
                        total_rows = ?ui.library.row_count,
                        cached_rows = ui.library.rows.len(),
                        last_cached_row = ?ui.library.rows.last().map(|row| row.id),
                        tick_ms = tick_started.elapsed().as_millis(), "Browse frame submitted"
                    );
                    last_browse_frame = Some(frame);
                }
            } else {
                last_browse_frame = None;
            }
        }
        thread::sleep(Duration::from_micros(16_667).saturating_sub(tick_started.elapsed()));
    }
}

#[derive(Default)]
struct TouchStrip {
    scrub_origin: Option<(i16, f64)>,
    touched: bool,
    needle_drop: bool,
    position: i16,
    previous: Option<i16>,
}

impl TouchStrip {
    const POSITION_MAX: i16 = 0x3ff;

    fn decode_position(value: f32) -> i16 {
        // The high byte changes through the swipe. Zero is the idle report.
        ((value.clamp(0.0, 1.0) * 1024.0).round() as i16).min(Self::POSITION_MAX)
    }

    fn needle_drop_position(&self) -> f64 {
        const START: i16 = 25;
        const CENTER: i16 = 512;
        const END: i16 = 1021;
        let position = self.position.clamp(START, END);
        if position <= CENTER {
            0.5 * f64::from(position - START) / f64::from(CENTER - START)
        } else {
            0.5 + 0.5 * f64::from(position - CENTER) / f64::from(END - CENTER)
        }
    }

    fn midi_message(&mut self, channel: u8, deck: &telemetry::DeckUpdate) -> Option<Vec<u8>> {
        if !self.touched {
            return None;
        }
        if self.needle_drop {
            let target = self.needle_drop_position();
            let endpoint = target == 0.0 || target == 1.0;
            if self.previous.is_some_and(|previous| {
                previous == self.position || (!endpoint && previous.abs_diff(self.position) < 8)
            }) {
                return None;
            }
            self.previous = Some(self.position);
            return Some(telemetry::needle_drop(channel, target));
        }
        let previous = self.previous.replace(self.position);
        let status = 0xb0 | channel;
        if deck.velocity == Some(0.0) || self.scrub_origin.is_some() {
            let (position, duration) = deck.position.zip(deck.duration)?;
            let bpm = deck.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0)?;
            if !duration.is_finite() || duration <= 0.0 {
                return None;
            }
            let (start_strip, start_track) =
                *self.scrub_origin.get_or_insert((self.position, position));
            let swipe = f64::from(start_strip - self.position) / f64::from(Self::POSITION_MAX);
            let target = (start_track + swipe * (180.0 / bpm) / duration).clamp(0.0, 1.0);
            return (previous.is_some() && previous != Some(self.position))
                .then(|| telemetry::needle_drop(channel, target));
        }
        // Set the starting position on touch, so placing a finger does not nudge.
        let delta = previous? - self.position;
        let delta = (delta + delta.signum()) / 2;
        (delta != 0).then(|| vec![status, 68, (64 + delta.clamp(-63, 63)) as u8])
    }
}

fn loop_led_step(deck: &telemetry::DeckUpdate) -> Option<u8> {
    let enabled = deck.loop_enabled == Some(true);
    let engaged = deck
        .loop_regions
        .values()
        .any(|&(_, _, status)| status == 2);
    if !enabled && !engaged {
        return None;
    }

    let Some((position, duration)) = deck.position.zip(deck.duration) else {
        return Some(0);
    };
    let elapsed = position.clamp(0.0, 1.0) * duration;
    let rate = deck
        .sample_rate
        .or_else(|| deck.length_samples.map(|n| n as f64 / duration));
    let beat = if let Some(rate) = rate.filter(|rate| rate.is_finite() && *rate > 0.0) {
        let sample = elapsed * rate;
        let start = deck
            .loop_regions
            .values()
            .find(|&&(start, end, status)| {
                (start..end).contains(&sample) && (status == 2 || (enabled && status == 1))
            })
            .map(|&(start, _, _)| start);
        let grid = &deck.beat_grid;
        let beat_at = |sample: f64| {
            if grid.len() < 2 || deck.track_start != Some(0.0) {
                return None;
            }
            let i = grid
                .partition_point(|anchor| anchor.sample <= sample)
                .saturating_sub(1)
                .min(grid.len() - 2);
            let (a, b) = (grid[i], grid[i + 1]);
            let span = b.sample - a.sample;
            (span > 0.0 && b.beat > a.beat).then(|| {
                f64::from(a.beat)
                    + (sample - a.sample) / span * (f64::from(b.beat) - f64::from(a.beat))
            })
        };
        beat_at(sample)
            .map(|beat| beat - start.and_then(beat_at).unwrap_or(0.0))
            .or_else(|| {
                deck.bpm
                    .map(|bpm| (elapsed - start.unwrap_or(0.0) / rate) * bpm / 60.0)
            })
    } else {
        deck.bpm.map(|bpm| elapsed * bpm / 60.0)
    };
    Some(
        beat.filter(|beat| beat.is_finite())
            .map_or(0, |beat| (beat + 0.000_001).floor().rem_euclid(4.0) as u8),
    )
}

fn browse_deck_playing(
    play_led: bool,
    velocity: Option<f64>,
    has_performer_playhead: bool,
    performer_motion_at: Option<std::time::Instant>,
) -> bool {
    if has_performer_playhead {
        // The Play LED can blink while paused. The display feed stops
        // advancing when the track stops.
        return performer_motion_at.is_some_and(|at| at.elapsed() < Duration::from_millis(250));
    }
    playback_from_velocity(velocity).unwrap_or(play_led)
}

fn playback_from_velocity(velocity: Option<f64>) -> Option<bool> {
    velocity.filter(|rate| rate.is_finite()).map(|rate| rate != 0.0)
}

#[cfg(test)]
mod load_warning_tests {
    use super::{browse_deck_playing, playback_from_velocity};
    use std::time::{Duration, Instant};

    #[test]
    fn paused_playhead_takes_precedence_over_a_blinking_play_led() {
        let now = Instant::now();
        let stale_motion = now.checked_sub(Duration::from_secs(1));
        assert!(!browse_deck_playing(true, None, true, stale_motion));
        assert!(browse_deck_playing(false, None, true, Some(now)));
        assert!(!browse_deck_playing(true, Some(0.0), false, None));
        assert!(browse_deck_playing(true, None, false, None));
    }

    #[test]
    fn playback_velocity_distinguishes_pause_reverse_and_missing_data() {
        assert_eq!(playback_from_velocity(Some(0.0)), Some(false));
        assert_eq!(playback_from_velocity(Some(-1.0)), Some(true));
        assert_eq!(playback_from_velocity(None), None);
    }
}

fn send_hot_cue_action(tx: &crossbeam_channel::Sender<Vec<u8>>, cc: u8) {
    let _ = tx.send(vec![0xbf, cc, 127]);
    let _ = tx.send(vec![0xbf, cc, 0]);
}

fn update_scheduled_cue_feedback(pending: &mut Option<std::time::Instant>, active: bool) {
    // djay can report an assigned cue when no action is scheduled.
    // Only a Shift tap starts the flash.
    if !active {
        *pending = None;
    }
}

#[cfg(test)]
mod hot_cue_led_tests {
    use super::*;

    #[test]
    fn saved_cue_feedback_does_not_start_or_restart_blinking() {
        let mut pending = None;
        update_scheduled_cue_feedback(&mut pending, true);
        assert_eq!(pending, None);

        let started = std::time::Instant::now();
        pending = Some(started);
        update_scheduled_cue_feedback(&mut pending, true);
        assert_eq!(pending, Some(started));
        update_scheduled_cue_feedback(&mut pending, false);
        assert_eq!(pending, None);
    }

    #[test]
    fn blink_dark_phase_only_turns_off_the_scheduled_pad() {
        let deck = telemetry::DeckUpdate {
            cues: vec![0, 1],
            ..Default::default()
        };
        let steady = cue_pad_values(&deck, 0, 0);
        assert!(matches!(steady[0], LedValue::Rgb { .. }));
        assert!(matches!(steady[1], LedValue::Rgb { .. }));
        assert_eq!(steady[2], LedValue::Off);
        let blinking = cue_pad_values(&deck, 0, 1);
        assert_eq!(blinking[0], LedValue::Off);
        assert_eq!(blinking[1..], steady[1..]);
    }
}

fn mixer_cue_led_value(enabled: bool) -> LedValue {
    if enabled { LedValue::Single(255) } else { LedValue::Off }
}

fn turn_off_mixer_cue(tx: &crossbeam_channel::Sender<Vec<u8>>, name: &str) {
    // djay's mapping toggles PFL on a press. Call this only when feedback says it is on.
    for pressed in [true, false] {
        if let Some(message) = mapping::button_message(name, pressed) {
            let _ = tx.send(message);
        }
    }
}

fn mixer_channel_index(name: &str, prefix: &str) -> Option<usize> {
    let name = name.strip_prefix(prefix)?;
    match name.rsplit('_').next()? {
        "a" => Some(0),
        "b" => Some(1),
        "c" => Some(2),
        "d" => Some(3),
        _ => None,
    }
}

fn update_mixer_vu_payload(payload: &mut [u8; 73], deck: u8, value: u8) {
    // S8 mixer report order is C, A, B, D.
    let Some(start) = (match deck {
        0 => Some(11), // Channel A
        2 => Some(0),  // Channel C
        3 => Some(33), // Channel D
        1 => Some(22), // Channel B
        _ => None,
    }) else {
        return;
    };
    let lit = ((usize::from(value) * 11 + 63) / 127).min(11);
    payload[start..start + 11].fill(0);
    payload[start..start + lit].fill(0x7f);
    payload[72] = 0x7f;
}

fn update_deck_layer_led(encdr: &Encdr, device: encdr::core::event::DeviceId, controller: Controller, side: usize, active: usize) {
    let group = controller.deck_led_group(side);
    if controller.is_d2() {
        for (deck, name) in ["deck_a", "deck_b", "deck_c", "deck_d"].into_iter().enumerate() {
            encdr.set_led_in_group(device, group, name, if deck == active { LedValue::Bright } else { LedValue::Off });
        }
    }
    for (alternate, name) in ["deck_white", "deck_blue"].into_iter().enumerate() {
        let value = if alternate == active / 2 { LedValue::Bright } else { LedValue::Off };
        encdr.set_led_in_group(device, group, name, value);
    }
}

fn selected_pad_mode(controller: Controller, button: u8, shift: bool) -> u8 {
    if controller == Controller::S5 && button == 81 && shift {
        STEM_PAD_MODE
    } else {
        button - 78
    }
}

fn stem_pad_values(stems: [LedValue; 4], solos: [bool; 4]) -> [LedValue; 8] {
    std::array::from_fn(|pad| {
        if pad < 4 {
            let level = if stems[pad] == LedValue::Off { 24 } else { 255 };
            LedValue::Rgb { r: 0, g: level, b: level }
        } else {
            let level = if solos[pad - 4] { 255 } else { 24 };
            LedValue::Rgb { r: level, g: level / 2, b: 0 }
        }
    })
}

#[cfg(test)]
#[test]
fn s5_shift_remix_enables_stems_and_keeps_plain_remix() {
    assert_eq!(selected_pad_mode(Controller::S5, 81, false), 3);
    assert_eq!(selected_pad_mode(Controller::S5, 81, true), STEM_PAD_MODE);
    assert_eq!(selected_pad_mode(Controller::S8, 81, true), 3);
    let pads = stem_pad_values([LedValue::Off; 4], [false, false, true, false]);
    assert_eq!(pads[6], LedValue::Rgb { r: 255, g: 127, b: 0 });
    assert_eq!(pads[5], LedValue::Rgb { r: 24, g: 12, b: 0 });
}

fn update_pad_mode_leds(
    encdr: &Encdr,
    device: encdr::core::event::DeviceId,
    group: &str,
    mode: u8,
) {
    for (index, name) in ["hotcue_blue", "loop_blue", "freeze_blue", "remix_white"]
        .into_iter()
        .enumerate()
    {
        let value = if index == usize::from(mode.min(3)) {
            LedValue::Bright
        } else {
            LedValue::Dim
        };
        encdr.set_led_in_group(device, group, name, value);
    }
    if (1..=3).contains(&mode) {
        let color = match mode {
            1 => LedValue::Rgb { r: 0, g: 0, b: 64 }, // Auto Loop
            2 => LedValue::Rgb {
                r: 0,
                g: 128,
                b: 128,
            }, // Slicer
            3 => LedValue::Rgb {
                r: 255,
                g: 0,
                b: 192,
            }, // Remix
            _ => LedValue::Off,
        };
        for pad in 1..=8 {
            encdr.set_led_in_group(device, group, &format!("pad_{pad}"), color);
        }
    }
}

fn cue_pad_values(deck: &telemetry::DeckUpdate, hotcue_feedback: u8, flashing_off: u8) -> [LedValue; 8] {
    const FALLBACK_COLORS: [u32; 8] = [
        0xff0000, 0xff6400, 0x0000ff, 0xffe000, 0x00ff00, 0xff00c0, 0x00ffff, 0x6000ff,
    ];
    std::array::from_fn(|pad| {
        let bit = 1 << pad;
        let cue = pad as u32;
        if flashing_off & bit != 0 || (hotcue_feedback & bit == 0 && !deck.cues.contains(&cue)) {
            return LedValue::Off;
        }
        let color = deck.cue_colors.get(&cue).copied().unwrap_or(FALLBACK_COLORS[pad]);
        let [r, g, b] = s8_pad_color(color);
        LedValue::Rgb { r, g, b }
    })
}

fn s8_pad_color(argb: u32) -> [u8; 3] {
    // The S8's pads wash djay's slightly mixed cue colors toward pink/yellow/turquoise.
    // Snap each telemetry color to the closest saturated pad color so the hue reads correctly.
    const PALETTE: [[u8; 3]; 8] = [
        [255, 0, 0],   // red
        [255, 64, 0],  // orange
        [0, 0, 255],   // blue
        [255, 224, 0], // yellow
        [0, 255, 0],   // green
        [255, 0, 192], // hot pink
        [0, 255, 255], // turquoise
        [32, 0, 255],  // purple; reduced red to distinguish it from hot pink on the S8
    ];
    let source = [
        ((argb >> 16) & 0xff) as i32,
        ((argb >> 8) & 0xff) as i32,
        (argb & 0xff) as i32,
    ];
    *PALETTE
        .iter()
        .min_by_key(|target| {
            source
                .iter()
                .zip(target.iter())
                .map(|(source, target)| (source - i32::from(*target)).pow(2))
                .sum::<i32>()
        })
        .unwrap_or(&[255, 255, 255])
}
