//! Restore local metadata for the signed-in listener first. Apple remains
//! authoritative, including an empty response. A cache hit never marks a list
//! freshly synced, starts playback on its own, or makes a library edit.

mod disk;

use crate::{is_generated_station_title, App, Folders, Message, Pins, Screen, Services, Task};
use am_catalog::{Catalog, LibraryAlbum};
use am_core::{Playlist, Track};
use disk::{Record, Store};
use futures_util::{stream, StreamExt};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::sync::oneshot;

pub(crate) const DISK_ART: &str = "cached-cover:";

type Rows = (Playlist, Vec<Track>);
type Page = (Playlist, Vec<Track>, Option<String>);

fn eligible(playlist: &Playlist) -> bool {
    !playlist.id.as_str().is_empty()
        && !playlist.id.as_str().starts_with("db:")
        && !is_generated_station_title(&playlist.name)
}

fn complete(p: &Playlist, tracks: &[Track]) -> bool {
    eligible(p) && p.track_count.is_none_or(|n| tracks.len() == n as usize)
}

#[derive(Default)]
pub(crate) struct LibraryCache {
    store: Option<Arc<Store>>,
    pub(crate) account: u64,
    pub(crate) sync_detail: Option<u64>,
    pub(crate) sidebar_request: u64,
    sidebar_live: bool,
    home_live: bool,
    songs_live: bool,
    albums_live: bool,
    favourites_live: bool,
    pins_live: bool,
    pub(crate) opening: Option<oneshot::Sender<()>>,
    pub(crate) login: u64,
    restored_sidebar: bool,
}

#[derive(Debug, Clone)]
pub enum Update {
    Restore(u64, Record),
    Preview {
        generation: u64,
        edits: u64,
        rows: Rows,
    },
    Remote {
        generation: u64,
        edits: u64,
        id: String,
        previewed: bool,
        result: Result<Page, String>,
    },
}

fn message(update: Update) -> Message {
    Message::LibraryCache(Box::new(update))
}

impl LibraryCache {
    pub(crate) fn new(
        services: &Services,
        saved: Option<&am_applemusic::Session>,
        enabled: bool,
    ) -> Self {
        let store = if enabled && services.apple.read().is_some() {
            saved.and_then(|s| Store::for_session(&services.paths.cache_dir, s))
        } else {
            None
        };
        Self {
            store,
            ..Self::default()
        }
    }

    pub(crate) fn leave(&mut self) {
        self.opening = None;
        self.account = self.account.wrapping_add(1);
        self.login = self.login.wrapping_add(1);
        self.sidebar_request = self.sidebar_request.wrapping_add(1);
    }

    pub(crate) fn restore(&self) -> Task<Message> {
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        let account = self.account;
        // Publish the lightweight sidebar before decoding the song library.
        let entries = stream::iter(["sidebar", "home", "pins", "songs", "albums"]);
        Task::stream(
            entries
                .then(move |key| {
                    let store = store.clone();
                    async move {
                        store
                            .read(key)
                            .await
                            .map(|r| message(Update::Restore(account, r)))
                    }
                })
                .filter_map(std::future::ready),
        )
    }

    /// The saved favourites wait until Apple is asked for them too: until then
    /// a heart taken off on another device would stay all along.
    pub(crate) fn restore_favourites(&self) -> Task<Message> {
        let Some(store) = self.store.clone() else {
            return Task::none();
        };
        let account = self.account;
        Task::stream(
            stream::once(async move { store.read("favourites").await })
                .filter_map(std::future::ready)
                .map(move |record| message(Update::Restore(account, record))),
        )
    }

    /// Waits for what is being saved.
    #[cfg(test)]
    pub(crate) async fn saved(&self) {
        if let Some(store) = &self.store {
            store.idle().await;
        }
    }

    pub(crate) fn remember_home(&mut self, sections: &[am_applemusic::home::HomeSection]) {
        self.home_live = true;
        if let Some(store) = &self.store {
            store.save(Record::Home(sections.to_vec()));
        }
    }

