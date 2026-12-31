//! Two-tier upcoming track preloader with bounded concurrency, TTL and RAM budget.
//!
//! - **Hot (`N+1`)**: resolved manifest, primed FairPlay keys, clear init segment and
//!   the first 1–3 decrypted media segments (~10–15s) held in RAM, ready for probing
//!   into the audio engine without waiting on the network.
//! - **Warm (`N+2..=N+5`)**: resolved manifest, primed keys and clear init segment only.
//!
//! In-flight tasks are cancelled immediately via a cooperative [`CancellationToken`] on
//! skip, shuffle, repeat, format or queue changes. Network fetches are capped at
//! [`MAX_CONCURRENT_PRELOADS`] permits so active playback is never starved or throttled.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use am_core::{AudioFormat, SourceQuality};
use chrono::NaiveDateTime;
use parking_lot::Mutex;
use tokio::sync::{watch, Semaphore};

use crate::client::AppleClient;
use crate::error::{AppleError, Result};
use crate::key_source::KeySource;
use crate::stream::{self, RamCachePolicy, StreamPlan};
use crate::track::AppleTrackSource;

/// Maximum concurrent preload network tasks.
pub const MAX_CONCURRENT_PRELOADS: usize = 2;
/// Global RAM budget for all cached preload entries (strictly <= 150 MB).
pub const MAX_CACHE_BYTES: usize = 150_000_000;
/// Maximum RAM dedicated to decrypted segments inside a single Hot entry.
pub const MAX_HOT_ENTRY_BYTES: usize = 32 * 1024 * 1024;
/// Upper bound for cached signed URLs and FairPlay keys.
pub const MAX_TTL: Duration = Duration::from_secs(20 * 60);
/// Default cooldown after a 429 / FairPlay `-1002` response without `Retry-After`.
const DEFAULT_BUSY_BACKOFF: Duration = Duration::from_secs(30);
/// Target buffered audio duration for Hot tier (first 1–3 segments, ~10–15s).
const HOT_TARGET_SECS: f64 = 10.0;
const MIN_HOT_SEGMENTS: usize = 1;
const MAX_HOT_SEGMENTS: usize = 3;
/// Maximum number of upcoming tracks allowed by configuration.
pub const MAX_PRELOAD_COUNT: usize = 5;

/// Cooperative cancellation token backed by `tokio::sync::watch` (zero extra deps).
#[derive(Clone)]
pub struct CancellationToken {
    tx: Arc<watch::Sender<bool>>,
    rx: watch::Receiver<bool>,
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancellationToken {
    pub fn new() -> Self {
        let (tx, rx) = watch::channel(false);
        Self {
            tx: Arc::new(tx),
            rx,
        }
    }

    /// Signals cancellation to all waiters immediately.
    pub fn cancel(&self) {
        self.tx.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.rx.borrow()
    }

    /// Completes once [`Self::cancel`] has been called.
    pub async fn cancelled(&self) {
        let mut rx = self.rx.clone();
        while !*rx.borrow() {
            if rx.changed().await.is_err() {
                return;
            }
        }
    }
}

/// Preload cache tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PreloadTier {
    /// Metadata, resolved URL/manifest, primed keys and init segment only.
    Warm,
    /// Warm plus the first 1–3 decrypted media segments (~10–15s) in RAM.
    Hot,
}

/// One requested track in the upcoming window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreloadRequest {
    pub song_id: String,
    pub tier: PreloadTier,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    song_id: String,
    format: u8,
}

impl CacheKey {
    fn new(song_id: String, format: AudioFormat) -> Self {
        let format = match format {
            AudioFormat::Normal => 0,
            AudioFormat::Lossless => 1,
            AudioFormat::HiRes => 2,
            AudioFormat::Dolby => 3,
        };
        Self { song_id, format }
    }
}

/// A cached preload asset taken for immediate playback.
pub struct PreloadedEntry {
    pub song_id: String,
    pub format: AudioFormat,
    pub tier: PreloadTier,
    plan: Arc<StreamPlan>,
    hot_segments: Vec<Arc<Vec<u8>>>,
    pub fetched_at: Instant,
    pub ttl: Duration,
}

impl PreloadedEntry {
    /// Declared quality of the resolved rendition.
    pub fn quality(&self) -> SourceQuality {
        self.plan.quality()
    }

