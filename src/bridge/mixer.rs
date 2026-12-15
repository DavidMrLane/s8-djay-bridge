use super::*;

pub(super) fn mixer_cue_led_value(enabled: bool) -> LedValue {
    if enabled {
        LedValue::Single(255)
    } else {
        LedValue::Off
    }
}

pub(super) fn turn_off_mixer_cue(tx: &crossbeam_channel::Sender<Vec<u8>>, name: &str) {
    // djay's mapping toggles PFL on a press. Call this only when feedback says it is on.
    for pressed in [true, false] {
        if let Some(message) = mapping::button_message(name, pressed) {
            let _ = tx.send(message);
        }
    }
}

pub(super) fn mixer_channel_index(name: &str, prefix: &str) -> Option<usize> {
    let name = name.strip_prefix(prefix)?;
    match name.rsplit('_').next()? {
        "a" => Some(0),
        "b" => Some(1),
        "c" => Some(2),
        "d" => Some(3),
        _ => None,
    }
}

pub(crate) fn update_mixer_vu_payload(payload: &mut [u8; 73], deck: u8, value: u8) {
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

#[test]
pub(super) fn meter_writes_only_its_channel_and_trailer() {
    for (deck, start) in [(0, 11), (1, 22), (2, 0), (3, 33)] {
        let mut report = [17; 73];
        update_mixer_vu_payload(&mut report, deck, 127);
        let mut expected = [17; 73];
        expected[start..start + 11].fill(127);
        expected[72] = 127;
        assert_eq!(report, expected);
        update_mixer_vu_payload(&mut report, deck, 0);
        expected[start..start + 11].fill(0);
        assert_eq!(report, expected);
    }
}

impl Bridge {
    /// Returns true when the event was consumed by the mixer.
    pub(super) fn mixer_button(
        &mut self,
        device: encdr::DeviceId,
        has_control: bool,
        name: &'static str,
        pressed: bool,
    ) -> bool {
        if let Some(channel) = mixer_channel_index(name, "mixer_cue_")
            .or_else(|| mixer_channel_index(name, "mixer_filter_on_"))
        {
            tracing::debug!(
                target: "s8_mixer",
                name, pressed, software = self.channels[channel].software,
                "S8 mixer button"
            );
        }
        // Allow a Cue release through if the channel switched modes
        // while the button was held.
        if pressed
            && mixer_channel_index(name, "mixer_cue_")
                .is_some_and(|channel| !self.channels[channel].software)
        {
            return true;
        }
        if let Some(channel) = mixer_channel_index(name, "mixer_filter_on_") {
            if self.channels[channel].software {
                let shifted = if pressed {
                    self.channels[channel].shifted_filter_pressed =
                        self.sides.iter().any(|side| side.shift);
                    self.channels[channel].shifted_filter_pressed
                } else {
                    std::mem::take(&mut self.channels[channel].shifted_filter_pressed)
                };
                if shifted {
                    // The S8 can change the LED locally when the
                    // button is pressed. Restore djay's state even
                    // if Shift is released before the Filter button.
                    if has_control && let Some(value) = self.channels[channel].filter_leds {
                        self.encdr.reassert_led(device, name, value);
                    }
                }
                if pressed && shifted {
                    let cc = 20 + channel as u8;
                    let _ = self.tx.send(vec![0xbf, cc, 127]);
                    let _ = self.tx.send(vec![0xbf, cc, 0]);
                } else if pressed {
                    for pressed in [true, false] {
                        if let Some(message) = mapping::button_message(name, pressed) {
                            let _ = self.tx.send(message);
                        }
                    }
                }
            }
            return true;
        }
        let mixer_channel = match name {
            "deck_assign_a" => Some((0, "mixer_direct_thru_a")),
            "deck_assign_b" => Some((1, "mixer_direct_thru_b")),
            "deck_assign_c" => Some((2, "mixer_direct_thru_c")),
            "deck_assign_d" => Some((3, "mixer_direct_thru_d")),
            _ => None,
        };
        if let Some((channel, mode_led)) = mixer_channel {
            if self.controller != Controller::S8 {
                return true;
            }
            let was_pressed = self.channels[channel].mode_pressed;
            self.channels[channel].mode_pressed = pressed && has_control;
            if was_pressed && !pressed && has_control {
                let software = !self.channels[channel].software;
                self.channels[channel].software = software;
                tracing::debug!(target: "s8_mixer", name, software, "S8 channel mode");
                let level = if software {
                    self.channels[channel].software_fader_levels
                } else {
                    Some(0.0)
                };
                if let Some(message) =
                    level.and_then(|level| mapping::slider_message(MIXER_FADERS[channel], level))
                {
                    let _ = self.tx.send(message);
                }
                let mode = if software {
                    LedValue::Bright
                } else {
                    LedValue::Off
                };
                self.encdr.reassert_led(device, mode_led, mode);
                if software {
                    if let Some(value) = self.channels[channel].filter_leds {
                        self.encdr
                            .reassert_led(device, MIXER_FILTERS[channel], value);
                    }
                    if let Some(enabled) = self.channels[channel].cue_enabled {
                        self.encdr.reassert_led(
                            device,
                            MIXER_CUES[channel],
                            mixer_cue_led_value(enabled),
                        );
                    }
                    self.mixer_ready_at = std::time::Instant::now() + Duration::from_millis(500);
                } else if self.channels[channel].cue_enabled == Some(true) {
                    turn_off_mixer_cue(&self.tx, MIXER_CUES[channel]);
                }
                self.mixer_dirty = true;
            }
            return true;
        }
        false
    }
}