    pub(crate) fn remember_pins(&mut self, ids: &HashSet<String>, changed: bool) {
        let first = !std::mem::replace(&mut self.pins_live, true);
        if let Some(store) = &self.store {
            if first || changed {
                store.save(Record::SongPins(ids.iter().cloned().collect()));
            }
        }
    }

    pub(crate) fn remember_songs(&mut self, rows: &[Track], changed: bool) {
        let first = !std::mem::replace(&mut self.songs_live, true);
        if let Some(store) = &self.store {
            if first || changed {
                store.save(Record::Songs(rows.to_vec()));
            }
        }
    }

    pub(crate) fn remember_albums(&mut self, rows: &[LibraryAlbum], changed: bool) {
        let first = !std::mem::replace(&mut self.albums_live, true);
        if let Some(store) = &self.store {
            if first || changed {
                let albums = rows
                    .iter()
                    .map(|x| (x.album.clone(), x.added.clone()))
                    .collect();
                store.save(Record::Albums(albums));
            }
        }
    }

    pub(crate) fn remember_favourites(&mut self, rows: &[Track], changed: bool) {
        let first = !std::mem::replace(&mut self.favourites_live, true);
        if let Some(store) = &self.store {
            if first || changed {
                store.save(Record::Favourites(rows.to_vec()));
            }
        }
    }
}

impl App {
    pub(crate) fn reset_library_cache(&mut self, signed_in: bool, erase: bool) -> Task<Message> {
        let old = std::mem::take(&mut self.library_cache);
        if signed_in {
            let saved = self.services.session.load();
            let enabled = !self.services.config.lock().library.disable_snapshots;
            self.library_cache = LibraryCache::new(&self.services, saved.as_ref(), enabled);
            if let (Some(previous), Some(current)) = (&old.store, &self.library_cache.store) {
                if previous.same_login(current) {
                    self.library_cache.store = old.store.clone();
                } else {
                    previous.retire();
                }
            }
        }
        self.library_cache.login = old.login;
        self.library_cache.account = old.account.wrapping_add(1);
        self.library_cache.sidebar_request = old.sidebar_request.wrapping_add(1);
        if erase {
            if let Some(store) = old.store {
                store.retire();
            }
        }
        self.library_cache.restore()
    }

    pub(crate) fn remember_sidebar(&mut self, changed: bool, playlists_changed: bool) {
        let cache = &mut self.library_cache;
        let first = !std::mem::replace(&mut cache.sidebar_live, true);
        let Some(store) = &cache.store else {
            return;
        };
        if (first && !cache.restored_sidebar) || changed {
            store.save(Record::Sidebar {
                playlists: self.playlists.clone(),
                folders: self.playlist_folders.clone(),
                pins: self.pinned_playlists.clone(),
            });
        }
        if first || playlists_changed {
            store.keep_only(&self.playlists);
        }
    }

    pub(crate) fn remember_open_playlist(&self) {
        let Some(store) = &self.library_cache.store else {
            return;
        };
        let Some(p) = &self.detail_playlist else {
            return;
        };
        if self.detail_next.is_none()
            && self.playlist_edit_pending == 0
            && complete(p, &self.detail_tracks)
            && (p.id.as_str().starts_with("p.")
                || self.playlists.iter().any(|item| item.id == p.id))
        {
            store.save_playlist(p.clone(), Arc::clone(&self.detail_tracks));
        }
    }

