use super::*;

pub(super) fn refresh(
    encdr: &Encdr,
    controller: Controller,
    ui: &skia_screen::ScreenState,
    sides: &mut [SideState; 2],
    decks: &mut [DeckState; 4],
    devices: [encdr::core::event::DeviceId; 2],
    side_control: [bool; 2],
    trace_needle_drop: bool,
    looper_pages: [u8; 2],
) {
    let screen_count = controller.screen_count();
    for (index, &active) in ui.active_decks[..screen_count].iter().enumerate() {
        if !side_control[index] {
            continue;
        }
        let device = devices[index];
        let deck = &ui.decks[active];
        let group = controller.deck_led_group(index);
        let pads = if decks[active].pad_mode == PadMode::HotCue {
            let mut flashing_off = 0;
            let mut flashing = 0;
            for (pad, pending) in decks[active].scheduled_hot_cues.iter_mut().enumerate() {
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
            Some(cue_pad_values(
                deck,
                &ui.performer_decks[active].cues,
                decks[active].hotcue_feedback | flashing,
                flashing_off,
            ))
        } else if decks[active].pad_mode == PadMode::Looper {
            Some(super::looper::looper_pad_values(
                index,
                looper_pages[index],
                &ui.looper_playing,
            ))
        } else if decks[active].pad_mode == PadMode::Stems {
            Some(stem_pad_values(
                decks[active].stem_leds,
                decks[active].stem_solo_leds,
            ))
        } else {
            None
        };
        let displayed = pads.map(|values| (active, values));
        if sides[index].displayed_pads != displayed {
            sides[index].displayed_pads = displayed;
            if let Some(pads) = pads {
                for (pad, value) in pads.into_iter().enumerate() {
                    encdr.set_led_in_group(device, group, &format!("pad_{}", pad + 1), value);
                }
            }
        }
        let browsing = ui.browser_screens[index];
        if !browsing {
            sides[index].preview_scrub = 0.0;
            sides[index].preview_scrub_sent_at = None;
        }
        if sides[index].browser_exit_leds != Some(browsing) {
            sides[index].browser_exit_leds = Some(browsing);
            let value = if browsing {
                LedValue::Bright
            } else {
                LedValue::Off
            };
            let browse_toggle = if browsing {
                LedValue::Bright
            } else {
                LedValue::Dim
            };
            encdr.set_led_in_group(device, group, "screen_right_1", browse_toggle);
            encdr.set_led_in_group(device, group, "back", value);
            let deck_button_value = if browsing {
                LedValue::Off
            } else {
                LedValue::Bright
            };
            for name in [
                "screen_left_2",
                "screen_left_3",
                "screen_right_2",
                "screen_right_3",
            ] {
                encdr.set_led_in_group(device, group, name, deck_button_value);
            }
            for (stem, name) in ["on_1", "on_2", "on_3", "on_4"]
                .into_iter()
                .enumerate()
                .filter(|_| controller != Controller::S5)
            {
                let value = if browsing {
                    if stem == 3 {
                        LedValue::Bright
                    } else {
                        LedValue::Off
                    }
                } else {
                    decks[active].stem_leds[stem]
                };
                encdr.set_led_in_group(device, group, name, value);
            }
            if controller == Controller::S5 {
                encdr.set_led_in_group(device, group, "screen_right_4", browse_toggle);
                encdr.set_led_in_group(device, group, "screen_left_1", LedValue::Dim);
            }
            sides[index].sort_leds = None;
        }
        let sort_open = ui.browser_sort_menu[index];
        if browsing && sides[index].sort_leds != Some(sort_open) {
            sides[index].sort_leds = Some(sort_open);
            let value = if sort_open {
                LedValue::Bright
            } else {
                LedValue::Off
            };
            let led = if controller == Controller::S5 {
                "screen_left_1"
            } else {
                "on_1"
            };
            encdr.set_led_in_group(device, group, led, value);
        }
        let strip = &sides[index].strip;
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
        if sides[index].touchstrip_led_positions != Some(marker) {
            sides[index].touchstrip_led_positions = Some(marker);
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
            let blue = leds.map(|orange| if track_loaded && orange == 0 { 0x14 } else { 0 });
            encdr.set_led_strip_in_group(device, group, "touchstrip_blue", &blue);
            encdr.set_led_strip_in_group(device, group, "touchstrip_orange", &leds);
        }

        let step = loop_led_step(deck);
        if sides[index].loop_led_steps == Some(step) {
            continue;
        }
        sides[index].loop_led_steps = Some(step);
        if controller == Controller::S5 {
            let value = if step.is_some() {
                LedValue::Bright
            } else {
                LedValue::Dim
            };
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
pub(super) fn loop_led_step(deck: &telemetry::DeckUpdate) -> Option<u8> {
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

pub(super) fn update_deck_layer_led(
    encdr: &Encdr,
    device: encdr::core::event::DeviceId,
    controller: Controller,
    side: usize,
    active: usize,
) {
    let group = controller.deck_led_group(side);
    if controller.is_d2() {
        for (deck, name) in ["deck_a", "deck_b", "deck_c", "deck_d"]
            .into_iter()
            .enumerate()
        {
            encdr.set_led_in_group(
                device,
                group,
                name,
                if deck == active {
                    LedValue::Bright
                } else {
                    LedValue::Off
                },
            );
        }
    }
    for (alternate, name) in ["deck_white", "deck_blue"].into_iter().enumerate() {
        let value = if alternate == active / 2 {
            LedValue::Bright
        } else {
            LedValue::Off
        };
        encdr.set_led_in_group(device, group, name, value);
    }
}
