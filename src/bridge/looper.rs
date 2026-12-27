//! djay's Looper on the S8: Freeze switches the pads to Looper mode, the deck faders set the
//! track volumes with soft takeover, and the Browse knob picks the Looper pack.
use super::*;
use crate::looper_pack;

/// Zero-based MIDI channel (channel 5) for the Looper CCs; the decks use channels 1–4.
const LOOPER_MIDI_CHANNEL: u8 = 4;
/// djay's Looper has six samples per track, shown two per page.
const LOOPER_SAMPLES: u8 = 6;
pub(super) const LOOPER_PAGES: u8 = LOOPER_SAMPLES / 2;
/// First Looper volume CC on the Looper channel; tracks 1–8 use CCs 48–55.
const LOOPER_VOLUME_CC: u8 = 48;
/// A Looper fader catches the volume within this distance (0–1).
const LOOPER_CATCH_RANGE: f32 = 0.03;
/// djay volume feedback this soon after a fader move is treated as an echo of it.
const LOOPER_ECHO_WINDOW: Duration = Duration::from_millis(600);
/// The Looper pack picker closes after this long without a turn.
const LOOPER_PICKER_TIMEOUT: Duration = Duration::from_secs(6);
/// Wait after a pack change before re-sending the Looper fader positions to djay.
const LOOPER_RESYNC_DELAY: Duration = Duration::from_millis(800);

/// djay's Looper track colours on the pads. Saturated values, because the S8 pads wash mixed
/// colours toward pink/yellow/turquoise.
const LOOPER_PAD_COLORS: [(u8, u8, u8); 8] = [
    (0, 0, 255),
    (32, 0, 255),
    (80, 0, 140),
    (255, 0, 192),
    (255, 0, 0),
    (255, 64, 0),
    (255, 224, 0),
    (0, 255, 0),
];

pub(super) struct LooperState {
    /// Looper pad page per side: page N shows samples 2N+1 and 2N+2.
    pub(super) page: [u8; 2],
    /// Last Freeze LED state drawn for the page indicator, per side.
    pub(super) freeze_led: [Option<bool>; 2],
    blink_epoch: Instant,
    /// Soft takeover per track: physical position, whether it has caught the volume, and the
    /// last value sent to djay (to tell echoes from changes made in djay).
    fader_position: [Option<f32>; 8],
    caught: [bool; 8],
    sent: [Option<u8>; 8],
    sent_at: [Option<Instant>; 8],
    picker_until: [Option<Instant>; 2],
    /// After a pack change djay resets the Looper volumes; when this is due, the faders'
    /// positions are sent again so the faders keep control.
    resync_at: Option<Instant>,
    packs: std::sync::mpsc::Receiver<looper_pack::LooperPack>,
}

impl Default for LooperState {
    fn default() -> Self {
        Self {
            page: [0; 2],
            freeze_led: [None; 2],
            blink_epoch: Instant::now(),
            fader_position: [None; 8],
            caught: [false; 8],
            sent: [None; 8],
            sent_at: [None; 8],
            picker_until: [None; 2],
            resync_at: None,
            packs: looper_pack::watch(),
        }
    }
}

/// Side (0 left, 1 right) and fader index (0–3) of an S8 deck fader.
pub(super) fn looper_fader(name: &str) -> Option<(usize, usize)> {
    let (side, rest) = if let Some(rest) = name.strip_prefix("left_fader_") {
        (0, rest)
    } else {
        (1, name.strip_prefix("right_fader_")?)
    };
    let fader = rest.parse::<usize>().ok().filter(|n| (1..=4).contains(n))?;
    Some((side, fader - 1))
}

/// Maps a pad (0–7) to a djay Looper (track, sample), laid out like djay's Looper grid:
/// the four pad columns are tracks (left side 1–4, right side 5–8), the two pad rows are
/// samples 1–2 on page 1, 3–4 on page 2 and 5–6 on page 3.
pub(super) fn looper_slot(side: usize, pad: u8, page: u8) -> (u8, u8) {
    let track = 1 + 4 * side as u8 + pad % 4;
    let sample = 1 + pad / 4 + 2 * page;
    (track, sample)
}

