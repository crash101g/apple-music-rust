//! The long lists of the account: songs, albums and favourites.
//!
//! Each one is read on its own, beside the playlists, folders and pins, so a
//! page waits for its list and nothing else. All of them are read once at the
//! start, whatever the page: hearts and albums are shown everywhere. Behind
//! other pages they are read again after a change and at the chosen interval.
//! The ones of the last launch are shown in the meantime (see
//! [`crate::library_cache`]).

use std::time::{Duration, Instant};

use am_catalog::{AppleFavourites, LibraryAlbum};
use am_core::Track;
use tokio::sync::oneshot;

use crate::{App, Message, Screen, SyncScope, Task};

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
    /// When Apple last gave it.
    read_at: Option<Instant>,
    /// When to ask again, after a failure.
    retry_at: Option<Instant>,
}

impl State {
    fn older_than(&self, age: Duration) -> bool {
        self.asked.is_none_or(|asked| asked.elapsed() >= age)
    }

    /// Whether to read a list that the open page does not show: once, then when
    /// it changed or failed and every `interval`, but never more often than an
    /// open page would.
    fn wanted_behind(&self, interval: Option<Duration>) -> bool {
        self.asked.is_none()
            || self.older_than(READ_INTERVAL)
                && (self.due != Due::No
                    || self.retry_at.is_some()
                    || interval.is_some_and(|interval| self.older_than(interval)))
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

    /// Everything is read at once, whatever the page.
    fn ask_again(&mut self) {
        for state in &mut self.states {
            state.due = Due::Now;
            state.asked = None;
        }
    }

    /// A heart was changed here and is shown already. Apple may answer with the
    /// state from before for a while, so the list is not read right away.
    pub(crate) fn favourite_changed(&mut self) {
        let state = self.state(List::Favourites);
        if state.asked.is_some() {
            state.asked = Some(Instant::now());
            state.due = Due::WhenOpened;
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

    /// When the oldest of the lists was read, once all of them were.
    fn synced_at(&self) -> Option<Instant> {
        let times = self.states.iter().map(|state| state.read_at);
        times.collect::<Option<Vec<_>>>()?.into_iter().min()
    }

    fn reading(&self) -> bool {
        self.states.iter().any(|state| state.running)
    }

    #[cfg(test)]
    fn asked_and_done(&self) -> bool {
        self.states.iter().any(|state| state.fresh) && !self.reading()
    }
}

/// The live answer keeps its order and metadata in either arrival order.
/// A partial answer can add a heart, but cannot take one away.
pub(crate) fn add_missing_favourites(tracks: &mut Vec<Track>, known: &[Track]) {
    let mut seen: std::collections::HashSet<_> = tracks.iter().map(|t| t.id.as_str()).collect();
    let missing: Vec<_> = known
        .iter()
        .filter(|t| seen.insert(t.id.as_str()))
        .collect();
    tracks.extend(missing.into_iter().cloned());
}

fn lists_of(scope: SyncScope) -> impl Iterator<Item = List> {
    LISTS.into_iter().filter(move |list| match list {
        List::Songs => scope.songs,
        List::Albums => scope.albums,
        List::Favourites => scope.favourites,
    })
}

/// What the settings say about the library of the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncStatus {
    Waiting,
    Updating,
    Failing,
    Updated(Duration),
}

impl App {
    pub(crate) fn sync_status(&self) -> SyncStatus {
        let lists = &self.library_lists;
        // Between two of them none is running.
        let left = lists.states.iter().filter(|state| state.asked.is_none());
        if lists.reading() || matches!(left.count(), 1 | 2) {
            SyncStatus::Updating
        } else if lists.states.iter().any(|state| state.retry_at.is_some()) {
            SyncStatus::Failing
        } else {
            let synced = lists.synced_at();
            synced.map_or(SyncStatus::Waiting, |at| SyncStatus::Updated(at.elapsed()))
        }
    }

    /// The button of the settings: every list, and the playlists.
    pub(crate) fn sync_now(&mut self) -> Task<Message> {
        self.library_lists.ask_again();
        let lists = self.read_changed_lists();
        if !self.account_sync_running {
            self.pending_full_sync = true;
        }
        let rest = self.start_account_sync().unwrap_or_else(Task::none);
        Task::batch([lists, rest, Task::done(Message::LoadPlaylists)])
    }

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

    /// Asks for the lists of the open page that are `wanted`, all at once. The
    /// others are read behind it, see [`State::wanted_behind`].
    fn read_lists(&mut self, wanted: impl Fn(&State) -> bool) -> Task<Message> {
        if self.services.apple.read().is_none() || self.library_link.blocked() {
            return Task::none();
        }
        let shown: Vec<List> = lists_of(SyncScope::of(&self.screen)).collect();
        let minutes = self.services.config.lock().library.sync_minutes;
        let interval = (minutes > 0).then(|| Duration::from_secs(u64::from(minutes) * 60));
        let mut lists = LISTS.to_vec();
        // Those of the page go first.
        lists.sort_by_key(|list| !shown.contains(list));
        lists.retain(|list| {
            // The requests share a few places: what no page shows waits until
            // the rest is there. The hearts do not, they are on every page.
            let busy = self.library_lists.reading() && *list != List::Favourites;
            let state = self.library_lists.state(*list);
            let start = !state.running
                && if shown.contains(list) {
                    wanted(state)
                } else {
                    !busy && state.wanted_behind(interval)
                };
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
        // The settings say when it is done, also when nothing changed.
        let told = matches!(self.screen, Screen::Settings);
        match read.result {
            Ok(items) => {
                state.fresh = true;
                state.read_at = Some(Instant::now());
                state.retry_at = None;
                let changed = self.show_list(items);
                self.account_sync_changed = failing || !known || changed || told;
                Task::none()
            }
            Err(error) => {
                tracing::warn!(%error, ?list, "account list not read; keeping the previous one");
                state.retry_at = Some(Instant::now() + RETRY_DELAY);
                self.account_sync_changed = !failing || told;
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

    /// Keep the complete metadata. Rows and cards request their own covers
    /// as they become visible. Report whether the window needs another frame.
    fn show_list(&mut self, items: Items) -> bool {
        match items {
            Items::Songs(mut tracks) => {
                tracing::info!(songs = tracks.len(), "cloud library read");
                self.freshen(&mut tracks);
                // An empty library is an answer too.
                self.account_songs_read = true;
                let changed = self.library.account_tracks != tracks;
                self.library_cache.remember_songs(&tracks, changed);
                if !changed {
                    return false;
                }
                self.library.account_tracks = tracks;
                self.rebuild_library_tracks();
                // Favourites can arrive before the library rows they mark.
                if !self.favourites.is_empty() {
                    self.rebuild_favourites();
                }
                true
            }
            Items::Albums(albums) => {
                tracing::info!(albums = albums.len(), "cloud albums read");
                let changed = self.library.account_albums.as_ref() != Some(&albums);
                self.library_cache.remember_albums(&albums, changed);
                if !changed {
                    return false;
                }
                self.library.account_albums = Some(albums);
                self.rebuild_library_albums();
                true
            }
            Items::Favourites(AppleFavourites {
                mut tracks,
                complete,
            }) => {
                tracing::info!(songs = tracks.len(), complete, "Apple favourites read");
                self.freshen(&mut tracks);
                self.account_favourites_complete = complete;
                // A partial answer adds songs but takes none away.
                if let Some(known) = self.account_favourites.as_ref().filter(|_| !complete) {
                    add_missing_favourites(&mut tracks, known);
                }
                let changed = self.account_favourites.as_ref() != Some(&tracks);
                if complete {
                    self.library_cache.remember_favourites(&tracks, changed);
                }
                if !changed {
                    return false;
                }
                self.account_favourites = Some(tracks);
                self.rebuild_favourites();
                true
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
