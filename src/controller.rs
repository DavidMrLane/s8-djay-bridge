use encdr::{ControllerFilter, core::event::DeviceId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Controller {
    S8,
    S5,
    D2,
    D2Pair,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadMode {
    #[default]
    HotCue,
    Loop,
    Freeze,
    Remix,
    Stems,
    /// djay's Looper (S8: Freeze; Shift + Freeze keeps the Slicer).
    Looper,
}

impl Controller {
    pub fn pad_mode(self, button: u8, shift: bool) -> Option<PadMode> {
        Some(match button {
            78 => PadMode::HotCue,
            79 => PadMode::Loop,
            80 if self == Self::S8 && !shift => PadMode::Looper,
            80 => PadMode::Freeze,
            81 if self == Self::S5 && shift => PadMode::Stems,
            81 => PadMode::Remix,
            _ => return None,
        })
    }

    pub fn filter() -> ControllerFilter {
        ControllerFilter::Ids(vec![(0x17cc, 0x1370), (0x17cc, 0x1420), (0x17cc, 0x1400)])
    }

    pub fn from_device(device: DeviceId) -> Self {
        match device.product_id() {
            0x1420 => Self::S5,
            0x1400 => Self::D2,
            _ => Self::S8,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::S8 => "Kontrol S8",
            Self::S5 => "Kontrol S5",
            Self::D2 => "Kontrol D2",
            Self::D2Pair => "Kontrol D2 pair",
        }
    }

    pub fn screen_count(self) -> usize {
        if self == Self::D2 { 1 } else { 2 }
    }

    pub fn deck_side(self, deck: usize) -> usize {
        if self == Self::D2 { 0 } else { deck % 2 }
    }

    pub fn is_d2(self) -> bool {
        matches!(self, Self::D2 | Self::D2Pair)
    }

    pub fn deck_led_group(self, side: usize) -> &'static str {
        if self.is_d2() {
            ""
        } else {
            ["left_deck", "right_deck"][side]
        }
    }

    pub fn deck_selection(
        self,
        name: &str,
        active: [usize; 2],
        side: usize,
    ) -> Option<(usize, usize)> {
        match name {
            "left_deck" if self == Self::D2 => Some((0, (active[0] + 1) % 4)),
            "left_deck" => Some((0, active[0] ^ 2)),
            "right_deck" => Some((1, active[1] ^ 2)),
            "deck_a" if self.is_d2() && (self == Self::D2 || side == 0) => Some((side, 0)),
            "deck_b" if self.is_d2() && (self == Self::D2 || side == 1) => Some((side, 1)),
            "deck_c" if self.is_d2() && (self == Self::D2 || side == 0) => Some((side, 2)),
            "deck_d" if self.is_d2() && (self == Self::D2 || side == 1) => Some((side, 3)),
            _ => None,
        }
    }

    pub fn input_name(self, name: &'static str, side: usize) -> &'static str {
        if !self.is_d2() {
            return name;
        }
        match name {
            "touchstrip" => ["left_touchstrip", "right_touchstrip"][side],
            "browse" => ["browse_encoder_left", "browse_encoder_right"][side],
            "loop_enc" => ["loop_encoder_left", "loop_encoder_right"][side],
            "encoder_loop_press" => ["left_loop_push", "right_loop_push"][side],
            "encoder_loop_touch" => ["left_loop_touch", "right_loop_touch"][side],
            "encoder_browse_press" => ["left_browse_push", "right_browse_push"][side],
            "back" => ["left_back", "right_back"][side],
            "cue" => ["left_cue", "right_cue"][side],
            "deck" => ["left_deck", "right_deck"][side],
            "fader_1" => ["left_fader_1", "right_fader_1"][side],
            "fader_2" => ["left_fader_2", "right_fader_2"][side],
            "fader_3" => ["left_fader_3", "right_fader_3"][side],
            "fader_4" => ["left_fader_4", "right_fader_4"][side],
            "flux" => ["left_flux", "right_flux"][side],
            "freeze" => ["left_freeze", "right_freeze"][side],
            "fx_1" => ["left_fx_1", "right_fx_1"][side],
            "fx_2" => ["left_fx_2", "right_fx_2"][side],
            "fx_3" => ["left_fx_3", "right_fx_3"][side],
            "fx_4" => ["left_fx_4", "right_fx_4"][side],
            "fx_dial_1" => ["left_fx_dial_1", "right_fx_dial_1"][side],
            "fx_dial_2" => ["left_fx_dial_2", "right_fx_dial_2"][side],
            "fx_dial_3" => ["left_fx_dial_3", "right_fx_dial_3"][side],
            "fx_dial_4" => ["left_fx_dial_4", "right_fx_dial_4"][side],
            "fx_select" => ["left_fx_select", "right_fx_select"][side],
            "hotcue" => ["left_hotcue", "right_hotcue"][side],
            "loop" => ["left_loop", "right_loop"][side],
            "on_1" => ["left_on_1", "right_on_1"][side],
            "on_2" => ["left_on_2", "right_on_2"][side],
            "on_3" => ["left_on_3", "right_on_3"][side],
            "on_4" => ["left_on_4", "right_on_4"][side],
            "pad_1" => ["left_pad_1", "right_pad_1"][side],
            "pad_2" => ["left_pad_2", "right_pad_2"][side],
            "pad_3" => ["left_pad_3", "right_pad_3"][side],
            "pad_4" => ["left_pad_4", "right_pad_4"][side],
            "pad_5" => ["left_pad_5", "right_pad_5"][side],
            "pad_6" => ["left_pad_6", "right_pad_6"][side],
            "pad_7" => ["left_pad_7", "right_pad_7"][side],
            "pad_8" => ["left_pad_8", "right_pad_8"][side],
            "play" => ["left_play", "right_play"][side],
            "remix" => ["left_remix", "right_remix"][side],
            "screen_encoder_1" => ["left_screen_encoder_1", "right_screen_encoder_1"][side],
            "screen_encoder_2" => ["left_screen_encoder_2", "right_screen_encoder_2"][side],
            "screen_encoder_3" => ["left_screen_encoder_3", "right_screen_encoder_3"][side],
            "screen_encoder_4" => ["left_screen_encoder_4", "right_screen_encoder_4"][side],
            "screen_encoder_touch_1" => [
                "left_screen_encoder_touch_1",
                "right_screen_encoder_touch_1",
            ][side],
            "screen_left_1" => ["left_screen_left_1", "right_screen_left_1"][side],
            "screen_left_2" => ["left_screen_left_2", "right_screen_left_2"][side],
            "screen_left_3" => ["left_screen_left_3", "right_screen_left_3"][side],
            "screen_left_4" => ["left_screen_left_4", "right_screen_left_4"][side],
            "screen_right_1" => ["left_screen_right_1", "right_screen_right_1"][side],
            "screen_right_2" => ["left_screen_right_2", "right_screen_right_2"][side],
            "screen_right_3" => ["left_screen_right_3", "right_screen_right_3"][side],
            "screen_right_4" => ["left_screen_right_4", "right_screen_right_4"][side],
            "shift" => ["left_shift", "right_shift"][side],
            "sync" => ["left_sync", "right_sync"][side],
            _ => name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encdr::device::loader::DescriptorRegistry;

    #[test]
    fn paired_d2_controls_stay_on_their_assigned_decks() {
        let pair = Controller::D2Pair;
        assert_eq!(pair.input_name("browse", 1), "browse_encoder_right");
        assert_eq!(pair.input_name("fader_1", 1), "right_fader_1");
        assert_eq!(
            pair.deck_selection(pair.input_name("deck", 0), [0, 1], 0),
            Some((0, 2))
        );
        assert_eq!(
            pair.deck_selection(pair.input_name("deck", 1), [0, 1], 1),
            Some((1, 3))
        );
        assert_eq!(pair.deck_selection("deck_d", [0, 1], 0), None);
        assert_eq!(pair.deck_selection("deck_d", [0, 1], 1), Some((1, 3)));
        assert_eq!(pair.deck_side(2), 0);
        assert_eq!(pair.deck_side(3), 1);
    }

    #[test]
    fn supported_controllers_match_encdr_screen_and_led_layouts() {
        let mut registry = DescriptorRegistry::new();
        registry.load_builtins().unwrap();
        registry
            .load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/descriptors"))
            .unwrap();
        for (controller, product_id) in [
            (Controller::S8, 0x1370),
            (Controller::S5, 0x1420),
            (Controller::D2, 0x1400),
        ] {
            let descriptor = registry.find(0x17cc, product_id).unwrap();
            assert!(Controller::filter().matches(descriptor));
            assert_eq!(descriptor.screens.len(), controller.screen_count());
            for side in 0..controller.screen_count() {
                assert!(
                    descriptor
                        .leds
                        .iter()
                        .any(|group| group.id == controller.deck_led_group(side))
                );
            }
        }
    }

    #[test]
    fn d2_reuses_deck_controls_and_displays_any_djay_deck_on_its_single_screen() {
        let d2 = Controller::D2;
        assert_eq!(
            crate::mapping::button_message(d2.input_name("play", 0), true),
            Some(vec![0xb0, 0, 127])
        );
        assert_eq!(d2.input_name("browse", 0), "browse_encoder_left");
        assert_eq!(d2.input_name("encoder_loop_touch", 0), "left_loop_touch");
        assert_eq!(d2.deck_selection("deck_d", [0, 1], 0), Some((0, 3)));
        assert_eq!(
            d2.deck_selection(d2.input_name("deck", 0), [3, 1], 0),
            Some((0, 0))
        );
        assert_eq!(d2.deck_side(3), 0);
        assert_eq!(
            Controller::S8.deck_selection("right_deck", [0, 1], 1),
            Some((1, 3))
        );
    }

    #[test]
    fn d2_strip_follows_physical_side() {
        assert_eq!(
            Controller::D2.input_name("touchstrip", 0),
            "left_touchstrip"
        );
        assert_eq!(
            Controller::D2Pair.input_name("touchstrip", 1),
            "right_touchstrip"
        );
    }

    #[test]
    fn s5_reports_decode_physical_controls() {
        use encdr::{core::event::Event, device::parser::PacketParser};
        let mut registry = DescriptorRegistry::new();
        registry.load_builtins().unwrap();
        registry
            .load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/descriptors"))
            .unwrap();
        let desc = registry.find(0x17cc, 0x1420).unwrap().clone();
        let names = registry.intern_descriptor_names(&desc);
        let mut parser = PacketParser::new(DeviceId::default(), &desc, names);
        let mut events = Vec::new();
        let mut buttons = [0; 30];
        buttons[0] = 1;
        parser.parse_from("control", &buttons, &mut events);
        events.clear();
        buttons[9] = 0x10;
        parser.parse_from("control", &buttons, &mut events);
        assert!(events.iter().any(|e| matches!(
            e,
            Event::Button {
                name: "left_shift",
                pressed: true,
                ..
            }
        )));
        assert!(!events.iter().any(|e| matches!(
            e,
            Event::Button {
                name: "left_play",
                ..
            }
        )));
        events.clear();
        buttons[9] = 4;
        buttons[12] = 0x20;
        buttons[1] = 0xf1;
        buttons[2] = 0x1f;
        buttons[21] = 2;
        buttons[27] = 1;
        parser.parse_from("control", &buttons, &mut events);
        for expected in ["left_play", "right_play"] {
            assert!(events.iter().any(
                |e| matches!(e, Event::Button { name, pressed: true, .. } if *name == expected)
            ));
        }
        for (expected, step) in [
            ("browse_encoder_left", 1),
            ("loop_encoder_left", -1),
            ("browse_encoder_right", -1),
            ("loop_encoder_right", 1),
        ] {
            assert!(events.iter().any(|e| matches!(e, Event::Encoder { name, delta, .. } if *name == expected && *delta == step)), "{expected}");
        }
        for (expected, position) in [("left_touchstrip", 0.5), ("right_touchstrip", 0.25)] {
            assert!(events.iter().any(|e| matches!(e, Event::Slider {name,value,..} if *name == expected && *value == position)), "{expected}");
        }
        let mut analog = [0; 79];
        analog[0] = 2;
        parser.parse_from("control", &analog, &mut events);
        events.clear();
        for byte in [1, 3, 5, 7, 9, 19, 59, 73] {
            analog[byte..byte + 2].copy_from_slice(&4095u16.to_le_bytes());
        }
        parser.parse_from("control", &analog, &mut events);
        for expected in [
            "mixer_fader_a",
            "mixer_fader_b",
            "mixer_fader_c",
            "mixer_fader_d",
            "crossfader",
            "mixer_gain_a",
            "left_fx_dial_1",
            "right_fx_dial_4",
        ] {
            assert!(events.iter().any(|e| matches!(e, Event::Slider { name,value,.. } if *name == expected && *value == 1.0)), "{expected}");
        }
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::EncoderFine { .. }))
        );
    }

    #[test]
    fn s5_led_reports_keep_meters_separate_from_buttons() {
        use encdr::{LedValue, device::led_builder::LedBuilder};
        let mut registry = DescriptorRegistry::new();
        let desc = registry
            .load_json(include_str!("../descriptors/ni_kontrol_s5.json"))
            .unwrap();
        for (side, layout) in desc.leds[..2].iter().enumerate() {
            let mut leds = LedBuilder::new(layout, &desc.interfaces[0]);
            assert!(leds.set("play", LedValue::Bright));
            assert!(leds.set_strip("touchstrip_blue", &[1; 25]));
            assert!(leds.set_strip("touchstrip_orange", &[2; 25]));
            let report = leds.flush().unwrap();
            assert_eq!(report.len(), 105);
            assert_eq!(report[0], 0x80 + side as u8);
            assert_ne!(report[54], 0);
            assert_eq!(&report[55..80], &[1; 25]);
            assert_eq!(&report[80..], &[2; 25]);
        }
        let mut mixer = LedBuilder::new(&desc.leds[2], &desc.interfaces[0]);
        assert!(mixer.set("mixer_cue_d", LedValue::Bright));
        assert!(mixer.set("mixer_filter_on_a", LedValue::Bright));
        for (deck, offset) in [(0, 30), (1, 41), (2, 19), (3, 52)] {
            let mut payload = [0; 73];
            crate::bridge::mixer::update_mixer_vu_payload(&mut payload, deck, 127);
            assert!(mixer.set_strip("channel_meters", &payload[..44]));
            let report = mixer.flush().unwrap();
            assert_eq!(report.len(), 74);
            assert_eq!(report[0], 0x82);
            assert_ne!(report[1 + 18], 0);
            assert_ne!(report[1 + 11], 0);
            assert_eq!(&report[1 + offset..1 + offset + 11], &[127; 11]);
            assert_eq!(report[20..].iter().filter(|&&v| v != 0).count(), 11);
        }
    }
}
