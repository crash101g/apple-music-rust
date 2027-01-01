//! The picture of a playlist: chosen here and, for a playlist of the account,
//! sent to Apple so that every device shows it.

use std::path::PathBuf;

use am_core::Artwork;
use am_db::playlist_cover_key;
use rust_glass::icon::Icon;

use crate::collections::{local_playlist_id, local_playlist_row};
use crate::lang::{fill, tr};
use crate::track_edits::chosen_artwork;
use crate::{pictures, App, Message, Screen, Task};

/// A picture ready to be used, or why it is not; `None` when none was chosen.
type Picture = Option<Result<String, String>>;

#[derive(Debug, Clone)]
pub enum CoverMessage {
    /// Asks for the picture of the playlist being written.
    Browse,
    /// Takes the picture that was copied.
    Paste,
    /// An image dropped on the page that creates a playlist.
    Dropped(PathBuf),
    Ready(Picture),
    /// The playlist being written goes back to the covers of its songs.
    Remove,
    /// Asks for a new picture of an existing playlist.
    Change(String),
    /// Gives an existing playlist the picture that was copied.
    PasteTo(String),
    Picked(u64, String, Picture),
    /// Completion of an upload started by this login.
    Sent {
        playlist: String,
        login: u64,
        name: String,
        submitted: Artwork,
        result: Result<(), String>,
    },
}

/// Keep the preview separate from confirmed artwork. One upload is active
/// per playlist. Only the last choice made while waiting needs to follow it.
pub(super) struct Upload {
    pub preview: Artwork,
    next: Option<(String, String)>,
}

/// Keeps `picture` for a local playlist; an empty one means none.
pub(crate) async fn store(db: &am_db::Db, row: i64, picture: &str) -> Result<(), String> {
    db.set_kv(&playlist_cover_key(row), picture)
        .await
        .map_err(|e| e.to_string())
}

/// The picture chosen for a local playlist, while its file is there.
pub(crate) async fn stored(db: &am_db::Db, row: i64) -> Option<Artwork> {
    let picture = db.get_kv(&playlist_cover_key(row)).await.ok().flatten()?;
    let there = !picture.is_empty() && std::path::Path::new(&picture).is_file();
    there.then(|| chosen_artwork(&picture)).flatten()
}

impl App {
    pub(crate) fn update_playlist_cover(&mut self, message: CoverMessage) -> Task<Message> {
        let login = self.library_cache.login;
        let ready = |picture| Message::PlaylistCover(CoverMessage::Ready(picture));
        match message {
            CoverMessage::Browse => return Task::perform(self.choose_playlist_picture(), ready),
            CoverMessage::Paste => return Task::perform(self.pasted_picture(), ready),
            CoverMessage::PasteTo(playlist) => {
                return Task::perform(self.pasted_picture(), move |picture| {
                    Message::PlaylistCover(CoverMessage::Picked(login, playlist, picture))
                });
            }
            CoverMessage::Dropped(path) => {
                let kept = pictures::keep_copy(self.covers_dir(), path);
                return Task::perform(kept, move |picture| ready(Some(picture)));
            }
            CoverMessage::Picked(account, _, _) if account != login => {}
            CoverMessage::Ready(None) | CoverMessage::Picked(_, _, None) => {}
            CoverMessage::Ready(Some(Ok(picture))) => {
                self.new_playlist.cover = picture;
                self.error = None;
            }
            CoverMessage::Ready(Some(Err(error)))
            | CoverMessage::Picked(_, _, Some(Err(error))) => {
                self.error = Some(error);
            }
            CoverMessage::Remove => self.new_playlist.cover.clear(),
            CoverMessage::Change(playlist) => {
                return Task::perform(self.choose_playlist_picture(), move |picture| {
                    Message::PlaylistCover(CoverMessage::Picked(login, playlist, picture))
                });
            }
            CoverMessage::Picked(_, playlist, Some(Ok(picture))) => {
                self.error = None;
                return self.change_playlist_cover(playlist, picture);
            }
            CoverMessage::Sent {
                playlist,
                login,
                name,
                submitted,
                result,
            } => {
                if login != self.library_cache.login {
                    return Task::none();
                }
                let Some(upload) = self.cover_uploads.remove(&playlist) else {
                    return Task::none();
                };
                if result.is_ok() {
                    self.show_playlist_cover(&playlist, Some(submitted));
                }
                if let Some((name, picture)) = upload.next {
                    return self.send_playlist_cover(playlist, name, picture);
                }
                match result {
                    Ok(()) => self.notify(
                        Icon::Check,
                        fill("Cover of “{0}” on all your devices", &[&name]),
                    ),
                    Err(error) => {
                        tracing::warn!(%playlist, %error, "playlist cover not uploaded");
                        self.error = Some(fill(
                            "The cover of “{0}” did not reach Apple Music: {1}",
                            &[&name, &error],
                        ));
                        return Task::done(Message::LoadPlaylists);
                    }
                }
            }
        }
        Task::none()
    }