    pub(crate) fn load_playlist_rows(&mut self, id: String) -> Task<Message> {
        let catalog = self.services.catalog.clone_refs();
        let store = self.library_cache.store.clone().filter(|_| {
            self.detail_playlist.as_ref().is_none_or(eligible)
                && (id.starts_with("p.") || self.playlists.iter().any(|p| p.id.as_str() == id))
        });
        let edits = self.playlist_edit_generation;
        let generation = self.detail_generation;
        let (cancel, cancelled) = oneshot::channel();
        self.library_cache.opening = Some(cancel);
        let stream = stream::once(async move {
            let cached = match store {
                Some(store) => store.playlist(&id).await,
                None => None,
            };
            let previous = cached.as_ref().map(|(_, tracks)| tracks.len());
            let first = cached.map(|rows| {
                message(Update::Preview {
                    generation,
                    edits,
                    rows,
                })
            });
            stream::iter(first).chain(stream::once(async move {
                let result = if let Some(count) = previous {
                    fetch_complete(&catalog, &id, count)
                        .await
                        .map(|(p, t)| (p, t, None))
                } else {
                    catalog
                        .apple_playlist_first_page(&id)
                        .await
                        .map_err(|e| e.to_string())
                };
                message(Update::Remote {
                    generation,
                    edits,
                    id,
                    previewed: previous.is_some(),
                    result,
                })
            }))
        });
        Task::stream(stream.flatten().take_until(cancelled))
    }

    pub(crate) fn update_library_cache(&mut self, update: Update) -> Task<Message> {
        match update {
            Update::Restore(account, data) => {
                if account != self.library_cache.account
                    || self.library_cache.store.is_none()
                    || self.library_link.blocked()
                    || self.services.apple.read().is_none()
                {
                    return Task::none();
                }
                match data {
                    Record::Sidebar {
                        playlists,
                        folders,
                        pins,
                    } if !self.library_cache.sidebar_live && self.playlist_edit_generation == 0 => {
                        self.library_cache.restored_sidebar = true;
                        self.playlists = playlists;
                        self.refresh_playlist_links();
                        self.show_playlist_folders(folders);
                        if self.pin_pending.is_empty() {
                            self.pinned_playlists = pins;
                        }
                    }
                    Record::Home(sections)
                        if !self.library_cache.home_live && self.home.sections.is_empty() =>
                    {
                        self.home.sections = sections;
                    }
                    Record::Songs(mut tracks) if !self.library_cache.songs_live => {
                        self.library_cache.songs_live = true;
                        self.freshen(&mut tracks);
                        self.library.account_tracks = tracks;
                        self.account_songs_read = true;
                        self.rebuild_library_tracks();
                        self.rebuild_favourites();
                    }
                    Record::Albums(albums) if !self.library_cache.albums_live => {
                        self.library_cache.albums_live = true;
                        self.library.account_albums = Some(
                            albums
                                .into_iter()
                                .map(|(album, added)| LibraryAlbum { album, added })
                                .collect(),
                        );
                        self.rebuild_library_albums();
                    }
                    Record::Favourites(mut tracks) if !self.library_cache.favourites_live => {
                        self.freshen(&mut tracks);
                        self.library_cache.favourites_live = true;
                        if let Some(live) = &mut self.account_favourites {
                            // A partial answer can finish before the disk read.
                            crate::library_lists::add_missing_favourites(live, &tracks);
                        } else {
                            self.account_favourites = Some(tracks);
                        }
                        self.rebuild_favourites();
                    }
                    Record::SongPins(pins)
                        if !self.library_cache.pins_live && self.song_pin_pending.is_empty() =>
                    {
                        self.library_cache.pins_live = true;
                        self.pinned_songs = pins.into_iter().collect();
                    }
                    _ => {}
                }
            }
            Update::Preview {
                generation,
                edits,
                rows: (p, mut tracks),
            } => {
                if self.detail_generation != generation
                    || self.playlist_edit_generation != edits
                    || self.detail_owner.as_deref() != Some(p.id.as_str())
                    || !matches!(&self.screen,Screen::Playlist(id) if id == p.id.as_str())
                    || self.library_cache.opening.is_none()
                    || self.library_link.blocked()
                    || !complete(&p, &tracks)
                {
                    return Task::none();
                }
                self.freshen(&mut tracks);
                self.detail_title = p.name.clone();
                self.detail_total = p.track_count;
                let artwork = self.load_artwork(p.artwork.as_ref());
                self.detail_artwork = p.artwork.clone();
                self.detail_tracks = Arc::new(tracks);
                self.detail_playlist = Some(p);
                self.detail_next = None;
                self.detail_loading = false;
                let play = self.play_requested_playlist();
                return Task::batch([artwork, play]);
            }
            Update::Remote {
                generation,
                edits,
                id,
                previewed,
                result,
            } => {
                if generation != self.detail_generation
                    || self.library_cache.opening.take().is_none()
                {
                    return Task::none();
                }
                if edits != self.playlist_edit_generation
                    && self.detail_playlist.is_some()
                    && !self.detail_loading
                {
                    return Task::none();
                }
                if previewed && !self.detail_loading {
                    match &result {
                        Err(_) => return Task::none(),
                        Ok((list, songs, None))
                            if self.detail_playlist.as_ref() == Some(list)
                                && self.detail_tracks.as_ref() == songs =>
                        {
                            return Task::none();
                        }
                        _ => {}
                    }
                }
                return self.update(Message::PlaylistLoaded { id, result });
            }
        }
        Task::none()
    }

