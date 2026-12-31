//! The long lists of the account: songs, albums and favourites.
//!
//! Each one is read on its own, beside the playlists, folders and pins, so a
//! page waits for its list and nothing else. The ones of the last launch are
//! shown in the meantime (see [`crate::library_cache`]).

use std::time::{Duration, Instant};

use am_catalog::{AppleFavourites, LibraryAlbum};
use am_core::{Artwork, Track};
use tokio::sync::oneshot;

use crate::{App, Message, SyncScope, Task};

#[cfg(test)]
mod test_server;
#[cfg(test)]
mod tests;

/// While its page is open a list is read again this often: a big library takes
/// dozens of requests.
const READ_INTERVAL: Duration = Duration::from_secs(60);
/// A page opened again this soon shows the list it has. The change listener
/// says at once when it is out of date; without it the time is shorter.
const RECENT: Duration = Duration::from_secs(60);
const RECENT_UNWATCHED: Duration = Duration::from_secs(15);
/// Pause before asking again for a list Apple did not give.
const RETRY_DELAY: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum List {
    Songs,
    Albums,
    Favourites,
}

const LISTS: [List; 3] = [List::Songs, List::Albums, List::Favourites];

#[derive(Debug, Clone)]
pub(crate) enum Items {
    Songs(Vec<Track>),
    Albums(Vec<LibraryAlbum>),
    Favourites(AppleFavourites),
}

/// The answer of Apple for a list.
#[derive(Debug, Clone)]
pub struct ListRead {
    /// The account it was asked for, see [`Lists::account`].
    account: u64,
    list: List,
    result: Result<Items, String>,
}

/// Whether a list is known to have changed since it was asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Due {
    #[default]
    No,
    /// Read when a page that shows it is opened.
    WhenOpened,
    /// Read as soon as its page is open.
    Now,
}

#[derive(Debug, Default)]
struct State {
    running: bool,
    /// Apple has given it since the app started.
    fresh: bool,
    asked: Option<Instant>,
    due: Due,
    /// When to ask again, after a failure.
    retry_at: Option<Instant>,
}

