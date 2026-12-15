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
