//! What can be done with a whole album or playlist, from the menu of its page.

use crate::lang::{fill, tr};
use am_core::Track;
use rust_glass::icon::Icon;

use crate::collections::remember;
use crate::library_items::Membership;
use crate::{App, Message, Task};

/// Prefix of the ids under which an album is downloaded, beside the playlists.
pub(crate) const ALBUM_DOWNLOAD: &str = "album:";

#[derive(Debug, Clone)]
pub enum CollectionMessage {
    /// Songs and albums in the library of the account.
    Library(crate::library_items::LibraryMessage),
    /// Adds a catalog album (`albums`) or playlist (`playlists`) to the
    /// library of the account.
    AddToLibrary {
        kind: &'static str,
        id: String,
    },
    AddedToLibrary {
        account: u64,
        id: String,
        result: Result<(), String>,
    },
    /// Puts the songs right after the current one, in their order.
    QueueNext(Vec<Track>),
    AddToLocal {
        playlist: i64,
        tracks: Vec<Track>,
    },
    AddToAccount {
        playlist: String,
        tracks: Vec<Track>,
    },
}

fn songs(count: usize) -> String {
    if count == 1 {
        tr("1 song").into()
    } else {
        fill("{0} songs", &[&count])
    }
}

impl App {
    /// Whether the album or playlist is in the library, as far as is known: it
    /// was added here, or Apple said so when its page was opened.
    pub(crate) fn added_to_library(&self, id: &str) -> bool {
        matches!(
            self.library_membership(id),
            Membership::In | Membership::Adding | Membership::Removing
        )
    }

    pub(crate) fn update_collection_menu(&mut self, message: CollectionMessage) -> Task<Message> {
        if !self.library_items.accepts(&message) {
            return Task::none();
        }
        match message {
            CollectionMessage::Library(message) => return self.update_library_items(message),
            CollectionMessage::AddToLibrary { kind, id } => {
                // Shown as added at once; a refusal takes it back.
                let Some(account) = self.library_items.start_adding(&id) else {
                    return Task::none();
                };
                let catalog = self.services.catalog.clone_refs();
                let sent = id.clone();
                return Task::perform(
                    async move {
                        catalog
                            .add_to_apple_library(kind, &sent)
                            .await
                            .map_err(|e| e.to_string())
                    },
                    move |result| {
                        Message::Collection(CollectionMessage::AddedToLibrary {
                            account,
                            id,
                            result,
                        })
                    },
                );
            }
            CollectionMessage::AddedToLibrary { id, result, .. } => {
                return self.added_to_apple_library(&id, result);
            }
            CollectionMessage::QueueNext(tracks) => {
                let count = self.enqueue_next_batch(tracks);
                if count > 0 {
                    self.notify(
                        Icon::Check,
                        fill("Next in the queue: {0}", &[&songs(count)]),
                    );
                }
            }
            CollectionMessage::AddToLocal { playlist, tracks } => {
                let db = self.db();
                self.notify(
                    Icon::Check,
                    fill(
                        "Added to the playlist: {0}|several",
                        &[&songs(tracks.len())],
                    ),
                );
                return Task::perform(
                    async move {
                        for track in &tracks {
                            remember(&db, track).await?;
                            db.append_playlist_item(playlist, "track", &track.id.0)
                                .await
                                .map_err(|e| e.to_string())?;
                        }
                        crate::collections::load(db).await
                    },
                    move |collections| Message::LocalPlaylistChanged {
                        playlist,
                        collections,
                        upload_id: None,
                    },
                );
            }
            CollectionMessage::AddToAccount { playlist, tracks } => {
                let login = self.library_cache.login;
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let catalog = self.services.catalog.clone_refs();
                return Task::perform(
                    async move {
                        let ids: Vec<String> = tracks.into_iter().map(|t| t.id.0).collect();
                        catalog
                            .add_all_to_apple_playlist(&playlist, &ids)
                            .await
                            .map(|()| {
                                fill("Added to the playlist: {0}|several", &[&songs(ids.len())])
                            })
                            .map_err(|e| e.to_string())
                    },
                    move |result| {
                        Message::PlaylistEdit(crate::playlist_edit::PlaylistEdit::Added(
                            login, result,
                        ))
                    },
                );
            }
        }
        Task::none()
    }
}
