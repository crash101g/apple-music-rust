//! A local reference carries no file name. A stream carries just enough
//! information for a cold cache. No URL, lyrics, artwork or playback state.
use std::collections::{HashMap, HashSet};

use super::{Failure, Saved};
use am_catalog::Catalog;
use am_core::{Id, Track, TrackInfo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub(super) const MAX_SONGS: usize = 10_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) enum Song {
    Local {
        row: i64,
        stamp: [u8; 32],
    },
    Stream {
        id: String,
        title: String,
        artist: String,
        album: String,
        duration: Option<u64>,
        explicit: bool,
        lyrics: bool,
    },
}

fn fingerprint(song: &Track) -> [u8; 32] {
    let mut hash = Sha256::new();
    for text in [&song.title, &song.artist, &song.album] {
        hash.update((text.len() as u64).to_le_bytes());
        hash.update(text);
    }
    hash.update(song.duration_ms.unwrap_or_default().to_le_bytes());
    hash.finalize().into()
}

fn stream_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && (value.bytes().all(|b| b.is_ascii_digit())
            || value.strip_prefix("i.").is_some_and(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            }))
}

fn plain(value: &str) -> bool {
    value.len() <= 1024
        && !value.contains("://")
        && !value.starts_with('/')
        && !value.contains('\\')
        && !value.starts_with("file:")
        && !value.chars().any(char::is_control)
}

impl Song {
    pub(super) fn valid(&self, offline: bool) -> bool {
        match self {
            Self::Local { row, .. } => *row > 0,
            Self::Stream {
                id,
                title,
                artist,
                album,
                ..
            } => !offline && stream_id(id) && plain(title) && plain(artist) && plain(album),
        }
    }

    pub(super) fn capture(track: &Track, offline: bool) -> Result<Self, Failure> {
        let record = if let Some(row) = am_catalog::local_row(track.id.as_str()) {
            Self::Local {
                row,
                stamp: fingerprint(track),
            }
        } else {
            Self::Stream {
                id: track.id.0.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                album: track.album.clone(),
                duration: track.duration_ms,
                explicit: track.info.explicit,
                lyrics: track.has_lyrics,
            }
        };
        record
            .valid(offline)
            .then_some(record)
            .ok_or(Failure::Unsupported)
    }
}

async fn local(catalog: &Catalog, row: i64) -> Result<Option<Track>, Failure> {
    let Some(current) = catalog
        .db()
        .local_track(row)
        .await
        .map_err(|_| Failure::Data)?
    else {
        return Ok(None);
    };
    if !tokio::fs::metadata(&current.path)
        .await
        .is_ok_and(|m| m.is_file())
    {
        return Ok(None);
    }
    let track = catalog
        .local_track_by_path(&current.path)
        .await
        .map_err(|_| Failure::Data)?;
    Ok(track.filter(|s| am_catalog::local_row(s.id.as_str()) == Some(row)))
}

impl Saved {
    pub(crate) fn count(&self) -> usize {
        self.songs.len()
    }

    pub(super) async fn resolve(&self, catalog: &Catalog) -> Result<Vec<Track>, Failure> {
        let ids: HashSet<_> = self
            .songs
            .iter()
            .filter_map(|s| match s {
                Song::Stream { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let cached = catalog
            .db()
            .cached_tracks(ids.into_iter().map(str::to_owned))
            .await
            .map_err(|_| Failure::Data)?;
        let cached: HashMap<_, _> = cached.iter().map(|s| (s.id.as_str(), s)).collect();
        let mut files = HashMap::new();
        let mut ready = Vec::with_capacity(self.count());
        for item in &self.songs {
            let song = match item {
                Song::Local { row, stamp } => {
                    if let std::collections::hash_map::Entry::Vacant(entry) = files.entry(*row) {
                        entry.insert(local(catalog, *row).await?);
                    }
                    let Some(track) = files.get(row).and_then(Option::as_ref) else {
                        continue;
                    };
                    if &fingerprint(track) != stamp {
                        continue;
                    }
                    track.clone()
                }
                Song::Stream {
                    id,
                    title,
                    artist,
                    album,
                    duration,
                    explicit,
                    lyrics,
                } => {
                    // Use cached artwork only on a matching recording.
                    if let Some(&track) = cached.get(id.as_str()) {
                        // Do not attach metadata from a different recording or
                        // turn a known unavailable song into a playable one.
                        if track.title != *title
                            || track.artist != *artist
                            || track.info.unavailable
                        {
                            continue;
                        }
                        track.clone()
                    } else {
                        Track {
                            id: Id::new(id.clone()),
                            title: title.clone(),
                            artist: artist.clone(),
                            album: album.clone(),
                            duration_ms: *duration,
                            album_id: None,
                            artist_id: None,
                            artwork: None,
                            disc_number: None,
                            track_number: None,
                            qualities: Vec::new(),
                            has_lyrics: *lyrics,
                            is_favourite: false,
                            info: TrackInfo {
                                explicit: *explicit,
                                ..Default::default()
                            },
                        }
                    }
                }
            };
            if crate::queue::playable(&song) && !am_applemusic::radio::is_radio(song.id.as_str()) {
                ready.push(song);
            }
        }
        Ok(ready)
    }
}
