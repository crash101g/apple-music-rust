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
/// Which speaker of the network `device` is, if it is one. A speaker has a volume of
/// its own, apart from that of this device, which may be at its maximum: on a TV and on
/// a phone it always is.
pub(crate) fn speaker(device: Option<&str>) -> Option<&str> {
    device.filter(|key| am_output::is_airplay(key))
}

/// The gain to start the app with, on the output that was chosen the last time.
pub fn at_start(audio: &am_config::AudioConfig) -> f32 {
    match speaker(audio.device.as_deref()) {
        Some(_) => SPEAKER_GAIN,
        None => audio.volume,
    }
}

impl crate::App {
    /// The gain to go on with on `device`, if its volume is not the one in use: a
    /// speaker starts quietly, and this device goes back to where it was.
    pub(crate) fn volume_on(&mut self, device: Option<&str>) -> Option<f32> {
        let speaker = speaker(device);
        if speaker == self.speaker.as_deref() {
            return None;
        }
        self.speaker = speaker.map(str::to_owned);
        let gain = at_start(&am_config::AudioConfig {
            device: self.speaker.clone(),
            ..self.services.config.lock().audio.clone()
        });
        self.volume = position(gain);
        // The sound turned on again must not be as loud as on the other one.
        self.unmuted = self.volume;
        Some(gain)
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

    /// The volume of the app, what the computer has for itself, and the gain sent.
    fn select(app: &mut crate::App, device: Option<&str>) -> (f32, f32) {
        let _ = app.update(crate::Message::SelectDevice(device.map(str::to_owned)));
        let own = app.services.config.lock().audio.volume;
        (gain(app.volume), own)
    }

    fn near(found: (f32, f32), wanted: (f32, f32)) {
        let off = (found.0 - wanted.0).abs().max((found.1 - wanted.1).abs());
        assert!(off < 0.001, "{found:?} is not {wanted:?}");
    }

    #[tokio::test]
    async fn a_speaker_never_gets_the_volume_of_the_computer() {
        use crate::Message;
        let (mut app, _) = crate::App::new(crate::glass::preview_tests::services().await);
        let _ = app.update(Message::SelectDevice(None));
        let _ = app.update(Message::SetVolume(1.0));
        app.unmuted = 1.0;
        near(select(&mut app, Some("dac")), (1.0, 1.0));
        near(select(&mut app, Some("airplay:a")), (SPEAKER_GAIN, 1.0));
        assert!(app.unmuted < 0.8);

        // The speaker is turned up, another one starts quietly again.
        let _ = app.update(Message::SetVolume(0.9));
        near(select(&mut app, Some("airplay:a")), (gain(0.9), 1.0));
        near(select(&mut app, Some("airplay:b")), (SPEAKER_GAIN, 1.0));
        // As the app does when it is opened again.
        assert_eq!(at_start(&app.services.config.lock().audio), SPEAKER_GAIN);
        near(select(&mut app, None), (1.0, 1.0));
        assert_eq!(at_start(&app.services.config.lock().audio), 1.0);

        // The device may already be changed in the settings when the output follows.
        select(&mut app, Some("airplay:a"));
        app.services.config.lock().audio.device = None;
        near(select(&mut app, None), (1.0, 1.0));
        app.services.engine.shutdown();
    }
}
