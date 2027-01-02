//! The requested songs occupy a run in the playing order, immediately
//! before the album or playlist continues. A second copy of a song has
//! its own position. Reading the boundary each frame is constant time.
use super::{Entries, HashMap, Track};

impl Entries {
    pub(in crate::queue) fn requests_after(&self, first: usize) -> usize {
        if self.requests.contains(&first) {
            self.requests
                .end
                .min(self.current.len())
                .saturating_sub(first)
        } else {
            0
        }
    }

    pub(in crate::queue) fn set_requests(&mut self, first: usize, count: usize) {
        let end = first.saturating_add(count).min(self.current.len());
        self.requests = if first < end { first..end } else { 0..0 };
    }

    pub(super) fn validate_requests(&mut self) {
        let span = self.requests.clone();
        if span.is_empty()
            || span.end > self.current.len()
            || span.into_iter().any(|index| self.suggested_at(index))
        {
            self.requests = 0..0;
        }
    }

    /// Dragging across a boundary joins the section where the song lands.
    /// On removal there is no destination. Undo restores the previous run.
    pub(super) fn move_request(&mut self, from: usize, to: Option<usize>) {
        let shift = |edge: usize| {
            edge - usize::from(from < edge) + usize::from(to.is_some_and(|to| to < edge))
        };
        self.requests = shift(self.requests.start)..shift(self.requests.end);
        if self.requests.is_empty() {
            self.requests = 0..0;
        }
    }

    pub(in crate::queue) fn request_keys(&self, first: usize) -> Vec<u64> {
        let count = self.requests_after(first);
        if count == 0 {
            return Vec::new();
        }
        self.current[first..first + count].to_vec()
    }

    /// An edit while shuffled can change the order of the requests. Keep
    /// their exact keys in front, then take the rest in original order.
    pub(in crate::queue) fn restore_requests(
        &mut self,
        queue: &mut [Track],
        first: usize,
        keys: &[u64],
    ) {
        self.requests = 0..0;
        if keys.is_empty() {
            return;
        }
        let Some(upcoming) = self.current.get_mut(first..) else {
            return;
        };
        if upcoming.starts_with(keys) {
            self.set_requests(first, keys.len());
            return;
        }
        let positions: HashMap<_, _> = upcoming
            .iter()
            .enumerate()
            .map(|(i, &key)| (key, i))
            .collect();
        let mut destinations = vec![usize::MAX; upcoming.len()];
        let mut count = 0;
        for key in keys {
            // A request played in the old order must not be resurrected.
            if let Some(&index) = positions.get(key) {
                destinations[index] = count;
                count += 1;
            }
        }
        let mut rest = count;
        for index in &mut destinations {
            if *index == usize::MAX {
                *index = rest;
                rest += 1;
            }
        }
        for i in 0..destinations.len() {
            while destinations[i] != i {
                let j = destinations[i];
                destinations.swap(i, j);
                upcoming.swap(i, j);
                queue.swap(first + i, first + j);
            }
        }
        self.set_requests(first, count);
        self.refresh_tail();
    }
}
