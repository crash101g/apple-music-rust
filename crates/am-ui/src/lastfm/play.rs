//! One play is bounded by the engine starting a deck, not by the song ID.
//! A repeated song can scrobble again. A seek, resume or output change can't.

use std::time::{Duration, Instant};

use am_core::Track;
use serde::{Deserialize, Serialize};

use super::metadata::Timing;

#[derive(Clone, Serialize, Deserialize)]
pub struct Song {
    pub(super) artist: String,
    pub(super) title: String,
    pub(super) album: String,
    pub(super) track_number: Option<u32>,
    pub(super) duration_ms: Option<u64>,
    pub(super) local: bool,
}

impl Song {
    pub(super) fn catalogue(track: &Track) -> Option<Self> {
        if am_catalog::is_local(track.id.as_str())
            || am_applemusic::radio::is_radio(track.id.as_str())
        {
            return None;
        }
        Self {
            artist: track.artist.trim().into(),
            title: track.title.trim().into(),
            album: track.album.trim().into(),
            track_number: track.track_number,
            duration_ms: track.duration_ms,
            local: false,
        }
        .named()
    }

    // The library fills in missing titles and albums from the file path. Read
    // only embedded tags and never put that path or an internal ID in a request.
    pub(super) fn tagged(tags: am_meta::Tags) -> Option<Self> {
        Self {
            artist: tags.artist?,
            title: tags.title?,
            album: tags.album.unwrap_or_default(),
            track_number: tags.track_number,
            duration_ms: tags.duration_ms,
            local: true,
        }
        .named()
    }

    fn named(self) -> Option<Self> {
        (!self.artist.trim().is_empty()
            && !self.title.trim().is_empty()
            && !self.artist.eq_ignore_ascii_case("unknown artist"))
        .then_some(self)
    }

    pub(super) fn threshold(&self, timing: Timing) -> Option<u64> {
        let duration = self.duration_ms?;
        (duration > 30_000).then(|| match timing {
            Timing::Standard => duration.div_ceil(2).min(240_000),
            Timing::ThreeQuarters => duration - duration / 4,
            Timing::NearEnd => duration - duration / 10,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Scrobble {
    pub(super) song: Song,
    pub(super) start: u64,
    pub(super) station: bool,
}

#[derive(Default)]
pub(super) struct Play {
    pub(super) song: Option<Song>,
    pub(super) excluded: bool,
    pub(super) love_checked: bool,
    pub(super) waiting_for_favourites: bool,
    pub(super) rating_read: Option<(u64, tokio::sync::oneshot::Sender<()>)>,
    pub(super) timing: Timing,
    pub(super) announced: bool,
    pub(super) submitted: bool,
    pub(super) accepted: bool,
    pub(super) skipped: bool,
    pub(super) start: Option<u64>,
    last: Option<(u64, Instant, u64)>,
    pub(super) listened: Duration,
    pub(super) speed: Option<f32>,
    spare: Duration,
}

impl Play {
    pub(super) fn interrupt(&mut self) {
        self.last = None;
        self.spare = Duration::ZERO;
    }

    pub(super) fn reset_history(&mut self) {
        self.interrupt();
        self.start = None;
        self.listened = Duration::ZERO;
    }

    /// Use the engine's positions, never the displayed slider or restored
    /// offset. The engine reports roughly every 100 ms. Reject discontinuities
    /// even if an old report was still in the channel when a seek was issued.
    pub(super) fn observe(&mut self, position: u64, now: Instant, unix: u64) {
        let Some((before, when, started)) = self.last.replace((position, now, unix)) else {
            return;
        };
        // A second of output consumes half a second of source at 0.5×.
        // Convert to elapsed listening time before checking for jumps.
        let progress = Duration::from_millis(position.saturating_sub(before))
            .div_f64(f64::from(self.speed.unwrap_or(1.0)));
        let elapsed = now.saturating_duration_since(when);
        const JITTER: Duration = Duration::from_millis(250);
        if progress.is_zero() || progress > elapsed + JITTER {
            self.spare = Duration::ZERO;
            return;
        }
        // At most 65 reports can arrive together after the dispatcher was
        // busy. Keep the time for that burst, never for a seek or stall.
        const BACKLOG: Duration = Duration::from_millis(65 * 100);
        let available = elapsed + self.spare;
        let heard = progress.min(available);
        self.start.get_or_insert(started);
        self.listened += heard;
        self.spare = available.saturating_sub(heard).min(BACKLOG);
    }

    pub(super) fn matches(&self, item: &Scrobble) -> bool {
        self.submitted
            && self.start == Some(item.start)
            && self.song.as_ref().is_some_and(|song| {
                song.artist == item.song.artist
                    && song.title == item.song.title
                    && song.album == item.song.album
                    && song.local == item.song.local
            })
    }

    pub(super) fn may_skip(&self) -> bool {
        !self.excluded
            && !self.skipped
            && !self.submitted
            && self
                .song
                .as_ref()
                .is_some_and(|s| s.threshold(self.timing).is_some())
    }

    pub(super) fn scrobble(&mut self, station: bool) -> Option<Scrobble> {
        let song = self.song.as_ref()?;
        let start = self.start?;
        if !self.may_skip() || self.listened < Duration::from_millis(song.threshold(self.timing)?) {
            return None;
        }
        self.submitted = true;
        Some(Scrobble {
            song: song.clone(),
            start,
            station,
        })
    }
}
