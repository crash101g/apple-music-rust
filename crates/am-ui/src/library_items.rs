//! Songs and albums in the library of the Apple account: whether they are
//! there, and adding or removing them from the menus.

use std::collections::{HashMap, HashSet};

use am_catalog::CatalogError;
use am_core::Track;
use rust_glass::icon::Icon;

use crate::collection_menu::CollectionMessage;
use crate::lang::{fill, tr};
use crate::library_lists::List;
use crate::{App, Message, Task};

#[derive(Debug, Clone)]
pub enum LibraryMessage {
    /// A menu was opened on a song (`songs`) or an album (`albums`).
    LookUp {
        kind: &'static str,
        id: String,
    },
    Found {
        account: u64,
        id: String,
        /// `None` when Apple did not tell.
        there: Option<bool>,
    },
    AddSong(Box<Track>),
    SongAdded(Box<Track>, Result<(), String>),
    /// `songs` are those of its page.
    RemoveAlbum {
        id: String,
        title: String,
        songs: Vec<String>,
    },
    AlbumRemoved {
        id: String,
        title: String,
        songs: Vec<String>,
        /// The id it had in the library.
        result: Result<String, String>,
    },
}

fn message(message: LibraryMessage) -> Message {
    Message::Collection(CollectionMessage::Library(message))
}

/// Where a song or an album stands with the library of the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Membership {
    /// Apple could not be asked, or its answer was not clear.
    Unknown,
    Checking,
    Adding,
    Removing,
    In,
    Out,
}

