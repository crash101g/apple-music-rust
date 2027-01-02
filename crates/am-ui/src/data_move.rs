//! Asked when the program has been moved to another disk: copy the data folder
//! (session, database, downloads) beside it, or go on with the old one. The old
//! folder is never removed.

use std::path::{Path, PathBuf};

use am_config::location::{disk_of, Location};
use am_config::Paths;
use am_db::Db;

use crate::lang::fill;
use crate::{App, Message, Task};

/// Not copied as files: the database is copied by itself, and the logs belong to
/// the folder they were written in.
// Named queues belong to the OS user and device where they were saved.
const LEFT: [&str; 5] = [
    "saved-queues",
    "library.sqlite",
    "library.sqlite-wal",
    "library.sqlite-shm",
    "logs",
];

/// The question, while it is on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ask {
    /// Disk the program is on now.
    pub disk: String,
    /// The folder that would be made.
    pub folder: PathBuf,
    pub copying: bool,
}

#[derive(Debug, Clone)]
pub enum DataMoveMessage {
    Copy,
    Keep,
    /// Ask again at the next start.
    Dismiss,
    Copied(Result<(), String>),
}

/// The question to ask at this start, if any.
pub(crate) fn question(paths: &Paths) -> Option<Ask> {
    let program = std::env::current_exe().ok()?;
    let usual = Paths::usual_data_dir()?;
    let disk = disk_of(&program)?;
    let file = paths.location_file();
    let mut location = Location::load(&file);
    let before = location.clone();
    if location.moved(&disk, &paths.data_dir, &usual) {
        let folder = Location::free_folder(program.parent()?);
        return Some(Ask {
            disk,
            folder,
            copying: false,
        });
    }
    if location != before {
        if let Err(error) = location.save(&file) {
            tracing::warn!(%error, "the disk of the app can't be remembered");
        }
    }
    None
}

fn copy_files(from: &Path, to: &Path, left: &[&str]) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if left.iter().any(|skip| name == *skip) {
            continue;
        }
        let (from, to) = (entry.path(), to.join(&name));
        if entry.file_type()?.is_dir() {
            copy_files(&from, &to, &[])?;
        } else {
            std::fs::copy(from, to)?;
        }
    }
    Ok(())
}

/// Makes `new`, which must not exist, a copy of the data folder `old`.
async fn copy(db: Db, old: PathBuf, new: PathBuf) -> Result<(), String> {
    // Made here, so that only a folder of this copy is ever removed below.
    std::fs::create_dir(&new).map_err(|e| e.to_string())?;
    let (from, to) = (old.clone(), new.clone());
    let files = tokio::task::spawn_blocking(move || copy_files(&from, &to, &LEFT))
        .await
        .map_err(|e| e.to_string())
        .and_then(|copied| copied.map_err(|e| e.to_string()));
    let result = match files {
        Ok(()) => db
            .copy_to(&new.join("library.sqlite"), &old, &new)
            .await
            .map_err(|e| e.to_string()),
        Err(error) => Err(error),
    };
    // Half a copy would only fill the disk.
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&new);
    }
    result
}

impl App {
    fn remember_location(&mut self, location: &Location) -> bool {
        let saved = location.save(&self.services.paths.location_file());
        if let Err(error) = &saved {
            self.error = Some(fill("The data was not moved: {0}", &[error]));
        }
        saved.is_ok()
    }

    pub(crate) fn update_data_move(&mut self, message: DataMoveMessage) -> Task<Message> {
        let Some(ask) = self.data_move.clone() else {
            return Task::none();
        };
        match message {
            DataMoveMessage::Copy if !ask.copying => {
                if let Some(ask) = &mut self.data_move {
                    ask.copying = true;
                }
                let db = self.services.catalog.db().clone();
                let old = self.services.paths.data_dir.clone();
                return Task::perform(copy(db, old, ask.folder), |result| {
                    Message::DataMove(DataMoveMessage::Copied(result))
                });
            }
            DataMoveMessage::Keep if !ask.copying => {
                let mut location = Location::load(&self.services.paths.location_file());
                location.disk = Some(ask.disk);
                self.remember_location(&location);
                self.data_move = None;
            }
            DataMoveMessage::Dismiss if !ask.copying => self.data_move = None,
            DataMoveMessage::Copied(Ok(())) => {
                self.data_move = None;
                let location = Location::beside_program(ask.disk, ask.folder);
                if self.remember_location(&location) {
                    // The app starts again on the new folder.
                    if let Ok(program) = std::env::current_exe() {
                        self.restart_into(program);
                    }
                }
            }
            DataMoveMessage::Copied(Err(error)) => {
                tracing::warn!(%error, "the data folder was not copied");
                self.data_move = None;
                self.error = Some(fill("The data was not moved: {0}", &[&error]));
            }
            _ => {}
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_data_is_copied_and_the_old_folder_stays() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));
        std::fs::create_dir_all(old.join("downloads")).unwrap();
        std::fs::create_dir_all(old.join("logs")).unwrap();
        std::fs::write(old.join("session.json"), "me").unwrap();
        std::fs::write(old.join("downloads").join("1.m4a"), "song").unwrap();
        let db = Db::open(&old.join("library.sqlite")).await.unwrap();

        copy(db.clone(), old.clone(), new.clone()).await.unwrap();
        for file in ["session.json", "downloads/1.m4a", "library.sqlite"] {
            assert!(new.join(file).is_file(), "{file}");
            assert!(old.join(file).is_file(), "{file}");
        }
        assert!(!new.join("logs").exists());

        // A folder that is already there is neither written over nor removed.
        std::fs::write(new.join("session.json"), "other").unwrap();
        assert!(copy(db, old, new.clone()).await.is_err());
        assert_eq!(
            std::fs::read_to_string(new.join("session.json")).unwrap(),
            "other"
        );
    }
}
