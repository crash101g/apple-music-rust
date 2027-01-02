//! Editing playlists and the order of their tracks.

use std::sync::Arc;

use crate::lang::{fill, tr};
use am_core::Track;
use rust_glass::icon::Icon;

use crate::collections::{local_playlist_id, local_playlist_row};
use crate::{App, Message, Screen, Task};

#[derive(Debug, Clone)]
pub struct Reorder {
    playlist: String,
    login: u64,
    generation: u64,
}

impl Reorder {
    fn still_open(&self, screen: &Screen, generation: u64) -> bool {
        self.generation == generation
            && matches!(screen, Screen::Playlist(id) if id == &self.playlist)
    }
}

async fn move_local(db: &am_db::Db, row: i64, from: usize, to: usize) -> Result<(), String> {
    move_result(db.move_playlist_item(row, from, to).await)
}

fn move_result(result: Result<bool, impl std::fmt::Display>) -> Result<(), String> {
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err(tr("The playlist changed. The song wasn’t moved.").to_string()),
        Err(error) => Err(error.to_string()),
    }
}

#[derive(Debug, Clone)]
pub enum PlaylistEdit {
    /// Adds a track to a playlist of the Apple Music account.
    AddToAccount {
        playlist: String,
        track: Box<Track>,
        front: bool,
    },
    /// `playlist` is the id of the open page, local (`db:`) or of the account.
    Remove {
        playlist: String,
        track: Box<Track>,
    },
    /// Moves the track at `from` where the one at `to` is, as a drag of a
    /// row does. A local playlist keeps the order in the database; an
    /// account playlist sends the whole order to Apple's servers, the way
    /// their web player does.
    Reorder {
        playlist: String,
        from: usize,
        to: usize,
    },
    Added(u64, Result<String, String>),
    /// A local or account move, tied to the view that showed it immediately.
    Reordered {
        edit: Reorder,
        result: Result<(), String>,
    },
    Removed {
        login: u64,
        playlist: String,
        track_id: String,
        result: Result<String, String>,
    },
    /// Deletes one of the account's own playlists on Apple's servers.
    DeletePlaylist {
        playlist: String,
    },
    /// Deletes one of the playlists created locally by the client (`db:` id),
    /// and with it the linked cloud playlist when there is one.
    DeleteLocalPlaylist {
        playlist: String,
    },
    Deleted {
        login: u64,
        playlist: String,
        result: Result<(), String>,
    },
    /// Outcome of deleting a local playlist: the local result, the id of the
    /// linked cloud playlist if there was one, and its deletion result.
    DeletedLocal {
        login: u64,
        playlist: String,
        cloud_id: Option<String>,
        result: Result<(), String>,
        cloud_result: Option<Result<(), String>>,
    },
    /// Pins (`pin` true) or unpins one of the account's playlists on Apple's
    /// servers, so that every other client shows it pinned as well.
    TogglePin {
        playlist: String,
        pin: bool,
    },
    PinChanged {
        login: u64,
        playlist: String,
        pin: bool,
        result: Result<Vec<(String, Option<String>)>, String>,
    },
    /// Moves a pinned playlist in the pin order on Apple's servers, so the
    /// new position is shared with the other clients: `after` is `"top"` or
    /// the `positionUUID` of the pin to place it right after.
    MovePin {
        playlist: String,
        after: String,
    },
    PinMoved {
        login: u64,
        playlist: String,
        after: String,
        result: Result<Vec<(String, Option<String>)>, String>,
    },
}

impl PlaylistEdit {
    /// Every reply belongs to the login that started the edit. Leaving the
    /// account advances this number even when disk caching is disabled.
    fn reply_login(&self) -> Option<u64> {
        match self {
            Self::Reordered { edit, .. } => Some(edit.login),
            Self::Added(login, _)
            | Self::Removed { login, .. }
            | Self::Deleted { login, .. }
            | Self::DeletedLocal { login, .. }
            | Self::PinChanged { login, .. }
            | Self::PinMoved { login, .. } => Some(*login),
            Self::AddToAccount { .. }
            | Self::Remove { .. }
            | Self::Reorder { .. }
            | Self::DeletePlaylist { .. }
            | Self::DeleteLocalPlaylist { .. }
            | Self::TogglePin { .. }
            | Self::MovePin { .. } => None,
        }
    }
}

