//! How the position of the volume slider becomes the gain of the sound, and
//! back. The ear hears ratios, so the same distance on the slider is always the
//! same number of decibels.

/// What the slider covers from its start to its end, in decibels.
const RANGE_DB: f32 = 40.0;
/// Below this position the sound fades evenly to silence, which no number of
/// decibels reaches.
const FADE: f32 = 0.1;
/// Where the sound comes back when there is no earlier volume to return to:
/// about a third of the slider.
const AUDIBLE_GAIN: f32 = 0.05;

fn curve(position: f32) -> f32 {
    10f32.powf((position - 1.0) * RANGE_DB / 20.0)
}

/// The gain at a position of the slider. The end is exactly 1, which leaves the
/// samples alone.
pub fn gain(position: f32) -> f32 {
    let position = position.clamp(0.0, 1.0);
    if position < FADE {
        curve(FADE) * position / FADE
    } else {
        curve(position)
    }
}

/// The position of the slider that gives this gain.
pub fn position(gain: f32) -> f32 {
    let gain = gain.clamp(0.0, 1.0);
    if gain < curve(FADE) {
        gain / curve(FADE) * FADE
    } else {
        1.0 + gain.log10() * 20.0 / RANGE_DB
    }
}

/// The position to turn the sound on again at, from the one it was turned off.
pub fn unmuted(before: f32) -> f32 {
    if before > 0.0 {
        before
    } else {
        position(AUDIBLE_GAIN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ends_are_silence_and_untouched_samples() {
        assert_eq!(gain(0.0), 0.0);
        assert_eq!(gain(1.0), 1.0);
        assert_eq!(position(0.0), 0.0);
        assert_eq!(position(1.0), 1.0);
        // A configuration written by hand can ask for more than the slider has.
        assert_eq!(position(2.0), 1.0);
    }

    #[test]
    fn the_same_distance_is_the_same_number_of_decibels() {
        for step in 2..20 {
            let at = step as f32 * 0.05;
            let db = 20.0 * (gain(at + 0.05) / gain(at)).log10();
            assert!((db - 2.0).abs() < 0.01, "{db} dB from {at}");
        }
    }

    #[test]
    fn the_slider_always_rises_and_returns_to_its_position() {
        for step in 0..100 {
            let at = step as f32 / 100.0;
            assert!(gain(at + 0.01) > gain(at), "flat at {at}");
            assert!((position(gain(at)) - at).abs() < 0.0001, "moved from {at}");
        }
    }

    #[test]
    fn the_sound_returns_where_it_was_or_where_it_is_heard() {
        assert_eq!(unmuted(0.02), 0.02);
        assert!((unmuted(0.0) - 0.35).abs() < 0.001);
    }
}