impl Membership {
    /// The menu entry that adds it, and whether it can be clicked. Adding what
    /// is already there does nothing, so it is offered in doubt too.
    pub(crate) fn adding(self) -> Option<(&'static str, Icon, bool)> {
        match self {
            Self::Unknown | Self::Out => Some((tr("Add to Library"), Icon::Plus, true)),
            Self::Checking => Some((tr("Add to Library"), Icon::Plus, false)),
            Self::Adding => Some((tr("Added to the library"), Icon::Check, false)),
            Self::Removing | Self::In => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct LibraryItems {
    /// Changed from here in this session. It wins over what Apple answers, which
    /// for a while is still the state from before.
    changed: HashMap<String, bool>,
    /// The last answers of Apple.
    read: HashMap<String, bool>,
    asking: HashSet<String>,
    working: HashSet<String>,
    /// Counts the accounts, to leave out the answers about another one.
    account: u64,
}

impl LibraryItems {
    pub(crate) fn added(&self, id: &str) -> bool {
        self.changed.get(id) == Some(&true)
    }

    /// Shows it as added. False when it already is, or is being changed.
    pub(crate) fn start_adding(&mut self, id: &str) -> bool {
        if self.added(id) || !self.working.insert(id.to_string()) {
            return false;
        }
        self.changed.insert(id.to_string(), true);
        true
    }

    /// Another account, or none.
    pub(crate) fn forget(&mut self) {
        *self = Self {
            account: self.account + 1,
            ..Self::default()
        };
    }
}

/// What to say when something stays in the library.
pub(crate) fn not_removed(error: &CatalogError) -> String {
    let reason = match error {
        CatalogError::NotInLibrary
        | CatalogError::Apple(am_applemusic::AppleError::LibraryItemUnclear(_)) => {
            tr("Apple Music does not find it in your library.").to_string()
        }
        other => other.to_string(),
    };
    fill("Not removed from the library: {0}", &[&reason])
}

impl App {
    pub(crate) fn library_membership(&self, id: &str) -> Membership {
        let items = &self.library_items;
        if self.removal_pending.contains(id) {
            return Membership::Removing;
        }
        if items.working.contains(id) {
            return if items.added(id) {
                Membership::Adding
            } else {
                Membership::Removing
            };
        }
        let known = items.changed.get(id).or_else(|| items.read.get(id));
        let there = known.copied().or_else(|| {
            let own = id.starts_with("i.") || id.starts_with("l.");
            let listed = || self.library.account_tracks.iter().any(|t| t.id.0 == id);
            (own || listed()).then_some(true)
        });
        match there {
            Some(true) => Membership::In,
            Some(false) => Membership::Out,
            None if items.asking.contains(id) => Membership::Checking,
            None => Membership::Unknown,
        }
    }

    pub(crate) fn look_up_library(&mut self, kind: &'static str, id: String) -> Task<Message> {
        let catalog = self.services.catalog.clone_refs();
        // The ids of the library itself have nothing to ask.
        let asked = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
        if !asked || !catalog.has_apple() || !self.library_items.asking.insert(id.clone()) {
            return Task::none();
        }
        let account = self.library_items.account;
        Task::perform(
            async move {
                let there = catalog.in_apple_library(kind, &id).await;
                let there = there
                    .map_err(|error| tracing::debug!(%error, "not known if it is in the library"))
                    .ok();
                (id, there)
            },
            move |(id, there)| message(LibraryMessage::Found { account, id, there }),
        )
    }

    /// The end of adding a song, an album or a playlist.
    pub(crate) fn added_to_apple_library(
        &mut self,
        id: &str,
        result: Result<(), String>,
    ) -> Task<Message> {
        self.library_items.working.remove(id);
        match result {
            Ok(()) => {
                self.notify(Icon::Check, tr("Added to the library"));
                Task::done(Message::SyncAccount)
            }
            Err(error) => {
                self.library_items.changed.remove(id);
                self.error = Some(fill("Not added to the library: {0}", &[&error]));
                Task::none()
            }
        }
    }

    /// Takes a song off the lists before the account is read again.
    pub(crate) fn song_left_library(&mut self, id: &str) {
        self.library_items.changed.insert(id.to_string(), false);
        self.library.account_tracks.retain(|t| t.id.0 != id);
        self.rebuild_library_tracks();
        self.remember_list(List::Songs);
    }

    pub(crate) fn update_library_items(&mut self, update: LibraryMessage) -> Task<Message> {
        match update {
            LibraryMessage::LookUp { kind, id } => return self.look_up_library(kind, id),
            LibraryMessage::Found { account, id, there } => {
                let items = &mut self.library_items;
                if account == items.account {
                    items.asking.remove(&id);
                    match there {
                        Some(there) => items.read.insert(id, there),
                        None => items.read.remove(&id),
                    };
                }
            }
            LibraryMessage::AddSong(track) => {
                let id = track.id.0.clone();
                if !self.library_items.start_adding(&id) {
                    return Task::none();
                }
                let catalog = self.services.catalog.clone_refs();
                return Task::perform(
                    async move {
                        catalog
                            .add_to_apple_library("songs", &id)
                            .await
                            .map_err(|error| error.to_string())
                    },
                    move |result| message(LibraryMessage::SongAdded(track, result)),
                );
            }
            LibraryMessage::SongAdded(track, result) => {
                let songs = &mut self.library.account_tracks;
                // A list not read yet would seem to have only this song.
                if result.is_ok()
                    && self.account_songs_read
                    && !songs.iter().any(|t| t.id == track.id)
                {
                    songs.push((*track).clone());
                    self.rebuild_library_tracks();
                    self.remember_list(List::Songs);
                }
                return self.added_to_apple_library(&track.id.0, result);
            }
            LibraryMessage::RemoveAlbum { id, title, songs } => {
                if !self.library_items.working.insert(id.clone()) {
                    return Task::none();
                }
                // While it leaves it is no longer shown as just added.
                self.library_items.changed.remove(&id);
                self.error = None;
                let catalog = self.services.catalog.clone_refs();
                let sent = id.clone();
                return Task::perform(
                    async move {
                        catalog
                            .remove_album_from_library(&sent)
                            .await
                            .map_err(|error| not_removed(&error))
                    },
                    move |result| {
                        message(LibraryMessage::AlbumRemoved {
                            id,
                            title,
                            songs,
                            result,
                        })
                    },
                );
            }
            LibraryMessage::AlbumRemoved {
                id,
                title,
                songs,
                result,
            } => {
                self.library_items.working.remove(&id);
                let own = match result {
                    Ok(own) => own,
                    Err(error) => {
                        self.error = Some(error);
                        return self.look_up_library("albums", id);
                    }
                };
                self.library_items.changed.insert(own.clone(), false);
                self.library_items.changed.insert(id, false);
                for song in &songs {
                    self.library_items.changed.remove(song);
                    self.library_items.read.remove(song);
                }
                let songs: HashSet<String> = songs.into_iter().collect();
                self.library
                    .account_tracks
                    .retain(|track| !songs.contains(&track.id.0));
                if let Some(albums) = &mut self.library.account_albums {
                    albums.retain(|album| album.album.id.0 != own);
                }
                self.rebuild_library_tracks();
                self.rebuild_library_albums();
                self.remember_list(List::Songs);
                self.remember_list(List::Albums);
                self.notify(
                    Icon::Check,
                    fill("“{0}” removed from the library", &[&title]),
                );
                return Task::done(Message::SyncAccount);
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_core::{Album, Id};

    fn song(id: &str) -> Track {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": id, "artist": "Artist", "album": "Album",
            "qualities": [], "has_lyrics": false, "is_favourite": false
        }))
        .expect("track")
    }

    fn send(app: &mut App, update: LibraryMessage) {
        drop(app.update(message(update)));
    }

    fn songs(app: &App) -> Vec<&str> {
        app.library.tracks.iter().map(|t| t.id.as_str()).collect()
    }

    #[tokio::test]
    async fn a_song_is_added_once_and_a_refusal_takes_it_back() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        app.account_songs_read = true;
        assert_eq!(app.library_membership("42"), Membership::Unknown);
        assert!(app.library_items.start_adding("42"));
        assert!(!app.library_items.start_adding("42"), "clicked twice");
        assert_eq!(app.library_membership("42"), Membership::Adding);
        let refused = LibraryMessage::SongAdded(Box::new(song("42")), Err("500".into()));
        send(&mut app, refused);
        assert!(app.error.is_some() && songs(&app).is_empty());
        assert_eq!(app.library_membership("42"), Membership::Unknown);

        assert!(app.library_items.start_adding("42"));
        send(
            &mut app,
            LibraryMessage::SongAdded(Box::new(song("42")), Ok(())),
        );
        assert_eq!(songs(&app), ["42"]);
        assert_eq!(app.library_membership("42"), Membership::In);
        // Apple still answers with the state from before.
        let late = LibraryMessage::Found {
            account: app.library_items.account,
            id: "42".into(),
            there: Some(false),
        };
        send(&mut app, late);
        assert_eq!(app.library_membership("42"), Membership::In);
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_song_leaves_the_library_only_when_apple_deleted_it() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        app.library.account_tracks = vec![song("42"), song("i.own")];
        app.rebuild_library_tracks();
        for id in ["42", "i.own"] {
            let remove = || Message::RemoveTrackFromLibrary(Box::new(song(id)));
            drop(app.update(remove()));
            assert_eq!(app.library_membership(id), Membership::Removing);
            app.status = None;
            drop(app.update(remove()));
            assert!(app.status.is_none(), "the second click does nothing");
            let done = |result| Message::TrackRemovalFinished {
                id: id.into(),
                result,
            };
            drop(app.update(done(Err("500".into()))));
            assert_eq!(app.library_membership(id), Membership::In);
            assert!(songs(&app).contains(&id));
            drop(app.update(done(Ok("gone".into()))));
            assert_eq!(app.library_membership(id), Membership::Out);
            assert!(!songs(&app).contains(&id));
        }
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn an_album_leaves_with_its_songs() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        app.library.account_tracks = vec![song("1"), song("2"), song("3")];
        app.library.account_albums = Some(vec![am_catalog::LibraryAlbum {
            album: Album {
                id: Id::new("l.own"),
                title: "Album".into(),
                artist: "Artist".into(),
                artwork: None,
                track_count: Some(2),
                release_date: None,
                best_quality: None,
                about: Default::default(),
            },
            added: None,
        }]);
        app.rebuild_library_tracks();
        app.rebuild_library_albums();
        let account = app.library_items.account;
        let found = |account| LibraryMessage::Found {
            account,
            id: "7".into(),
            there: Some(true),
        };
        send(&mut app, found(account + 1));
        assert_eq!(app.library_membership("7"), Membership::Unknown);
        send(&mut app, found(account));
        assert_eq!(app.library_membership("7"), Membership::In);

        let done = |result| LibraryMessage::AlbumRemoved {
            id: "7".into(),
            title: "Album".into(),
            songs: vec!["1".into(), "2".into()],
            result,
        };
        send(&mut app, done(Err("500".into())));
        assert_eq!((songs(&app).len(), app.library.albums.len()), (3, 1));
        assert_eq!(app.library_membership("7"), Membership::In);
        send(&mut app, done(Ok("l.own".into())));
        assert_eq!(songs(&app), ["3"]);
        assert!(app.library.albums.is_empty());
        assert_eq!(app.library_membership("7"), Membership::Out);
        assert_eq!(app.library_membership("l.own"), Membership::Out);

        app.forget_account_library();
        assert_eq!(app.library_membership("7"), Membership::Unknown);
        services.engine.shutdown();
    }
}
