//! An ID belongs to one position added to this queue. Song IDs still identify
//! music. Two positions can refer to the same song, including the one playing.

use am_core::Track;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

mod additions;
pub(super) mod history;
mod playlist;
mod suggestions;

pub(crate) use playlist::QueuedPlaylist;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entries {
    #[serde(default, skip_serializing_if = "std::ops::Range::is_empty")]
    requests: std::ops::Range<usize>,
    #[serde(default)]
    current: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    original: Vec<u64>,
    next: u64,
    /// Absent in older snapshots. A present empty set is also authoritative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    suggested: Option<BTreeSet<u64>>,
    /// Length of the uninterrupted run at the end of the visible order.
    #[serde(skip)]
    suggested_tail: usize,
    /// The playlist the queue was started from, and which entries are its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    playlist: Option<QueuedPlaylist>,
}

impl Entries {
    pub(crate) fn empty(&self) -> bool {
        self.current.is_empty() && self.original.is_empty()
    }

    /// A list of consecutive keys ending at next can be recovered from
    /// the queue length. Only rearranged or shortened lists need an array.
    pub(crate) fn write<S: serde::Serializer>(&self, output: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = output.serialize_map(None)?;
        if !self.requests.is_empty() {
            map.serialize_entry("requests", &self.requests)?;
        }
        map.serialize_entry("next", &self.next)?;
        if let Some(suggested) = &self.suggested {
            map.serialize_entry("suggested", suggested)?;
        }
        if let Some(playlist) = &self.playlist {
            map.serialize_entry("playlist", playlist)?;
        }
        for (name, keys) in [("current", &self.current), ("original", &self.original)] {
            let first = self.next.saturating_sub(keys.len() as u64);
            if !keys.iter().copied().eq(first..self.next) {
                map.serialize_entry(name, keys)?;
            }
        }
        map.end()
    }

