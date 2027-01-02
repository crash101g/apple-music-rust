//! How long a paused song stays, and when a playing one began.
use std::time::{Duration, Instant};

use am_config::DiscordPause;

use super::listening_time;

#[derive(Default)]
pub(super) struct Clock {
    song: String,
    paused_at: Option<Instant>,
    times: Option<(i64, i64)>,
}

impl Clock {
    /// Only a song that has actually played in this session may stay visible
    /// on pause. Restoring a paused queue at launch does not publish it.
    pub(super) fn visible(
        &mut self,
        id: &str,
        playing: bool,
        paused: DiscordPause,
        now: Instant,
    ) -> bool {
        if self.song != id {
            *self = Self::default();
        }
        if playing {
            if self.song.is_empty() {
                self.song = id.to_owned();
            }
            if self.paused_at.take().is_some() {
                self.times = None;
            }
            return true;
        }
        if self.song.is_empty() {
            return false;
        }
        let age = now.saturating_duration_since(*self.paused_at.get_or_insert(now));
        match paused {
            DiscordPause::Hide => false,
            DiscordPause::Brief => age < Duration::from_secs(30),
            DiscordPause::Extended => age < Duration::from_secs(300),
            DiscordPause::Always => true,
        }
    }

    /// Keep the same start/end during ordinary progress. Seek and speed
    /// changes move the timestamps instead of publishing a clock every tick.
    pub(super) fn timeline(
        &mut self,
        pos: u64,
        length: u64,
        speed: f32,
        now: i64,
    ) -> Option<(i64, i64)> {
        let Some((elapsed, left)) = listening_time(pos, length, speed) else {
            self.times = None;
            return None;
        };
        let start = now.saturating_sub_unsigned(elapsed);
        let end = now.saturating_add_unsigned(left);
        if self
            .times
            .is_none_or(|(a, b)| a.abs_diff(start) >= 1_500 || b.abs_diff(end) >= 1_500)
        {
            self.times = Some((start, end));
        }
        self.times
    }
}
