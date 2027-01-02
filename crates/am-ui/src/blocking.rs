//! Songs and artists the listener doesn't want from stations and similar songs.
//! They stay in the library, in search and in playlists, and play when chosen.
//! Kept on this computer only.
use crate::{App, ContinuationSource};
use am_config::{Blocked, BlockedSong};
use am_core::Track;

/// Pages in a row that may hold only blocked songs before the station is left
/// as ended.
const EMPTY_PAGES: u8 = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Block(Block),
    Unblock(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Song { title: String, artist: String },
    Artist(String),
}

impl Block {
    pub(crate) fn song(track: &Track) -> Self {
        Self::Song {
            title: track.title.clone(),
            artist: track.artist.clone(),
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether `name` is the whole `credit` or one of the artists written in it.
fn credited(credit: &str, name: &str) -> bool {
    same(credit, name)
        || credit
            .split([',', '&'])
            .flat_map(|part| part.split(" feat. "))
            .flat_map(|part| part.split(" ft. "))
            .any(|part| same(part, name))
}

pub(crate) fn has_artist(blocked: &Blocked, name: &str) -> bool {
    blocked.artists.iter().any(|artist| same(artist, name))
}

pub(crate) fn has_song(blocked: &Blocked, track: &Track) -> bool {
    blocked
        .songs
        .iter()
        .any(|song| same(&song.title, &track.title) && same(&song.artist, &track.artist))
}

pub(crate) fn stops(blocked: &Blocked, track: &Track) -> bool {
    has_song(blocked, track)
        || blocked
            .artists
            .iter()
            .any(|artist| credited(&track.artist, artist))
}

fn apply(blocked: &mut Blocked, change: &Change) {
    let (block, add) = match change {
        Change::Block(block) => (block, true),
        Change::Unblock(block) => (block, false),
    };
    match block {
        Block::Song { title, artist } => {
            blocked
                .songs
                .retain(|song| !(same(&song.title, title) && same(&song.artist, artist)));
            if add {
                blocked.songs.push(BlockedSong {
                    title: title.clone(),
                    artist: artist.clone(),
                });
            }
        }
        Block::Artist(name) => {
            blocked.artists.retain(|artist| !same(artist, name));
            if add {
                blocked.artists.push(name.clone());
            }
        }
    }
}

impl App {
    pub(crate) fn change_blocked(&mut self, change: Change) {
        apply(&mut self.services.config.lock().library.blocked, &change);
        self.drop_blocked_upcoming();
    }

    /// Leaves out of `tracks` what a station must not bring.
    pub(crate) fn without_blocked(&self, tracks: &mut Vec<Track>) {
        let config = self.services.config.lock();
        tracks.retain(|track| !stops(&config.library.blocked, track));
    }

    /// Takes the newly blocked songs out of what a station had already queued.
    /// The song playing is left to finish.
    fn drop_blocked_upcoming(&mut self) {
        let Some(station) = self.station.as_ref() else {
            return;
        };
        // A playlist that loads as it goes is the listener's own list.
        if matches!(station.source, ContinuationSource::Playlist { .. }) {
            return;
        }
        // After a searched song only the similar ones are the app's choice.
        let only_suggestions = station.seed.is_some() || self.queue_entries.has_suggestions();
        let blocked = self.services.config.lock().library.blocked.clone();
        let gone = |track: &Track, suggested: bool| {
            (!only_suggestions || suggested) && stops(&blocked, track)
        };
        self.drop_upcoming_where(gone);
        self.sync_preloader();
    }

    /// A page of a station held only blocked songs: whether to ask for another.
    pub(crate) fn skip_blocked_page(&mut self, emptied: bool) -> bool {
        if !emptied {
            self.blocked_pages = 0;
            return false;
        }
        self.blocked_pages += 1;
        self.blocked_pages <= EMPTY_PAGES
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str) -> Track {
        let mut track = crate::glass::preview_tests::track(0);
        track.title = title.into();
        track.artist = artist.into();
        track
    }

    #[test]
    fn a_blocked_artist_is_found_in_a_shared_credit() {
        let blocked = Blocked {
            artists: vec!["Drake".into(), "Simon & Garfunkel".into()],
            songs: vec![],
        };
        assert!(stops(&blocked, &song("A", "drake")));
        assert!(stops(&blocked, &song("A", "21 Savage & Drake")));
        assert!(stops(&blocked, &song("A", "Simon & Garfunkel")));
        assert!(!stops(&blocked, &song("A", "Drake Bell")));
        assert!(!stops(&blocked, &song("A", "Simon")));
    }

    #[test]
    fn a_song_is_blocked_and_unblocked() {
        let mut blocked = Blocked::default();
        let track = song("Blue Hour", "Studio Aurora");
        let block = Block::song(&track);
        apply(&mut blocked, &Change::Block(block.clone()));
        apply(&mut blocked, &Change::Block(block.clone()));
        assert_eq!(blocked.songs.len(), 1);
        assert!(stops(&blocked, &track));
        assert!(!stops(&blocked, &song("Blue Hour", "Someone Else")));
        apply(&mut blocked, &Change::Unblock(block));
        assert!(blocked.is_empty());
    }
}

#[cfg(test)]
mod station_tests {
    use super::*;
    use crate::glass::preview_tests::{services, track};
    use am_core::Id;

    fn by(id: &str, title: &str, artist: &str) -> Track {
        let mut song = track(0);
        song.id = Id::new(id);
        song.title = title.into();
        song.artist = artist.into();
        song
    }

    #[tokio::test]
    async fn similar_songs_come_without_the_blocked_and_blocking_takes_them_out() {
        let (mut app, _) = App::new(services().await);
        app.queue = vec![by("now", "Now", "Someone")];
        app.change_blocked(Change::Block(Block::Artist("Unwanted".into())));
        app.mark_similar(vec![
            by("1", "One", "Unwanted"),
            by("2", "Two", "Welcome"),
            by("3", "Three", "Later"),
        ]);
        let ids = |app: &App| app.queue.iter().map(|t| t.id.0.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&app), ["now", "2", "3"]);
        app.enqueue_first(by("3", "Three", "Later"));
        app.enqueue_first(by("3", "Three", "Later"));
        assert_eq!(app.chosen_upcoming(), 2);
        let draft: Vec<_> = app.queue_songs().map(|t| t.id.as_str()).collect();
        assert_eq!(draft, ["now", "3", "3"]);
        drop(app.queue_to_playlist());
        // The playlist editor chooses each song once, not each occurrence.
        let selected: Vec<_> = app
            .new_playlist
            .songs
            .iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(selected, ["now", "3"]);
        app.change_blocked(Change::Block(Block::Artist("Later".into())));
        assert_eq!(ids(&app), ["now", "3", "3", "2"]);
        app.drop_similar();
        assert_eq!(ids(&app), ["now", "3", "3"]);
    }
}