    pub(crate) fn read<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Entries(Box<Entries>),
            Unknown(serde::de::IgnoredAny),
        }
        Ok(match Saved::deserialize(input)? {
            Saved::Entries(entries) => *entries,
            Saved::Unknown(_) => Self::default(),
        })
    }

    fn allocate(&mut self, count: usize) -> std::ops::Range<u64> {
        let from = self.next;
        self.next += count as u64;
        from..self.next
    }

    pub(super) fn replace(&mut self, count: usize) {
        self.requests = 0..0;
        self.original.clear();
        self.forget_suggestions();
        self.playlist = None;
        self.current = self.allocate(count).collect();
    }

    pub(super) fn key_at(&self, index: usize) -> Option<u64> {
        self.current.get(index).copied()
    }

    pub(super) fn aligned(&self, queue: &[Track], original: Option<&[Track]>) -> bool {
        self.current.len() == queue.len()
            && self.original.len() == original.map_or(0, <[Track]>::len)
    }

    /// Validate on restore only. Neither a damaged mapping nor an older
    /// snapshot should prevent the rest of the session from loading.
    pub(crate) fn restored(&self, queue: &[Track], original: Option<&[Track]>) -> Self {
        if original.is_none() && self.empty() {
            // The ordinary snapshot needs only a range. Avoid building an
            // index or scanning song metadata on this startup path.
            let count = queue.len() as u64;
            let next = if (count..=u64::MAX / 2).contains(&self.next) {
                self.next
            } else {
                count
            };
            let mut suggested = self.suggested.clone();
            if let Some(keys) = &mut suggested {
                keys.retain(|key| next == self.next && (next - count..next).contains(key));
            }
            let mut restored = Self {
                requests: if next == self.next {
                    self.requests.clone()
                } else {
                    0..0
                },
                current: (next - count..next).collect(),
                original: Vec::new(),
                next,
                suggested,
                suggested_tail: 0,
                playlist: self.playlist.clone().filter(|_| next == self.next),
            };
            restored.validate_requests();
            restored.refresh_tail();
            return restored;
        }
        let mut saved = self.clone();
        let expand = |keys: &mut Vec<u64>, count: usize| {
            if keys.is_empty() && self.next >= count as u64 {
                *keys = (self.next - count as u64..self.next).collect();
            }
        };
        expand(&mut saved.current, queue.len());
        expand(&mut saved.original, original.map_or(0, <[Track]>::len));
        if saved.aligned(queue, original) && saved.valid(queue, original) {
            saved.trim_suggestions();
            saved.validate_requests();
            return saved;
        }
        // A repaired mapping cannot reuse markers belonging to the old keys.
        // Keep the distinction between "no markers" and an older ID-only save.
        let mut entries = Self {
            suggested: self.suggested.as_ref().map(|_| BTreeSet::new()),
            ..Self::default()
        };
        let Some(original) = original else {
            entries.current = entries.allocate(queue.len()).collect();
            return entries;
        };
        // Older saves have no occurrence IDs. Match copies of each song in
        // order, consuming a different slot for every match.
        entries.original = entries.allocate(original.len()).collect();
        let mut positions: HashMap<&str, Vec<u64>> = HashMap::new();
        for (track, &key) in original.iter().zip(&entries.original).rev() {
            positions.entry(track.id.as_str()).or_default().push(key);
        }
        for song in queue {
            let key = positions.get_mut(song.id.as_str()).and_then(Vec::pop);
            let key = key.unwrap_or_else(|| {
                let key = entries.next;
                entries.next += 1;
                key
            });
            entries.current.push(key);
        }
        entries
    }

    fn valid(&self, queue: &[Track], original: Option<&[Track]>) -> bool {
        if self.next > u64::MAX / 2 {
            return false;
        }
        let Some(original) = original else {
            let mut seen = HashSet::with_capacity(self.current.len());
            return self
                .current
                .iter()
                .all(|&id| id < self.next && seen.insert(id));
        };
        let mut by_key = HashMap::with_capacity(original.len());
        for (&key, song) in self.original.iter().zip(original) {
            if key >= self.next || by_key.insert(key, &song.id).is_some() {
                return false;
            }
        }
        self.current
            .iter()
            .zip(queue)
            .all(|(key, song)| by_key.remove(key) == Some(&song.id))
    }

    pub(super) fn remember(&mut self) {
        self.original.clone_from(&self.current);
    }

    pub(super) fn original_index(&self, at: usize) -> Option<usize> {
        let key = self.current.get(at)?;
        self.original.iter().position(|id| id == key)
    }

    pub(super) fn restore_order(&mut self, at: usize) -> Option<usize> {
        let index = self.original_index(at);
        let original = std::mem::take(&mut self.original);
        if index.is_some() {
            self.current = original;
            self.refresh_tail();
        }
        index
    }

    /// Each draw moves the song and its identity together.
    pub(super) fn shuffle(&mut self, queue: &mut [Track], start: usize, first: usize) {
        queue.swap(first, start);
        self.current.swap(first, start);
        let mut rng = rand::thread_rng();
        let count = self.requests_after(first + 1);
        self.set_requests(first + 1, count);
        let after = first + 1 + count;
        for i in (after + 1..queue.len()).rev() {
            let j = rng.gen_range(after..=i);
            queue.swap(i, j);
            self.current.swap(i, j);
        }
        self.refresh_tail();
    }

    pub(super) fn spread_artists(&mut self, queue: &mut [Track], first: usize) {
        super::spacing::spread(&mut queue[first..], &mut self.current[first..]);
        self.refresh_tail();
    }

    pub(super) fn move_to(&mut self, from: usize, to: usize) {
        self.move_request(from, Some(to));
        let key = self.current.remove(from);
        self.current.insert(to, key);
        self.refresh_tail();
    }

    pub(super) fn insert(&mut self, at: usize, original_at: Option<usize>, count: usize) {
        let keys = self.allocate(count);
        if let Some(index) = original_at {
            self.original.splice(index..index, keys.clone());
        }
        self.current.splice(at..at, keys);
        self.refresh_tail();
    }

    pub(super) fn remove(
        &mut self,
        index: usize,
        original: Option<&mut Vec<Track>>,
    ) -> Option<(usize, Track)> {
        if let Some(keys) = &mut self.suggested {
            keys.remove(&self.current[index]);
        }
        let removed = original.and_then(|original| {
            let at = self.original_index(index)?;
            self.original.remove(at);
            Some((at, original.remove(at)))
        });
        self.move_request(index, None);
        self.current.remove(index);
        self.refresh_tail();
        removed
    }

    pub(super) fn prune(&mut self, count: usize, original: Option<&mut Vec<Track>>) {
        if let Some(keys) = &mut self.suggested {
            for key in &self.current[..count] {
                keys.remove(key);
            }
        }
        // Removing a history prefix can only shorten the existing suffix.
        self.suggested_tail = self.suggested_tail.min(self.current.len() - count);
        self.requests =
            self.requests.start.saturating_sub(count)..self.requests.end.saturating_sub(count);
        let gone = self.current.drain(..count);
        if let Some(original) = original {
            let gone: HashSet<_> = gone.collect();
            retain(original, &mut self.original, |_, id, _| !gone.contains(&id));
        }
    }

    pub(super) fn filter(
        &mut self,
        queue: &mut Vec<Track>,
        original: Option<&mut Vec<Track>>,
        first: usize,
        gone: impl Fn(&Track, bool) -> bool,
    ) {
        let suggested = &self.suggested;
        let remove = |id, song: &Track| {
            gone(
                song,
                suggested.as_ref().is_some_and(|keys| keys.contains(&id)),
            )
        };
        let mut requests = self.requests.clone();
        retain(queue, &mut self.current, |i, id, song| {
            let keep = i < first || !remove(id, song);
            if !keep && i < self.requests.end {
                requests.start -= usize::from(i < self.requests.start);
                requests.end -= 1;
            }
            keep
        });
        self.requests = if requests.is_empty() { 0..0 } else { requests };
        if let Some(original) = original {
            let past: HashSet<_> = self.current.iter().take(first).copied().collect();
            retain(original, &mut self.original, |_, id, song| {
                past.contains(&id) || !remove(id, song)
            });
        }
        self.trim_suggestions();
    }
}

fn retain(
    tracks: &mut Vec<Track>,
    keys: &mut Vec<u64>,
    mut keep: impl FnMut(usize, u64, &Track) -> bool,
) {
    let (mut row, mut kept) = (0, 0);
    tracks.retain(|track| {
        let key = keys[row];
        let yes = keep(row, key, track);
        row += 1;
        if yes {
            keys[kept] = key;
            kept += 1;
        }
        yes
    });
    keys.truncate(kept);
}
