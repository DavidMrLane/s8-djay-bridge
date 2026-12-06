use encdr::{ControllerFilter, core::event::DeviceId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Controller {
    S8,
    S5,
    D2,
    D2Pair,
}

impl Controller {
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

pub fn s5_navigation_encoder(name: &str) -> Option<(usize, &'static str)> {
    match name {
        "left_screen_encoder_2" => Some((0, "browse_encoder_left")),
        "right_screen_encoder_2" => Some((1, "browse_encoder_right")),
        "left_screen_encoder_3" => Some((2, "loop_encoder_left")),
        "right_screen_encoder_3" => Some((3, "loop_encoder_right")),
        _ => None,
    }
}

pub fn coarse_encoder_steps(accumulator: &mut f32, delta: f32) -> Option<i32> {
    if !delta.is_finite() || delta.abs() > 0.25 {
        return None;
    }
    const STEP: f32 = 0.12;
    *accumulator += delta;
    let steps = (*accumulator / STEP).trunc() as i32;
    *accumulator -= steps as f32 * STEP;
    (steps != 0).then_some(steps)
}

pub fn s5_navigation_button(name: &'static str, browsing: [bool; 2]) -> &'static str {
    match name {
        "left_screen_left_4" => "left_browse_push",
        "right_screen_left_4" => "right_browse_push",
        "left_screen_left_1" if browsing[0] => "left_on_1",
        "right_screen_left_1" if browsing[1] => "right_on_1",
        "left_screen_right_4" if browsing[0] => "left_on_4",
        "right_screen_right_4" if browsing[1] => "right_on_4",
        "left_screen_right_4" => "left_loop_push",
        "right_screen_right_4" => "right_loop_push",
        _ => name,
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
    fn s5_navigation_uses_documented_performance_encoders_and_screen_buttons() {
        assert_eq!(
            s5_navigation_encoder("right_screen_encoder_2"),
            Some((1, "browse_encoder_right"))
        );
        assert_eq!(
            s5_navigation_encoder("left_screen_encoder_3"),
            Some((2, "loop_encoder_left"))
        );
        assert_eq!(
            s5_navigation_button("right_screen_right_4", [false, true]),
            "right_on_4"
        );
        assert_eq!(
            s5_navigation_button("right_screen_right_4", [false, false]),
            "right_loop_push"
        );
        let mut accumulated = 0.0;
        assert_eq!(coarse_encoder_steps(&mut accumulated, 0.07), None);
        assert_eq!(coarse_encoder_steps(&mut accumulated, 0.06), Some(1));
        assert_eq!(coarse_encoder_steps(&mut accumulated, -0.20), Some(-1));
    }
}
