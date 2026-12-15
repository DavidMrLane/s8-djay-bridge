use super::*;

#[derive(Default)]
pub(super) struct TouchStrip {
    pub(super) scrub_origin: Option<(i16, f64)>,
    pub(super) touched: bool,
    pub(super) needle_drop: bool,
    pub(super) position: i16,
    pub(super) previous: Option<i16>,
}

impl TouchStrip {
    pub(super) const POSITION_MAX: i16 = 0x3ff;

    pub(super) fn decode_position(value: f32) -> i16 {
        // The high byte changes through the swipe. Zero is the idle report.
        ((value.clamp(0.0, 1.0) * 1024.0).round() as i16).min(Self::POSITION_MAX)
    }

    pub(super) fn needle_drop_position(&self) -> f64 {
        const START: i16 = 25;
        const CENTER: i16 = 512;
        const END: i16 = 1021;
        let position = self.position.clamp(START, END);
        if position <= CENTER {
            0.5 * f64::from(position - START) / f64::from(CENTER - START)
        } else {
            0.5 + 0.5 * f64::from(position - CENTER) / f64::from(END - CENTER)
        }
    }

    pub(super) fn midi_message(
        &mut self,
        channel: u8,
        deck: &telemetry::DeckUpdate,
    ) -> Option<Vec<u8>> {
        if !self.touched {
            return None;
        }
        if self.needle_drop {
            let target = self.needle_drop_position();
            let endpoint = target == 0.0 || target == 1.0;
            if self.previous.is_some_and(|previous| {
                previous == self.position || (!endpoint && previous.abs_diff(self.position) < 8)
            }) {
                return None;
            }
            self.previous = Some(self.position);
            return Some(telemetry::needle_drop(channel, target));
        }
        let previous = self.previous.replace(self.position);
        let status = 0xb0 | channel;
        if deck.velocity == Some(0.0) || self.scrub_origin.is_some() {
            let (position, duration) = deck.position.zip(deck.duration)?;
            let bpm = deck.bpm.filter(|bpm| bpm.is_finite() && *bpm > 0.0)?;
            if !duration.is_finite() || duration <= 0.0 {
                return None;
            }
            let (start_strip, start_track) =
                *self.scrub_origin.get_or_insert((self.position, position));
            let swipe = f64::from(start_strip - self.position) / f64::from(Self::POSITION_MAX);
            let target = (start_track + swipe * (180.0 / bpm) / duration).clamp(0.0, 1.0);
            return (previous.is_some() && previous != Some(self.position))
                .then(|| telemetry::needle_drop(channel, target));
        }
        // Set the starting position on touch, so placing a finger does not nudge.
        let delta = previous? - self.position;
        let delta = (delta + delta.signum()) / 2;
        (delta != 0).then(|| vec![status, 68, (64 + delta.clamp(-63, 63)) as u8])
    }
}

#[test]
pub(super) fn needle_drop_clamps_and_hits_center() {
    for (position, expected) in [(0, 0.0), (512, 0.5), (1023, 1.0)] {
        let strip = TouchStrip {
            position,
            ..Default::default()
        };
        assert_eq!(strip.needle_drop_position(), expected);
    }
}
#[test]
pub(super) fn first_touch_is_silent_then_nudges_on_active_channel() {
    let mut strip = TouchStrip {
        position: 500,
        touched: true,
        ..Default::default()
    };
    let deck = telemetry::DeckUpdate::default();
    assert_eq!(strip.midi_message(3, &deck), None);
    strip.position = 490;
    assert_eq!(strip.midi_message(3, &deck), Some(vec![0xb3, 68, 69]));
}
