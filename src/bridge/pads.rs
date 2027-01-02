use super::*;

pub(super) fn send_hot_cue_action(tx: &crossbeam_channel::Sender<Vec<u8>>, cc: u8) {
    let _ = tx.send(vec![0xbf, cc, 127]);
    let _ = tx.send(vec![0xbf, cc, 0]);
}

pub(super) fn update_scheduled_cue_feedback(
    pending: &mut Option<std::time::Instant>,
    active: bool,
) {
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
    fn decks_c_and_d_take_the_cue_colours_of_the_performer_feed() {
        let mut cues = [None; 8];
        cues[0] = Some((1_000, 0xff00_5aff));
        cues[3] = Some((9_000, 0xffff_d60a));
        let pads = cue_pad_values(&Default::default(), &cues, 0b0000_0011, 0);
        assert_eq!(pads[0], LedValue::Rgb { r: 0, g: 0, b: 255 });
        // Set, but without a colour from djay: the pad's usual one.
        assert_eq!(pads[1], LedValue::Rgb { r: 255, g: 64, b: 0 });
        // djay has not reported this pad as set.
        assert_eq!(pads[3], LedValue::Off);
    }

    #[test]
    fn djay_cue_colours_keep_their_hue() {
        // The colours djay sends, as logged from its PERFORMER feed.
        for (djay, pad) in [
            (0xff_eb163a, [255, 0, 0]),
            (0xff_ff3377, [255, 0, 48]),
            (0xff_f27900, [255, 64, 0]),
            (0xff_f2b600, [255, 224, 0]),
            (0xff_22c715, [0, 255, 0]),
            (0xff_00e586, [0, 255, 0]),
            (0xff_00ccca, [0, 255, 255]),
            (0xff_007eff, [0, 0, 255]),
            (0xff_6a4dff, [32, 0, 255]),
            (0xff_d12ab5, [255, 0, 192]),
        ] {
            assert_eq!(s8_pad_color(djay), pad, "{djay:x}");
        }
    }

    #[test]
    fn blink_dark_phase_only_turns_off_the_scheduled_pad() {
        let deck = telemetry::DeckUpdate {
            cues: vec![0, 1],
            ..Default::default()
        };
        let steady = cue_pad_values(&deck, &[None; 8], 0, 0);
        assert!(matches!(steady[0], LedValue::Rgb { .. }));
        assert!(matches!(steady[1], LedValue::Rgb { .. }));
        assert_eq!(steady[2], LedValue::Off);
        let blinking = cue_pad_values(&deck, &[None; 8], 0, 1);
        assert_eq!(blinking[0], LedValue::Off);
        assert_eq!(blinking[1..], steady[1..]);
    }
}

pub(super) fn stem_pad_values(stems: [LedValue; 4], solos: [bool; 4]) -> [LedValue; 8] {
    std::array::from_fn(|pad| {
        if pad < 4 {
            let level = if stems[pad] == LedValue::Off { 24 } else { 255 };
            LedValue::Rgb {
                r: 0,
                g: level,
                b: level,
            }
        } else {
            let level = if solos[pad - 4] { 255 } else { 24 };
            LedValue::Rgb {
                r: level,
                g: level / 2,
                b: 0,
            }
        }
    })
}

#[cfg(test)]
#[test]
pub(super) fn s5_shift_remix_enables_stems_and_keeps_plain_remix() {
    assert_eq!(Controller::S5.pad_mode(81, false), Some(PadMode::Remix));
    assert_eq!(Controller::S5.pad_mode(81, true), Some(PadMode::Stems));
    assert_eq!(Controller::S8.pad_mode(81, true), Some(PadMode::Remix));
    let pads = stem_pad_values([LedValue::Off; 4], [false, false, true, false]);
    assert_eq!(
        pads[6],
        LedValue::Rgb {
            r: 255,
            g: 127,
            b: 0
        }
    );
    assert_eq!(pads[5], LedValue::Rgb { r: 24, g: 12, b: 0 });
}