/// Freeze LED pattern for Looper page `count`: `count` short flashes, then a pause.
pub(super) fn looper_freeze_flash(count: u8, elapsed_ms: u128) -> bool {
    const FLASH_MS: u128 = 150;
    const CYCLE_MS: u128 = 1500;
    let t = elapsed_ms % CYCLE_MS;
    t < u128::from(count) * 2 * FLASH_MS && (t / FLASH_MS) % 2 == 0
}

/// Each pad shows its track's colour: bright while its loop plays, dim otherwise.
pub(super) fn looper_pad_values(side: usize, page: u8, playing: &[u8; 8]) -> [LedValue; 8] {
    std::array::from_fn(|pad| {
        let (track, sample) = looper_slot(side, pad as u8, page);
        let (r, g, b) = LOOPER_PAD_COLORS[usize::from(track - 1)];
        let on = playing[usize::from(track - 1)] & (1 << (sample - 1)) != 0;
        let scale = |v: u8| if on { v } else { v / 5 };
        LedValue::Rgb {
            r: scale(r),
            g: scale(g),
            b: scale(b),
        }
    })
}

impl Bridge {
    fn looper_active(&self, side: usize) -> bool {
        self.decks[self.ui.active_decks[side]].pad_mode == PadMode::Looper
    }

    /// In Looper mode the deck faders set the volume of that side's four tracks.
    pub(super) fn looper_slider(&mut self, name: &str, value: f32) -> bool {
        let Some((side, fader)) = looper_fader(name).filter(|&(side, _)| self.looper_active(side))
        else {
            return false;
        };
        // Soft takeover: a fader only takes over once it reaches the track's current volume;
        // until then the screen shows it as a ghost marker.
        let track = 4 * side + fader;
        let position = value.clamp(0.0, 1.0);
        let looper = &mut self.looper;
        let previous = looper.fader_position[track].replace(position);
        if !looper.caught[track] {
            looper.caught[track] = match self.ui.looper_volumes[track] {
                None => true,
                Some(volume) => {
                    (position - volume).abs() <= LOOPER_CATCH_RANGE
                        || previous.is_some_and(|previous| {
                            (previous - volume) * (position - volume) <= 0.0
                        })
                }
            };
        }
        if looper.caught[track] {
            self.ui.looper_ghosts[track] = None;
            self.ui.looper_volumes[track] = Some(position);
            self.send_looper_volume(track, position);
        } else {
            self.ui.looper_ghosts[track] = Some(position);
        }
        true
    }

    fn send_looper_volume(&mut self, track: usize, position: f32) {
        let value = (position * 127.0).round() as u8;
        self.looper.sent[track] = Some(value);
        self.looper.sent_at[track] = Some(Instant::now());
        let _ = self.tx.send(vec![
            0xB0 | LOOPER_MIDI_CHANNEL,
            LOOPER_VOLUME_CC + track as u8,
            value,
        ]);
    }

    /// Freeze pressed (without Shift): enter the Looper, or go to the next page.
    pub(super) fn select_looper(&mut self, side: usize) {
        let active = self.ui.active_decks[side];
        if self.decks[active].pad_mode == PadMode::Looper {
            self.looper.page[side] = (self.looper.page[side] + 1) % LOOPER_PAGES;
        } else {
            // The faders were controlling stems: release this side's Looper faders until each
            // catches its track volume.
            for track in 4 * side..4 * side + 4 {
                self.looper.caught[track] = false;
                self.looper.fader_position[track] = None;
                self.ui.looper_ghosts[track] = None;
            }
        }
        // Entering the Looper shows its screen, so the Browse knob picks packs instead of
        // scrolling a browser left open.
        self.ui.browser_screens[side] = false;
        self.looper.freeze_led[side] = None;
        let row = 1 + 2 * self.looper.page[side];
        let tracks = 1 + 4 * side;
        eprintln!(
            "S8 Looper pads: tracks {tracks}-{} rows {row}-{}",
            tracks + 3,
            row + 1
        );
    }

