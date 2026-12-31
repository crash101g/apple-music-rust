//! Making playlist folders and moving playlists in them. They are changed on Apple's
//! servers, so every device of the account gets them.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use am_core::PlaylistFolder;
use rust_glass::icon::Icon;

use crate::lang::{fill, tr};
use crate::{App, Folders, Message, Task};

/// Apple's list may lag behind a change this long. After that it is right.
const LAG: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone)]
pub enum FolderMessage {
    Create {
        name: String,
        parent: Option<String>,
        /// A playlist to put in it.
        playlist: Option<String>,
    },
    Created {
        account: usize,
        name: String,
        parent: Option<String>,
        playlist: Option<String>,
        result: Result<String, String>,
    },
    /// Without a folder the playlist goes out of the one it is in.
    Move {
        playlist: String,
        folder: Option<String>,
    },
    Moved {
        account: usize,
        playlist: String,
        result: Result<(), String>,
    },
    Change {
        folder: String,
        change: Change,
    },
    Changed {
        account: usize,
        folder: String,
        change: Change,
        result: Result<(), String>,
    },
}

/// A change of a folder itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Name(String),
    /// Inside another folder, or at the top.
    Into(Option<String>),
    /// What is inside goes to the folder above.
    Delete,
}

impl Change {
    /// Makes the change in `folders`. False when there was nothing left to do.
    fn apply(&self, folders: &mut Folders, id: &str) -> bool {
        let Some(index) = folders.iter().position(|folder| folder.id == id) else {
            return false;
        };
        if let Self::Into(Some(parent)) = self {
            // Another device may have deleted that folder, or put it inside this one.
            if !folders.iter().any(|folder| folder.id == *parent) || within(folders, parent, id) {
                return false;
            }
        }
        match self {
            Self::Name(name) if folders[index].name != *name => folders[index].name = name.clone(),
            Self::Into(parent) if folders[index].parent != *parent => {
                folders[index].parent = parent.clone();
            }
            Self::Delete => {
                let gone = folders.remove(index);
                for folder in folders.iter_mut() {
                    if folder.parent.as_deref() == Some(id) {
                        folder.parent = gone.parent.clone();
                    }
                    if Some(&folder.id) == gone.parent.as_ref() {
                        folder.playlists.extend(gone.playlists.iter().cloned());
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

/// What was changed here and Apple may not list yet.
#[derive(Default)]
pub(crate) struct FolderEdits {
    made: Vec<(PlaylistFolder, Instant)>,
    /// Where each playlist was put, and where it was before.
    moved: HashMap<String, Move>,
    changed: Vec<(String, Change, Instant)>,
    creating: bool,
    /// The playlists and folders with a request on its way.
    moving: HashSet<String>,
}

struct Move {
    to: Option<String>,
    from: Option<String>,
    at: Instant,
}

/// The folder a playlist is in.
fn home<'a>(folders: &'a [PlaylistFolder], playlist: &str) -> Option<&'a str> {
    let folder = folders
        .iter()
        .find(|folder| folder.playlists.iter().any(|id| id == playlist))?;
    Some(&folder.id)
}

fn put(folders: &mut [PlaylistFolder], playlist: &str, to: Option<&str>) {
    for folder in folders {
        folder.playlists.retain(|id| id != playlist);
        if Some(folder.id.as_str()) == to {
            folder.playlists.push(playlist.to_string());
        }
    }
}

/// Whether `parent` has a folder called `name`. Two would be shown as one.
pub(crate) fn taken(folders: &[PlaylistFolder], name: &str, parent: Option<&str>) -> bool {
    folders
        .iter()
        .any(|folder| folder.parent.as_deref() == parent && folder.name.trim() == name.trim())
}

/// Whether `folder` is `above` or somewhere inside it.
pub(crate) fn within(folders: &[PlaylistFolder], folder: &str, above: &str) -> bool {
    let mut at = Some(folder);
    // No more steps than folders, should Apple's tree go around in a circle.
    for _ in 0..=folders.len() {
        let Some(id) = at else { return false };
        if id == above {
            return true;
        }
        let here = folders.iter().find(|folder| folder.id == id);
        at = here.and_then(|folder| folder.parent.as_deref());
    }
    false
}

impl FolderEdits {
    /// Adds to Apple's list what it does not have yet.
    fn complete(&mut self, mut folders: Folders, now: Instant) -> Folders {
        self.made.retain(|(folder, at)| {
            let listed = folders.iter().any(|known| known.id == folder.id)
                || taken(&folders, &folder.name, folder.parent.as_deref());
            let parent = folder.parent.as_ref();
            let placed = parent.is_none_or(|up| folders.iter().any(|known| known.id == *up));
            let waiting = !listed && placed && now.duration_since(*at) < LAG;
            if waiting {
                folders.push(folder.clone());
            }
            waiting
        });
        self.changed.retain(|(id, change, at)| {
            now.duration_since(*at) < LAG && change.apply(&mut folders, id)
        });
        self.moved.retain(|playlist, change| {
            let to = change.to.as_deref();
            let exists = to.is_none_or(|to| folders.iter().any(|folder| folder.id == to));
            let waiting =
                exists && home(&folders, playlist) != to && now.duration_since(change.at) < LAG;
            if waiting {
                put(&mut folders, playlist, to);
            }
            waiting
        });
        folders
    }
}

impl App {
    /// Shows the list Apple gave. Never the one on screen: it has the changes already,
    /// and they would be taken for known to Apple.
    pub(crate) fn show_playlist_folders(&mut self, folders: Folders) {
        self.playlist_folders = self.folder_edits.complete(folders, Instant::now());
    }

    /// Whether a request about folders is on its way. One at a time: a playlist that
    /// is going in a folder must not meet the end of that folder.
    pub(crate) fn folders_busy(&self) -> bool {
        self.folder_edits.creating || !self.folder_edits.moving.is_empty()
    }

    fn wait_for_folders(&mut self) -> Task<Message> {
        self.error = Some(tr("Another change of your folders is not finished yet.").into());
        Task::none()
    }

    /// The playlists of a deleted folder are in the one above, also while Apple's list
    /// doesn't say so.
    fn folder_left(&mut self, id: &str, at: Instant) {
        self.folder_edits.made.retain(|(folder, _)| folder.id != id);
        let Some(gone) = self.playlist_folders.iter().find(|folder| folder.id == id) else {
            return;
        };
        for change in self.folder_edits.moved.values_mut() {
            if change.to.as_deref() == Some(id) {
                change.to = gone.parent.clone();
            }
        }
        for playlist in &gone.playlists {
            let change = Move {
                to: gone.parent.clone(),
                from: None,
                at,
            };
            self.folder_edits.moved.insert(playlist.clone(), change);
        }
    }

    pub(crate) fn folder_of(&self, playlist: &str) -> Option<&str> {
        home(&self.playlist_folders, playlist)
    }

    pub(crate) fn update_playlist_folders(&mut self, message: FolderMessage) -> Task<Message> {
        let account = self.account_mark();
        match message {
            FolderMessage::Create {
                name,
                parent,
                playlist,
            } => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return Task::none();
                }
                if self.folders_busy() {
                    return self.wait_for_folders();
                }
                if taken(&self.playlist_folders, &name, parent.as_deref()) {
                    self.error = Some(fill("There is already a folder “{0}” here.", &[&name]));
                    return Task::none();
                }
                self.folder_edits.creating = true;
                let catalog = self.services.catalog.clone_refs();
                let (sent, place) = (name.clone(), parent.clone());
                Task::perform(
                    async move {
                        catalog
                            .create_playlist_folder(&sent, place.as_deref())
                            .await
                            .map_err(|error| error.to_string())
                    },
                    move |result| {
                        Message::PlaylistFolder(FolderMessage::Created {
                            account,
                            name,
                            parent,
                            playlist,
                            result,
                        })
                    },
                )
            }
            FolderMessage::Created { account: other, .. }
            | FolderMessage::Moved { account: other, .. }
            | FolderMessage::Changed { account: other, .. }
                if other != account =>
            {
                Task::none()
            }
            FolderMessage::Created {
                name,
                parent,
                playlist,
                result,
                ..
            } => {
                self.folder_edits.creating = false;
                let id = match result {
                    Ok(id) => id,
                    Err(error) => {
                        self.error = Some(fill("Folder not created: {0}", &[&error]));
                        return Task::none();
                    }
                };
                self.notify(
                    Icon::Check,
                    fill("Folder “{0}” created on all your devices", &[&name]),
                );
                let folder = PlaylistFolder {
                    id: id.clone(),
                    name,
                    parent,
                    playlists: Vec::new(),
                };
                if !self.playlist_folders.iter().any(|known| known.id == id) {
                    self.playlist_folders.push(folder.clone());
                }
                self.folder_edits.made.push((folder, Instant::now()));
                match playlist {
                    Some(playlist) => self.update_playlist_folders(FolderMessage::Move {
                        playlist,
                        folder: Some(id),
                    }),
                    None => Task::none(),
                }
            }
            FolderMessage::Move { playlist, folder } => {
                let from = self.folder_of(&playlist).map(str::to_string);
                if from == folder {
                    return Task::none();
                }
                // The folder may be on its way out.
                let moving = &self.folder_edits.moving;
                if [&from, &folder]
                    .into_iter()
                    .flatten()
                    .any(|id| moving.contains(id))
                    || !self.folder_edits.moving.insert(playlist.clone())
                {
                    return self.wait_for_folders();
                }
                put(&mut self.playlist_folders, &playlist, folder.as_deref());
                let change = Move {
                    to: folder.clone(),
                    from,
                    at: Instant::now(),
                };
                self.folder_edits.moved.insert(playlist.clone(), change);
                let catalog = self.services.catalog.clone_refs();
                let id = playlist.clone();
                Task::perform(
                    async move {
                        catalog
                            .move_playlist_to_folder(&id, folder.as_deref())
                            .await
                            .map_err(|error| error.to_string())
                    },
                    move |result| {
                        Message::PlaylistFolder(FolderMessage::Moved {
                            account,
                            playlist,
                            result,
                        })
                    },
                )
            }
            FolderMessage::Change { folder, mut change } => {
                let folders = &self.playlist_folders;
                let Some(old) = folders.iter().find(|known| known.id == folder) else {
                    return Task::none();
                };
                let (name, parent) = match &mut change {
                    Change::Name(name) => {
                        *name = name.trim().to_string();
                        if name.is_empty() {
                            return Task::none();
                        }
                        (name.clone(), old.parent.clone())
                    }
                    Change::Into(into) => {
                        if into
                            .as_ref()
                            .is_some_and(|into| within(folders, into, &folder))
                        {
                            return Task::none();
                        }
                        (old.name.clone(), into.clone())
                    }
                    Change::Delete => (old.name.clone(), old.parent.clone()),
                };
                if change != Change::Delete {
                    if (&name, &parent) == (&old.name, &old.parent) {
                        return Task::none();
                    }
                    let others: Folders = folders
                        .iter()
                        .filter(|known| known.id != folder)
                        .cloned()
                        .collect();
                    if taken(&others, &name, parent.as_deref()) {
                        self.error = Some(fill("There is already a folder “{0}” here.", &[&name]));
                        return Task::none();
                    }
                }
                if self.folders_busy() {
                    return self.wait_for_folders();
                }
                // All that is known to be inside, also what Apple doesn't list yet.
                let above = old.parent.clone();
                let subfolders = folders
                    .iter()
                    .filter(|known| known.parent.as_deref() == Some(&folder))
                    .map(|known| known.id.clone());
                let inside: Vec<String> = old.playlists.iter().cloned().chain(subfolders).collect();
                self.folder_edits.moving.insert(folder.clone());
                self.notify(Icon::Folder, tr("Changing the folder…"));
                let catalog = self.services.catalog.clone_refs();
                let data_dir = self.services.paths.data_dir.clone();
                let (id, sent) = (folder.clone(), change.clone());
                Task::perform(
                    async move {
                        match &sent {
                            Change::Name(name) => catalog.rename_playlist_folder(&id, name).await,
                            Change::Into(into) => {
                                catalog.move_playlist_folder(&id, into.as_deref()).await
                            }
                            Change::Delete => {
                                catalog
                                    .delete_playlist_folder(
                                        &data_dir,
                                        &id,
                                        &inside,
                                        above.as_deref(),
                                    )
                                    .await
                            }
                        }
                        .map_err(|error| error.to_string())
                    },
                    move |result| {
                        Message::PlaylistFolder(FolderMessage::Changed {
                            account,
                            folder,
                            change,
                            result,
                        })
                    },
                )
            }
            FolderMessage::Changed {
                folder,
                change,
                result,
                ..
            } => {
                self.folder_edits.moving.remove(&folder);
                if let Err(error) = result {
                    self.error = Some(fill("Folder not changed: {0}", &[&error]));
                    // Some of it may have been done, such as taking playlists out.
                    return Task::done(Message::LoadPlaylists);
                }
                let now = Instant::now();
                if change == Change::Delete {
                    self.folder_left(&folder, now);
                }
                self.notify(
                    Icon::Check,
                    if change == Change::Delete {
                        tr("Folder deleted on all your devices")
                    } else {
                        tr("Folder changed on all your devices")
                    },
                );
                change.apply(&mut self.playlist_folders, &folder);
                self.folder_edits.changed.push((folder, change, now));
                Task::none()
            }
            FolderMessage::Moved {
                playlist, result, ..
            } => {
                self.folder_edits.moving.remove(&playlist);
                match result {
                    Ok(()) => self.notify(Icon::Check, tr("Playlist moved on all your devices")),
                    Err(error) => {
                        if let Some(change) = self.folder_edits.moved.remove(&playlist) {
                            put(
                                &mut self.playlist_folders,
                                &playlist,
                                change.from.as_deref(),
                            );
                        }
                        self.error = Some(fill("Playlist not moved: {0}", &[&error]));
                    }
                }
                Task::none()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(id: &str, name: &str, playlists: &[&str]) -> PlaylistFolder {
        PlaylistFolder {
            id: id.into(),
            name: name.into(),
            parent: None,
            playlists: playlists.iter().map(|id| id.to_string()).collect(),
        }
    }

    #[tokio::test]
    async fn a_new_folder_and_a_moved_playlist_stay_while_apple_lags() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        let old = vec![folder("p.a", "A", &["p.1", "p.2"])];
        app.show_playlist_folders(old.clone());
        let account = app.account_mark();
        let created = |account| FolderMessage::Created {
            account,
            name: "Trip".into(),
            parent: None,
            playlist: Some("p.1".into()),
            result: Ok("p.trip".into()),
        };
        // The answer for another account is dropped.
        drop(app.update_playlist_folders(created(account + 1)));
        assert_eq!(app.playlist_folders, old);
        drop(app.update_playlist_folders(created(account)));
        let wanted = [
            folder("p.a", "A", &["p.2"]),
            folder("p.trip", "Trip", &["p.1"]),
        ];
        assert_eq!(app.playlist_folders, wanted);
        // Apple still answers with the old list.
        app.show_playlist_folders(old.clone());
        assert_eq!(app.playlist_folders, wanted);
        // Then it has both, and a later change from another device is followed.
        app.show_playlist_folders(wanted.to_vec());
        app.show_playlist_folders(old.clone());
        assert_eq!(app.playlist_folders, old);
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_refused_move_goes_back_and_a_double_name_is_not_sent() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        let old = vec![folder("p.a", "A", &["p.1"]), folder("p.b", "B", &[])];
        app.show_playlist_folders(old.clone());
        drop(app.update_playlist_folders(FolderMessage::Move {
            playlist: "p.1".into(),
            folder: Some("p.b".into()),
        }));
        assert_eq!(app.folder_of("p.1"), Some("p.b"));
        let account = app.account_mark();
        drop(app.update_playlist_folders(FolderMessage::Moved {
            account,
            playlist: "p.1".into(),
            result: Err("no".into()),
        }));
        assert_eq!(app.playlist_folders, old);
        assert!(app.error.take().is_some());
        drop(app.update_playlist_folders(FolderMessage::Create {
            name: " A ".into(),
            parent: None,
            playlist: None,
        }));
        assert!(app.error.is_some() && !app.folder_edits.creating);
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_folder_is_renamed_moved_and_deleted_once_apple_did_it() {
        let services = crate::glass::preview_tests::services().await;
        let (mut app, _) = App::new(services.clone());
        let mut inner = folder("p.b", "B", &["p.2"]);
        inner.parent = Some("p.a".into());
        let old = vec![folder("p.a", "A", &["p.1"]), inner];
        app.show_playlist_folders(old.clone());
        let account = app.account_mark();
        let done = |id: &str, change: Change| FolderMessage::Changed {
            account,
            folder: id.into(),
            change,
            result: Ok(()),
        };
        // Not inside itself, and nothing changes before the answer.
        let ask = |id: &str, change: Change| FolderMessage::Change {
            folder: id.into(),
            change,
        };
        drop(app.update_playlist_folders(ask("p.a", Change::Into(Some("p.b".into())))));
        assert!(app.folder_edits.moving.is_empty());
        drop(app.update_playlist_folders(ask("p.a", Change::Name("New".into()))));
        assert!(app.folder_edits.moving.contains("p.a"));
        assert_eq!(app.playlist_folders, old);
        drop(app.update_playlist_folders(done("p.a", Change::Name("New".into()))));
        assert_eq!(app.playlist_folders[0].name, "New");
        drop(app.update_playlist_folders(done("p.b", Change::Into(None))));
        // Apple's list is late.
        app.show_playlist_folders(old.clone());
        assert_eq!(app.playlist_folders[0].name, "New");
        assert_eq!(app.playlist_folders[1].parent, None);
        // What was inside stays, one folder up.
        app.folder_edits.changed.clear();
        app.show_playlist_folders(old.clone());
        for _ in 0..2 {
            drop(app.update_playlist_folders(done("p.b", Change::Delete)));
            app.show_playlist_folders(old.clone());
            assert_eq!(app.playlist_folders, [folder("p.a", "A", &["p.1", "p.2"])]);
        }
        // Refused: the folder is still there.
        app.folder_edits = Default::default();
        app.show_playlist_folders(old.clone());
        // Not while a playlist is on its way there.
        app.folder_edits.moving.insert("p.9".into());
        drop(app.update_playlist_folders(ask("p.a", Change::Delete)));
        assert!(!app.folder_edits.moving.contains("p.a"));
        assert!(app.error.take().is_some());
        // A place that is gone, or inside the folder itself, is not a place.
        let mut list = old.clone();
        assert!(!Change::Into(Some("p.gone".into())).apply(&mut list, "p.a"));
        assert!(!Change::Into(Some("p.b".into())).apply(&mut list, "p.a"));
        assert_eq!(list, old);
        drop(app.update_playlist_folders(FolderMessage::Changed {
            account,
            folder: "p.a".into(),
            change: Change::Delete,
            result: Err("no".into()),
        }));
        assert_eq!(app.playlist_folders, old);
        assert!(app.error.is_some());
        services.engine.shutdown();
    }
}