    /// Opens an [`AppleTrackSource`] directly from the preloaded plan and segments.
    /// For Hot entries, probing and the first 1–3 segments come straight from RAM.
    pub async fn open_source(self) -> Result<AppleTrackSource> {
        let runtime = tokio::runtime::Handle::current();
        let handle = self
            .plan
            .open_at_with_prefetched(0, self.hot_segments, None)
            .await?;
        Ok(AppleTrackSource::from_handle(
            handle,
            &self.song_id,
            runtime,
        ))
    }
}

/// Snapshot of cache counters for diagnostics and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PreloadStats {
    pub entries: usize,
    pub hot_entries: usize,
    pub warm_entries: usize,
    pub total_bytes: usize,
    pub in_flight: usize,
    /// Songs asked for in advance.
    pub window: usize,
}

struct CachedAsset {
    tier: PreloadTier,
    plan: Arc<StreamPlan>,
    hot_segments: Vec<Arc<Vec<u8>>>,
    fetched_at: Instant,
    ttl: Duration,
    last_used: Instant,
    byte_size: usize,
}

impl CachedAsset {
    fn is_expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.fetched_at) >= self.ttl
    }

    fn recompute_bytes(&mut self) {
        let segments_bytes: usize = self.hot_segments.iter().map(|seg| seg.len()).sum();
        self.byte_size = self
            .plan
            .estimated_metadata_bytes()
            .saturating_add(segments_bytes);
    }

    fn into_preloaded(self, song_id: String, format: AudioFormat) -> PreloadedEntry {
        PreloadedEntry {
            song_id,
            format,
            tier: self.tier,
            plan: self.plan,
            hot_segments: self.hot_segments,
            fetched_at: self.fetched_at,
            ttl: self.ttl,
        }
    }
}

struct PreloadState {
    entries: HashMap<CacheKey, CachedAsset>,
    total_bytes: usize,
    active_window: Vec<PreloadRequest>,
    active_format: Option<AudioFormat>,
    generation: CancellationToken,
    in_flight: usize,
    backoff_until: Option<Instant>,
    max_cache_bytes: usize,
    max_hot_entry_bytes: usize,
    max_ttl: Duration,
}

impl PreloadState {
    fn new(max_cache_bytes: usize, max_hot_entry_bytes: usize, max_ttl: Duration) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            active_window: Vec::new(),
            active_format: None,
            generation: CancellationToken::new(),
            in_flight: 0,
            backoff_until: None,
            max_cache_bytes,
            max_hot_entry_bytes,
            max_ttl: max_ttl.min(MAX_TTL),
        }
    }

    fn remove_entry(&mut self, key: &CacheKey) -> Option<CachedAsset> {
        let removed = self.entries.remove(key)?;
        self.total_bytes = self.total_bytes.saturating_sub(removed.byte_size);
        Some(removed)
    }

    fn purge_expired(&mut self, now: Instant) {
        let expired: Vec<CacheKey> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.is_expired(now))
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired {
            let _ = self.remove_entry(&key);
        }
    }

    fn retain_window(&mut self, keep: &HashSet<&str>, format: AudioFormat) {
        let wanted_format = CacheKey::new(String::new(), format).format;
        let drop_keys: Vec<CacheKey> = self
            .entries
            .keys()
            .filter(|key| key.format != wanted_format || !keep.contains(key.song_id.as_str()))
            .cloned()
            .collect();
        for key in drop_keys {
            let _ = self.remove_entry(&key);
        }
    }

    fn insert_or_replace(&mut self, key: CacheKey, entry: CachedAsset, now: Instant) {
        self.purge_expired(now);
        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size);
        }
        self.total_bytes = self.total_bytes.saturating_add(entry.byte_size);
        let protected = (entry.tier == PreloadTier::Hot).then(|| key.clone());
        self.entries.insert(key, entry);
        self.evict_to_budget(protected.as_ref());
    }

    fn evict_to_budget(&mut self, protected: Option<&CacheKey>) {
        while self.total_bytes > self.max_cache_bytes {
            // Prefer evicting Warm entries by oldest `last_used` first so N+1 Hot survives.
            let warm_victim = self
                .entries
                .iter()
                .filter(|(key, entry)| entry.tier == PreloadTier::Warm && Some(*key) != protected)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());
            if let Some(victim) = warm_victim {
                let _ = self.remove_entry(&victim);
                continue;
            }
            // Otherwise drop decrypted segments from the oldest non-protected Hot entry.
            let hot_victim = self
                .entries
                .iter()
                .filter(|(key, _)| Some(*key) != protected)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());
            if let Some(victim) = hot_victim {
                if let Some(entry) = self.entries.get_mut(&victim) {
                    if !entry.hot_segments.is_empty() {
                        self.total_bytes = self.total_bytes.saturating_sub(entry.byte_size);
                        entry.hot_segments.clear();
                        entry.tier = PreloadTier::Warm;
                        entry.recompute_bytes();
                        self.total_bytes = self.total_bytes.saturating_add(entry.byte_size);
                        continue;
                    }
                }
                let _ = self.remove_entry(&victim);
                continue;
            }
            // Only the protected entry remains. If even it exceeds the budget,
            // drop its buffered segments while preserving the Warm plan if possible.
            if let Some(key) = protected {
                if let Some(entry) = self.entries.get_mut(key) {
                    if !entry.hot_segments.is_empty() {
                        let drop_bytes =
                            entry.hot_segments.pop().map_or(0, |segment| segment.len());
                        entry.byte_size = entry.byte_size.saturating_sub(drop_bytes);
                        self.total_bytes = self.total_bytes.saturating_sub(drop_bytes);
                        if entry.hot_segments.is_empty() {
                            entry.tier = PreloadTier::Warm;
                        }
                        continue;
                    }
                }
                let _ = self.remove_entry(key);
            }
            break;
        }
    }
}

