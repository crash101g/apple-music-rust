//! Which entries came from the playlist the queue was started from. The songs
//! added to it since then belong to their own albums.
use super::{Deserialize, Entries, Serialize};
use am_core::Artwork;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct QueuedPlaylist {
    /// The id Apple knows it by, of the catalog or of the library.
    pub id: String,
    /// The public id of a playlist of the library, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<Artwork>,
    /// Keys given to its songs. They stay the same when the queue is shuffled
    /// or edited.
    #[serde(default)]
    pub keys: Vec<Range<u64>>,
}

impl Entries {
    /// The whole queue comes from `playlist`.
    pub(in crate::queue) fn come_from(&mut self, playlist: Option<QueuedPlaylist>) {
        let keys = self.next - self.current.len() as u64..self.next;
        self.playlist = playlist.map(|playlist| QueuedPlaylist {
            keys: vec![keys],
            ..playlist
        });
    }

    /// The last `count` entries added are the next page of the playlist.
    pub(crate) fn playlist_goes_on(&mut self, count: usize) {
        if let Some(playlist) = &mut self.playlist {
            playlist.keys.push(self.next - count as u64..self.next);
        }
    }

    /// The playlist the entry at `index` came from.
    pub(crate) fn playlist_at(&self, index: usize) -> Option<&QueuedPlaylist> {
        let key = self.current.get(index)?;
        let playlist = self.playlist.as_ref()?;
        let listed = playlist.keys.iter().any(|keys| keys.contains(key));
        listed.then_some(playlist)
    }
}