    pub(crate) fn request_playlist_play(&mut self, id: String, shuffle: bool) -> Task<Message> {
        let open = self.detail_owner.as_ref() == Some(&id)
            && matches!(&self.screen, Screen::Playlist(current) if current == &id);
        let ready = !self.detail_tracks.is_empty()
            && (self.detail_next.is_none() || is_generated_station_title(&self.detail_title));
        if open && (self.detail_loading || ready) {
            self.play_after_load = Some((id, shuffle));
            return self.play_requested_playlist();
        }
        let load = self.open_playlist(id.clone(), false);
        self.play_after_load = Some((id, shuffle));
        load
    }

    pub(crate) fn play_requested_playlist(&mut self) -> Task<Message> {
        if self.detail_loading {
            return Task::none();
        }
        let Some((id, shuffle)) = self.play_after_load.take() else {
            return Task::none();
        };
        if self.detail_owner.as_ref() != Some(&id)
            || !matches!(&self.screen, Screen::Playlist(current) if current == &id)
        {
            return Task::none();
        }
        let tracks = if shuffle {
            self.detail_tracks.to_vec()
        } else {
            crate::playlist_view::sorted(&self.detail_tracks, self.playlist_sort(&id))
        };
        let Some(start) = tracks.iter().position(crate::queue::playable) else {
            return Task::none();
        };
        let continuation = self.playlist_continuation();
        let source = self.page_title();
        let task = if shuffle {
            self.play_shuffled(tracks)
        } else {
            self.shuffle = false;
            self.play_tracks(tracks, start)
        };
        self.queue_source = source;
        self.finish_playlist_playback(task, continuation)
    }
}

// Never publish a partially refreshed playlist. Existing first loads remain
// progressive; this path runs behind a saved list.
async fn fetch_complete(catalog: &Catalog, id: &str, previous: usize) -> Result<Rows, String> {
    let (mut p, mut tracks, mut next) = catalog
        .apple_playlist_first_page(id)
        .await
        .map_err(|e| e.to_string())?;
    if p.id.as_str() != id || !eligible(&p) {
        return Err("playlist changed".into());
    }
    let mut seen = HashSet::new();
    while let Some(cursor) = next.take() {
        if !seen.insert(cursor.clone()) || seen.len() > 1000 || tracks.len() > 100_000 {
            return Err("incomplete playlist".into());
        }
        let (rows, more) = catalog
            .apple_playlist_track_block(&cursor, p.track_count, id.starts_with("p."))
            .await
            .map_err(|e| e.to_string())?;
        tracks.extend(rows);
        next = more;
    }
    // Check against the advertised total before replacing it with the rows served.
    if !crate::playlist_refresh::can_replace(previous, &p, &tracks) {
        return Err("incomplete playlist".into());
    }
    p.track_count = u32::try_from(tracks.len()).ok();
    Ok((p, tracks))
}

#[cfg(test)]
mod tests;
