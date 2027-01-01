//! Local, opt-in storage for named queues. Opening the sheet is the first read.
//! Never place a record, song or account name in diagnostics or a file name.

use super::{Failure, Song, MAX_SONGS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const LIMIT: usize = 32;
const TOTAL: usize = 32_768;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Store {
    path: PathBuf,
    owner: String,
    pub(super) offline: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Saved {
    pub(crate) name: String,
    pub(super) songs: Vec<Song>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Book {
    version: u8,
    owner: String,
    pub(crate) lists: Vec<Saved>,
    #[serde(skip)]
    pub(super) stamp: Option<[u8; 32]>,
}

pub(super) enum WriteBook {
    Save(Saved),
    Delete(usize),
}

impl Book {
    pub(crate) fn can_name(&self, name: &str) -> bool {
        let clean = name.trim();
        if clean.is_empty() || clean.chars().count() > 64 || clean.chars().any(char::is_control) {
            return false;
        }
        let key = clean.to_lowercase();
        !self.lists.iter().any(|q| q.name.to_lowercase() == key)
    }

    fn validate(&self, store: &Store) -> Result<(), Failure> {
        if self.version != 1 || self.owner != store.owner || self.lists.len() > LIMIT {
            return Err(Failure::Data);
        }
        let mut names = std::collections::HashSet::new();
        let mut total = 0;
        for list in &self.lists {
            total += list.songs.len();
            if list.name.trim().is_empty()
                || list.name.trim() != list.name
                || list.name.chars().count() > 64
                || list.name.chars().any(char::is_control)
                || !names.insert(list.name.to_lowercase())
                || list.songs.is_empty()
                || list.songs.len() > MAX_SONGS
                || total > TOTAL
                || list.songs.iter().any(|song| !song.valid(store.offline))
            {
                return Err(Failure::Data);
            }
        }
        Ok(())
    }
}

impl Store {
    pub(super) fn for_login(
        root: &Path,
        online: bool,
        login: Option<&am_applemusic::Session>,
    ) -> Option<Self> {
        let mut hash = Sha256::new();
        hash.update(b"saved-queues-v1\0");
        if online {
            let login = login.filter(|s| !s.user_token.is_empty())?;
            // A web login may still have a previous native Store account.
            // Without one unambiguous native account, isolate this login.
            let mut ids = [&login.store, &login.store_windows]
                .into_iter()
                .flatten()
                .map(|s| s.dsid.as_str())
                .filter(|id| !id.is_empty());
            if let Some(id) = ids
                .next()
                .filter(|id| !login.web_only && ids.all(|x| x == *id))
            {
                hash.update(b"store\0");
                hash.update(id);
            } else {
                hash.update(b"login\0");
                hash.update(&login.user_token);
            }
        } else {
            hash.update(b"offline");
        }
        let owner = format!("{:x}", hash.finalize());
        let path = root.join("saved-queues").join(format!("{owner}.bin"));
        Some(Self {
            path,
            owner,
            offline: !online,
        })
    }

    fn bytes(&self) -> Result<Option<Vec<u8>>, Failure> {
        let file = match File::open(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        let mut bytes = Vec::new();
        file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.is_empty() || bytes.len() > MAX_BYTES || !am_platform::secret::is_protected(&bytes)
        {
            return Err(Failure::Data);
        }
        Ok(Some(bytes))
    }

    fn decode(&self, bytes: Option<Vec<u8>>) -> Result<Book, Failure> {
        let Some(bytes) = bytes else {
            return Ok(Book {
                version: 1,
                owner: self.owner.clone(),
                lists: Vec::new(),
                stamp: None,
            });
        };
        let stamp = Some(Sha256::digest(&bytes).into());
        let decoded = am_platform::secret::unprotect(bytes).map_err(|_| Failure::Data)?;
        let mut book: Book = serde_json::from_slice(&decoded).map_err(|_| Failure::Data)?;
        book.validate(self)?;
        book.stamp = stamp;
        Ok(book)
    }

    fn load(&self) -> Result<Book, Failure> {
        self.decode(self.bytes()?)
    }

    fn edit(&self, expected: Option<[u8; 32]>, change: WriteBook) -> Result<Book, Failure> {
        let dir = self.path.parent().ok_or(Failure::Data)?;
        fs::create_dir_all(dir)?;
        // Serialise writers even when a second player has this sheet open.
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.try_lock().map_err(|_| Failure::Changed)?;
        let mut book = self.load()?;
        if book.stamp != expected {
            return Err(Failure::Changed);
        }
        match change {
            WriteBook::Save(list) => {
                if !book.can_name(&list.name) {
                    return Err(Failure::Name);
                }
                if book.lists.len() >= LIMIT
                    || list.songs.len() > MAX_SONGS
                    || book.lists.iter().map(|q| q.songs.len()).sum::<usize>() + list.songs.len()
                        > TOTAL
                {
                    return Err(Failure::Full);
                }
                book.lists.insert(0, list);
            }
            WriteBook::Delete(index) => {
                if index >= book.lists.len() {
                    return Err(Failure::Changed);
                }
                book.lists.remove(index);
            }
        }
        book.validate(self)?;
        let json = serde_json::to_vec(&book).map_err(|_| Failure::Data)?;
        if json.len() > MAX_BYTES {
            return Err(Failure::Full);
        }
        let bytes = am_platform::secret::protect(json).map_err(|_| Failure::Private)?;
        // Some platforms may fall back to the input when a keyring is unavailable.
        if !am_platform::secret::is_protected(&bytes) {
            return Err(Failure::Private);
        }
        if bytes.len() > MAX_BYTES {
            return Err(Failure::Full);
        }
        let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        temporary.persist(&self.path).map_err(|_| Failure::Data)?;
        book.stamp = Some(Sha256::digest(&bytes).into());
        Ok(book)
    }

    pub(super) async fn open(
        self,
        change: Option<(Option<[u8; 32]>, WriteBook)>,
    ) -> Result<Book, Failure> {
        tokio::task::spawn_blocking(move || match change {
            Some((stamp, change)) => self.edit(stamp, change),
            None => self.load(),
        })
        .await
        .map_err(|_| Failure::Data)?
    }

    pub(super) async fn current(self, expected: Option<[u8; 32]>) -> bool {
        tokio::task::spawn_blocking(move || {
            self.bytes()
                .is_ok_and(|value| value.map(|b| <[u8; 32]>::from(Sha256::digest(b))) == expected)
        })
        .await
        .unwrap_or(false)
    }
}

impl From<io::Error> for Failure {
    fn from(_: io::Error) -> Self {
        Self::Data
    }
}