/// Manages background 2-tier preloading for the upcoming queue window.
#[derive(Clone)]
pub struct PreloadManager {
    state: Arc<Mutex<PreloadState>>,
    semaphore: Arc<Semaphore>,
}

impl Default for PreloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl PreloadManager {
    pub fn new() -> Self {
        Self::with_limits(MAX_CACHE_BYTES, MAX_HOT_ENTRY_BYTES, MAX_TTL)
    }

    /// Creates a manager with explicit RAM/TTL bounds (used by tests and tuning).
    pub fn with_limits(
        max_cache_bytes: usize,
        max_hot_entry_bytes: usize,
        max_ttl: Duration,
    ) -> Self {
        Self {
            state: Arc::new(Mutex::new(PreloadState::new(
                max_cache_bytes,
                max_hot_entry_bytes,
                max_ttl,
            ))),
            semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_PRELOADS)),
        }
    }

    /// Cancels all in-flight preload tasks immediately without dropping fresh cache entries.
    /// The window is forgotten, so that the next one is asked for even if it is the same.
    pub fn cancel_in_flight(&self) {
        let mut state = self.state.lock();
        state.generation.cancel();
        state.generation = CancellationToken::new();
        state.active_window.clear();
    }

    /// Cancels all in-flight tasks and clears every cached plan and segment.
    pub fn clear(&self) {
        let mut state = self.state.lock();
        state.generation.cancel();
        state.generation = CancellationToken::new();
        state.entries.clear();
        state.total_bytes = 0;
        state.active_window.clear();
        state.active_format = None;
    }

    /// Returns the tier and declared quality of a fresh cached entry, if present.
    pub fn peek(&self, song_id: &str, format: AudioFormat) -> Option<(PreloadTier, SourceQuality)> {
        let now = Instant::now();
        let mut state = self.state.lock();
        state.purge_expired(now);
        let key = CacheKey::new(song_id.to_owned(), format);
        let entry = state.entries.get_mut(&key)?;
        entry.last_used = now;
        Some((entry.tier, entry.plan.quality()))
    }

    /// Removes and returns a fresh cached asset for immediate playback.
    pub fn take_for_playback(&self, song_id: &str, format: AudioFormat) -> Option<PreloadedEntry> {
        let now = Instant::now();
        let mut state = self.state.lock();
        state.purge_expired(now);
        let key = CacheKey::new(song_id.to_owned(), format);
        let entry = state.remove_entry(&key)?;
        Some(entry.into_preloaded(key.song_id, format))
    }

    /// Current cache counters.
    pub fn stats(&self) -> PreloadStats {
        let now = Instant::now();
        let mut state = self.state.lock();
        state.purge_expired(now);
        let mut hot_entries = 0;
        let mut warm_entries = 0;
        for entry in state.entries.values() {
            match entry.tier {
                PreloadTier::Hot => hot_entries += 1,
                PreloadTier::Warm => warm_entries += 1,
            }
        }
        PreloadStats {
            entries: state.entries.len(),
            hot_entries,
            warm_entries,
            total_bytes: state.total_bytes,
            in_flight: state.in_flight,
            window: state.active_window.len(),
        }
    }

    /// Synchronizes the preloader with the current upcoming queue window.
    ///
    /// Cancels in-flight tasks immediately whenever the window or format changes,
    /// evicts entries outside the new window, promotes surviving Warm entries to Hot
    /// without re-resolving manifests/keys, and schedules missing fetches capped by
    /// `Semaphore(2)`.
    pub fn sync_window(
        &self,
        window: &[PreloadRequest],
        format: AudioFormat,
        client: Arc<AppleClient>,
        keys: Arc<dyn KeySource>,
        ram_cache: Option<Arc<RamCachePolicy>>,
    ) {
        let mut deduped: Vec<PreloadRequest> =
            Vec::with_capacity(window.len().min(MAX_PRELOAD_COUNT));
        let mut seen: HashSet<&str> = HashSet::new();
        for request in window {
            if deduped.len() >= MAX_PRELOAD_COUNT {
                break;
            }
            if crate::radio::is_radio(&request.song_id) {
                continue;
            }
            if seen.insert(request.song_id.as_str()) {
                deduped.push(request.clone());
            }
        }

        if deduped.is_empty() {
            self.clear();
            return;
        }

        let now = Instant::now();
        let (token, jobs, max_hot_entry_bytes, max_ttl) = {
            let mut state = self.state.lock();
            state.purge_expired(now);
            let same_window = state.active_format == Some(format) && state.active_window == deduped;
            if same_window {
                return;
            }
            // Window or format changed: cancel previous in-flight work immediately.
            state.generation.cancel();
            state.generation = CancellationToken::new();
            state.active_window = deduped.clone();
            state.active_format = Some(format);

            let keep: HashSet<&str> = deduped.iter().map(|req| req.song_id.as_str()).collect();
            state.retain_window(&keep, format);

            if state.backoff_until.is_some_and(|until| now < until) {
                return;
            }

            let mut jobs: Vec<(PreloadRequest, Option<Arc<StreamPlan>>, Instant, Duration)> =
                Vec::new();
            for req in &deduped {
                let key = CacheKey::new(req.song_id.clone(), format);
                let mut byte_delta: Option<(usize, usize)> = None;
                match state.entries.get_mut(&key) {
                    Some(existing) if existing.tier >= req.tier => {
                        existing.last_used = now;
                        // If a Hot entry moved back to Warm (e.g. queue insertion), shed
                        // its buffered segments so RAM stays focused on N+1.
                        if existing.tier == PreloadTier::Hot && req.tier == PreloadTier::Warm {
                            let old_bytes = existing.byte_size;
                            existing.hot_segments.clear();
                            existing.tier = PreloadTier::Warm;
                            existing.recompute_bytes();
                            byte_delta = Some((old_bytes, existing.byte_size));
                        }
                    }
                    Some(existing) => {
                        // Promote Warm -> Hot reusing the already resolved manifest & keys.
                        existing.last_used = now;
                        jobs.push((
                            req.clone(),
                            Some(existing.plan.clone()),
                            existing.fetched_at,
                            existing.ttl,
                        ));
                    }
                    None => {
                        jobs.push((req.clone(), None, now, state.max_ttl));
                    }
                }
                if let Some((old_bytes, new_bytes)) = byte_delta {
                    state.total_bytes = state
                        .total_bytes
                        .saturating_sub(old_bytes)
                        .saturating_add(new_bytes);
                }
            }
            (
                state.generation.clone(),
                jobs,
                state.max_hot_entry_bytes,
                state.max_ttl,
            )
        };

        for (req, existing_plan, fetched_at, existing_ttl) in jobs {
            let state = self.state.clone();
            let semaphore = self.semaphore.clone();
            let token = token.clone();
            let client = client.clone();
            let keys = keys.clone();
            let ram_cache = ram_cache.clone();
            tokio::spawn(async move {
                let _permit = tokio::select! {
                    biased;
                    () = token.cancelled() => return,
                    permit = semaphore.acquire() => match permit {
                        Ok(permit) => permit,
                        Err(_) => return,
                    },
                };
                if token.is_cancelled() {
                    return;
                }
                {
                    let mut guard = state.lock();
                    guard.in_flight += 1;
                }
                struct InFlightGuard(Arc<Mutex<PreloadState>>);
                impl Drop for InFlightGuard {
                    fn drop(&mut self) {
                        let mut guard = self.0.lock();
                        guard.in_flight = guard.in_flight.saturating_sub(1);
                    }
                }
                let _in_flight = InFlightGuard(state.clone());

                let resolved = match existing_plan {
                    Some(plan) => Ok((plan, fetched_at, existing_ttl)),
                    None => {
                        let work = async {
                            let http = client.http_client();
                            let resolved =
                                stream::resolve_playlist(&client, keys, &req.song_id, None, format)
                                    .await?;
                            if resolved.live.is_some() {
                                return Err(AppleError::NoRendition("live stream".into()));
                            }
                            let plan = StreamPlan::from_resolved(http, resolved, ram_cache);
                            let ttl = derive_ttl(&plan, max_ttl);
                            if ttl.is_zero() {
                                return Err(AppleError::Manifest(
                                    "signed URL already expired".into(),
                                ));
                            }
                            Ok::<_, AppleError>((plan, Instant::now(), ttl))
                        };
                        tokio::select! {
                            biased;
                            () = token.cancelled() => return,
                            result = work => result,
                        }
                    }
                };

                let (plan, fetched_at, ttl) = match resolved {
                    Ok(ok) => ok,
                    Err(AppleError::Busy { retry_after, .. }) => {
                        let wait = retry_after.unwrap_or(DEFAULT_BUSY_BACKOFF);
                        let mut guard = state.lock();
                        guard.backoff_until = Some(Instant::now() + wait);
                        tracing::warn!(
                            song_id = %req.song_id,
                            ?wait,
                            "preloader backing off after busy response"
                        );
                        return;
                    }
                    Err(error) => {
                        tracing::debug!(song_id = %req.song_id, %error, "preload resolve failed");
                        return;
                    }
                };

                let mut hot_segments = Vec::new();
                let mut tier = PreloadTier::Warm;
                if req.tier == PreloadTier::Hot {
                    let count = hot_segment_target(plan.segments());
                    let mut seg_bytes = 0usize;
                    for index in 0..count {
                        let fetched = tokio::select! {
                            biased;
                            () = token.cancelled() => return,
                            seg = plan.clear_segment(index) => seg,
                        };
                        match fetched {
                            Ok(bytes) => {
                                if seg_bytes.saturating_add(bytes.len()) > max_hot_entry_bytes {
                                    break;
                                }
                                seg_bytes += bytes.len();
                                hot_segments.push(bytes);
                            }
                            Err(AppleError::Busy { retry_after, .. }) => {
                                let wait = retry_after.unwrap_or(DEFAULT_BUSY_BACKOFF);
                                let mut guard = state.lock();
                                guard.backoff_until = Some(Instant::now() + wait);
                                tracing::warn!(
                                    song_id = %req.song_id,
                                    ?wait,
                                    "preloader segment fetch throttled"
                                );
                                break;
                            }
                            Err(error) => {
                                tracing::debug!(
                                    song_id = %req.song_id,
                                    segment = index,
                                    %error,
                                    "preload hot segment failed"
                                );
                                break;
                            }
                        }
                    }
                    if !hot_segments.is_empty() {
                        tier = PreloadTier::Hot;
                    }
                }

                if token.is_cancelled() {
                    return;
                }
                let now = Instant::now();
                let mut guard = state.lock();
                if guard.active_format != Some(format)
                    || !guard
                        .active_window
                        .iter()
                        .any(|item| item.song_id == req.song_id)
                {
                    return;
                }
                // Respect the active tier if the queue shifted while we waited.
                let desired = guard
                    .active_window
                    .iter()
                    .find(|item| item.song_id == req.song_id)
                    .map_or(PreloadTier::Warm, |item| item.tier);
                if desired == PreloadTier::Warm {
                    hot_segments.clear();
                    tier = PreloadTier::Warm;
                }
                let mut entry = CachedAsset {
                    tier,
                    plan,
                    hot_segments,
                    fetched_at,
                    ttl,
                    last_used: now,
                    byte_size: 0,
                };
                if entry.is_expired(now) {
                    return;
                }
                entry.recompute_bytes();
                let key = CacheKey::new(req.song_id, format);
                guard.insert_or_replace(key, entry, now);
            });
        }
    }
}