impl State {
    fn older_than(&self, age: Duration) -> bool {
        self.asked.is_none_or(|asked| asked.elapsed() >= age)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Lists {
    /// Counts the accounts: an answer for an earlier one is dropped.
    account: u64,
    states: [State; 3],
}

impl Lists {
    fn state(&mut self, list: List) -> &mut State {
        &mut self.states[list as usize]
    }

    /// The account is another one, or none.
    pub(crate) fn forget(&mut self) {
        self.account += 1;
        self.states = Default::default();
    }

    /// The library changed, here or on another device.
    pub(crate) fn library_changed(&mut self) {
        for state in &mut self.states {
            state.due = Due::Now;
        }
    }

    /// Only playlists changed: the favourites are one of them.
    pub(crate) fn playlists_changed(&mut self) {
        let state = self.state(List::Favourites);
        if state.due == Due::No {
            state.due = Due::WhenOpened;
        }
    }

    pub(crate) fn songs_are_fresh(&self) -> bool {
        self.states[List::Songs as usize].fresh
    }

    /// Whether Apple did not give one of the lists of `scope`.
    pub(crate) fn failing(&self, scope: SyncScope) -> bool {
        lists_of(scope).any(|list| self.states[list as usize].retry_at.is_some())
    }

    #[cfg(test)]
    pub(crate) fn fail(&mut self, list: List) {
        self.state(list).retry_at = Some(Instant::now());
    }

    #[cfg(test)]
    fn reading(&self) -> bool {
        self.states.iter().any(|state| state.running)
    }

    #[cfg(test)]
    fn asked_and_done(&self) -> bool {
        self.states.iter().any(|state| state.fresh) && !self.reading()
    }
}

fn lists_of(scope: SyncScope) -> impl Iterator<Item = List> {
    LISTS.into_iter().filter(move |list| match list {
        List::Songs => scope.songs,
        List::Albums => scope.albums,
        List::Favourites => scope.favourites,
    })
}

impl App {
    /// A page of the library was opened: reads what it shows, unless that was
    /// done a moment ago.
    pub(crate) fn open_library_page(&mut self) -> Task<Message> {
        let recent = if self.daap_watch_healthy {
            RECENT
        } else {
            RECENT_UNWATCHED
        };
        let lists = self.read_lists(|state| {
            state.due != Due::No || state.retry_at.is_some() || state.older_than(recent)
        });
        let old = self
            .last_account_sync
            .is_none_or(|last| last.elapsed() >= RECENT);
        let rest = old.then(|| self.start_account_sync()).flatten();
        Task::batch([lists, rest.unwrap_or_else(Task::none)])
    }

    /// Reads what the open page shows after a change of the library, or again
    /// after a failure.
    pub(crate) fn read_changed_lists(&mut self) -> Task<Message> {
        self.read_lists(|state| {
            state.due == Due::Now || state.retry_at.is_some_and(|at| Instant::now() >= at)
        })
    }

    /// Reads what the open page shows once a minute, and after a change.
    pub(crate) fn poll_lists(&mut self) -> Task<Message> {
        self.read_lists(|state| state.due == Due::Now || state.older_than(READ_INTERVAL))
    }

    fn list_is_known(&self, list: List) -> bool {
        match list {
            List::Songs => self.account_songs_read,
            List::Albums => self.library.account_albums.is_some(),
            List::Favourites => self.account_favourites.is_some(),
        }
    }

    /// Asks for the lists of the open page that are `wanted`, all at once.
    fn read_lists(&mut self, wanted: impl Fn(&State) -> bool) -> Task<Message> {
        if self.services.apple.read().is_none() || self.library_link.blocked() {
            return Task::none();
        }
        let mut lists: Vec<List> = lists_of(SyncScope::of(&self.screen)).collect();
        lists.retain(|list| {
            let state = self.library_lists.state(*list);
            let start = !state.running && wanted(state);
            if start {
                state.running = true;
                state.asked = Some(Instant::now());
                state.due = Due::No;
            }
            start
        });
        // Without the playlist of the favourites their ratings are needed, song
        // by song: the library is not read twice for that.
        let (mut give, mut take) = (None, None);
        if lists.contains(&List::Songs) && lists.contains(&List::Favourites) {
            let (sender, receiver) = oneshot::channel();
            (give, take) = (Some(sender), Some(receiver));
        }
        let account = self.library_lists.account;
        let mut tasks = Vec::new();
        if lists.contains(&List::Favourites) && self.account_favourites.is_none() {
            tasks.push(self.library_cache.restore_favourites());
        }
        for list in lists {
            let catalog = self.services.catalog.clone_refs();
            let give = (list == List::Songs).then(|| give.take()).flatten();
            let take = (list == List::Favourites).then(|| take.take()).flatten();
            tasks.push(Task::perform(
                read_list(catalog, list, give, take),
                move |result| {
                    Message::LibraryListRead(Box::new(ListRead {
                        account,
                        list,
                        result,
                    }))
                },
            ));
        }
        Task::batch(tasks)
    }

    pub(crate) fn library_list_read(&mut self, read: ListRead) -> Task<Message> {
        self.account_sync_changed = false;
        if read.account != self.library_lists.account {
            return Task::none();
        }
        let list = read.list;
        let known = self.list_is_known(list);
        let state = self.library_lists.state(list);
        state.running = false;
        let failing = state.retry_at.is_some();
        match read.result {
            Ok(items) => {
                state.fresh = true;
                state.retry_at = None;
                let artworks = self.show_list(items);
                self.account_sync_changed = failing || !known || artworks.is_some();
                self.prefetch_artworks(artworks.unwrap_or_default())
            }
            Err(error) => {
                tracing::warn!(%error, ?list, "account list not read; keeping the previous one");
                state.retry_at = Some(Instant::now() + RETRY_DELAY);
                self.account_sync_changed = !failing;
                Task::none()
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn receive(&mut self, list: List, result: Result<Items, String>) {
        drop(self.library_list_read(ListRead {
            account: self.library_lists.account,
            list,
            result,
        }));
    }

    /// Puts a list in place of the one there is. Gives its covers, or `None`
    /// when nothing changed.
    fn show_list(&mut self, items: Items) -> Option<Vec<Artwork>> {
        let covers = |tracks: &[Track]| tracks.iter().filter_map(|t| t.artwork.clone()).collect();
        match items {
            Items::Songs(mut tracks) => {
                tracing::info!(songs = tracks.len(), "cloud library read");
                self.freshen(&mut tracks);
                // An empty library is an answer too.
                self.account_songs_read = true;
                let changed = self.library.account_tracks != tracks;
                self.library_cache.remember_songs(&tracks, changed);
                if !changed {
                    return None;
                }
                self.library.account_tracks = tracks;
                self.rebuild_library_tracks();
                Some(covers(&self.library.account_tracks))
            }
            Items::Albums(albums) => {
                tracing::info!(albums = albums.len(), "cloud albums read");
                let changed = self.library.account_albums.as_ref() != Some(&albums);
                self.library_cache.remember_albums(&albums, changed);
                if !changed {
                    return None;
                }
                self.library.account_albums = Some(albums);
                self.rebuild_library_albums();
                // The pages ask for the covers of the albums they draw.
                Some(Vec::new())
            }
            Items::Favourites(AppleFavourites {
                mut tracks,
                complete,
            }) => {
                tracing::info!(songs = tracks.len(), complete, "Apple favourites read");
                self.freshen(&mut tracks);
                self.account_favourites_complete = complete;
                // A partial answer adds songs but takes none away.
                if !complete {
                    for known in self.account_favourites.iter().flatten() {
                        if !tracks.iter().any(|track| track.id == known.id) {
                            tracks.push(known.clone());
                        }
                    }
                }
                let changed = self.account_favourites.as_ref() != Some(&tracks);
                if complete {
                    self.library_cache.remember_favourites(&tracks, changed);
                }
                if !changed {
                    return None;
                }
                self.account_favourites = Some(tracks);
                self.rebuild_favourites();
                Some(covers(&self.favourites))
            }
        }
    }

    /// Saves a list for the next launch after a change made here.
    pub(crate) fn remember_list(&mut self, list: List) {
        if !self.list_is_known(list) {
            return;
        }
        let cache = &mut self.library_cache;
        let library = &self.library;
        match list {
            List::Songs => cache.remember_songs(&library.account_tracks, true),
            List::Albums => {
                cache.remember_albums(library.account_albums.as_deref().unwrap_or_default(), true)
            }
            List::Favourites => cache
                .remember_favourites(self.account_favourites.as_deref().unwrap_or_default(), true),
        }
    }
}

async fn read_list(
    catalog: am_catalog::Catalog,
    list: List,
    give: Option<oneshot::Sender<Vec<Track>>>,
    take: Option<oneshot::Receiver<Vec<Track>>>,
) -> Result<Items, String> {
    let read = match list {
        List::Songs => catalog.apple_library_songs().await.map(|tracks| {
            // Nobody listens any more when the playlist was there.
            if let Some(give) = give.filter(|give| !give.is_closed()) {
                let _ = give.send(tracks.clone());
            }
            Items::Songs(tracks)
        }),
        List::Albums => catalog.apple_library_albums().await.map(Items::Albums),
        List::Favourites => {
            let library = async { take?.await.ok() };
            let read = catalog.apple_favourites_beside(library).await;
            read.map(Items::Favourites)
        }
    };
    read.map_err(|error| error.to_string())
}
