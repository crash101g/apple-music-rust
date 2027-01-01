//! Keep runs short in a shuffled queue. The ordinary shuffle supplies the
//! random order. An artist's first remaining song breaks ties, so a library
//! of unrelated singles keeps its draw.
use am_core::Track;
use std::collections::{BTreeSet, BinaryHeap, HashMap};

#[derive(Hash, Eq, PartialEq)]
enum Artist<'a> {
    Id(&'a str),
    Name(String),
    Unknown(&'a str),
}

fn artist(track: &Track) -> Artist<'_> {
    if let Some(id) = track.artist_id.as_ref().filter(|id| !id.0.is_empty()) {
        Artist::Id(&id.0)
    } else if !track.artist.trim().is_empty() {
        Artist::Name(track.artist.trim().to_lowercase())
    } else {
        // Uncredited songs are unrelated unless they are the very same song.
        Artist::Unknown(track.id.as_str())
    }
}

fn same_album(a: &Track, b: &Track) -> bool {
    match (&a.album_id, &b.album_id) {
        (Some(left), Some(right)) => !left.0.is_empty() && left == right,
        _ => !a.album.is_empty() && a.album == b.album && a.artist == b.artist,
    }
}

const LOOK_AHEAD: usize = 6;

#[derive(Default)]
struct Group {
    next: usize,
    count: usize,
}

impl Group {
    fn take(&mut self, queue: &[Track], prior: &Track, links: &mut [usize]) -> usize {
        // Each artist has a list of positions in draw order. Zero ends a
        // list because the first song can never be picked again here.
        let rows = std::iter::successors(Some((0, self.next)), |&(_, i)| {
            (links[i] != 0).then_some((i, links[i]))
        });
        let (before, row) = rows
            .take(LOOK_AHEAD)
            .min_by_key(|&(_, i)| (queue[i].id == prior.id, same_album(&queue[i], prior)))
            .unwrap();
        if before == 0 {
            self.next = links[row];
        } else {
            links[before] = links[row];
        }
        self.count -= 1;
        row
    }
}