/// Computes how many initial segments to fetch for Hot tier (1–3 segments, ~10–15s).
fn hot_segment_target(segments: &[crate::manifest::Segment]) -> usize {
    if segments.is_empty() {
        return 0;
    }
    let mut elapsed = 0.0;
    let mut count = 0usize;
    for seg in segments.iter().take(MAX_HOT_SEGMENTS) {
        count += 1;
        elapsed += seg.duration.unwrap_or(0.0).max(0.0);
        if count >= MIN_HOT_SEGMENTS && elapsed >= HOT_TARGET_SECS {
            break;
        }
    }
    count
}

/// Computes the effective cache TTL, capped at `max_ttl` (<= 20 minutes).
fn derive_ttl(plan: &StreamPlan, max_ttl: Duration) -> Duration {
    let cap = max_ttl.min(MAX_TTL);
    let now = SystemTime::now();
    let mut earliest = url_expiry_remaining(plan.media_base(), now);
    if let Some(first) = plan.segments().first() {
        if let Ok(seg_url) = url::Url::parse(&first.uri) {
            if let Some(rem) = url_expiry_remaining(&seg_url, now) {
                earliest = Some(earliest.map_or(rem, |prev| prev.min(rem)));
            }
        }
    }
    earliest.map_or(cap, |rem| rem.min(cap))
}