pub(super) fn update_pad_mode_leds(
    encdr: &Encdr,
    device: encdr::core::event::DeviceId,
    group: &str,
    mode: PadMode,
) {
    for (index, name) in ["hotcue_blue", "loop_blue", "freeze_blue", "remix_white"]
        .into_iter()
        .enumerate()
    {
        let value = if index == mode.button_index() {
            LedValue::Bright
        } else {
            LedValue::Dim
        };
        encdr.set_led_in_group(device, group, name, value);
    }
    if matches!(mode, PadMode::Loop | PadMode::Freeze | PadMode::Remix) {
        let color = match mode {
            PadMode::Loop => LedValue::Rgb { r: 0, g: 0, b: 64 }, // Auto Loop
            PadMode::Freeze => LedValue::Rgb {
                r: 0,
                g: 128,
                b: 128,
            }, // Slicer
            PadMode::Remix => LedValue::Rgb {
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

/// SYSTEM ONE telemetry has the cue colours of decks A/B. `performer_cues` has those of C/D.
pub(super) fn cue_pad_values(
    deck: &telemetry::DeckUpdate,
    performer_cues: &[Option<(i32, u32)>; 8],
    hotcue_feedback: u8,
    flashing_off: u8,
) -> [LedValue; 8] {
    const FALLBACK_COLORS: [u32; 8] = [
        0xff0000, 0xff6400, 0x0000ff, 0xffe000, 0x00ff00, 0xff00c0, 0x00ffff, 0x6000ff,
    ];
    std::array::from_fn(|pad| {
        let bit = 1 << pad;
        let cue = pad as u32;
        if flashing_off & bit != 0 || (hotcue_feedback & bit == 0 && !deck.cues.contains(&cue)) {
            return LedValue::Off;
        }
        let color = deck
            .cue_colors
            .get(&cue)
            .copied()
            .or(performer_cues[pad].map(|(_, argb)| argb))
            .unwrap_or(FALLBACK_COLORS[pad]);
        let [r, g, b] = s8_pad_color(color);
        LedValue::Rgb { r, g, b }
    })
}

pub(super) fn s8_pad_color(argb: u32) -> [u8; 3] {
    // The S8's pads wash djay's slightly mixed cue colors toward pink/yellow/turquoise.
    // Snap each telemetry color to the closest saturated pad color so the hue reads correctly.
    const PALETTE: [([u8; 3], [u8; 3]); 9] = [
        // (colour from djay, colour for the pad)
        ([255, 0, 0], [255, 0, 0]),     // red
        ([255, 64, 0], [255, 64, 0]),   // orange
        ([0, 0, 255], [0, 0, 255]),     // blue
        ([255, 224, 0], [255, 224, 0]), // yellow
        ([0, 255, 0], [0, 255, 0]),     // green
        ([255, 0, 192], [255, 0, 192]), // hot pink
        ([0, 255, 255], [0, 255, 255]), // turquoise
        ([32, 0, 255], [32, 0, 255]), // purple; reduced red to distinguish it from hot pink on the S8
        // djay's section colours that fall closer to a neighbour than to their own hue.
        ([255, 51, 119], [255, 0, 48]), // pinkish red, not hot pink
    ];
    let source = [
        ((argb >> 16) & 0xff) as i32,
        ((argb >> 8) & 0xff) as i32,
        (argb & 0xff) as i32,
    ];
    // djay has a green and a turquoise that are close together: tell them apart by hue, where
    // 120 is pure green and 180 turquoise.
    let [r, g, b] = source;
    if g > r && g >= b && g > 100 && r < b && r * 2 < g {
        let hue = 120 + 60 * (b - r) / (g - r);
        return if hue < 163 { [0, 255, 0] } else { [0, 255, 255] };
    }
    PALETTE
        .iter()
        .min_by_key(|(from, _)| {
            source
                .iter()
                .zip(from.iter())
                .map(|(source, from)| (source - i32::from(*from)).pow(2))
                .sum::<i32>()
        })
        .map_or([255, 255, 255], |(_, pad)| *pad)
}

pub(super) enum PadAction {
    Control(u8),
    Solo(Vec<u8>),
    Schedule(u8),
}
impl PadMode {
    fn button_index(self) -> usize {
        match self {
            Self::HotCue => 0,
            Self::Loop => 1,
            Self::Freeze | Self::Looper => 2,
            Self::Remix | Self::Stems => 3,
        }
    }
    pub(super) fn action(self, deck: usize, cc: u8, shift: bool) -> PadAction {
        let pad = cc - 8;
        match self {
            Self::HotCue if shift => PadAction::Schedule(48 + 8 * deck as u8 + pad),
            Self::HotCue => PadAction::Control(cc),
            Self::Loop => PadAction::Control(88 + pad),
            Self::Freeze => PadAction::Control(96 + pad),
            Self::Remix => PadAction::Control(104 + pad),
            Self::Stems if pad < 4 => PadAction::Control(64 + pad),
            Self::Stems => PadAction::Solo(vec![0xbe, 32 + deck as u8 * 4 + (pad - 4), 127]),
            // Looper pads are handled before this, with their own page layout.
            Self::Looper => PadAction::Control(cc),
        }
    }
}
#[test]
pub(super) fn pad_ranges_and_shift_routing() {
    for (mode, base) in [
        (PadMode::HotCue, 8),
        (PadMode::Loop, 88),
        (PadMode::Freeze, 96),
        (PadMode::Remix, 104),
    ] {
        for pad in 0..8 {
            assert!(matches!(mode.action(0,8+pad,false),PadAction::Control(cc) if cc==base+pad));
        }
    }
    for deck in 0..4 {
        assert!(
            matches!(PadMode::HotCue.action(deck,15,true),PadAction::Schedule(cc) if cc==55+8*deck as u8)
        );
        assert!(
            matches!(PadMode::Stems.action(deck,15,false),PadAction::Solo(msg) if msg==[0xbe,35+4*deck as u8,127])
        );
    }
}
