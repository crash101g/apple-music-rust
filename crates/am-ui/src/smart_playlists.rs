//! Smart Playlists are local rules over the merged Songs list. A result is
//! just indices into that list until the listener asks to play it.

use crate::lang::tr;
use crate::playlist_view::fold;
use crate::{App, Message, Screen, Services, Task};
use am_core::Track;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Tag {
    Artist,
    Album,
    Genre,
    Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Comparison {
    Contains,
    Excludes,
    Equals,
    Differs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Rule {
    Text(Tag, Comparison, String),
    Favourite(bool),
    Shared(bool),
    Duration { longer: bool, seconds: u32 },
    Group { any: bool, rows: Vec<Rule> },
}

/// Keep nested controls usable even in a narrow window.
pub(crate) const GROUP_DEPTH: usize = 3;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Order {
    #[default]
    Library,
    Title,
    Artist,
    Album,
    Shortest,
    Longest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rules {
    pub any: bool,
    pub rows: Vec<Rule>,
    pub order: Order,
    pub limit: Option<usize>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            any: false,
            rows: vec![Rule::Favourite(true)],
            order: Order::Library,
            limit: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Playlist {
    pub id: u64,
    pub name: String,
    pub rules: Rules,
}

impl Rule {
    pub(crate) fn needs_favourites(&self) -> bool {
        match self {
            Self::Favourite(_) => true,
            Self::Group { rows, .. } => rows.iter().any(Self::needs_favourites),
            _ => false,
        }
    }

    fn valid(&self, depth: usize) -> bool {
        match self {
            Self::Text(_, _, value) => !value.trim().is_empty(),
            Self::Duration { seconds, .. } => *seconds > 0,
            Self::Group { rows, .. } => {
                depth < GROUP_DEPTH
                    && !rows.is_empty()
                    && rows.iter().all(|row| row.valid(depth + 1))
            }
            _ => true,
        }
    }

    fn prepare(&mut self) {
        match self {
            Self::Text(_, _, value) => *value = fold(value.trim()),
            Self::Group { rows, .. } => rows.iter_mut().for_each(Self::prepare),
            _ => {}
        }
    }

    fn matches(
        &self,
        song: &Track,
        favourites: &HashSet<String>,
        shared: &HashSet<String>,
    ) -> bool {
        let id = song.id.as_str();
        match self {
            Rule::Group { any, rows } => matches_group(*any, rows, song, favourites, shared),
            Rule::Favourite(want) => favourites.contains(id) == *want,
            Rule::Shared(want) => (!am_catalog::is_local(id) || shared.contains(id)) == *want,
            Rule::Duration { longer, seconds } => song.duration_ms.is_some_and(|ms| {
                let threshold = u64::from(*seconds) * 1000;
                if *longer {
                    ms > threshold
                } else {
                    ms < threshold
                }
            }),
            Rule::Text(tag, comparison, value) => {
                let text = match tag {
                    Tag::Title => &song.title,
                    Tag::Album => &song.album,
                    Tag::Artist => &song.artist,
                    Tag::Genre => song.info.genre.as_deref().unwrap_or_default(),
                };
                let text = fold(text.trim());
                match comparison {
                    Comparison::Contains => text.contains(value),
                    Comparison::Excludes => !text.contains(value),
                    Comparison::Equals => text == *value,
                    Comparison::Differs => text != *value,
                }
            }
        }
    }
}

fn matches_group(
    any: bool,
    rows: &[Rule],
    song: &Track,
    favourites: &HashSet<String>,
    shared: &HashSet<String>,
) -> bool {
    let matches = |rule: &Rule| rule.matches(song, favourites, shared);
    if any {
        rows.iter().any(matches)
    } else {
        rows.iter().all(matches)
    }
}

impl Rules {
    pub(crate) fn valid(&self) -> bool {
        self.limit != Some(0) && !self.rows.is_empty() && self.rows.iter().all(|row| row.valid(0))
    }

    fn select(
        &self,
        songs: &[Track],
        favourites: &HashSet<String>,
        shared: &HashSet<String>,
    ) -> Vec<usize> {
        if !self.valid() {
            return vec![];
        }
        let mut rows = self.rows.clone();
        rows.iter_mut().for_each(Rule::prepare);
        let mut matched = Vec::new();
        let limit = self.limit.unwrap_or(usize::MAX);
        for (index, song) in songs.iter().enumerate() {
            // Unreleased and withdrawn songs cannot start playback and
            // shouldn't take a place away from a playable match in a limit.
            if !crate::queue::playable(song) {
                continue;
            }
            if matches_group(self.any, &rows, song, favourites, shared) {
                matched.push(index);
                if self.order == Order::Library && matched.len() == limit {
                    break;
                }
            }
        }
        // Stable ties retain the library order. Unknown durations come last.
        match self.order {
            Order::Library => {}
            Order::Title => matched.sort_by_cached_key(|&i| fold(&songs[i].title)),
            Order::Artist => matched.sort_by_cached_key(|&i| fold(&songs[i].artist)),
            Order::Album => matched.sort_by_cached_key(|&i| {
                let song = &songs[i];
                (fold(&song.album), song.disc_number, song.track_number)
            }),
            Order::Shortest => matched.sort_by_key(|&i| songs[i].duration_ms.unwrap_or(u64::MAX)),
            Order::Longest => matched.sort_by_key(|&i| std::cmp::Reverse(songs[i].duration_ms)),
        }
        matched.truncate(limit);
        matched
    }
}

/// Only the open page holds a result. Renaming and scrolling leave it intact.
#[derive(Default)]
pub(crate) struct Matches {
    key: Option<(u64, Rules)>,
    order: Vec<usize>,
    playing: Option<(am_core::Id, Option<usize>)>,
}

impl Matches {
    pub(crate) fn rows(&mut self, app: &App, rules: &Rules) -> (&[usize], Option<usize>) {
        let generation = app.smart.library_generation;
        if !self
            .key
            .as_ref()
            .is_some_and(|(old, r)| *old == generation && r == rules)
        {
            self.order = rules.select(&app.library.tracks, &app.favourite_ids, &app.shared_songs);
            self.key = Some((generation, rules.clone()));
            self.playing = None;
        }
        // Keep the playing row reachable by keyboard, including outside the
        // viewport. Find it once per new song or new result.
        let current = app.now.as_ref().map(|song| &song.id);
        if current != self.playing.as_ref().map(|(id, _)| id) {
            self.playing = current.map(|id| {
                let at = self
                    .order
                    .iter()
                    .position(|&i| app.library.tracks[i].id == *id);
                (id.clone(), at)
            });
        }
        (&self.order, self.playing.as_ref().and_then(|(_, at)| *at))
    }
}

pub(crate) fn queue(app: &App, indices: &[usize]) -> Vec<Track> {
    indices
        .iter()
        .map(|&i| app.library.tracks[i].clone())
        .collect()
}

pub(crate) struct Playlists {
    path: Option<PathBuf>,
    pub lists: Vec<Playlist>,
    pub revision: u64,
    library_generation: u64,
}

// Keep unexpected files intact. Never turn a truncated or newer file into
// an empty list and overwrite it on the next Save.
const MAX_BYTES: u64 = 1024 * 1024;

// Older players reject the whole list on seeing a rule they don't know.
// Only switch files when a group is saved. Keep the old snapshot readable.
fn active_file(path: &Path) -> io::Result<PathBuf> {
    let groups = path.with_extension("groups.json");
    if groups.try_exists()? {
        Ok(groups)
    } else {
        Ok(path.to_owned())
    }
}

fn read(path: &Path) -> io::Result<Vec<Playlist>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let lists: Vec<Playlist> = serde_json::from_slice(&bytes)?;
    let mut ids = HashSet::new();
    if lists
        .iter()
        .any(|p| !ids.insert(p.id) || p.name.trim().is_empty() || !p.rules.valid())
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(lists)
}

impl Playlists {
    pub(crate) fn load(services: &Services, session: Option<&am_applemusic::Session>) -> Self {
        Self::for_login(
            &services.paths.data_dir,
            services.apple.read().is_some(),
            session,
        )
    }

    fn for_login(root: &Path, signed_in: bool, session: Option<&am_applemusic::Session>) -> Self {
        // The file contains neither the account nor its songs, just the
        // listener's rules.
        let file = |key: &str| root.join("smart-playlists").join(format!("{key}.json"));
        if !signed_in {
            return Self::open(Some(file("offline")));
        }
        let Some(session) = session.filter(|s| !s.user_token.is_empty()) else {
            return Self::open(None);
        };
        let hashed = |label: &[u8], value: &str| {
            let mut hash = Sha256::new();
            hash.update(label);
            hash.update(value);
            file(&format!("{:x}", hash.finalize()))
        };
        // The token changes at every sign-in, the account does not. Web access
        // does not tell the account: its lists stay on this computer until a
        // full sign-in takes them.
        let web = file("web");
        let account = [&session.store, &session.store_windows]
            .into_iter()
            .flatten()
            .find(|store| !store.dsid.is_empty());
        let path = account.map_or_else(
            || web.clone(),
            |store| hashed(b"am-smart-playlists-account\0", &store.dsid),
        );
        // The first version named the file after the token.
        let old = hashed(b"am-smart-playlists-v1\0", &session.user_token);
        for earlier in [old, web] {
            if path.exists() || path.with_extension("groups.json").exists() {
                break;
            }
            for extension in ["groups.json", "json"] {
                let from = earlier.with_extension(extension);
                if from.exists() {
                    if let Err(error) = fs::rename(&from, path.with_extension(extension)) {
                        tracing::warn!(%error, "the earlier Smart Playlists stay where they are");
                        break;
                    }
                }
            }
        }
        Self::open(Some(path))
    }

    fn open(mut path: Option<PathBuf>) -> Self {
        let lists = path
            .as_deref()
            .and_then(|file| active_file(file).and_then(|p| read(&p)).ok())
            .unwrap_or_else(|| {
                path = None;
                Vec::new()
            });
        Self {
            path,
            lists,
            revision: 0,
            library_generation: 0,
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.path.is_some()
    }

    pub(crate) fn library_changed(&mut self) {
        self.library_generation = self.library_generation.wrapping_add(1);
    }

    fn apply(&mut self, id: Option<u64>, edit: Option<Playlist>) -> io::Result<Screen> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let path = self.path.as_ref().ok_or_else(invalid)?;
        // Refuse to overwrite edits from another running copy.
        let active = active_file(path)?;
        if read(&active)? != self.lists {
            return Err(invalid());
        }
        let mut updated = self.lists.clone();
        let index = match id {
            Some(id) => updated
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(invalid)?,
            None => updated.len(),
        };
        let screen = if let Some(mut playlist) = edit {
            playlist.name = playlist.name.trim().to_owned();
            if playlist.name.is_empty() || !playlist.rules.valid() {
                return Err(invalid());
            }
            let id = id.unwrap_or_else(rand::random);
            playlist.id = id;
            if index == updated.len() {
                updated.push(playlist);
            } else {
                updated[index] = playlist;
            }
            Screen::SmartPlaylist(Some(id))
        } else if id.is_some() {
            updated.remove(index);
            Screen::Playlists
        } else {
            return Err(invalid());
        };
        let bytes = serde_json::to_vec(&updated)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        let directory = path.parent().ok_or_else(invalid)?;
        fs::create_dir_all(directory)?;
        let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        let grouped = updated
            .iter()
            .any(|p| p.rules.rows.iter().any(|r| matches!(r, Rule::Group { .. })));
        if active == *path && grouped {
            tmp.persist_noclobber(path.with_extension("groups.json"))?;
        } else {
            tmp.persist(active)?;
        }
        self.lists = updated;
        self.revision = self.revision.wrapping_add(1);
        Ok(screen)
    }
}

/// A save or confirmed deletion from one particular open editor.
#[derive(Debug, Clone)]
pub struct Change {
    pub(crate) login: u64,
    pub(crate) revision: u64,
    pub(crate) id: Option<u64>,
    pub(crate) edit: Option<Playlist>,
}

impl App {
    pub(crate) fn switch_smart_playlists(&mut self) {
        let login = self.services.session.load();
        self.smart = Playlists::load(&self.services, login.as_ref());
        self.saved_queues = crate::saved_queues::Shelf::new(&self.services, login.as_ref());
        self.history
            .retain(|page| !matches!(page, Screen::SmartPlaylist(_)));
        if matches!(self.screen, Screen::SmartPlaylist(_)) {
            self.screen = Screen::Playlists;
        }
    }

    pub(crate) fn update_smart_playlist(&mut self, change: Change) -> Task<Message> {
        if self.screen != Screen::SmartPlaylist(change.id)
            || self.library_cache.login != change.login
            || self.smart.revision != change.revision
        {
            return Task::none();
        }
        match self.smart.apply(change.id, change.edit) {
            Ok(screen) => {
                self.ahead.clear();
                if screen == Screen::Playlists {
                    self.history.retain(|page| page != &self.screen);
                    if self.history.last() == Some(&screen) {
                        self.history.pop();
                    }
                }
                // Replace the form in history so Back never reopens a deleted
                // playlist or a blank copy of the playlist just created.
                self.screen = screen;
            }
            Err(_) => self.error = Some(tr("Couldn’t save Smart Playlists.").into()),
        }
        Task::none()
    }
}
