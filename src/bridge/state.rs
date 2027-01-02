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
    pub(super) browse_touch: BrowseTouch,
}

/// Optional: touching Browse shows the library, like Traktor. A browser opened that way always
/// closes by itself some time after the knob is let go: soon if it was only touched, later if it
/// was turned or pressed too.
#[derive(Default)]
pub(super) struct BrowseTouch {
    opened: bool,
    used: bool,
    released: Option<Instant>,
    /// Set when a track loads: the hand is still on the knob and must not open it again.
    ignore_until: Option<Instant>,
}

impl BrowseTouch {
    const TOUCHED: Duration = Duration::from_secs(3);
    const USED: Duration = Duration::from_secs(4);
    const AFTER_LOAD: Duration = Duration::from_millis(1500);

    /// The knob was touched. Returns whether to open the browser.
    pub(super) fn touch(&mut self, can_open: bool, now: Instant) -> bool {
        self.released = None;
        if !can_open || self.ignore_until.is_some_and(|until| now < until) {
            return false;
        }
        self.opened = true;
        self.used = false;
        true
    }
    pub(super) fn release(&mut self, now: Instant) {
        if self.opened {
            self.released = Some(now);
        }
    }
    /// The open browser was used (turned, pressed, sorted) or is waiting for djay.
    pub(super) fn keep_open(&mut self, now: Instant) {
        self.used = true;
        if self.released.is_some() {
            self.released = Some(now);
        }
    }
    pub(super) fn loaded(&mut self, now: Instant) {
        self.closed();
        self.ignore_until = Some(now + Self::AFTER_LOAD);
    }
    pub(super) fn closed(&mut self) {
        self.opened = false;
        self.used = false;
        self.released = None;
    }
    pub(super) fn should_close(&self, now: Instant) -> bool {
        let wait = if self.used { Self::USED } else { Self::TOUCHED };
        self.opened
            && self
                .released
                .is_some_and(|at| now.saturating_duration_since(at) >= wait)
    }
}

#[test]
fn a_browser_opened_by_touch_always_closes() {
    let start = Instant::now();
    let at = |seconds: f32| start + Duration::from_secs_f32(seconds);
    let mut touch = BrowseTouch::default();
    assert!(touch.touch(true, start));
    assert!(!touch.should_close(at(60.0)), "still held");
    touch.release(at(1.0));
    assert!(!touch.should_close(at(3.9)));
    assert!(touch.should_close(at(4.1)));
    // Turning it gives more time, but it still closes.
    touch.keep_open(at(2.0));
    assert!(!touch.should_close(at(5.9)));
    assert!(touch.should_close(at(6.1)));
    // After a load the hand still on the knob does not open it again.
    touch.loaded(at(20.0));
    assert!(!touch.touch(true, at(21.0)));
    assert!(!touch.should_close(at(60.0)));
    assert!(touch.touch(true, at(22.0)));
    // A browser opened in another way is left alone.
    touch.closed();
    assert!(!touch.touch(false, at(30.0)));
    touch.release(at(31.0));
    assert!(!touch.should_close(at(90.0)));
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
