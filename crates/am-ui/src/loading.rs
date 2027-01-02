//! The song that is being loaded. Whoever skips through many songs leaves most of
//! them before they are heard: only the last one is asked for, and what was going
//! on for the others ends.

use std::future::Future;
use std::time::{Duration, Instant};

use am_audio::error::EngineError;
use am_audio::{Event, Loudness, Rules, TrackSource};
use am_core::{SourceQuality, Track};
use tokio::sync::watch;

use crate::lang::{fill, tr};
use crate::{App, Message, SourceSlot, Task, Transport};

/// Another song chosen this soon after the last one may not be the final choice.
const HASTE: Duration = Duration::from_millis(1_500);
/// How long a choice made in haste has to last before its song is asked for.
const SETTLE: Duration = Duration::from_millis(350);
/// The waits before asking again a service that gave no time of its own.
const WAITS: [u64; 8] = [5, 10, 20, 40, 60, 60, 60, 60];
/// A longer wait than this is not kept in silence: playback stops and says why.
const LONGEST: Duration = Duration::from_secs(10 * 60);

/// Tells whether the song that something is made for is still the current one.
#[derive(Clone, Debug)]
pub struct Wanted {
    song: watch::Receiver<()>,
    request: Option<watch::Receiver<()>>,
}

impl Wanted {
    /// A new preparation cancels only the old one, even if both songs
    /// have the same IDs. Leaving the playing song still cancels both.
    pub(crate) fn for_request(mut self, active: &mut Option<watch::Sender<()>>) -> Self {
        let (sender, receiver) = watch::channel(());
        *active = Some(sender);
        self.request = Some(receiver);
        self
    }

    pub(crate) fn is_over(&self) -> bool {
        self.song.has_changed().is_err()
            || self
                .request
                .as_ref()
                .is_some_and(|r| r.has_changed().is_err())
    }

    /// These channels close when their owner leaves or replaces a request.
    async fn over(&mut self) {
        if let Some(request) = &mut self.request {
            tokio::select! {
                _ = self.song.changed() => {}
                _ = request.changed() => {}
            }
        } else {
            let _ = self.song.changed().await;
        }
    }

    /// Does `work`, or drops it without a message when the song is left.
    pub(crate) fn perform<A, F>(
        mut self,
        work: impl Future<Output = A> + Send + 'static,
        map: F,
    ) -> Task<Message>
    where
        A: Send + 'static,
        F: FnOnce(A) -> Message + Send + 'static,
    {
        Task::stream(futures_util::StreamExt::filter_map(
            futures_util::stream::once(async move {
                tokio::select! {
                    biased;
                    () = self.over() => None,
                    done = work => Some(map(done)),
                }
            }),
            std::future::ready,
        ))
    }

    /// Ends `source` when the song is left, for who reads it whole on a thread
    /// that nothing else can stop.
    pub(crate) fn guard(&self, source: Box<dyn TrackSource>) -> Box<dyn TrackSource> {
        Box::new(Guarded {
            source,
            wanted: self.clone(),
        })
    }
}

struct Guarded {
    source: Box<dyn TrackSource>,
    wanted: Wanted,
}

impl TrackSource for Guarded {
    fn describe(&self) -> String {
        self.source.describe()
    }

    fn quality(&self) -> SourceQuality {
        self.source.quality()
    }

    fn duration(&self) -> Option<Duration> {
        self.source.duration()
    }

    fn read(&mut self, out: &mut [u8]) -> am_audio::error::Result<usize> {
        if self.wanted.is_over() {
            return Err(EngineError::Source("not needed any more".into()));
        }
        self.source.read(out)
    }

    fn seek(&mut self, to: Duration) -> am_audio::error::Result<()> {
        self.source.seek(to)
    }

    fn is_exhausted(&self) -> bool {
        self.source.is_exhausted()
    }

    fn loudness(&self) -> Option<Loudness> {
        self.source.loudness()
    }

    fn rules(&self) -> Rules {
        self.source.rules()
    }
}

