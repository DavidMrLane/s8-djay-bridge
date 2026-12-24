use super::*;

pub(super) fn browse_deck_playing(
    play_led: bool,
    velocity: Option<f64>,
    has_performer_playhead: bool,
    performer_motion_at: Option<std::time::Instant>,
) -> bool {
    if has_performer_playhead {
        // The Play LED can blink while paused. The display feed stops
        // advancing when the track stops.
        return performer_motion_at.is_some_and(|at| at.elapsed() < Duration::from_millis(250));
    }
    playback_from_velocity(velocity).unwrap_or(play_led)
}

pub(super) fn playback_from_velocity(velocity: Option<f64>) -> Option<bool> {
    velocity
        .filter(|rate| rate.is_finite())
        .map(|rate| rate != 0.0)
}

#[cfg(test)]
mod load_warning_tests {
    use super::{browse_deck_playing, playback_from_velocity};
    use std::time::{Duration, Instant};

    #[test]
    fn paused_playhead_takes_precedence_over_a_blinking_play_led() {
        let now = Instant::now();
        let stale_motion = now.checked_sub(Duration::from_secs(1));
        assert!(!browse_deck_playing(true, None, true, stale_motion));
        assert!(browse_deck_playing(false, None, true, Some(now)));
        assert!(!browse_deck_playing(true, Some(0.0), false, None));
        assert!(browse_deck_playing(true, None, false, None));
    }

    #[test]
    fn playback_velocity_distinguishes_pause_reverse_and_missing_data() {
        assert_eq!(playback_from_velocity(Some(0.0)), Some(false));
        assert_eq!(playback_from_velocity(Some(-1.0)), Some(true));
        assert_eq!(playback_from_velocity(None), None);
    }
}
