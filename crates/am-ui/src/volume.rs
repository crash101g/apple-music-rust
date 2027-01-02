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

/// The gain a speaker of the network starts with. It is the speaker's own volume,
/// and 1 would be as loud as it goes.
const SPEAKER_GAIN: f32 = 0.25;
/// A phone and a TV have buttons for their own volume, so that of the app stays at
/// its maximum there: a speaker needs one apart.
const APART: bool = cfg!(target_os = "android");

/// The gain to go on with when the music moves from one output to another, if it is
/// not the same. `own` is the one of this device.
pub fn moved(to_speaker: bool, from_speaker: bool, own: f32) -> Option<f32> {
    moved_if(APART, to_speaker, from_speaker, own)
}

fn moved_if(apart: bool, to_speaker: bool, from_speaker: bool, own: f32) -> Option<f32> {
    match (to_speaker, from_speaker) {
        _ if !apart => None,
        (true, _) => Some(SPEAKER_GAIN),
        (false, true) => Some(own),
        (false, false) => None,
    }
}

/// Whether the volume is that of this device, and is kept for the next time.
pub fn is_own(on_speaker: bool) -> bool {
    !(APART && on_speaker)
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
    fn a_speaker_never_starts_at_the_volume_of_a_tv() {
        assert_eq!(moved_if(true, true, false, 1.0), Some(SPEAKER_GAIN));
        assert_eq!(moved_if(true, true, true, 1.0), Some(SPEAKER_GAIN));
        assert_eq!(moved_if(true, false, true, 1.0), Some(1.0));
        assert_eq!(moved_if(true, false, false, 1.0), None);
        assert_eq!(moved_if(false, true, false, 1.0), None);
    }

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
