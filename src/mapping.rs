pub fn slider_message(name: &str, value: f32) -> Option<Vec<u8>> {
    let (cc, channel) = match name {
        "mixer_fader_a" => (20, 0),
        "mixer_fader_b" => (21, 0),
        "mixer_fader_c" => (20, 2),
        "mixer_fader_d" => (21, 3),
        "crossfader" => {
            // Endpoints observed in the S8 crossfader capture.
            let position = ((value - 43.0) / (4085.0 - 43.0)).clamp(0.0, 1.0);
            return Some(vec![0xBF, 8, (position * 127.0).round() as u8]);
        }
        "left_fader_1" => (30, 0),
        "left_fader_2" => (31, 0),
        "left_fader_3" => (32, 0),
        "left_fader_4" => (33, 0),
        "right_fader_1" => (34, 1),
        "right_fader_2" => (35, 1),
        "right_fader_3" => (36, 1),
        "right_fader_4" => (37, 1),
        "left_fx_dial_1" => (60, 0),
        "left_fx_dial_2" => (61, 0),
        "left_fx_dial_3" => (62, 0),
        "left_fx_dial_4" => (63, 0),
        "right_fx_dial_1" => (60, 1),
        "right_fx_dial_2" => (61, 1),
        "right_fx_dial_3" => (62, 1),
        "right_fx_dial_4" => (63, 1),
        "mixer_gain_a" => (40, 0),
        "mixer_gain_b" => (41, 0),
        "mixer_gain_c" => (42, 0),
        "mixer_gain_d" => (43, 0),
        "mixer_eq_hi_a" => (44, 0),
        "mixer_eq_hi_b" => (45, 0),
        "mixer_eq_hi_c" => (46, 0),
        "mixer_eq_hi_d" => (47, 0),
        "mixer_eq_mid_a" => (48, 0),
        "mixer_eq_mid_b" => (49, 0),
        "mixer_eq_mid_c" => (50, 0),
        "mixer_eq_mid_d" => (51, 0),
        "mixer_eq_low_a" => (52, 0),
        "mixer_eq_low_b" => (53, 0),
        "mixer_eq_low_c" => (54, 0),
        "mixer_eq_low_d" => (55, 0),
        "mixer_filter_a" => (56, 0),
        "mixer_filter_b" => (57, 0),
        "mixer_filter_c" => (58, 0),
        "mixer_filter_d" => (59, 0),
        _ => return None,
    };
    Some(vec![
        0xB0 | channel,
        cc,
        (value.clamp(0.0, 1.0) * 127.0).round() as u8,
    ])
}

pub fn button_message(name: &str, pressed: bool) -> Option<Vec<u8>> {
    if let Some(suffix) = name.strip_prefix("mixer_filter_on_") {
        let cc = match suffix {
            "a" => 16,
            "b" => 17,
            "c" => 18,
            "d" => 19,
            _ => return None,
        };
        return Some(vec![0xBF, cc, if pressed { 127 } else { 0 }]);
    }

    if let Some(suffix) = name.strip_prefix("mixer_cue_") {
        let cc = match suffix {
            "a" => 16,
            "b" => 17,
            "c" => 18,
            "d" => 19,
            _ => return None,
        };
        return Some(vec![0xB0, cc, if pressed { 127 } else { 0 }]);
    }

    let (deck, control) = if let Some(suffix) = name.strip_prefix("left_") {
        (0, suffix)
    } else if let Some(suffix) = name.strip_prefix("right_") {
        (1, suffix)
    } else {
        return None;
    };
    let (cc, channel) = match control {
        "play" => (0, deck),
        "shift" => (28, deck),
        "cue" => (1, deck),
        "sync" => (2, deck),
        "back" => (3, deck),
        "browse_push" => (121, deck),
        "flux" => (112, deck),
        "hotcue" => (78, deck),
        "loop" => (79, deck),
        "loop_push" => (114, deck),
        "freeze" => (80, deck),
        "remix" => (81, deck),
        "fx_select" => (82, deck),
        "fx_1" => (119, deck), // Rescue: turn off all effects.
        "fx_2" => (83, deck),
        "fx_3" => (84, deck),
        "fx_4" => (85, deck),
        "on_1" => (64, deck),
        "on_2" => (65, deck),
        "on_3" => (66, deck),
        "on_4" => (67, deck),
        _ if control.starts_with("pad_") => {
            let pad = control[4..].parse::<u8>().ok()?;
            if !(1..=8).contains(&pad) {
                return None;
            }
            // The djay profile assigns hotcue pads to CCs 8–15.
            (7 + pad, deck)
        }
        _ => return None,
    };
    Some(vec![0xB0 | channel, cc, if pressed { 127 } else { 0 }])
}

pub fn encoder_fine_message(name: &str, delta: f32) -> Option<Vec<u8>> {
    let (cc, channel) = match name {
        "left_screen_encoder_1" => (72, 0),
        "left_screen_encoder_2" => (73, 0),
        "left_screen_encoder_3" => (74, 0),
        "left_screen_encoder_4" => (75, 0),
        "right_screen_encoder_1" => (72, 1),
        "right_screen_encoder_2" => (73, 1),
        "right_screen_encoder_3" => (74, 1),
        "right_screen_encoder_4" => (75, 1),
        _ => return None,
    };
    let value = if delta >= 0.0 { 1 } else { 127 };
    Some(vec![0xB0 | channel, cc, value])
}