pub(crate) struct Loading {
    /// Dropped with the song: everything made for it ends.
    current: watch::Sender<()>,
    /// The current song was asked for and is not here yet.
    pending: bool,
    /// When Apple was last asked for a song.
    asked: Option<Instant>,
    /// Apple told not to ask before this moment.
    closed_until: Option<Instant>,
    /// When a song that was refused is asked for again.
    refused_until: Option<Instant>,
    /// Refusals in a row of a service that is too busy.
    refusals: usize,
}

impl Default for Loading {
    fn default() -> Self {
        Self {
            current: watch::channel(()).0,
            pending: false,
            asked: None,
            closed_until: None,
            refused_until: None,
            refusals: 0,
        }
    }
}

impl Loading {
    pub(crate) fn wanted(&self) -> Wanted {
        Wanted {
            song: self.current.subscribe(),
            request: None,
        }
    }

    /// Leaves the current song: what was being loaded for it ends.
    pub(crate) fn leave(&mut self) {
        self.current = watch::channel(()).0;
        self.pending = false;
    }

    /// Another song is asked for, in place of the current one.
    pub(crate) fn begin(&mut self) {
        self.leave();
        self.pending = true;
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending
    }

    /// Apple gave the song. Another answer for it would begin it again.
    pub(crate) fn answered(&mut self) {
        self.leave();
        self.closed_until = None;
        self.refused_until = None;
        self.refusals = 0;
    }

    /// How long Apple still has to be left alone.
    fn closed(&self, now: Instant) -> Duration {
        let until = self.closed_until;
        until.map_or(Duration::ZERO, |until| until.saturating_duration_since(now))
    }

    /// No song is asked for in advance soon after a refusal.
    pub(crate) fn is_refused(&self, now: Instant) -> bool {
        self.refused_until.is_some_and(|until| now < until)
    }

    /// Whether the songs after the current one can be asked for: whoever is
    /// skipping leaves them too, and the current one must not wait for them.
    pub(crate) fn may_look_ahead(&self, now: Instant) -> bool {
        let hasty = self
            .asked
            .is_some_and(|asked| now.duration_since(asked) < HASTE);
        !self.pending && !hasty && !self.is_refused(now)
    }

    /// How long to wait before asking Apple for a song chosen `now`.
    fn pause(&mut self, now: Instant) -> Duration {
        let last = self.asked.replace(now);
        let hasty = last.is_some_and(|last| now.duration_since(last) < HASTE);
        let settle = if hasty { SETTLE } else { Duration::ZERO };
        settle.max(self.closed(now))
    }

    /// Apple is too busy for the song. Returns when to ask again, or `None`
    /// after too many attempts.
    fn refused(&mut self, told: Option<Duration>, now: Instant) -> Option<Duration> {
        let wait = match told {
            Some(told) => told,
            None => Duration::from_secs(*WAITS.get(self.refusals)?),
        };
        if self.refusals >= WAITS.len() {
            return None;
        }
        self.refusals += 1;
        // Kept for any song, also when this one is given up.
        self.closed_until = told.map(|told| now + told);
        self.refused_until = Some(now + wait);
        (wait <= LONGEST).then_some(wait)
    }
}

impl App {
    /// Another song takes the place of the current one: that one is not heard
    /// any more, and nothing is prepared after it.
    pub(crate) fn leave_song(&mut self) {
        self.loading.begin();
        self.upcoming_song = None;
        self.handoffs.leave();
        self.mixing = None;
        self.drop_old_events();
    }

    /// Drain abandoned events before sending a new load. Reuse the existing
    /// history entry only for the direct retry of a manual Play Next.
    pub(crate) fn opening_source(&mut self, label: &str) -> bool {
        if self.handoffs.waiting() {
            self.drop_old_events();
        }
        let retry = self.handoffs.source_opened();
        if retry {
            self.listening_time.reopen(label);
        }
        self.lastfm.expect_deck(label.to_owned());
        retry
    }

    /// What the engine has already told of the song just left would be taken for
    /// news of the next one: its end would skip a song.
    fn drop_old_events(&mut self) {
        let told: Vec<Event> = {
            let events = self.services.events.lock();
            events.try_iter().collect()
        };
        for event in told {
            match event {
                Event::Warning(_) | Event::Error(_) => drop(self.apply_engine_event(event)),
                // The next song meets it again.
                Event::OutputFailed(reason) => {
                    tracing::warn!(%reason, "audio output unavailable");
                    self.error = Some(reason);
                }
                _ => {}
            }
        }
    }

