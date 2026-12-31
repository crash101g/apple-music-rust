//! Deduplicate missing artwork and song links without keeping a browsing log.
//! Hits touch only their own entry. A new key at capacity retires the older
//! half in one pass, leaving room for the next group of rows.

use std::collections::HashMap;
use std::time::{Duration, Instant};

const LIMIT: usize = 1024;

#[derive(Default)]
pub(super) struct Requests {
    entries: HashMap<String, (u64, Instant)>,
    sequence: u64,
}

impl Requests {
    pub(super) fn artwork(&mut self, key: String) -> bool {
        // An empty response (including a disk-only miss) never reaches the
        // texture cache. Allow a later frame to try again, without a timer.
        self.begin(key, Instant::now(), Duration::from_secs(60))
    }

    pub(super) fn links(&mut self, id: &str) -> bool {
        self.begin(id, Instant::now(), Duration::from_secs(15))
    }

    fn begin(&mut self, key: impl AsRef<str> + Into<String>, now: Instant, wait: Duration) -> bool {
        self.sequence = self.sequence.wrapping_add(1);
        if let Some((seen, sent)) = self.entries.get_mut(key.as_ref()) {
            *seen = self.sequence;
            if now.saturating_duration_since(*sent) < wait {
                return false;
            }
            *sent = now;
            return true;
        }
        if self.entries.len() >= LIMIT {
            let current = self.sequence;
            self.entries
                .retain(|_, (seen, _)| current.wrapping_sub(*seen) <= LIMIT as u64 / 2);
        }
        self.entries.insert(key.into(), (self.sequence, now));
        true
    }

    pub(super) fn remove(&mut self, key: &str) {
        self.entries.remove(key);
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.entries.retain(|key, _| keep(key));
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(super) fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_frames_do_not_postpone_the_next_attempt() {
        let start = Instant::now();
        let mut requests = Requests::default();
        let interval = Duration::from_secs(15);
        assert!(requests.begin("song", start, interval));
        for second in 1..15 {
            assert!(!requests.begin("song", start + Duration::from_secs(second), interval));
        }
        assert!(requests.begin("song", start + interval, interval));
        assert!(!requests.begin("song", start + interval, interval));
        requests.remove("song");
        assert!(requests.begin("song", start + interval, interval));
    }

    #[test]
    fn a_large_browse_keeps_the_visible_miss_and_forgets_cold_ones() {
        let now = Instant::now();
        let interval = Duration::from_secs(60);
        let mut requests = Requests::default();
        assert!(requests.begin("visible", now, interval));
        for n in 0..(LIMIT * 10) {
            assert!(requests.begin(n.to_string(), now, interval));
            assert!(!requests.begin("visible", now, interval));
            assert!(requests.len() <= LIMIT);
        }
        assert!(!requests.contains("0"));
        assert!(requests.begin("visible", now + interval, interval));
        assert!(requests.begin("0", now, interval));
    }
}