    /// A pad in Looper mode starts or stops its loop.
    pub(super) fn looper_pad(&mut self, side: usize, cc: u8) -> bool {
        if !self.looper_active(side) {
            return false;
        }
        let (track, sample) = looper_slot(side, cc - 8, self.looper.page[side]);
        let looper_cc = (track - 1) * LOOPER_SAMPLES + (sample - 1);
        // Show the tap at once; djay's feedback corrects it when it arrives.
        // djay plays one loop per track: tapping a playing loop stops it.
        let bit = 1u8 << (sample - 1);
        let playing = &mut self.ui.looper_playing[usize::from(track - 1)];
        *playing = if *playing & bit != 0 { 0 } else { bit };
        let _ = self
            .tx
            .send(vec![0xB0 | LOOPER_MIDI_CHANNEL, looper_cc, 127]);
        true
    }

    /// In Looper mode, Browse picks the Looper pack. Pressing Browse loads it.
    pub(super) fn looper_browse_turn(&mut self, side: usize, delta: i32) -> bool {
        if !self.looper_active(side) || self.ui.browser_screens[side] {
            return false;
        }
        if let Some(selected) = self.ui.looper_pack_picker[side] {
            let last = self.ui.looper_pack_list.len().saturating_sub(1) as i64;
            let next = (selected as i64 + i64::from(delta.signum())).clamp(0, last);
            self.ui.looper_pack_picker[side] = Some(next as usize);
            self.load_picker_images(next as usize);
        } else {
            self.ui.looper_pack_list = looper_pack::available_packs();
            let current = self.ui.looper_pack.as_ref().map(|pack| pack.id.clone());
            self.ui.looper_pack_picker[side] = Some(
                self.ui
                    .looper_pack_list
                    .iter()
                    .position(|pack| Some(&pack.id) == current.as_ref())
                    .unwrap_or(0),
            );
            if let Some(selected) = self.ui.looper_pack_picker[side] {
                self.load_picker_images(selected);
            }
        }
        self.looper.picker_until[side] = Some(Instant::now() + LOOPER_PICKER_TIMEOUT);
        true
    }

    /// Pictures for the picker's highlighted pack and its neighbours (and the next ones,
    /// so turning Browse doesn't wait for them).
    fn load_picker_images(&mut self, selected: usize) {
        let from = selected.saturating_sub(2);
        let to = (selected + 3).min(self.ui.looper_pack_list.len());
        let pictures: Vec<(String, Vec<u8>)> = self.ui.looper_pack_list[from..to]
            .iter()
            .filter_map(|pack| Some((pack.id.clone(), pack.image.clone()?)))
            .collect();
        for (id, bytes) in pictures {
            self.ui.set_looper_image(&id, &bytes);
        }
    }

    /// Browse pressed while the pack picker is open: load the highlighted pack.
    pub(super) fn looper_browse_press(&mut self, side: usize, pressed: bool) -> bool {
        if self.ui.looper_pack_picker[side].is_none() {
            return false;
        }
        if pressed
            && let Some(pack) = self.ui.looper_pack_picker[side]
                .take()
                .and_then(|selected| self.ui.looper_pack_list.get(selected))
        {
            eprintln!("Loading djay Looper pack: {}", pack.name);
            looper_pack::set_active_pack(&pack.id);
        }
        self.looper.picker_until[side] = None;
        self.sides[side].browse_press_cc = None;
        true
    }