impl App {
    /// The open playlist, when the user can take `track` out of it.
    pub(crate) fn removable_from(&self, track: &Track) -> Option<&str> {
        let Screen::Playlist(id) = &self.screen else {
            return None;
        };
        let editable = local_playlist_row(id).is_some()
            || self
                .detail_playlist
                .as_ref()
                .is_some_and(|playlist| playlist.id.0 == *id && playlist.editable);
        let listed = self.detail_tracks.iter().any(|t| t.id == track.id);
        (editable && listed).then_some(id.as_str())
    }

    pub(crate) fn update_playlist_edit(&mut self, message: PlaylistEdit) -> Task<Message> {
        // Check before touching the new login's pending edits or starting
        // a follow-up sync for a local playlist.
        let login = self.library_cache.login;
        if message.reply_login().is_some_and(|sender| sender != login) {
            return Task::none();
        }
        let finished = matches!(
            &message,
            PlaylistEdit::Added(..)
                | PlaylistEdit::Reordered { .. }
                | PlaylistEdit::Removed { .. }
                | PlaylistEdit::Deleted { .. }
                | PlaylistEdit::DeletedLocal { .. }
        );
        if finished {
            self.playlist_edit_pending = self.playlist_edit_pending.saturating_sub(1);
        }
        match message {
            PlaylistEdit::AddToAccount {
                playlist,
                track,
                front,
            } => {
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let catalog = self.services.catalog.clone_refs();
                return Task::perform(
                    async move {
                        if front {
                            catalog
                                .add_track_to_apple_playlist_front(&playlist, &track)
                                .await
                        } else {
                            catalog.add_track_to_apple_playlist(&playlist, &track).await
                        }
                        .map(|()| fill("Added to the playlist: {0}", &[&track.title]))
                        .map_err(|e| e.to_string())
                    },
                    move |result| Message::PlaylistEdit(PlaylistEdit::Added(login, result)),
                );
            }
            PlaylistEdit::Remove { playlist, track } => {
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let catalog = self.services.catalog.clone_refs();
                let id = playlist.clone();
                let track_id = track.id.0.clone();
                return Task::perform(
                    async move {
                        match local_playlist_row(&id) {
                            Some(row) => catalog
                                .db()
                                .remove_playlist_entity(row, &track.id.0)
                                .await
                                .map_err(|e| e.to_string()),
                            None => catalog
                                .remove_from_apple_playlist(&id, &track.id.0)
                                .await
                                .map_err(|e| e.to_string()),
                        }
                        .map(|()| fill("Removed from the playlist: {0}", &[&track.title]))
                    },
                    move |result| {
                        Message::PlaylistEdit(PlaylistEdit::Removed {
                            login,
                            playlist,
                            track_id,
                            result,
                        })
                    },
                );
            }
            PlaylistEdit::Reorder { playlist, from, to } => {
                let local = local_playlist_row(&playlist);
                let editable = local.is_some()
                    || self
                        .detail_playlist
                        .as_ref()
                        .is_some_and(|p| p.id.0 == playlist && p.editable);
                if !editable
                    || from == to
                    || !matches!(&self.screen, Screen::Playlist(id) if *id == playlist)
                    || self.detail_owner.as_ref().is_some_and(|id| *id != playlist)
                {
                    return Task::none();
                }
                // A partial first load can have both rows but still be missing
                // most of the playlist. Don't use it to authorize a rewrite.
                let count = self.detail_tracks.len();
                let incomplete = local.is_none()
                    && (self.detail_loading
                        || self.detail_next.is_some()
                        || !am_applemusic::is_whole_list(self.detail_total, count));
                if incomplete || from >= count || to >= count {
                    self.notify(
                        Icon::Warning,
                        tr("The playlist changed. The song wasn’t moved."),
                    );
                    return Task::none();
                }
                let edit = Reorder {
                    playlist: playlist.clone(),
                    login,
                    generation: self.detail_generation,
                };
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let rows = Arc::make_mut(&mut self.detail_tracks);
                // Save the two row IDs before changing the visible order.
                let source = rows[from].id.clone();
                let target = rows[to].id.clone();
                let track = rows.remove(from);
                rows.insert(to, track);
                let catalog = self.services.catalog.clone_refs();
                return Task::perform(
                    async move {
                        if let Some(row) = local {
                            return move_local(catalog.db(), row, from, to).await;
                        }
                        move_result(
                            catalog
                                .reorder_apple_playlist_from_view(
                                    &playlist,
                                    count,
                                    (from, source.as_str()),
                                    (to, target.as_str()),
                                )
                                .await,
                        )
                    },
                    move |result| Message::PlaylistEdit(PlaylistEdit::Reordered { edit, result }),
                );
            }
            PlaylistEdit::Reordered {
                edit,
                result: Err(error),
            } => {
                if edit.still_open(&self.screen, self.detail_generation) {
                    // Reload in this dispatch. A queued OpenPlaylist could run
                    // after the listener left and take them back to this page.
                    let reload = self.open_playlist(edit.playlist, self.detail_from_home);
                    self.error = Some(error);
                    return reload;
                }
                // The current page may have its own, more recent error.
                self.notify(Icon::Warning, error);
            }
            PlaylistEdit::Added(_, Ok(status)) => {
                self.status = Some(status.clone());
                self.notify(Icon::Check, status);
            }
            PlaylistEdit::Reordered {
                edit,
                result: Ok(()),
            } => {
                let Some(playlist) = local_playlist_row(&edit.playlist) else {
                    let status = fill("Playlist order updated: {0}", &[&edit.playlist]);
                    self.status = Some(status.clone());
                    self.notify(Icon::Check, status);
                    return Task::none();
                };
                let status = tr("Playlist order updated").to_string();
                self.status = Some(status.clone());
                self.notify(Icon::Check, status);
                return Task::batch([
                    Task::done(Message::LoadCollections),
                    Task::done(Message::SyncLocalPlaylist {
                        playlist,
                        upload_id: None,
                    }),
                ]);
            }
            PlaylistEdit::Removed {
                playlist,
                track_id,
                result: Ok(status),
                ..
            } => {
                self.status = Some(status.clone());
                self.notify(Icon::Check, status);
                // Apple takes a while to show the change: update the page here.
                if matches!(&self.screen, Screen::Playlist(id) if *id == playlist) {
                    Arc::make_mut(&mut self.detail_tracks).retain(|t| t.id.0 != track_id);
                    self.detail_total = u32::try_from(self.detail_tracks.len()).ok();
                }
                if let Some(row) = local_playlist_row(&playlist) {
                    return Task::batch([
                        Task::done(Message::LoadCollections),
                        Task::done(Message::SyncLocalPlaylist {
                            playlist: row,
                            upload_id: None,
                        }),
                    ]);
                }
            }
            PlaylistEdit::Added(_, Err(error))
            | PlaylistEdit::Removed {
                result: Err(error), ..
            } => self.error = Some(error),
            PlaylistEdit::DeletePlaylist { playlist } => {
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let catalog = self.services.catalog.clone_refs();
                let db = self.services.catalog.db().clone();
                let id = playlist.clone();
                return Task::perform(
                    async move {
                        catalog
                            .delete_apple_playlist(&id)
                            .await
                            .map_err(|e| e.to_string())?;
                        // The local playlist linked to this cloud one goes too.
                        if let Some(row) = db
                            .playlist_row_by_apple_id(&id)
                            .await
                            .map_err(|e| e.to_string())?
                        {
                            db.delete_playlist(row).await.map_err(|e| e.to_string())?;
                        }
                        Ok(())
                    },
                    move |result| {
                        Message::PlaylistEdit(PlaylistEdit::Deleted {
                            login,
                            playlist,
                            result,
                        })
                    },
                );
            }
            PlaylistEdit::DeleteLocalPlaylist { playlist } => {
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let Some(row) = local_playlist_row(&playlist) else {
                    return Task::done(Message::PlaylistEdit(PlaylistEdit::DeletedLocal {
                        login,
                        playlist,
                        cloud_id: None,
                        result: Err(tr("Playlist not found on this PC").to_string()),
                        cloud_result: None,
                    }));
                };
                let db = self.services.catalog.db().clone();
                let catalog = self.services.catalog.clone_refs();
                let name = playlist.clone();
                return Task::perform(
                    async move {
                        let cloud_id =
                            db.playlist_apple_id(row).await.map_err(|e| e.to_string())?;
                        db.delete_playlist(row).await.map_err(|e| e.to_string())?;
                        // The linked cloud playlist goes with the local one, so
                        // it disappears from the other devices as well.
                        let cloud_result = match &cloud_id {
                            Some(id) => Some(
                                catalog
                                    .delete_apple_playlist(id)
                                    .await
                                    .map_err(|e| e.to_string()),
                            ),
                            None => None,
                        };
                        Ok((cloud_id, cloud_result))
                    },
                    move |result| match result {
                        Ok((cloud_id, cloud_result)) => {
                            Message::PlaylistEdit(PlaylistEdit::DeletedLocal {
                                login,
                                playlist: name,
                                cloud_id,
                                result: Ok(()),
                                cloud_result,
                            })
                        }
                        Err(error) => Message::PlaylistEdit(PlaylistEdit::DeletedLocal {
                            login,
                            playlist: name,
                            cloud_id: None,
                            result: Err(error),
                            cloud_result: None,
                        }),
                    },
                );
            }
            PlaylistEdit::Deleted {
                playlist, result, ..
            } => match result {
                Ok(()) => {
                    let status = fill("Playlist deleted: {0}", &[&playlist]);
                    self.status = Some(status.clone());
                    self.notify(Icon::Check, status);
                    // The cloud row leaves the sidebar, and with it the local playlist
                    // linked to it.
                    let open = self.showing_playlist(&playlist);
                    self.playlists.retain(|p| p.id.0 != playlist);
                    self.local_playlists
                        .retain(|p| p.apple_id.as_deref() != Some(playlist.as_str()));
                    self.playlist_links.remove(&playlist);
                    self.cover_uploads.remove(&playlist);
                    self.set_playlist_shuffle(&playlist, false);
                    // If either view was open, go back to the playlists.
                    if open {
                        return Task::done(Message::Navigate(Screen::Playlists));
                    }
                }
                Err(error) => self.error = Some(error),
            },
            PlaylistEdit::DeletedLocal {
                playlist,
                cloud_id,
                result,
                cloud_result,
                ..
            } => match result {
                Ok(()) => {
                    // The local row leaves the sidebar, and with it the cloud playlist
                    // linked to it.
                    self.local_playlists
                        .retain(|p| local_playlist_id(p.id) != playlist);
                    self.set_playlist_shuffle(&playlist, false);
                    let removed_from_account = matches!(cloud_result, Some(Ok(())));
                    if let Some(id) = &cloud_id {
                        self.playlist_links.remove(id);
                        if removed_from_account {
                            self.cover_uploads.remove(id);
                            self.set_playlist_shuffle(id, false);
                            self.playlists.retain(|p| p.id.0 != *id);
                        }
                    }
                    match cloud_result {
                        Some(Err(error)) => {
                            self.error = Some(fill(
                                "Deleted on this PC, but not in the cloud: {0}",
                                &[&error],
                            ));
                        }
                        _ => {
                            let status = fill("Playlist deleted: {0}", &[&playlist]);
                            self.status = Some(status.clone());
                            self.notify(Icon::Check, status);
                        }
                    }
                    // The account page stays open if only the local deletion succeeded.
                    if matches!(&self.screen, Screen::Playlist(id) if *id == playlist ||
                        (removed_from_account && Some(id) == cloud_id.as_ref()))
                    {
                        return Task::done(Message::Navigate(Screen::Playlists));
                    }
                }
                Err(error) => self.error = Some(error),
            },
            PlaylistEdit::TogglePin { playlist, pin } => {
                if !self.pin_pending.insert(playlist.clone()) {
                    return Task::none();
                }
                let catalog = self.services.catalog.clone_refs();
                let data_dir = self.services.paths.data_dir.clone();
                let id = playlist.clone();
                return Task::perform(
                    async move {
                        let native = if pin {
                            catalog.pin_apple_playlist_native(&data_dir, &id).await
                        } else {
                            catalog.unpin_apple_playlist_native(&data_dir, &id).await
                        };
                        match native {
                            Ok(pins) => Ok(pins),
                            Err(native_error) => {
                                // DAAP is preferred because the official clients
                                // use it, but REST must not leave the operation
                                // half-finished when that protocol is unavailable.
                                let rest = if pin {
                                    catalog.pin_apple_playlist(&id).await
                                } else {
                                    catalog.unpin_apple_playlist(&id).await
                                };
                                match rest {
                                    Ok(()) => catalog.apple_pins().await.map_err(|error| {
                                        format!("DAAP: {native_error}; REST: {error}")
                                    }),
                                    Err(rest_error) => {
                                        Err(format!("DAAP: {native_error}; REST: {rest_error}"))
                                    }
                                }
                            }
                        }
                    },
                    move |result| {
                        Message::PlaylistEdit(PlaylistEdit::PinChanged {
                            login,
                            playlist,
                            pin,
                            result,
                        })
                    },
                );
            }
            PlaylistEdit::PinChanged {
                playlist,
                pin,
                result,
                ..
            } => {
                self.pin_pending.remove(&playlist);
                tracing::info!(playlist = %playlist, pin, ?result, "pin operation");
                match result {
                    Ok(pins) => {
                        // The server has already read the snapshot again: use the real
                        // order and UUIDs instead of an optimistic update.
                        self.pinned_playlists = pins;
                        let status = if pin {
                            fill("Playlist pinned: {0}", &[&playlist])
                        } else {
                            fill("Unpinned: {0}", &[&playlist])
                        };
                        self.status = Some(status.clone());
                        self.notify(Icon::Check, status);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            PlaylistEdit::MovePin { playlist, after } => {
                if !self.pin_pending.insert(playlist.clone()) {
                    return Task::none();
                }
                let catalog = self.services.catalog.clone_refs();
                let data_dir = self.services.paths.data_dir.clone();
                let id = playlist.clone();
                let place = after.clone();
                return Task::perform(
                    async move {
                        let native = catalog.move_apple_pin_native(&data_dir, &id, &place).await;
                        match native {
                            Ok(pins) => Ok(pins),
                            Err(native_error) => match catalog.move_apple_pin(&id, &place).await {
                                Ok(()) => catalog.apple_pins().await.map_err(|error| {
                                    format!("DAAP: {native_error}; REST: {error}")
                                }),
                                Err(rest_error) => {
                                    Err(format!("DAAP: {native_error}; REST: {rest_error}"))
                                }
                            },
                        }
                    },
                    move |result| {
                        Message::PlaylistEdit(PlaylistEdit::PinMoved {
                            login,
                            playlist,
                            after,
                            result,
                        })
                    },
                );
            }
            PlaylistEdit::PinMoved {
                playlist,
                after,
                result,
                ..
            } => match result {
                Ok(pins) => {
                    self.pin_pending.remove(&playlist);
                    self.pinned_playlists = pins;
                    let status = fill("Order of the pins updated: {0} ({1})", &[&playlist, &after]);
                    self.status = Some(status.clone());
                    self.notify(Icon::Check, status);
                }
                Err(error) => {
                    self.pin_pending.remove(&playlist);
                    self.error = Some(error);
                }
            },
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn late_playlist_replies_leave_the_new_login_alone() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        let login = app.library_cache.login;
        app.forget_account_library();

        let song = crate::glass::preview_tests::track(1);
        let playlist = "db:7".to_string();
        app.screen = Screen::Playlist(playlist.clone());
        app.detail_tracks = Arc::new(vec![song.clone()]);
        app.playlist_edit_pending = 1;
        app.pin_pending.insert("p.1".into());
        app.pinned_playlists = vec![("p.current".into(), None)];
        app.error = None;
        app.status = None;

        drop(app.update_playlist_edit(PlaylistEdit::Removed {
            login,
            playlist,
            track_id: song.id.0,
            result: Ok("old removal".into()),
        }));
        drop(app.update_playlist_edit(PlaylistEdit::PinChanged {
            login,
            playlist: "p.1".into(),
            pin: true,
            result: Ok(vec![("p.old".into(), None)]),
        }));
        drop(app.update_playlist_edit(PlaylistEdit::Added(login, Err("old error".into()))));
        assert_eq!(app.detail_tracks.len(), 1);
        assert_eq!(app.pinned_playlists[0].0, "p.current");
        assert!(app.pin_pending.contains("p.1"));
        assert!(app.status.is_none() && app.error.is_none());
        assert_eq!(app.playlist_edit_pending, 1);

        drop(app.update_playlist_edit(PlaylistEdit::Added(
            app.library_cache.login,
            Ok("current".into()),
        )));
        assert_eq!(app.playlist_edit_pending, 0);
        assert_eq!(app.status.as_deref(), Some("current"));
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_stale_local_move_is_not_a_saved_order() {
        let db = am_db::Db::open_memory().await.unwrap();
        let row = db.create_playlist("Mix", None).await.unwrap();
        for id in ["a", "b", "c"] {
            db.append_playlist_item(row, "track", id).await.unwrap();
        }

        // The third song disappeared between the drag and the write.
        db.remove_playlist_item(row, 2).await.unwrap();
        let before = db.playlist_items(row).await.unwrap();
        assert!(move_local(&db, row, 2, 0).await.is_err());
        assert!(move_local(&db, row, 0, 2).await.is_err());
        assert!(move_local(&db, row, 0, 0).await.is_err());
        assert_eq!(db.playlist_items(row).await.unwrap(), before);

        move_local(&db, row, 1, 0).await.unwrap();
        assert_eq!(db.playlist_items(row).await.unwrap()[0].1, "b");
    }

    #[tokio::test]
    async fn a_partial_view_never_starts_a_drag_write() {
        use crate::glass::preview_tests::{filed_playlists, services, track};
        let services = services().await;
        let (mut app, _) = App::new(services.clone());
        let mut playlist = filed_playlists().0.remove(0);
        let id = playlist.id.0.clone();
        app.screen = Screen::Playlist(id.clone());
        app.detail_owner = Some(id.clone());
        let rows = Arc::new(vec![track(0), track(1)]);
        app.detail_tracks = rows.clone();
        let drag = || PlaylistEdit::Reorder {
            playlist: id.clone(),
            from: 1,
            to: 0,
        };

        for (loading, next, count) in [
            (true, None, None),
            (false, Some("next"), None),
            (false, None, Some(1852)),
        ] {
            app.detail_loading = loading;
            app.detail_next = next.map(String::from);
            app.detail_total = count;
            playlist.track_count = count;
            app.detail_playlist = Some(playlist.clone());
            drop(app.update_playlist_edit(drag()));
            assert!(Arc::ptr_eq(&rows, &app.detail_tracks));
            assert_eq!(app.playlist_edit_pending, 0);
        }

        playlist.track_count = Some(2);
        app.detail_playlist = Some(playlist);
        app.detail_total = Some(2);
        // Dropping the task exercises the optimistic move without sending it.
        drop(app.update_playlist_edit(drag()));
        assert_eq!(app.detail_tracks[0].id, rows[1].id);
        assert_eq!(app.playlist_edit_pending, 1);

        // Apple may count a song it no longer serves.
        app.detail_total = Some(3);
        drop(app.update_playlist_edit(drag()));
        assert_eq!(app.detail_tracks[0].id, rows[0].id);
        assert_eq!(app.playlist_edit_pending, 2);
        services.engine.shutdown();
    }

    #[test]
    fn a_rejected_move_can_only_reload_the_original_view() {
        for id in ["db:7", "p.mix"] {
            let edit = Reorder {
                playlist: id.into(),
                login: 1,
                generation: 3,
            };
            let page = Screen::Playlist(id.into());
            assert!(edit.still_open(&page, 3));
            assert!(!edit.still_open(&Screen::Songs, 3));
            assert!(!edit.still_open(&Screen::Playlist("p.other".into()), 3));
            // Leaving and returning to the same playlist replaces the rows.
            assert!(!edit.still_open(&page, 4));
        }
    }
}