    /// Asks Apple for `track`, `wait` from now at the earliest.
    pub(crate) fn load_online(&mut self, track: Track, wait: Duration) -> Task<Message> {
        let Some(apple) = self.services.apple.read().clone() else {
            return Task::none();
        };
        let closed = self.loading.closed(Instant::now());
        if closed > LONGEST {
            return self.give_up(&track);
        }
        if closed > SETTLE {
            self.tell_wait(&track);
        }
        let wait = wait.max(self.loading.pause(Instant::now()));
        let keys = self.services.key_source.clone();
        let ram_cache = self.services.ram_cache.clone();
        let preload_context = self.preload_context();
        let format = preload_context.format();
        let slot = SourceSlot::new();
        let source = slot.clone();
        let id = track.id.0.clone();
        let preloaded = self.preloader.take_for_playback(&id, &preload_context);
        let opened = async move {
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
            if let Some(entry) = preloaded {
                match entry.open_source().await {
                    Ok(opened) => {
                        source.put(Box::new(opened));
                        return Ok(());
                    }
                    Err(error) => {
                        tracing::debug!(song_id = %id, %error, "preloaded track open failed, retrying fresh");
                    }
                }
            }
            let opened = am_applemusic::AppleTrackSource::open(
                &apple,
                &id,
                keys,
                None,
                format,
                None,
                Some(ram_cache),
            );
            source.put(Box::new(opened.await?));
            Ok(())
        };
        let track = Box::new(track);
        self.loading.wanted().perform(opened, move |result| {
            use am_applemusic::AppleError;
            match result {
                Ok(()) => Message::TrackReady {
                    track,
                    source: slot,
                },
                Err(AppleError::Busy { retry_after, .. }) => {
                    Message::TrackRefused { track, retry_after }
                }
                Err(AppleError::SessionExpired) => Message::TrackFailed {
                    track,
                    error: tr(
                        "Apple no longer accepts your saved sign-in. Sign out in Settings, then sign in again.",
                    )
                    .into(),
                },
                Err(error) => Message::TrackFailed {
                    track,
                    error: error.to_string(),
                },
            }
        })
    }

    /// Apple was asked for too much. Going on to the next song would only ask for
    /// more: this one is tried again later, by itself.
    pub(crate) fn wait_for_apple(
        &mut self,
        track: Track,
        retry_after: Option<Duration>,
    ) -> Task<Message> {
        if self.now.as_ref().is_none_or(|now| now.id != track.id) {
            return Task::none();
        }
        let Some(wait) = self.loading.refused(retry_after, Instant::now()) else {
            return self.give_up(&track);
        };
        tracing::warn!(track_id = %track.id.0, ?wait, "Apple Music is busy, the song waits");
        self.tell_wait(&track);
        self.loading.begin();
        self.load_online(track, wait)
    }

    fn tell_wait(&mut self, track: &Track) {
        self.status = Some(fill(
            "Apple Music is receiving too many requests. {0} will start by itself shortly.",
            &[&track.title],
        ));
    }

    /// Stops until a song is chosen by hand, which is tried from the first wait on.
    fn give_up(&mut self, track: &Track) -> Task<Message> {
        tracing::warn!(track_id = %track.id.0, "Apple Music stays busy, playback stops");
        self.error = Some(fill(
            "Apple Music is receiving too many requests and can’t play {0} now. Try again in a few minutes.",
            &[&track.title],
        ));
        self.loading.refusals = 0;
        self.stop_playback();
        Task::none()
    }