    pub(super) fn looper_feedback(&mut self, feedback: &midi::Feedback) -> bool {
        match *feedback {
            midi::Feedback::LooperSample {
                track,
                sample,
                playing,
            } => {
                if let Some(state) = self.ui.looper_playing.get_mut(track) {
                    let bit = 1u8 << sample;
                    if playing {
                        *state |= bit
                    } else {
                        *state &= !bit
                    }
                }
            }
            midi::Feedback::LooperVolume { track, value } => {
                if let Some(volume) = self.ui.looper_volumes.get_mut(track) {
                    *volume = Some(value);
                    // A change made in djay (not an echo of the fader) releases the fader until
                    // it catches the new volume again. While the fader is moving, djay's echoes
                    // of earlier values arrive late, so only a change well after the last fader
                    // move releases it.
                    let raw = (value * 127.0).round() as u8;
                    let fader_moving = self.looper.sent_at[track]
                        .is_some_and(|sent| sent.elapsed() < LOOPER_ECHO_WINDOW);
                    if !fader_moving
                        && self.looper.sent[track].is_none_or(|sent| sent.abs_diff(raw) > 1)
                    {
                        self.looper.caught[track] = false;
                        self.ui.looper_ghosts[track] = self.looper.fader_position[track];
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// Pack changes, the post-change fader resync, and which sides show the Looper screen.
    pub(super) fn tick_looper(&mut self) {
        while let Ok(pack) = self.looper.packs.try_recv() {
            let changed = self.ui.looper_pack.is_some();
            // Looper Pack Maker may have given the pack a new picture.
            self.ui.forget_looper_image(&pack.id);
            if let Some(bytes) = &pack.image {
                self.ui.set_looper_image(&pack.id, bytes);
            }
            self.ui.looper_pack = Some(std::sync::Arc::new(pack));
            self.ui.looper_playing = [0; 8];
            if changed {
                self.looper.resync_at = Some(Instant::now() + LOOPER_RESYNC_DELAY);
            }
        }
        if self.looper.resync_at.is_some_and(|at| Instant::now() >= at) {
            self.looper.resync_at = None;
            for track in 0..8 {
                let Some(position) = self.looper.fader_position[track] else {
                    continue;
                };
                self.looper.caught[track] = true;
                self.ui.looper_ghosts[track] = None;
                self.ui.looper_volumes[track] = Some(position);
                self.send_looper_volume(track, position);
            }
        }
        for side in 0..2 {
            self.ui.looper_screens[side] =
                self.looper_active(side).then_some(self.looper.page[side]);
            if self.ui.looper_screens[side].is_none()
                || self.looper.picker_until[side].is_some_and(|until| Instant::now() >= until)
            {
                self.ui.looper_pack_picker[side] = None;
                self.looper.picker_until[side] = None;
            }
        }
    }

    /// Freeze LED as the page indicator: lit on page 1, N flashes then a pause on page N.
    pub(super) fn looper_freeze_led(&mut self, side: usize) -> Option<LedValue> {
        if !self.looper_active(side) {
            self.looper.freeze_led[side] = None;
            return None;
        }
        let page = self.looper.page[side];
        let lit = page == 0
            || looper_freeze_flash(page + 1, self.looper.blink_epoch.elapsed().as_millis());
        if self.looper.freeze_led[side] == Some(lit) {
            return None;
        }
        self.looper.freeze_led[side] = Some(lit);
        Some(if lit { LedValue::Bright } else { LedValue::Off })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_follow_djays_looper_grid() {
        assert_eq!(looper_slot(0, 0, 0), (1, 1));
        assert_eq!(looper_slot(0, 7, 0), (4, 2));
        assert_eq!(looper_slot(1, 4, 2), (5, 6));
    }

    #[test]
    fn faders_map_to_their_side() {
        assert_eq!(looper_fader("left_fader_1"), Some((0, 0)));
        assert_eq!(looper_fader("right_fader_4"), Some((1, 3)));
        assert_eq!(looper_fader("left_fader_5"), None);
        assert_eq!(looper_fader("crossfader"), None);
    }

    #[test]
    fn freeze_flashes_once_per_page() {
        let flashes = |count| {
            (0..1500)
                .step_by(150)
                .filter(|&t| looper_freeze_flash(count, t))
                .count()
        };
        assert_eq!(flashes(2), 2);
        assert_eq!(flashes(3), 3);
    }

    #[test]
    fn playing_loop_is_bright() {
        let mut playing = [0; 8];
        playing[0] = 1;
        let pads = looper_pad_values(0, 0, &playing);
        assert_eq!(pads[0], LedValue::Rgb { r: 0, g: 0, b: 255 });
        assert_eq!(pads[4], LedValue::Rgb { r: 0, g: 0, b: 51 });
    }
}
