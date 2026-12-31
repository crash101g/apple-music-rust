//! The only durable outbound work is a qualified scrobble. A rating belongs
//! to one explicit action and is never replayed after a restart or a pause.

use am_core::Track;

use super::{Action, Exclusion, Kind, LastFm, Profile, Song};
use crate::lang::tr;

pub(super) struct Rating {
    pub(super) id: u64,
    pub(super) song: Song,
    pub(super) love: bool,
    apple: bool,
}

impl Profile {
    pub(crate) fn excludes(&self, song: &Song) -> bool {
        self.exclusions.iter().any(|rule| rule.matches(song))
    }

    pub(crate) fn affects_pending(&self, rule: &Exclusion) -> bool {
        self.queue.iter().any(|item| rule.matches(&item.song))
    }
}

impl LastFm {
    pub(crate) fn sharing(&self) -> bool {
        !self.sharing_paused
            && !self.storage_failed()
            && self
                .profile
                .as_ref()
                .is_some_and(|p| p.connected() && !p.private)
    }

    /// The app owns this preference. Never overwrite Last.fm's own pause
    /// setting when all services are paused or resumed together.
    pub(crate) fn set_sharing_paused(&mut self, paused: bool) {
        if self.sharing_paused == paused {
            return;
        }
        self.sharing_paused = paused;
        self.flight = None;
        self.auth = None;
        self.ratings.clear();
        self.pending_favourites.clear();
        self.feedback = None;
        self.reset_sharing();
    }

    pub(super) fn settings(&mut self, action: Action) {
        if matches!(action, Action::SyncFavourites) && self.profile.is_none() {
            self.love_on_connect = !self.love_on_connect;
            return;
        }
        let Some(profile) = &mut self.profile else {
            return;
        };
        match action {
            Action::Cleanup => {
                profile.cleanup = !profile.cleanup;
                // An unsubmitted live update can still contain the old tags.
                if matches!(self.flight.as_ref().map(|f| f.kind), Some(Kind::NowPlaying)) {
                    self.flight = None;
                    self.play.announced = false;
                }
            }
            Action::Timing(timing) => {
                profile.timing = timing;
                self.play.timing = timing;
            }
            // Resume future actions only. Never replay old Love or Unlove requests.
            Action::RetryLove => profile.love_unavailable = false,
            Action::SyncFavourites => {
                profile.sync_favourites = !profile.sync_favourites;
                if !profile.sync_favourites {
                    self.play.rating_read = None;
                    self.play.waiting_for_favourites = false;
                    self.pending_favourites.clear();
                    self.cancel_ratings(|r| r.apple);
                }
            }
            _ => return,
        }
        self.save();
    }

    pub(super) fn exclude(&mut self, rule: Exclusion) {
        let Some(profile) = &mut self.profile else {
            return;
        };
        if profile.exclusions.contains(&rule) {
            return;
        }
        let current = self.play.song.as_ref().is_some_and(|s| rule.matches(s));
        if self
            .flight
            .as_ref()
            .is_some_and(|flight| match flight.kind {
                Kind::Scrobble(count) => profile
                    .queue
                    .iter()
                    .take(count)
                    .any(|p| rule.matches(&p.song)),
                Kind::NowPlaying => current,
                _ => false,
            })
        {
            self.flight = None;
        }
        profile.queue.retain(|p| !rule.matches(&p.song));
        if current {
            self.play.excluded = true;
            self.play.rating_read = None;
            self.play.waiting_for_favourites = false;
            self.play.reset_history();
        }
        self.cancel_ratings(|r| rule.matches(&r.song));
        self.profile.as_mut().unwrap().exclusions.push(rule);
        self.save();
    }

    pub(super) fn remove_exclusion(&mut self, rule: &Exclusion) {
        let Some(profile) = &mut self.profile else {
            return;
        };
        // Remove by value. A second click or a stale frame must never
        // accidentally unhide the next artist in the list.
        profile.exclusions.retain(|r| r != rule);
        if self.play.excluded {
            self.play.excluded = self.play.song.as_ref().is_some_and(|s| profile.excludes(s));
            self.play.reset_history();
        }
        self.save();
    }

