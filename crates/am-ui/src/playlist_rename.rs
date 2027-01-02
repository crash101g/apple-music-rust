//! Another name for a playlist, on the account and on this computer.

use crate::collections::local_playlist_row;
use crate::{App, Message, Task};

#[derive(Debug, Clone)]
pub enum RenameMessage {
    /// `playlist` is local (`db:`) or of the account.
    Ask { playlist: String, name: String },
    Done {
        login: u64,
        playlist: String,
        name: String,
        result: Result<(), String>,
    },
}

/// Renames on the account first: when Apple refuses, the two copies of a linked
/// playlist still have one name.
async fn rename(catalog: &am_catalog::Catalog, id: &str, name: &str) -> Result<(), String> {
    let db = catalog.db();
    let failed = |error: am_db::DbError| error.to_string();
    let row = local_playlist_row(id);
    let (row, apple) = match row {
        Some(row) => (Some(row), db.playlist_apple_id(row).await.map_err(failed)?),
        None => (
            db.playlist_row_by_apple_id(id).await.map_err(failed)?,
            Some(id.to_string()),
        ),
    };
    if let Some(apple) = apple {
        let renamed = catalog.rename_apple_playlist(&apple, name).await;
        renamed.map_err(|error| error.to_string())?;
    }
    match row {
        Some(row) => db.rename_playlist(row, name).await.map_err(failed),
        None => Ok(()),
    }
}

impl App {
    pub(crate) fn update_playlist_rename(&mut self, message: RenameMessage) -> Task<Message> {
        match message {
            RenameMessage::Ask { playlist, name } => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return Task::none();
                }
                // A list of the account read before this has the old name.
                self.playlist_edit_generation += 1;
                self.playlist_edit_pending += 1;
                let login = self.library_cache.login;
                let catalog = self.services.catalog.clone_refs();
                let (id, wanted) = (playlist.clone(), name.clone());
                Task::perform(
                    async move { rename(&catalog, &id, &wanted).await },
                    move |result| {
                        Message::PlaylistRename(RenameMessage::Done {
                            login,
                            playlist,
                            name,
                            result,
                        })
                    },
                )
            }
            RenameMessage::Done { login, .. } if login != self.library_cache.login => Task::none(),
            RenameMessage::Done {
                playlist,
                name,
                result,
                ..
            } => {
                self.playlist_edit_pending = self.playlist_edit_pending.saturating_sub(1);
                if let Err(error) = result {
                    self.error = Some(error);
                    return Task::none();
                }
                self.show_playlist_name(&playlist, &name);
                Task::done(Message::LoadCollections)
            }
        }
    }

    /// Writes the new name wherever the playlist, or its linked copy, is shown.
    fn show_playlist_name(&mut self, id: &str, name: &str) {
        let row = local_playlist_row(id);
        let linked = self.local_playlists.iter_mut().find(|list| match row {
            Some(row) => list.id == row,
            None => list.apple_id.as_deref() == Some(id),
        });
        let apple = match linked {
            Some(list) => {
                list.name = name.to_string();
                list.apple_id.clone()
            }
            None => None,
        };
        let apple = apple.as_deref().unwrap_or(id);
        for list in self.playlists.iter_mut().filter(|list| list.id.0 == apple) {
            list.name = name.to_string();
        }
        if self.showing_playlist(id) || self.showing_playlist(apple) {
            self.detail_title = name.to_string();
            if let Some(list) = &mut self.detail_playlist {
                list.name = name.to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{local_playlist_id, Screen};

    #[tokio::test]
    async fn a_new_name_is_kept_and_shown_on_both_copies() {
        let services = crate::glass::preview_tests::services().await;
        let db = services.catalog.db().clone();
        let row = db.create_playlist("Old", None).await.unwrap();
        let (mut app, _) = App::new(services.clone());
        let id = local_playlist_id(row);

        rename(&services.catalog, &id, "New").await.unwrap();
        app.local_playlists = db.playlists().await.unwrap();
        assert_eq!(app.local_playlists[0].name, "New");

        // Without the account the linked one keeps its name on both sides.
        db.set_playlist_apple_id(row, "p.1").await.unwrap();
        for id in [id.as_str(), "p.1"] {
            assert!(rename(&services.catalog, id, "Lost").await.is_err());
        }
        app.local_playlists = db.playlists().await.unwrap();
        assert_eq!(app.local_playlists[0].name, "New");

        app.playlists = vec![serde_json::from_str(r#"{"id":"p.1","name":"New"}"#).unwrap()];
        app.detail_playlist = app.playlists.first().cloned();
        app.screen = Screen::Playlist("p.1".into());
        for (playlist, name) in [("p.1", "Trip"), (id.as_str(), "Summer")] {
            app.playlist_edit_pending = 1;
            let done = |login| RenameMessage::Done {
                login,
                playlist: playlist.into(),
                name: name.into(),
                result: Ok(()),
            };
            let login = app.library_cache.login;
            drop(app.update_playlist_rename(done(login + 1)));
            assert_ne!(app.detail_title, name);
            drop(app.update_playlist_rename(done(login)));
            assert_eq!(app.playlist_edit_pending, 0);
            assert_eq!(app.detail_title, name);
            assert_eq!(app.playlists[0].name, name);
            assert_eq!(app.local_playlists[0].name, name);
        }
        services.engine.shutdown();
    }
}
