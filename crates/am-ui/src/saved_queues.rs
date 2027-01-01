//! A listener can put the same recording in a saved queue several times.
//! Only an explicit Add or Load affects Playing Next. Merely opening a saved
//! queue never plays, changes the current song, or contacts a music service.

mod song;
mod store;
#[cfg(test)]
mod tests;

use crate::{queue::Entries, App, Message, Services, Task};
use am_core::{Id, Track};
use rust_glass::prelude::Icon;
use song::{Song, MAX_SONGS};
use std::sync::Arc;
use store::{Book, Saved, Store, WriteBook};
use tokio::sync::oneshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Data,
    Changed,
    Private,
    Full,
    Unsupported,
    Name,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Goal {
    Open,
    Name,
    Saved,
    Deleted,
}

#[derive(Clone)]
pub(crate) enum Action {
    Open(Goal),
    Close,
    Back,
    Save(String),
    Inspect(usize),
    Remove,
    Confirm,
    Add,
    Loaded(Goal, Result<Arc<Book>, Failure>),
    Ready(usize, Result<Arc<Vec<Track>>, Failure>),
    Checked(Result<Arc<Vec<Track>>, Failure>),
}

#[derive(Clone)]
pub struct Change {
    login: u64,
    revision: u64,
    action: Action,
}

impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SavedQueue")
    }
}

pub(crate) enum Page {
    Loading,
    Writing,
    Name(usize),
    List,
    Preview(usize, Arc<Vec<Track>>),
    Remove(usize),
    Failed(Failure),
}

// Capture the occurrence order only on demand. Never hash or scan the queue
// in the draw loop, and never apply a selection made for a different queue.
struct Before {
    playing: Option<Id>,
    position: usize,
    order: Entries,
    len: usize,
    shuffle: bool,
}

impl Before {
    fn capture(app: &App) -> Self {
        Self {
            playing: app.now.as_ref().map(|s| s.id.clone()),
            position: app.queue_index,
            order: app.queue_entries.clone(),
            len: app.queue.len(),
            shuffle: app.shuffle,
        }
    }

    fn matches(&self, app: &App) -> bool {
        self.playing.as_ref() == app.now.as_ref().map(|s| &s.id)
            && self.position == app.queue_index
            && self.len == app.queue.len()
            && self.shuffle == app.shuffle
            && self.order == app.queue_entries
    }
}

#[derive(Default)]
pub(crate) struct Shelf {
    store: Option<Store>,
    revision: u64,
    sheet: Option<Box<Sheet>>,
}

pub(crate) struct Sheet {
    login: u64,
    pub(crate) page: Page,
    pub(crate) book: Option<Arc<Book>>,
    before: Option<Before>,
    presented: u64,
    pending: Option<(usize, oneshot::Sender<()>)>,
}

impl Sheet {
    pub(crate) fn checking(&self) -> Option<usize> {
        self.pending.as_ref().map(|(index, _)| *index)
    }
}

impl Shelf {
    pub(crate) fn new(services: &Services, login: Option<&am_applemusic::Session>) -> Self {
        let store = Store::for_login(
            &services.paths.data_dir,
            services.apple.read().is_some(),
            login,
        );
        Self {
            store,
            ..Default::default()
        }
    }

    pub(crate) fn close(&mut self) {
        self.sheet = None;
        self.revision = self.revision.wrapping_add(1);
    }

    fn fail(&mut self, reason: Failure) {
        if let Some(s) = self.sheet.as_mut() {
            s.page = Page::Failed(reason);
            s.pending = None;
        }
    }
}

impl App {
    pub(crate) fn saved_queues_available(&self) -> bool {
        // The remote window can contain only a slice of the other queue.
        self.saved_queues.store.is_some() && !self.is_remote_controlling()
    }

    pub(crate) fn saved_sheet(&self) -> Option<(&Sheet, u64)> {
        let shelf = &self.saved_queues;
        let page = shelf.sheet.as_deref()?;
        (self.saved_queues_available() && page.login == self.library_cache.login)
            .then_some((page, page.presented))
    }

    pub(crate) fn saved_action(&self, action: Action) -> Message {
        Message::SavedQueue(Change {
            login: self.library_cache.login,
            revision: self.saved_queues.revision,
            action,
        })
    }