    /// The source for a current song's menu and Settings actions, even when
    /// both automatic sharing options are off. Never read a filename here.
    pub(crate) fn action_song(&self, track: &Track, current: bool) -> Option<Song> {
        if !self.sharing() {
            return None;
        }
        if am_catalog::is_local(track.id.as_str()) {
            return self
                .play
                .song
                .as_ref()
                .filter(|s| current && s.local && self.profile.as_ref().is_some_and(|p| p.local))
                .cloned();
        }
        Song::catalogue(track)
    }

    pub(crate) fn love_action(&self, track: &am_core::Id, song: Song, love: bool) -> Action {
        Action::Love(self.generation, track.clone(), song, love)
    }

    pub(super) fn queue_rating(&mut self, song: Song, love: bool, apple: bool) -> Option<u64> {
        let profile = self.profile.as_ref()?;
        if !self.sharing()
            || (song.local && !profile.local)
            || profile.excludes(&song)
            || profile.love_unavailable
            || (apple && !profile.sync_favourites)
        {
            return None;
        }
        let sending = self.flight.as_ref().map(|f| f.kind);
        self.ratings.retain(|r| {
            !r.song.same_track(&song) || matches!(sending, Some(Kind::Rating(id)) if r.id == id)
        });
        // The first write may still be in flight when a second source
        // asks for the same change. An opposite choice must still run.
        if let Some(in_flight) = self.ratings.front_mut().filter(|r| {
            r.love == love
                && r.song.same_track(&song)
                && matches!(sending, Some(Kind::Rating(id)) if r.id == id)
        }) {
            in_flight.apple &= apple;
            return Some(in_flight.id);
        }
        if self.ratings.len() >= 32
            || profile.limited()
            || (!apple && profile.retry_at > chrono::Utc::now().timestamp())
        {
            self.feedback = Some(tr("Couldn’t update Last.fm. Try again later."));
            return None;
        }
        self.sequence = self.sequence.wrapping_add(1);
        let id = self.sequence;
        self.ratings.push_back(Rating {
            id,
            song,
            love,
            apple,
        });
        Some(id)
    }

    pub(super) fn cancel_ratings(&mut self, cancel: impl Fn(&Rating) -> bool) {
        let sending = self.flight.as_ref().map(|f| f.kind);
        self.ratings.retain(|r| {
            if !cancel(r) {
                return true;
            }
            if matches!(sending, Some(Kind::Rating(id)) if r.id == id) {
                self.flight = None;
            }
            false
        });
    }

    /// A Pro restriction on ratings doesn't revoke authorization for playback.
    /// Drop only ratings and their in-flight Apple lookups.
    pub(super) fn pause_love(&mut self) {
        let Some(profile) = &mut self.profile else {
            return;
        };
        profile.love_unavailable = true;
        self.ratings.clear();
        self.pending_favourites.clear();
        self.play.love_checked = true;
        self.play.rating_read = None;
        self.play.waiting_for_favourites = false;
        self.error = None;
        self.feedback = Some(tr(
            "Last.fm Love is unavailable. Scrobbling is still available.",
        ));
        self.save();
    }

    pub(super) fn rating_answer(&mut self, id: u64, success: bool) {
        let Some(index) = self.ratings.iter().position(|r| r.id == id) else {
            return;
        };
        let rating = self.ratings.remove(index).unwrap();
        self.feedback = if !success {
            Some(tr("Couldn’t update Last.fm. Try again later."))
        } else if rating.apple {
            None
        } else if rating.love {
            Some(tr("Loved on Last.fm"))
        } else {
            Some(tr("Removed from Last.fm loved tracks"))
        };
    }

    pub(crate) fn take_feedback(&mut self) -> Option<&'static str> {
        self.feedback.take()
    }
}