/// Extracts remaining lifetime from common signed URL expiry parameters.
fn url_expiry_remaining(url: &url::Url, now: SystemTime) -> Option<Duration> {
    let now_secs = now.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let mut amz_date: Option<u64> = None;
    let mut amz_expires: Option<u64> = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "exp" | "Expires" => {
                if let Ok(epoch) = value.parse::<u64>() {
                    return Some(Duration::from_secs(epoch.saturating_sub(now_secs)));
                }
            }
            "X-Amz-Date" => {
                amz_date = NaiveDateTime::parse_from_str(value.as_ref(), "%Y%m%dT%H%M%SZ")
                    .ok()
                    .map(|dt| dt.and_utc().timestamp().max(0) as u64);
            }
            "X-Amz-Expires" => {
                amz_expires = value.parse::<u64>().ok();
            }
            _ => {}
        }
    }
    if let (Some(date), Some(ttl)) = (amz_date, amz_expires) {
        let expires_at = date.saturating_add(ttl);
        return Some(Duration::from_secs(expires_at.saturating_sub(now_secs)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Segment;
    use am_auth::fps::ContentKey;
    use am_core::{ChannelLayout, Codec, SampleKind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct TestKeys;

    #[async_trait::async_trait]
    impl KeySource for TestKeys {
        async fn key(&self, _adam_id: &str, _uri: &str) -> Result<ContentKey> {
            Err(AppleError::KeySource("no key needed".into()))
        }

        fn describe(&self) -> String {
            "test".into()
        }
    }

    fn fake_plan(url: &str, seg_durations: &[f64]) -> Arc<StreamPlan> {
        let segments = seg_durations
            .iter()
            .enumerate()
            .map(|(i, dur)| Segment {
                uri: format!("{url}/seg{i}.mp4"),
                range: None,
                duration: Some(*dur),
                key: None,
            })
            .collect();
        let resolved = stream::ResolvedPlaylist {
            prepared: crate::fetch::PreparedPlaylist {
                quality: SourceQuality::new(
                    Codec::Alac,
                    SampleKind::S24,
                    48_000,
                    ChannelLayout::Stereo,
                ),
                media: crate::manifest::MediaPlaylist {
                    segments,
                    keys: Vec::new(),
                    map: None,
                    map_range: None,
                    sequence: 0,
                    ended: true,
                },
                media_base: url::Url::parse(url).expect("url"),
                init: vec![0u8; 16],
                tencs: HashMap::new(),
                duration: Duration::from_secs(30),
            },
            adam_id: "1".into(),
            keys: Arc::new(TestKeys),
            plain_file_url: None,
            live: None,
        };
        StreamPlan::from_resolved(reqwest::Client::new(), resolved, None)
    }

    fn fake_entry(url: &str, tier: PreloadTier, seg_bytes: usize, ttl: Duration) -> CachedAsset {
        let hot_segments = if tier == PreloadTier::Hot {
            vec![Arc::new(vec![7u8; seg_bytes])]
        } else {
            Vec::new()
        };
        let mut entry = CachedAsset {
            tier,
            plan: fake_plan(url, &[6.0, 6.0]),
            hot_segments,
            fetched_at: Instant::now(),
            ttl,
            last_used: Instant::now(),
            byte_size: 0,
        };
        entry.recompute_bytes();
        entry
    }

    #[test]
    fn hot_segment_target_covers_10_to_15_seconds_capped_at_three() {
        let four_sec = [4.0, 4.0, 4.0, 4.0].map(|d| Segment {
            uri: "s".into(),
            range: None,
            duration: Some(d),
            key: None,
        });
        assert_eq!(hot_segment_target(&four_sec), 3);

        let seven_sec = [7.0, 7.0, 7.0].map(|d| Segment {
            uri: "s".into(),
            range: None,
            duration: Some(d),
            key: None,
        });
        assert_eq!(hot_segment_target(&seven_sec), 2);

        let twelve_sec = [12.0, 12.0].map(|d| Segment {
            uri: "s".into(),
            range: None,
            duration: Some(d),
            key: None,
        });
        assert_eq!(hot_segment_target(&twelve_sec), 1);
    }

    #[test]
    fn url_expiry_is_respected_and_clamped_to_20_minutes() {
        let now = SystemTime::now();
        let now_secs = now.duration_since(UNIX_EPOCH).expect("epoch").as_secs();
        let short = url::Url::parse(&format!("https://cdn.test/m.m3u8?exp={}", now_secs + 120))
            .expect("url");
        let rem = url_expiry_remaining(&short, now).expect("rem");
        assert!(rem <= Duration::from_secs(120) && rem >= Duration::from_secs(118));

        let expired = url::Url::parse(&format!("https://cdn.test/m.m3u8?Expires={}", now_secs - 5))
            .expect("url");
        assert_eq!(url_expiry_remaining(&expired, now), Some(Duration::ZERO));

        let long_plan = fake_plan(
            &format!("https://cdn.test/m.m3u8?exp={}", now_secs + 7200),
            &[6.0],
        );
        assert_eq!(derive_ttl(&long_plan, MAX_TTL), MAX_TTL);
    }

    #[test]
    fn lru_budget_evicts_warm_before_hot_and_expires_old_entries() {
        let mut state = PreloadState::new(300, 250, Duration::from_secs(60));
        let t0 = Instant::now();
        let mut warm1 = fake_entry(
            "https://cdn.test/w1",
            PreloadTier::Warm,
            0,
            Duration::from_secs(60),
        );
        warm1.last_used = t0;
        let mut warm2 = fake_entry(
            "https://cdn.test/w2",
            PreloadTier::Warm,
            0,
            Duration::from_secs(60),
        );
        warm2.last_used = t0 + Duration::from_secs(1);
        let mut hot = fake_entry(
            "https://cdn.test/h",
            PreloadTier::Hot,
            120,
            Duration::from_secs(60),
        );
        hot.last_used = t0;

        let wk1 = CacheKey::new("w1".into(), AudioFormat::Lossless);
        let wk2 = CacheKey::new("w2".into(), AudioFormat::Lossless);
        let hk = CacheKey::new("h".into(), AudioFormat::Lossless);

        state.insert_or_replace(wk1.clone(), warm1, t0);
        state.insert_or_replace(wk2.clone(), warm2, t0);
        state.insert_or_replace(hk.clone(), hot, t0);
        assert!(state.total_bytes <= 300, "total={}", state.total_bytes);
        assert!(state.entries.contains_key(&hk), "Hot N+1 must survive");
        assert!(
            !state.entries.contains_key(&wk1),
            "oldest Warm evicted first"
        );

        // Expired entries are purged on access.
        let mut short = fake_entry(
            "https://cdn.test/exp",
            PreloadTier::Warm,
            0,
            Duration::from_millis(5),
        );
        short.fetched_at = t0;
        let ek = CacheKey::new("exp".into(), AudioFormat::Lossless);
        state.insert_or_replace(ek.clone(), short, t0);
        state.purge_expired(t0 + Duration::from_secs(1));
        assert!(!state.entries.contains_key(&ek));
    }

    #[tokio::test]
    async fn cancellation_token_wakes_immediately() {
        let token = CancellationToken::new();
        let waiter = token.clone();
        let task = tokio::spawn(async move {
            waiter.cancelled().await;
            true
        });
        token.cancel();
        let done = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("cancel must not hang")
            .expect("join");
        assert!(done);
        assert!(token.is_cancelled());
    }

    #[tokio::test]
    async fn sync_window_respects_semaphore_2_and_two_tier_fetching() {
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let seg_hits = Arc::new(AtomicUsize::new(0));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let addr = listener.local_addr().expect("addr");
        let active_srv = active.clone();
        let max_active_srv = max_active.clone();
        let seg_hits_srv = seg_hits.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let active_c = active_srv.clone();
                let max_active_c = max_active_srv.clone();
                let seg_hits_c = seg_hits_srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let Ok(n) = socket.read(&mut buf).await else {
                        return;
                    };
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let raw_path = req.split_whitespace().nth(1).unwrap_or_default();
                    let path = raw_path.split('?').next().unwrap_or(raw_path).to_string();
                    let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active_c.fetch_max(cur, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(40)).await;

                    let (status, ctype, body) = if path.starts_with("/v1/catalog/") {
                        let id = path.split('/').next_back().unwrap_or("1");
                        let body = serde_json::json!({"data": [{
                            "id": id,
                            "type": "songs",
                            "attributes": {"extendedAssetUrls": {
                                "enhancedHls": format!("http://{addr}/master-{id}.m3u8")
                            }}
                        }]})
                        .to_string()
                        .into_bytes();
                        ("200 OK", "application/json", body)
                    } else if path.starts_with("/master-") {
                        let id = path
                            .trim_start_matches("/master-")
                            .trim_end_matches(".m3u8");
                        let body = format!(
                            "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio-alac-stereo-48000-16\"\n#EXT-X-STREAM-INF:BANDWIDTH=128000,AUDIO=\"audio-alac-stereo-48000-16\"\nmedia-{id}.m3u8\n"
                        )
                        .into_bytes();
                        ("200 OK", "application/vnd.apple.mpegurl", body)
                    } else if path.starts_with("/media-") {
                        let id = path.trim_start_matches("/media-").trim_end_matches(".m3u8");
                        let body = format!(
                            "#EXTM3U\n#EXTINF:6.0,\nseg-{id}-0.mp4\n#EXTINF:6.0,\nseg-{id}-1.mp4\n#EXTINF:6.0,\nseg-{id}-2.mp4\n"
                        )
                        .into_bytes();
                        ("200 OK", "application/vnd.apple.mpegurl", body)
                    } else if path.starts_with("/seg-") {
                        seg_hits_c.fetch_add(1, Ordering::SeqCst);
                        ("200 OK", "application/octet-stream", b"clear-seg".to_vec())
                    } else {
                        ("404 Not Found", "text/plain", b"missing".to_vec())
                    };
                    active_c.fetch_sub(1, Ordering::SeqCst);
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                });
            }
        });

        let client = Arc::new(
            AppleClient::new(crate::ClientConfig {
                host: format!("http://{addr}"),
                ..Default::default()
            })
            .expect("client"),
        );
        let manager = PreloadManager::new();
        let window = vec![
            PreloadRequest {
                song_id: "1".into(),
                tier: PreloadTier::Hot,
            },
            PreloadRequest {
                song_id: "2".into(),
                tier: PreloadTier::Warm,
            },
            PreloadRequest {
                song_id: "3".into(),
                tier: PreloadTier::Warm,
            },
        ];
        manager.sync_window(
            &window,
            AudioFormat::Lossless,
            client.clone(),
            Arc::new(TestKeys),
            None,
        );

        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if manager.stats().entries == 3 && manager.stats().in_flight == 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("preload window completes");

        assert!(max_active.load(Ordering::SeqCst) <= MAX_CONCURRENT_PRELOADS);
        // Only N+1 ("1") fetches media segments: 2 segments of 6s = 12s.
        assert_eq!(seg_hits.load(Ordering::SeqCst), 2);
        assert_eq!(
            manager.peek("1", AudioFormat::Lossless).map(|p| p.0),
            Some(PreloadTier::Hot)
        );
        assert_eq!(
            manager.peek("2", AudioFormat::Lossless).map(|p| p.0),
            Some(PreloadTier::Warm)
        );
        assert_eq!(
            manager.peek("3", AudioFormat::Lossless).map(|p| p.0),
            Some(PreloadTier::Warm)
        );

        // Shifting window forward promotes "2" Warm -> Hot without re-resolving "2" catalog.
        let shifted = vec![
            PreloadRequest {
                song_id: "2".into(),
                tier: PreloadTier::Hot,
            },
            PreloadRequest {
                song_id: "3".into(),
                tier: PreloadTier::Warm,
            },
        ];
        manager.sync_window(
            &shifted,
            AudioFormat::Lossless,
            client,
            Arc::new(TestKeys),
            None,
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if manager.peek("2", AudioFormat::Lossless).map(|p| p.0) == Some(PreloadTier::Hot)
                    && manager.stats().in_flight == 0
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("promotion completes");
        assert!(manager.peek("1", AudioFormat::Lossless).is_none());
        assert_eq!(seg_hits.load(Ordering::SeqCst), 4);
        assert!(manager
            .take_for_playback("2", AudioFormat::Lossless)
            .is_some());

        manager.clear();
        server.abort();
    }
}
