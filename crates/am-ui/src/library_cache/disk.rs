//! Account-scoped metadata in the disposable cache directory. Each playlist
//! stands alone, so startup never has to unpack every song in every list.

use super::{Folders, Pins};
use am_applemusic::Session;
use am_core::{Album, Artwork, Playlist, Track};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MIB: usize = 1024 * 1024;
const MAX_PACKED: usize = 16 * MIB;
const MAX_JSON: usize = 64 * MIB;
const LIST_BUDGET: u64 = 128 * MIB as u64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Record {
    Sidebar {
        playlists: Vec<Playlist>,
        folders: Folders,
        pins: Pins,
    },
    Home(Vec<am_applemusic::home::HomeSection>),
    Songs(Vec<Track>),
    Albums(Vec<(Album, Option<String>)>),
    Favourites(Vec<Track>),
    SongPins(Vec<String>),
    Playlist(Playlist, Vec<Track>),
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn playlist_key(id: &str) -> String {
    format!("list-{}", digest(id))
}

impl Record {
    fn key(&self) -> String {
        match self {
            Self::Sidebar { .. } => "sidebar".into(),
            Self::Home(_) => "home".into(),
            Self::Songs(_) => "songs".into(),
            Self::Albums(_) => "albums".into(),
            Self::Favourites(_) => "favourites".into(),
            Self::SongPins(_) => "pins".into(),
            Self::Playlist(list, _) => playlist_key(list.id.as_str()),
        }
    }

    // Keep the disk artwork identity, never the expiring signature of a
    // private cover. Sync replaces it with the current URL.
    fn clean(&mut self) {
        fn clean(art: &mut Option<Artwork>) {
            if let Some(art) = art {
                if art.url_template.contains('?') {
                    let key = crate::artwork_cache_key(&art.url_template);
                    if key != art.url_template {
                        // A URL parser percent-encodes braces. Restore only
                        // Apple's two size placeholders before later sizing.
                        let template = key.replace("%7Bw%7D", "{w}").replace("%7Bh%7D", "{h}");
                        art.url_template = format!("{}{template}", super::DISK_ART);
                    }
                }
            }
        }
        match self {
            Self::Sidebar { playlists, .. } => {
                for p in playlists {
                    clean(&mut p.artwork);
                }
            }
            Self::Home(sections) => {
                for section in sections.iter_mut() {
                    section
                        .items
                        .retain(|item| !matches!(item.kind, am_applemusic::home::ItemKind::Link));
                    for item in &mut section.items {
                        clean(&mut item.artwork);
                    }
                    for track in &mut section.tracks {
                        clean(&mut track.artwork);
                    }
                }
                sections.retain(|s| !s.items.is_empty() || !s.tracks.is_empty());
            }
            Self::Albums(albums) => {
                for (album, _) in albums {
                    clean(&mut album.artwork);
                }
            }
            Self::Playlist(p, tracks) => {
                clean(&mut p.artwork);
                for track in tracks {
                    clean(&mut track.artwork);
                }
            }
            Self::Songs(tracks) | Self::Favourites(tracks) => {
                for track in tracks {
                    clean(&mut track.artwork);
                }
            }
            Self::SongPins(_) => {}
        }
    }
}

// A new snapshot for the same playlist can supersede this one before
// the writer reaches it. Keep the visible rows shared until then.
enum Pending {
    Ready(Record),
    Playlist(Playlist, Arc<Vec<Track>>),
}

impl Pending {
    fn into_record(self) -> Record {
        match self {
            Self::Ready(record) => record,
            Self::Playlist(list, rows) => Record::Playlist(list, Arc::unwrap_or_clone(rows)),
        }
    }
}

#[derive(Default)]
struct Writes {
    running: bool,
    retired: bool,
    pending: HashMap<String, Pending>,
}

pub(super) struct Store {
    dir: PathBuf,
    writes: Mutex<Writes>,
    // Byte accounting is only locked on the background I/O threads.
    used: Mutex<Option<u64>>,
}

impl Store {
    #[cfg(test)]
    pub(super) async fn idle(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(6), async {
            while self.writes.lock().running {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("metadata writer");
    }

    pub(super) fn for_session(root: &Path, session: &Session) -> Option<Arc<Self>> {
        // An earlier native Store account can still be present during a
        // web sign-in. Partition by the active music login only. Its opaque
        // token never goes into the snapshot, file name or diagnostics.
        if session.user_token.is_empty() {
            return None;
        }
        let mut hash = Sha256::new();
        hash.update(b"am-library-v1\0");
        hash.update(&session.user_token);
        let name = format!("{:x}", hash.finalize());
        Some(Arc::new(Self {
            dir: root.join("library-v1").join(name),
            writes: Mutex::default(),
            used: Mutex::default(),
        }))
    }

    pub(super) async fn read(self: &Arc<Self>, key: &str) -> Option<Record> {
        let store = Arc::clone(self);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || store.read_file(&key))
            .await
            .ok()
            .flatten()
    }

    pub(super) async fn playlist(self: &Arc<Self>, id: &str) -> Option<(Playlist, Vec<Track>)> {
        match self.read(&playlist_key(id)).await? {
            Record::Playlist(p, tracks) if p.id.as_str() == id && super::complete(&p, &tracks) => {
                Some((p, tracks))
            }
            _ => None,
        }
    }

    fn read_file(&self, key: &str) -> Option<Record> {
        let file = fs::File::open(self.dir.join(key)).ok()?;
        let size = file.metadata().ok()?.len();
        if size > MAX_PACKED as u64 {
            return None;
        }
        let mut packed = Vec::with_capacity(size as usize);
        file.take(MAX_PACKED as u64 + 1)
            .read_to_end(&mut packed)
            .ok()?;
        if packed.len() > MAX_PACKED {
            return None;
        }
        let raw =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, MAX_JSON).ok()?;
        let record: Record = serde_json::from_slice(&raw).ok()?;
        (record.key() == key).then_some(record)
    }

    pub(super) fn save(self: &Arc<Self>, value: Record) {
        self.enqueue(value.key(), Pending::Ready(value));
    }

    pub(super) fn save_playlist(self: &Arc<Self>, playlist: Playlist, rows: Arc<Vec<Track>>) {
        self.enqueue(
            playlist_key(playlist.id.as_str()),
            Pending::Playlist(playlist, rows),
        );
    }

    // One short-lived writer drains the latest snapshot per section. Only
    // the final rename is serialized with retirement, never compression.
    fn enqueue(self: &Arc<Self>, key: String, value: Pending) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let mut writes = self.writes.lock();
        if writes.retired {
            return;
        }
        writes.pending.insert(key, value);
        if writes.running {
            return;
        }
        writes.running = true;
        let store = self.clone();
        runtime.spawn_blocking(move || store.drain());
    }

    fn drain(&self) {
        loop {
            let (key, pending) = {
                let mut writes = self.writes.lock();
                let Some(key) = writes.pending.keys().next().cloned() else {
                    writes.running = false;
                    return;
                };
                let pending = writes.pending.remove(&key).unwrap();
                (key, pending)
            };
            // The view may still own the rows. Copy and clean them off
            // the UI thread, with the writer lock released.
            let mut record = pending.into_record();
            record.clean();
            if self.write_file(&key, &record).is_err() {
                tracing::debug!("could not save a library snapshot");
            }
        }
    }

    fn write_file(&self, key: &str, value: &Record) -> std::io::Result<()> {
        if matches!(value, Record::Playlist(p, tracks) if !super::complete(p, tracks)) {
            return Ok(());
        }
        let json = serde_json::to_vec(value)?;
        if json.len() > MAX_JSON {
            return Ok(());
        }
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&json, 1);
        if packed.len() > MAX_PACKED {
            return Ok(());
        }
        let tmp = self
            .dir
            .join(format!("part-{:016x}", rand::random::<u64>()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = {
            let writes = self.writes.lock();
            if writes.retired || writes.pending.contains_key(key) {
                return Ok(());
            }
            fs::create_dir_all(&self.dir)?;
            options.open(&tmp)?
        };
        let result = file.write_all(&packed);
        drop(file);
        let mut usage = self.used.lock();
        let dest = self.dir.join(key);
        let projected = if key.starts_with("list-") && result.is_ok() {
            let current = *usage.get_or_insert_with(|| self.trim(None, None, LIST_BUDGET));
            let old = fs::metadata(&dest).map_or(0, |m| m.len());
            let bytes = packed.len() as u64;
            let mut remaining = current.saturating_sub(old);
            if remaining + bytes > LIST_BUDGET {
                remaining = self.trim(None, Some(key), LIST_BUDGET.saturating_sub(bytes));
                *usage = Some(remaining + old);
            }
            if remaining + bytes > LIST_BUDGET {
                let _ = fs::remove_file(tmp);
                return Ok(());
            }
            Some(remaining + bytes)
        } else {
            None
        };
        let writes = self.writes.lock();
        if result.is_err() || writes.retired || writes.pending.contains_key(key) {
            let _ = fs::remove_file(tmp);
            return result;
        }
        if let Err(error) = fs::rename(&tmp, dest) {
            let _ = fs::remove_file(tmp);
            return Err(error);
        }
        if let Some(total) = projected {
            *usage = Some(total);
        }
        Ok(())
    }

    /// Deletes the playlists that are no longer among `lists`, in the background.
    pub(super) fn keep_only(self: &Arc<Self>, lists: &[Playlist]) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let keys = lists.iter().map(|p| playlist_key(p.id.as_str())).collect();
        let store = self.clone();
        runtime.spawn_blocking(move || {
            let mut used = store.used.lock();
            if !store.writes.lock().retired {
                *used = Some(store.trim(Some(&keys), None, LIST_BUDGET));
            }
        });
    }

    fn trim(&self, current: Option<&HashSet<String>>, replacing: Option<&str>, limit: u64) -> u64 {
        let mut kept = Vec::new();
        let mut size = 0_u64;
        if let Ok(files) = fs::read_dir(&self.dir) {
            for file in files.flatten() {
                let key = file.file_name();
                let Some(key) = key
                    .to_str()
                    .filter(|n| n.len() == 69 && n.starts_with("list-"))
                else {
                    continue;
                };
                if Some(key) == replacing {
                    continue;
                }
                if current.is_some_and(|ids| !ids.contains(key))
                    && fs::remove_file(file.path()).is_ok()
                {
                    continue;
                }
                if let Ok(meta) = file.metadata() {
                    size = size.saturating_add(meta.len());
                    kept.push((meta.modified().ok(), meta.len(), file.path()));
                }
            }
        }
        if size > limit {
            kept.sort_unstable();
            for (_, bytes, path) in kept {
                if size <= limit {
                    break;
                }
                if fs::remove_file(path).is_ok() {
                    size = size.saturating_sub(bytes);
                }
            }
        }
        size
    }

    pub(super) fn same_login(&self, other: &Store) -> bool {
        self.dir == other.dir
    }

    // Detach before deleting, so a delayed writer or quick subsequent
    // sign-in can never overwrite a more recent snapshot.
    pub(super) fn retire(&self) {
        let mut writes = self.writes.lock();
        writes.retired = true;
        writes.pending.clear();
        let old = self
            .dir
            .with_file_name(format!("retired-{:016x}", rand::random::<u64>()));
        if fs::rename(&self.dir, &old).is_ok() {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn_blocking(move || {
                    let _ = fs::remove_dir_all(old);
                });
            } else {
                let _ = fs::remove_dir_all(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_login_never_has_a_cache_and_names_are_opaque() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Store::for_session(dir.path(), &Session::new("", "example")).is_none());
        let first = Store::for_session(dir.path(), &Session::new("one", "example")).unwrap();
        let fresh = Store::for_session(dir.path(), &Session::new("one", "updated")).unwrap();
        let other = Store::for_session(dir.path(), &Session::new("two", "example")).unwrap();
        assert!(first.same_login(&fresh));
        assert!(!first.same_login(&other));
        let leaf = first.dir.file_name().unwrap().to_str().unwrap();
        assert_eq!(leaf.len(), 64);
        assert!(leaf.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[tokio::test]
    async fn pending_playlists_share_rows_until_the_writer_needs_them() {
        let dir = tempfile::tempdir().unwrap();
        let disk = Store::for_session(dir.path(), &Session::new("one", "example")).unwrap();
        let list: Playlist =
            serde_json::from_str(r#"{"id":"p.1","name":"Mix","track_count":1}"#).unwrap();
        let mut track = crate::glass::preview_tests::track(1);
        track.artwork = Some(Artwork {
            url_template: "https://fixture.blobstore.apple.com/cover.jpg?X-Amz-Signature=temporary"
                .into(),
            width: None,
            height: None,
        });
        let old = Arc::new(vec![crate::glass::preview_tests::track(0)]);
        let live = Arc::new(vec![track]);

        // Hold the worker at the end of another write. A second save
        // replaces the pending one without copying either list of songs.
        disk.writes.lock().running = true;
        disk.save_playlist(list.clone(), Arc::clone(&old));
        assert_eq!(Arc::strong_count(&old), 2);
        disk.save_playlist(list, Arc::clone(&live));
        assert_eq!(Arc::strong_count(&old), 1);
        assert_eq!(Arc::strong_count(&live), 2);
        disk.drain();
        assert_eq!(Arc::strong_count(&live), 1);
        let (list, rows) = disk.playlist("p.1").await.unwrap();
        assert_eq!(rows[0].id, live[0].id);
        assert!(live[0]
            .artwork
            .as_ref()
            .unwrap()
            .url_template
            .contains("temporary"));
        assert!(!rows[0]
            .artwork
            .as_ref()
            .unwrap()
            .url_template
            .contains("temporary"));

        // After the page closes there is no second owner and the writer
        // can move the original buffer into the record.
        let ptr = old.as_ptr();
        let Record::Playlist(_, moved) = Pending::Playlist(list, old).into_record() else {
            panic!("expected a playlist")
        };
        assert_eq!(ptr, moved.as_ptr());
    }

    #[test]
    fn corrupt_cache_and_wrong_type_are_misses() {
        let dir = tempfile::tempdir().unwrap();
        let disk = Store::for_session(dir.path(), &Session::new("one", "demo")).unwrap();
        fs::create_dir_all(&disk.dir).unwrap();
        let path = disk.dir.join("albums");
        fs::write(&path, b"partial").unwrap();
        assert!(disk.read_file("albums").is_none());
        fs::write(&path, vec![77; 800]).unwrap();
        assert!(disk.read_file("albums").is_none());
        disk.write_file("albums", &Record::Songs(Vec::new()))
            .unwrap();
        assert!(disk.read_file("albums").is_none());
        disk.write_file("albums", &Record::Albums(Vec::new()))
            .unwrap();
        assert!(matches!(disk.read_file("albums"),Some(Record::Albums(a)) if a.is_empty()));
    }

    #[test]
    fn pruning_protects_the_replacement_and_other_data() {
        let dir = tempfile::tempdir().unwrap();
        let disk = Store::for_session(dir.path(), &Session::new("one", "demo")).unwrap();
        fs::create_dir_all(&disk.dir).unwrap();
        let keep = playlist_key("p.replacing");
        let other = playlist_key("p.older");
        for name in [&keep, &other, "songs", "other"] {
            fs::write(disk.dir.join(name), [0; 64]).unwrap();
        }
        assert_eq!(disk.trim(None, Some(&keep), 63), 0);
        for name in [&keep, "songs", "other"] {
            assert!(disk.dir.join(name).is_file());
        }
        assert!(!disk.dir.join(other).exists());
    }
}