    /// Pausing a song that is not here yet: it does not begin on its own later.
    /// Play asks for it again.
    pub(crate) fn stop_loading(&mut self) -> bool {
        let stops = self.loading.is_pending() && self.transport == Transport::Playing;
        if stops {
            self.loading.leave();
            self.status = None;
            self.transport = Transport::Idle;
        }
        stops
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_choice_made_in_haste_waits() {
        let mut loading = Loading::default();
        let begin = Instant::now();
        assert_eq!(loading.pause(begin), Duration::ZERO);
        let soon = begin + Duration::from_millis(200);
        assert_eq!(loading.pause(soon), SETTLE);
        assert_eq!(loading.pause(soon + HASTE), Duration::ZERO);
    }

    #[test]
    fn a_time_told_by_apple_holds_for_every_song() {
        let mut loading = Loading::default();
        let now = Instant::now();
        let told = Duration::from_secs(30);
        assert_eq!(loading.refused(Some(told), now), Some(told));
        loading.begin();
        let later = now + Duration::from_secs(10);
        assert_eq!(loading.pause(later), Duration::from_secs(20));
        loading.answered();
        assert_eq!(loading.closed(later), Duration::ZERO);
        assert_eq!(loading.refused(Some(LONGEST * 2), now), None);
    }

    #[test]
    fn a_busy_service_is_asked_less_and_less_and_not_forever() {
        let mut loading = Loading::default();
        let now = Instant::now();
        let mut waits = Vec::new();
        while let Some(wait) = loading.refused(None, now) {
            waits.push(wait.as_secs());
        }
        assert_eq!(waits, WAITS);
        // Another song is still tried at once.
        assert_eq!(loading.pause(now), Duration::ZERO);
    }

    #[tokio::test]
    async fn replacing_a_transition_stops_just_that_job() {
        let mut loading = Loading::default();
        let playback = loading.wanted();
        let mut request = None;
        let stale = loading.wanted().for_request(&mut request);
        let (sender, mut messages) = tokio::sync::mpsc::unbounded_channel();
        stale
            .clone()
            .perform(std::future::pending::<()>(), |()| Message::Next)
            .spawn(sender);
        tokio::task::yield_now().await;

        let current = loading.wanted().for_request(&mut request);
        assert!(stale.is_over());
        assert!(!current.is_over());
        assert!(!playback.is_over());
        assert!(
            tokio::time::timeout(Duration::from_secs(2), messages.recv())
                .await
                .unwrap()
                .is_none()
        );

        loading.leave();
        assert!(current.is_over() && playback.is_over());
    }

    #[tokio::test]
    async fn what_was_made_for_a_song_ends_with_it() {
        let mut loading = Loading::default();
        let (sender, mut messages) = tokio::sync::mpsc::unbounded_channel();
        let left = loading.wanted();
        left.clone()
            .perform(std::future::pending::<()>(), |()| Message::Next)
            .spawn(sender.clone());
        tokio::task::yield_now().await;
        loading.begin();
        assert!(left.is_over());
        let wanted = loading.wanted();
        assert!(!wanted.is_over());
        wanted
            .perform(async {}, |()| Message::Previous)
            .spawn(sender);
        assert!(matches!(messages.recv().await, Some(Message::Previous)));
        // The channel closes: the other one is not waiting any more.
        assert!(messages.recv().await.is_none());
    }

    #[tokio::test]
    async fn skipping_asks_for_no_song_in_advance() {
        let (mut app, _) = App::new(crate::glass::preview_tests::services().await);
        *app.services.apple.write() = Some(std::sync::Arc::new(
            am_applemusic::AppleClient::new(Default::default()).expect("client"),
        ));
        app.services.config.lock().apple_music.preload_count = 2;
        app.queue = ["1", "2", "3", "4", "5", "6"]
            .map(|id| crate::account_sync_tests::track(id, "Song", 45_000))
            .to_vec();
        for index in 0..3 {
            app.queue_index = index;
            drop(app.play(app.queue[index].clone()));
            assert_eq!(app.preloader.stats().window, 0);
            app.sync_preloader();
            assert_eq!(app.preloader.stats().window, 0);
        }
        // It is here, but the listener may still be looking for another one.
        app.loading.answered();
        app.sync_preloader();
        assert_eq!(app.preloader.stats().window, 0);
        app.loading.asked = None;
        app.sync_preloader();
        assert_eq!(app.preloader.stats().window, 2);
        // The next choice leaves what was going on for the songs after it.
        app.queue_index = 3;
        drop(app.play(app.queue[3].clone()));
        assert_eq!(app.preloader.stats().window, 0);
        app.services.engine.shutdown();
    }
}