    fn choose_playlist_picture(
        &self,
    ) -> impl std::future::Future<Output = Picture> + Send + 'static {
        let covers = self.covers_dir();
        async move {
            let path = crate::local_editor::open(tr("Choose the cover"), &pictures::IMAGES).await?;
            Some(pictures::keep_copy(covers, path).await)
        }
    }

    /// Shows `artwork` on the account's playlist `id`, wherever it is listed.
    fn show_playlist_cover(&mut self, id: &str, artwork: Option<Artwork>) {
        for playlist in self.playlists.iter_mut().filter(|p| p.id.0 == id) {
            playlist.artwork = artwork.clone();
        }
        if matches!(&self.screen, Screen::Playlist(open) if open == id) {
            if let Some(playlist) = &mut self.detail_playlist {
                playlist.artwork = artwork.clone();
            }
            self.detail_artwork = artwork;
        }
    }

    fn change_playlist_cover(&mut self, id: String, picture: String) -> Task<Message> {
        let Some(row) = local_playlist_row(&id) else {
            let known = self.playlists.iter().find(|p| p.id.0 == id);
            let name = known.map_or_else(|| self.detail_title.clone(), |p| p.name.clone());
            return self.send_playlist_cover(id, name, picture);
        };
        let artwork = chosen_artwork(&picture);
        if let Some(artwork) = artwork.clone() {
            self.local_covers.insert(row, artwork);
        }
        self.show_playlist_cover(&local_playlist_id(row), artwork);
        let known = self.local_playlists.iter().find(|p| p.id == row);
        let linked = known.and_then(|p| Some((p.apple_id.clone()?, p.name.clone())));
        let send =
            linked.map(|(apple, name)| self.send_playlist_cover(apple, name, picture.clone()));
        let db = self.services.catalog.db().clone();
        let save = Task::perform(
            async move {
                store(&db, row, &picture).await?;
                crate::collections::load(db).await
            },
            Message::CollectionsLoaded,
        );
        Task::batch([save, send.unwrap_or_else(Task::none)])
    }

    /// Sends `picture` to Apple for the account's playlist `id`.
    pub(crate) fn send_playlist_cover(
        &mut self,
        id: String,
        name: String,
        picture: String,
    ) -> Task<Message> {
        let Some(submitted) = chosen_artwork(&picture) else {
            return Task::none();
        };
        if let Some(upload) = self.cover_uploads.get_mut(&id) {
            if upload.preview != submitted {
                upload.preview = submitted;
                upload.next = Some((name, picture));
            }
            return Task::none();
        }
        self.cover_uploads.insert(
            id.clone(),
            Upload {
                preview: submitted.clone(),
                next: None,
            },
        );
        let login = self.library_cache.login;
        let catalog = self.services.catalog.clone_refs();
        let data_dir = self.services.paths.data_dir.clone();
        let playlist = id.clone();
        Task::perform(
            async move {
                let image = tokio::fs::read(&picture)
                    .await
                    .map_err(|e| fill("Can’t read the cover: {0}", &[&e]))?;
                catalog
                    .upload_playlist_cover(&data_dir, &playlist, image)
                    .await
                    .map_err(|e| e.to_string())
            },
            move |result| {
                Message::PlaylistCover(CoverMessage::Sent {
                    playlist: id,
                    login,
                    name,
                    submitted,
                    result,
                })
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(login: u64, path: &str, result: Result<(), String>) -> CoverMessage {
        CoverMessage::Sent {
            playlist: "p.example".into(),
            name: "Mix".into(),
            login,
            submitted: chosen_artwork(path).unwrap(),
            result,
        }
    }

    #[tokio::test]
    async fn pending_art_is_a_preview_and_only_the_last_choice_follows() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        let id = "p.example";
        let login = app.library_cache.login;
        let list: am_core::Playlist =
            serde_json::from_str(r#"{"id":"p.example","name":"Mix"}"#).unwrap();
        app.screen = Screen::Playlist(id.into());
        app.playlists = vec![list.clone()];
        app.detail_playlist = Some(list);

        // Drop the upload tasks and supply the server's answers explicitly.
        drop(app.change_playlist_cover(id.into(), "first".into()));
        assert_eq!(app.page_artwork(), chosen_artwork("first").as_ref());
        assert!(app.playlists[0].artwork.is_none());
        drop(app.update_playlist_cover(answer(login, "first", Err("offline".into()))));
        assert!(app.listed_playlist_art(&app.playlists[0]).is_none());
        assert!(app.page_artwork().is_none());

        for file in ["one", "two", "three"] {
            drop(app.change_playlist_cover(id.into(), file.into()));
        }
        assert_eq!(app.cover_uploads.len(), 1);
        assert_eq!(app.cover_uploads[id].next.as_ref().unwrap().1, "three");
        drop(app.update_playlist_cover(answer(login, "one", Ok(()))));
        assert_eq!(app.playlists[0].artwork, chosen_artwork("one"));
        assert_eq!(app.page_artwork(), chosen_artwork("three").as_ref());
        drop(app.update_playlist_cover(answer(login, "three", Err("offline".into()))));
        assert_eq!(app.page_artwork(), chosen_artwork("one").as_ref());
        assert!(app.cover_uploads.is_empty());
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_late_cover_choice_or_completion_cannot_cross_logins() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        let login = app.library_cache.login;
        let id = "p.example";
        drop(app.change_playlist_cover(id.into(), "old".into()));
        app.forget_account_library();
        assert!(app.cover_uploads.is_empty());
        drop(app.update_playlist_cover(CoverMessage::Picked(
            login,
            id.into(),
            Some(Ok("late".into())),
        )));
        assert!(app.cover_uploads.is_empty());
        drop(app.change_playlist_cover(id.into(), "current".into()));
        drop(app.update_playlist_cover(answer(login, "old", Ok(()))));
        assert_eq!(
            app.cover_uploads[id].preview,
            chosen_artwork("current").unwrap()
        );
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_chosen_picture_comes_before_the_songs() {
        let db = am_db::Db::open_memory().await.expect("db");
        let row = db.create_playlist("Mix", None).await.expect("playlist");
        assert!(stored(&db, row).await.is_none());

        let dir = tempfile::tempdir().expect("dir");
        let picture = dir.path().join("cover.png");
        std::fs::write(&picture, b"x").expect("write");
        let picture = picture.display().to_string();
        store(&db, row, &picture).await.expect("store");
        let loaded = crate::collections::load(db.clone()).await.expect("load");
        assert_eq!(
            loaded.covers[&row].url_template,
            format!("file:{picture}"),
            "the playlist shows its own picture"
        );

        // A file that went away leaves the covers of the songs.
        std::fs::remove_file(&picture).expect("remove");
        assert!(stored(&db, row).await.is_none());
        store(&db, row, "").await.expect("clear");
        assert!(stored(&db, row).await.is_none());
    }
}