/// The first row is already playing, chosen by the listener or preloaded.
/// Only permute the suffix, moving each occurrence key with its song.
pub(super) fn spread(queue: &mut [Track], keys: &mut [u64]) {
    if queue.len() < 3 || keys.len() != queue.len() {
        return;
    }
    let mut groups = Vec::<Group>::new();
    let mut ids = HashMap::new();
    let mut links = vec![0; queue.len()];
    // Link positions in reverse, so each group's head is its first draw.
    let mut last = 0;
    for (i, song) in queue.iter().enumerate().rev() {
        let who = *ids.entry(artist(song)).or_insert_with(|| {
            groups.push(Group::default());
            groups.len() - 1
        });
        if i == 0 {
            last = who;
            break;
        }
        let group = &mut groups[who];
        links[i] = group.next;
        group.next = i;
        group.count += 1;
    }
    drop(ids);
    let mut ready = BTreeSet::new();
    let mut counts = BinaryHeap::with_capacity(groups.len());
    for (who, group) in groups.iter().enumerate() {
        if group.count > 0 {
            ready.insert((group.next, who));
            counts.push((group.count, who));
        }
    }

    let mut recent = [usize::MAX; 2];
    let mut run = 1usize;
    let mut prior = 0;
    for at in 1..queue.len() {
        let left = queue.len() - at;
        // Counts only decrease. Refresh the largest stored count when it
        // can affect this choice, without rebuilding or searching the heap.
        let (count, biggest) = loop {
            let mut high = counts.peek_mut().unwrap();
            let actual = groups[high.1].count;
            if high.0 <= left / 2 || high.0 == actual {
                break *high;
            }
            high.0 = actual;
        };
        let rest = left - count;
        // If a majority is waiting, putting another artist first would
        // strand two songs together later. When repeats are unavoidable,
        // share them across the remaining gaps instead of piling up at the end.
        let who = if count > rest && (last != biggest || run.saturating_mul(rest) < count) {
            biggest
        } else {
            let &(_, who) = ready
                .iter()
                .take(LOOK_AHEAD)
                .min_by_key(|&&(i, who)| {
                    (
                        who == last,
                        same_album(&queue[i], &queue[prior]),
                        who == recent[0],
                        who == recent[1],
                    )
                })
                .unwrap();
            who
        };
        let group = &mut groups[who];
        ready.remove(&(group.next, who));
        let row = group.take(queue, &queue[prior], &mut links);
        // A consumed link now holds the destination of the original row.
        links[row] = at;
        if group.count > 0 {
            ready.insert((group.next, who));
        }
        recent = [last, recent[0]];
        run = if last == who { run + 1 } else { 1 };
        last = who;
        prior = row;
    }

    for i in 1..queue.len() {
        while links[i] != i {
            let other = links[i];
            queue.swap(i, other);
            keys.swap(i, other);
            links.swap(i, other);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use am_core::Id;

    fn song(at: usize, name: &str) -> Track {
        Track {
            id: Id::new(at.to_string()),
            title: at.to_string(),
            artist: name.into(),
            album: String::new(),
            album_id: None,
            artist_id: None,
            artwork: None,
            duration_ms: None,
            disc_number: None,
            track_number: None,
            qualities: vec![],
            has_lyrics: false,
            is_favourite: false,
            info: Default::default(),
        }
    }

    #[test]
    fn no_avoidable_neighbours_with_a_fixed_first_song() {
        let names = ["A", "B", "C"];
        for mut pattern in 0..3usize.pow(6) {
            let mut tracks = vec![song(0, "A")];
            let mut counts = [0usize; 3];
            for at in 1..=6 {
                counts[pattern % 3] += 1;
                tracks.push(song(at, names[pattern % 3]));
                pattern /= 3;
            }
            let mut keys = [0, 1, 2, 3, 4, 5, 6];
            spread(&mut tracks, &mut keys);
            assert_eq!(keys[0], 0);
            for (track, key) in tracks.iter().zip(keys) {
                assert_eq!(track.id.as_str(), key.to_string());
            }
            keys.sort_unstable();
            assert_eq!(keys, [0, 1, 2, 3, 4, 5, 6]);
            // An artist can occupy one gap per other song. The lead artist
            // cannot use the gap immediately after the opener.
            let fewest = counts
                .iter()
                .enumerate()
                .map(|(artist, &n)| n.saturating_sub(6 - n + usize::from(artist != 0)))
                .max()
                .unwrap();
            let adjacent = tracks
                .windows(2)
                .filter(|pair| pair[0].artist == pair[1].artist)
                .count();
            assert_eq!(adjacent, fewest);
        }
    }

    #[test]
    fn the_same_artist_can_have_several_names_or_albums() {
        let mut tracks = [song(0, "A"), song(1, "A & B"), song(2, "C")];
        tracks[0].artist_id = Some(Id::new("artist"));
        tracks[1].artist_id = tracks[0].artist_id.clone();
        let mut keys = [40, 41, 42];
        spread(&mut tracks, &mut keys);
        assert_eq!(keys, [40, 42, 41]);

        let mut tracks = [song(0, "A"), song(1, "a "), song(2, " A")];
        tracks[0].album_id = Some(Id::new("one"));
        tracks[1].album_id = tracks[0].album_id.clone();
        tracks[2].album_id = Some(Id::new("two"));
        spread(&mut tracks, &mut keys);
        assert_eq!(keys, [40, 41, 42]);
    }

    #[test]
    fn keep_duplicate_copies_and_leave_a_diverse_draw_alone() {
        let mut tracks = [song(1, "A"), song(1, "A"), song(2, "B"), song(3, "C")];
        let mut keys = [5, 6, 7, 8];
        spread(&mut tracks, &mut keys);
        assert_eq!(keys, [5, 7, 8, 6]);
        spread(&mut tracks, &mut keys);
        assert_eq!(keys, [5, 7, 8, 6]);
    }
}
