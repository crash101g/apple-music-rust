//! Only the occurrences that arrived from Similar Songs belong to that section.
use super::{Entries, HashMap, HashSet, Track};

impl Entries {
    pub(crate) fn has_suggestions(&self) -> bool {
        self.suggested.as_ref().is_some_and(|keys| !keys.is_empty())
    }

    pub(in crate::queue) fn suggested_at(&self, index: usize) -> bool {
        self.suggested
            .as_ref()
            .is_some_and(|keys| self.key_at(index).is_some_and(|key| keys.contains(&key)))
    }

    pub(in crate::queue) fn mark_tail(&mut self, start: usize) {
        self.suggested
            .get_or_insert_default()
            .extend(&self.current[start..]);
        self.refresh_tail();
    }

    pub(in crate::queue) fn forget_suggestions(&mut self) {
        self.suggested = None;
        self.suggested_tail = 0;
    }

    pub(in crate::queue) fn move_suggestion(&mut self, at: usize, suggested: bool) {
        let key = self.current[at];
        if suggested {
            self.suggested.get_or_insert_default().insert(key);
        } else if let Some(keys) = &mut self.suggested {
            keys.remove(&key);
        }
        self.refresh_tail();
    }

    pub(super) fn refresh_tail(&mut self) {
        self.suggested_tail = self.suggested.as_ref().map_or(0, |keys| {
            self.current
                .iter()
                .rev()
                .take_while(|&key| keys.contains(key))
                .count()
        });
    }

    /// Up Next is always a suffix. Moving the playhead in either direction
    /// doesn't change the boundary, even if older entries are interleaved.
    pub(in crate::queue) fn chosen(&self, upcoming: usize) -> usize {
        upcoming.saturating_sub(self.suggested_tail)
    }

    /// Keep skipped rows that exist only in the unshuffled order.
    pub(super) fn trim_suggestions(&mut self) {
        if let Some(keys) = self.suggested.as_mut().filter(|keys| !keys.is_empty()) {
            let live: HashSet<_> = self.current.iter().chain(&self.original).copied().collect();
            keys.retain(|key| live.contains(key));
        }
        self.refresh_tail();
    }

    /// Old saves named songs, not queue entries. Only a count matching every
    /// distinct copy can identify them safely. Include played and hidden rows,
    /// but don't count a key a second time in the other order.
    pub(crate) fn migrate_suggestions(
        &mut self,
        legacy: &[String],
        queue: &[Track],
        original: Option<&[Track]>,
    ) {
        if self.suggested.is_some() || legacy.is_empty() {
            return;
        }
        let mut counts = HashMap::new();
        for id in legacy {
            counts
                .entry(id.as_str())
                .or_insert_with(|| (0usize, HashSet::new()))
                .0 += 1;
        }
        for (track, &key) in queue
            .iter()
            .zip(&self.current)
            .chain(original.unwrap_or_default().iter().zip(&self.original))
        {
            if let Some((_, keys)) = counts.get_mut(track.id.as_str()) {
                keys.insert(key);
            }
        }
        let marked = self.suggested.get_or_insert_default();
        for (count, keys) in counts.into_values() {
            if count == keys.len() {
                marked.extend(keys);
            }
        }
        self.refresh_tail();
    }

    /// Shuffle can scatter suggestions, and an edit while shuffled can put
    /// one in the middle of the original order. Keep each section stable.
    pub(in crate::queue) fn group_upcoming(&mut self, queue: &mut [Track], first: usize) {
        let Some(keys) = self.suggested.as_ref().filter(|keys| !keys.is_empty()) else {
            return;
        };
        let Some(upcoming) = self.current.get(first..) else {
            return;
        };
        let Some(start) = upcoming.iter().position(|key| keys.contains(key)) else {
            return;
        };
        let mixed = &upcoming[start..];
        let mut automatic = mixed.iter().filter(|&key| !keys.contains(key)).count();
        if automatic == 0 {
            return;
        }
        let mut manual = 0;
        let mut to: Vec<_> = mixed
            .iter()
            .map(|key| {
                let next = if keys.contains(key) {
                    &mut automatic
                } else {
                    &mut manual
                };
                let target = *next;
                *next += 1;
                target
            })
            .collect();
        let base = first + start;
        for i in 0..to.len() {
            while to[i] != i {
                let j = to[i];
                queue.swap(base + i, base + j);
                self.current.swap(base + i, base + j);
                to.swap(i, j);
            }
        }
        self.refresh_tail();
    }
}
