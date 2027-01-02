//! Keep the complete list interactive while an account sync fetches its replacement.

use std::collections::HashSet;

use am_core::{Artwork, Playlist, Track};

use crate::{
    artwork_cache_key, is_generated_station_title, AccountPlaylistSnapshot, App, Message, Task,
};

/// A terminal cursor alone does not confirm a shorter list. Count occurrences,
/// including duplicates and unavailable rows, before filtering or sorting.
pub(crate) fn can_replace(previous: usize, playlist: &Playlist, tracks: &[Track]) -> bool {
    // Without a total only a last page that isn't full shows a shorter list.
    let total = playlist.track_count.or(Some(previous as u32));
    let ended = playlist.track_count.is_none() && !tracks.len().is_multiple_of(100);
    ended || am_applemusic::is_whole_list(total, tracks.len())
}

/// Keep the newest usable URL for the same blob. Dimensions, other query
/// parameters and all other metadata still participate in the usual comparison.
pub(crate) fn renew_cover(current: &mut Option<Artwork>, incoming: &Option<Artwork>) {
    if let (Some(old), Some(new)) = (current, incoming) {
        if old.url_template != new.url_template
            && artwork_cache_key(&old.url_template) == artwork_cache_key(&new.url_template)
        {
            old.url_template.clone_from(&new.url_template);
        }
    }
}

pub(crate) fn playlists_changed(current: &mut [Playlist], incoming: &[Playlist]) -> bool {
    current.len() != incoming.len()
        || current.iter_mut().zip(incoming).any(|(old, new)| {
            if old.id != new.id {
                return true;
            }
            renew_cover(&mut old.artwork, &new.artwork);
            old != new
        })
}

pub(crate) struct Refresh {
    pub(crate) playlist: Playlist,
    tracks: Vec<Track>,
    edits: u64,
    cursors: HashSet<String>,
}

impl App {
    pub(crate) fn refresh_playlist(&mut self, open: AccountPlaylistSnapshot) -> Task<Message> {
        let id = open.id;
        match open.result {
            Ok((playlist, tracks, next))
                if self.detail_owner.as_ref() == Some(&id)
                    && !self.detail_tracks.is_empty()
                    && !is_generated_station_title(&playlist.name) =>
            {
                let Some(next) = next else {
                    return self.finish_refresh(id, playlist, tracks);
                };
                self.detail_generation += 1;
                self.playlist_refresh = Some(Refresh {
                    playlist,
                    tracks,
                    edits: self.playlist_edit_generation,
                    cursors: HashSet::from([next.clone()]),
                });
                Task::done(Message::LoadPlaylistPage {
                    generation: self.detail_generation,
                    id,
                    next,
                })
            }
            // First loads and open-ended stations keep their normal behaviour.
            result => Task::done(Message::PlaylistLoaded { id, result }),
        }
    }

    /// The dispatcher already checked that the page still belongs to this
    /// screen and generation. A local edit also supersedes the entire refresh.
    pub(crate) fn continue_refresh(
        &mut self,
        mut refresh: Refresh,
        id: String,
        result: Result<(Vec<Track>, Option<String>), String>,
    ) -> Task<Message> {
        if refresh.edits != self.playlist_edit_generation {
            return Task::none();
        }
        let Ok((tracks, next)) = result else {
            // A later poll can retry. The previous complete list stays usable.
            tracing::warn!("keeping the open playlist after a background page failed");
            return Task::none();
        };
        refresh.tracks.extend(tracks);
        if let Some(next) = next {
            if !refresh.cursors.insert(next.clone()) {
                return Task::none();
            }
            self.playlist_refresh = Some(refresh);
            return Task::done(Message::LoadPlaylistPage {
                generation: self.detail_generation,
                id,
                next,
            });
        }
        self.finish_refresh(id, refresh.playlist, refresh.tracks)
    }

    fn finish_refresh(
        &mut self,
        id: String,
        mut playlist: Playlist,
        tracks: Vec<Track>,
    ) -> Task<Message> {
        if playlist.id.as_str() != id || !can_replace(self.detail_tracks.len(), &playlist, &tracks)
        {
            tracing::warn!("keeping the open playlist after an incomplete refresh");
            return Task::none();
        }
        // The rows Apple serves are the list, also when it counts some it left out.
        playlist.track_count = u32::try_from(tracks.len()).ok();
        // Apply current edits, header, artwork and rows in the same dispatch.
        self.update(Message::PlaylistLoaded {
            id,
            result: Ok((playlist, tracks, None)),
        })
    }
}
