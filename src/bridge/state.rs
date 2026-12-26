use super::*;
use std::time::Instant;
#[derive(Default)]
pub(super) struct SideState {
    pub(super) shift: bool,
    pub(super) bpm_steps: Option<(usize, u8, u32)>,
    pub(super) loop_touched: bool,
    pub(super) loop_adjusted_at: Option<Instant>,
    pub(super) strip: TouchStrip,
    pub(super) browse_press_cc: Option<u8>,
    pub(super) displayed_pads: Option<(usize, [LedValue; 8])>,
    pub(super) dismissed_load_warning: bool,
    pub(super) retry_load_after_pause: bool,
    pub(super) loop_led_steps: Option<Option<u8>>,
    pub(super) touchstrip_led_positions: Option<(Option<usize>, bool, bool)>,
    pub(super) browser_exit_leds: Option<bool>,
    pub(super) sort_knob_touched: bool,
    pub(super) sort_menu_until: Option<Instant>,
    pub(super) sort_knob_delta: f32,
    pub(super) sort_leds: Option<bool>,
    pub(super) preview_scrub: f32,
    pub(super) preview_scrub_sent_at: Option<Instant>,
    /// Touching Browse shows the library, like Traktor. A browser opened only by touch closes
    /// a few seconds after the knob is let go, unless it was turned or pressed.
    pub(super) browse_touch_opened: bool,
    pub(super) browse_touch_released: Option<Instant>,
}
#[derive(Default)]
pub(super) struct DeckState {
    pub(super) stem_leds: [LedValue; 4],
    pub(super) pad_mode: PadMode,
    pub(super) playing: bool,
    pub(super) has_track_telemetry: bool,
    pub(super) hotcue_feedback: u8,
    pub(super) scheduled_hot_cues: [Option<Instant>; 8],
    pub(super) performer_motion_at: Option<Instant>,
    pub(super) title: Option<String>,
    pub(super) waiting_for_playback: bool,
    pub(super) stem_solo_leds: [bool; 4],
}
#[derive(Default)]
pub(super) struct MixerChannelState {
    pub(super) software: bool,
    pub(super) mode_pressed: bool,
    pub(super) cue_enabled: Option<bool>,
    pub(super) filter_leds: Option<LedValue>,
    pub(super) shifted_filter_pressed: bool,
    pub(super) software_fader_levels: Option<f32>,
    pub(super) meter_seen: bool,
}

/// Releases must target the deck and CC that received the press, even if
/// the physical side has since switched layers or pad modes.
#[derive(Default)]
pub(super) struct HeldButtons(HashMap<&'static str, [u8; 3]>);

impl HeldButtons {
    pub(super) fn press(&mut self, name: &'static str, message: &[u8]) {
        self.0.insert(name, [message[0], message[1], 0]);
    }
    pub(super) fn release(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.remove(name).map(Vec::from)
    }
}

impl MixerChannelState {
    /// Only a complete press and release while we own the controller toggles the channel.
    pub(super) fn mode_button(&mut self, pressed: bool, has_control: bool) -> Option<bool> {
        let was_pressed = self.mode_pressed;
        self.mode_pressed = pressed && has_control;
        if was_pressed && !pressed && has_control {
            self.software = !self.software;
            Some(self.software)
        } else {
            None
        }
    }
}

#[test]
fn release_targets_original_layer_once() {
    let mut held = HeldButtons::default();
    let mut active = 2;
    held.press("left_play", &[0xb0 | active, 0, 127]);
    active = 0;
    held.press("left_cue", &[0xb0 | active, 1, 127]);
    assert_eq!(held.release("left_play"), Some(vec![0xb2, 0, 0]));
    assert_eq!(held.release("left_play"), None);
    assert_eq!(held.release("left_cue"), Some(vec![0xb0, 1, 0]));
}

#[test]
fn mixer_mode_requires_an_uninterrupted_press_and_release() {
    let mut channel = MixerChannelState {
        software: true,
        ..Default::default()
    };
    assert_eq!(channel.mode_button(true, true), None);
    assert_eq!(channel.mode_button(false, false), None);
    assert_eq!(channel.mode_button(false, true), None);
    assert!(channel.software);
    for expected in [false, true] {
        assert_eq!(channel.mode_button(true, true), None);
        assert_eq!(channel.mode_button(false, true), Some(expected));
        assert_eq!(channel.mode_button(false, true), None);
    }
}
