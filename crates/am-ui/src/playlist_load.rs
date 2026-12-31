//! Loads the playlists of the account: the list first, then what goes with it.

use std::sync::Arc;

use crate::{App, Folders, Message, Pins, Task};

/// Pins or folders of the account playlists, read after the list itself.
#[derive(Debug, Clone)]
pub struct PlaylistExtras {
    /// The account they were asked for.
    account: usize,
    /// `None` when they were not read: the old ones stay.
    pins: Option<Pins>,
    folders: Option<Folders>,
}

impl App {
    /// Which account is connected, 0 for none.
    pub(crate) fn account_mark(&self) -> usize {
        let apple = self.services.apple.read();
        apple
            .as_ref()
            .map_or(0, |client| Arc::as_ptr(client) as *const () as usize)
    }

    pub(crate) fn load_playlists(&mut self) -> Task<Message> {
        let cache = &mut self.library_cache;
        cache.sidebar_request = cache.sidebar_request.wrapping_add(1);
        let request = cache.sidebar_request;
        let catalog = self.services.catalog.clone_refs();
        Task::perform(
            async move {
                catalog
                    .library_playlists(100)
                    .await
                    .map_err(|error| error.to_string())
            },
            move |result| Message::PlaylistsLoaded(request, result),
        )
    }

    /// Shows the playlists at once. The pins need a connection to the cloud
    /// library, slow on the first start, and the folders one request each: they
    /// come later, each on its own.
    pub(crate) fn playlists_loaded(
        &mut self,
        result: Result<Vec<am_core::Playlist>, String>,
    ) -> Task<Message> {
        let playlists = match result {
            Ok(playlists) => playlists,
            Err(error) => {
                tracing::error!(%error, "loading the account playlists failed");
                self.error = Some(error);
                return Task::none();
            }
        };
        tracing::info!(count = playlists.len(), "account playlists loaded");
        let artworks = playlists
            .iter()
            .filter_map(|playlist| playlist.artwork.clone())
            .collect();
        let changed = crate::playlist_refresh::playlists_changed(&mut self.playlists, &playlists);
        self.playlists = playlists;
        self.refresh_playlist_links();
        self.remember_sidebar(changed, changed);
        let account = self.account_mark();
        if account == 0 {
            return Task::none();
        }
        Task::batch([
            self.prefetch_artworks(artworks),
            self.load_song_pins(),
            self.load_playlist_pins(account),
            self.load_playlist_tree(account),
        ])
    }

    fn load_playlist_pins(&self, account: usize) -> Task<Message> {
        let catalog = self.services.catalog.clone_refs();
        let data_dir = self.services.paths.data_dir.clone();
        Task::perform(
            async move {
                // Prefer the native DAAP pin list used by iOS and the desktop
                // clients. REST remains only a read fallback.
                match catalog.apple_pins_native(&data_dir).await {
                    Ok(pins) => Some(pins),
                    Err(error) => {
                        tracing::warn!(%error, "DAAP pin list failed; using REST fallback");
                        catalog
                            .apple_pins()
                            .await
                            .map_err(|error| tracing::warn!(%error, "both pin readers failed"))
                            .ok()
                    }
                }
            },
            move |pins| {
                Message::PlaylistExtrasLoaded(PlaylistExtras {
                    account,
                    pins,
                    folders: None,
                })
            },
        )
    }

    fn load_playlist_tree(&self, account: usize) -> Task<Message> {
        let catalog = self.services.catalog.clone_refs();
        Task::perform(
            async move { crate::load_playlist_folders(&catalog).await },
            move |folders| {
                Message::PlaylistExtrasLoaded(PlaylistExtras {
                    account,
                    pins: None,
                    folders,
                })
            },
        )
    }

    pub(crate) fn playlist_extras_loaded(&mut self, extras: PlaylistExtras) {
        if extras.account != self.account_mark() {
            return;
        }
        let before = (self.playlist_folders.clone(), self.pinned_playlists.clone());
        if let Some(folders) = extras.folders {
            self.show_playlist_folders(folders);
        }
        if let Some(pins) = extras.pins.filter(|_| self.pin_pending.is_empty()) {
            self.pinned_playlists = pins;
        }
        let changed = before.0 != self.playlist_folders || before.1 != self.pinned_playlists;
        self.remember_sidebar(changed, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(id: &str) -> am_core::Playlist {
        am_core::Playlist {
            id: am_core::Id::new(id),
            name: "Mix".into(),
            description: None,
            artwork: None,
            track_count: None,
            curator: None,
            modified: None,
            copyright: None,
            editable: true,
        }
    }

    #[tokio::test]
    async fn the_list_is_shown_before_its_pins_and_folders() {
        let services = crate::glass::preview_tests::services().await;
        *services.apple.write() = Some(Arc::new(
            am_applemusic::AppleClient::new(Default::default()).expect("client"),
        ));
        let (mut app, _) = App::new(services.clone());
        // Read again at every sync: the list is replaced, not added to.
        for _ in 0..3 {
            drop(app.playlists_loaded(Ok(vec![playlist("p.1"), playlist("p.2")])));
            assert_eq!(app.playlists.len(), 2);
        }
        let folder = am_core::PlaylistFolder {
            id: "p.f".into(),
            name: "Decades".into(),
            parent: None,
            playlists: vec!["p.1".into()],
        };
        let mut extras = PlaylistExtras {
            account: app.account_mark(),
            pins: None,
            folders: Some(vec![folder]),
        };
        app.playlist_extras_loaded(extras.clone());
        assert_eq!(app.playlist_folders.len(), 1);
        // Pins that come later leave the folders alone.
        extras.folders = None;
        extras.pins = Some(vec![("p.2".into(), None)]);
        app.playlist_extras_loaded(extras.clone());
        assert_eq!(app.playlist_folders.len(), 1);
        assert_eq!(app.pinned_playlists.len(), 1);
        // The answer for an account that is gone is dropped.
        *services.apple.write() = None;
        app.pinned_playlists.clear();
        app.playlist_extras_loaded(extras);
        assert!(app.pinned_playlists.is_empty());
        services.engine.shutdown();
    }
}