    pub(crate) fn change_saved_queue(&mut self, change: Change) -> Task<Message> {
        if change.login != self.library_cache.login || change.revision != self.saved_queues.revision
        {
            return Task::none();
        }
        if !self.saved_queues_available() || matches!(change.action, Action::Close) {
            self.saved_queues.close();
            return Task::none();
        }
        let Some(store) = self.saved_queues.store.clone() else {
            return Task::none();
        };
        let revision = self.saved_queues.revision.wrapping_add(1);
        self.saved_queues.revision = revision;
        let login = change.login;
        let reply = move |action| {
            Message::SavedQueue(Change {
                login,
                revision,
                action,
            })
        };
        if let Action::Open(goal @ (Goal::Name | Goal::Open)) = change.action {
            self.saved_queues.sheet = Some(Box::new(Sheet {
                login,
                page: Page::Loading,
                book: None,
                before: (goal == Goal::Name).then(|| Before::capture(self)),
                presented: revision,
                pending: None,
            }));
            return Task::perform(store.open(None), move |r| {
                reply(Action::Loaded(goal, r.map(Arc::new)))
            });
        }
        let Some(sheet) = self.saved_queues.sheet.as_deref() else {
            return Task::none();
        };
        let matches = || sheet.before.as_ref().is_some_and(|b| b.matches(self));
        let mut write = None;
        let next = match change.action {
            Action::Loaded(Goal::Saved, Ok(_)) => {
                self.saved_queues.close();
                self.notify(Icon::Check, crate::lang::tr("Queue Saved"));
                return Task::none();
            }
            Action::Loaded(goal, Ok(book)) => {
                let page = if goal == Goal::Name {
                    let count = self.queue_songs().take(MAX_SONGS + 1).count();
                    if !matches() || count == 0 {
                        Page::Failed(Failure::Changed)
                    } else if count > MAX_SONGS {
                        Page::Failed(Failure::Full)
                    } else {
                        Page::Name(count)
                    }
                } else {
                    Page::List
                };
                if let Some(s) = self.saved_queues.sheet.as_mut() {
                    s.book = Some(book);
                }
                page
            }
            Action::Ready(_, Err(e)) | Action::Loaded(_, Err(e)) | Action::Checked(Err(e)) => {
                Page::Failed(e)
            }
            Action::Back if sheet.book.is_some() => Page::List,
            Action::Save(name) if matches!(sheet.page, Page::Name(_)) => {
                let Some(book) = sheet.book.as_deref() else {
                    return Task::none();
                };
                if !matches() {
                    Page::Failed(Failure::Changed)
                } else if !book.can_name(&name) {
                    Page::Failed(Failure::Name)
                } else {
                    let songs: Result<Vec<_>, _> = self
                        .queue_songs()
                        .map(|s| Song::capture(s, store.offline))
                        .collect();
                    match songs {
                        Ok(songs) => {
                            write = Some((
                                Goal::Saved,
                                book.stamp,
                                WriteBook::Save(Saved {
                                    name: name.trim().into(),
                                    songs,
                                }),
                            ));
                            Page::Loading
                        }
                        Err(e) => Page::Failed(e),
                    }
                }
            }
            Action::Remove => {
                if let Page::Preview(index, _) = sheet.page {
                    Page::Remove(index)
                } else {
                    return Task::none();
                }
            }
            Action::Confirm => {
                let (Page::Remove(index), Some(book)) = (&sheet.page, sheet.book.as_deref()) else {
                    return Task::none();
                };
                write = Some((Goal::Deleted, book.stamp, WriteBook::Delete(*index)));
                Page::Loading
            }
            Action::Inspect(_) | Action::Add => {
                let Some(book) = sheet.book.clone() else {
                    return Task::none();
                };
                let (index, prior) = match (&sheet.page, change.action) {
                    (Page::List, Action::Inspect(i)) => (i, None),
                    (Page::Preview(i, tracks), Action::Add) if !tracks.is_empty() && matches() => {
                        (*i, Some(tracks.clone()))
                    }
                    _ => {
                        self.saved_queues.fail(Failure::Changed);
                        return Task::none();
                    }
                };
                if index >= book.lists.len() {
                    self.saved_queues.fail(Failure::Changed);
                    return Task::none();
                }
                let before = Before::capture(self);
                let catalog = self.services.catalog.clone_refs();
                let (cancel, closed) = oneshot::channel::<()>();
                if let Some(s) = self.saved_queues.sheet.as_mut() {
                    // Keep the current panel in place while resolving entries.
                    // Closing it or going back drops the sender and stops work.
                    s.before = Some(before);
                    s.pending = Some((index, cancel));
                }
                return Task::perform(
                    async move {
                        let check = async {
                            let songs = book.lists[index].resolve(&catalog).await?;
                            if !store.current(book.stamp).await {
                                return Err(Failure::Changed);
                            }
                            if let Some(old) = &prior {
                                if old.iter().map(|s| &s.id).ne(songs.iter().map(|s| &s.id)) {
                                    return Err(Failure::Changed);
                                }
                            }
                            Ok(Arc::new(songs))
                        };
                        let result = tokio::select! { r=check=>r, _=closed=>Err(Failure::Changed) };
                        if prior.is_some() {
                            Action::Checked(result)
                        } else {
                            Action::Ready(index, result)
                        }
                    },
                    reply,
                );
            }
            Action::Ready(index, Ok(tracks)) if matches() => Page::Preview(index, tracks),
            Action::Checked(Ok(tracks)) if matches() && !tracks.is_empty() => {
                self.saved_queues.close();
                let tracks = Arc::unwrap_or_clone(tracks);
                self.add_saved_queue(tracks);
                return Task::none();
            }
            _ => Page::Failed(Failure::Changed),
        };
        if let Some(sheet) = self.saved_queues.sheet.as_mut() {
            sheet.page = if write.is_some() { Page::Writing } else { next };
            sheet.presented = revision;
            sheet.pending = None;
        }
        if let Some((goal, stamp, change)) = write {
            return Task::perform(store.open(Some((stamp, change))), move |r| {
                reply(Action::Loaded(goal, r.map(Arc::new)))
            });
        }
        Task::none()
    }
}
