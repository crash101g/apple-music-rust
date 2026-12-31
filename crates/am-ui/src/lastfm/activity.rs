//! Controls and status for the Last.fm panel in Settings.

use super::{Error, Kind, LastFm};
use crate::lang::{fill, tr};
use std::time::Duration;

impl LastFm {
    pub(super) fn toggle_privacy(&mut self) {
        let Some(profile) = self.profile.as_mut().filter(|p| p.connected()) else {
            return;
        };
        profile.private = !profile.private;
        self.flight = None;
        self.ratings.clear();
        self.pending_favourites.clear();
        self.feedback = None;
        self.reset_sharing();
        self.save();
    }

    pub(super) fn clear_pending(&mut self) {
        let Some(profile) = self.profile.as_mut().filter(|p| !p.queue.is_empty()) else {
            return;
        };
        if matches!(
            self.flight.as_ref().map(|f| f.kind),
            Some(Kind::Scrobble(_))
        ) {
            self.flight = None;
        }
        profile.queue.clear();
        self.save();
    }

    /// The playhead can move by a seek. Only progress credited by the
    /// playback tracker belongs in the countdown.
    pub(crate) fn progress(&self) -> Option<String> {
        let profile = self.profile.as_ref()?;
        if !self.sharing() || !profile.history || self.play.excluded {
            return None;
        }
        if self.play.accepted {
            return Some(tr("Scrobbled").to_string());
        }
        if self.play.skipped {
            return Some(tr("Skipped for this play").to_string());
        }
        if self.play.submitted || self.play.start.is_none() {
            return None;
        }
        let threshold = self.play.song.as_ref()?.threshold(profile.timing)?;
        let left = Duration::from_millis(threshold).saturating_sub(self.play.listened);
        let seconds = left.as_millis().div_ceil(1000) as u64;
        let time = am_platform::format_duration(Some(seconds * 1000));
        Some(fill("Scrobbles in {0} of listening time.", &[&time]))
    }

    pub(crate) fn pending_status(&self) -> String {
        let Some(profile) = &self.profile else {
            return String::new();
        };
        if !self.sharing() || profile.limited() {
            return String::new();
        }
        if matches!(
            self.flight.as_ref().map(|f| f.kind),
            Some(Kind::Scrobble(_))
        ) {
            return tr("Sending…").into();
        }
        let seconds = profile
            .retry_at
            .saturating_sub(chrono::Utc::now().timestamp());
        if seconds <= 0 {
            return String::new();
        }
        let time = am_platform::format_duration(Some((seconds as u64).saturating_mul(1000)));
        fill("Retry in {0}", &[&time])
    }

    pub(super) fn open_approval(&mut self) {
        if !self.can_finish() {
            return;
        }
        let Some(auth) = &self.auth else { return };
        let Some(token) = &auth.token else { return };
        let url = auth.keys.approval_url(token);
        if am_platform::open_url(&url).is_err() {
            self.error = Some(Error::Browser);
        } else if self.error == Some(Error::Browser) {
            self.error = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lastfm::{Action, Keys, Profile, Reply, Scrobble, Song};

    fn active(dir: &std::path::Path) -> LastFm {
        let mut service = LastFm::load(dir);
        service.profile = Some(Profile::new(Keys::default(), "Demo".into(), "test".into()));
        service.play.song = Some(Song {
            artist: "Example".into(),
            title: "Song".into(),
            album: String::new(),
            track_number: None,
            duration_ms: Some(100_000),
            local: false,
        });
        service.play.start = Some(1);
        service.play.listened = Duration::from_millis(19_950);
        service
    }

    fn enqueue(service: &mut LastFm) {
        service.play.submitted = true;
        service.profile.as_mut().unwrap().queue.push_back(Scrobble {
            song: service.play.song.clone().unwrap(),
            start: 1,
            station: false,
        });
    }

    #[test]
    fn pausing_preserves_the_queue_and_privacy_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let mut service = active(dir.path());
        enqueue(&mut service);
        drop(service.send_due(false).expect("dispatch queued"));
        let stale = service.sequence;
        drop(service.update(Action::Privacy));
        assert!(service.flight.is_none());
        service.answer(stale, Ok(Reply::Scrobbled { ignored: 0 }), |_| false);
        assert!(service.progress().is_none());
        assert!(service.play.start.is_none());
        assert!(service.play.submitted);
        let mut restored = LastFm::load(dir.path());
        let profile = restored.profile.as_ref().unwrap();
        assert!(profile.private && profile.connected());
        assert_eq!(profile.waiting(), 1);
        assert!(restored.send_due(true).is_none());
        drop(restored.update(Action::Privacy));
        assert!(restored.send_due(false).is_some());
    }

    #[test]
    fn clearing_pending_does_not_disconnect_or_accept_late_results() {
        let dir = tempfile::tempdir().unwrap();
        let mut service = active(dir.path());
        enqueue(&mut service);
        drop(service.send_due(false).unwrap());
        let stale = service.sequence;
        drop(service.update(Action::ClearPending));
        service.answer(stale, Ok(Reply::Scrobbled { ignored: 0 }), |_| false);
        assert!(service.progress().is_none());
        let restored = LastFm::load(dir.path());
        let profile = restored.profile.unwrap();
        assert!(profile.connected() && profile.history);
        assert_eq!(profile.waiting(), 0);
    }

    #[test]
    fn a_queued_play_is_not_a_receipt() {
        for ignored in [0, 1] {
            let dir = tempfile::tempdir().unwrap();
            let mut service = active(dir.path());
            assert!(service.progress().unwrap().contains("0:31"));
            enqueue(&mut service);
            assert!(service.progress().is_none());
            drop(service.send_due(false).unwrap());
            let id = service.sequence;
            service.answer(id, Ok(Reply::Scrobbled { ignored }), |_| false);
            assert_eq!(service.progress().is_some(), ignored == 0);
            drop(service.update(Action::Privacy));
            drop(service.update(Action::Privacy));
            assert!(service.play.submitted);
            assert_eq!(service.progress().is_some(), ignored == 0);
        }
    }
}
