//! The artists of the library, each one once. A song names its artists in a
//! single text ("A, B & C"), and a name may have the same signs in it ("Earth,
//! Wind & Fire"): Apple is asked who is who, by song, and the answers are kept.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use am_applemusic::song_artists::{plain_name, SongArtists, SONGS_PER_REQUEST};
use am_core::{Id, Track};

use crate::{App, Message, Screen, Task};

/// Where the answers are kept in the `key_value` table.
const KEY: &str = "artist_credits";
/// Pause after Apple did not answer.
const RETRY_DELAY: Duration = Duration::from_secs(60);
/// What may stand between two artists in one text.
const SIGNS: [&str; 20] = [
    ",", "&", "+", "/", ";", "×", "、", " feat", " ft.", " with ", " and ", " x ", " vs", " e ",
    " y ", " et ", " und ", " en ", " och ", " og ",
];
/// What always is followed by another artist, never part of a name.
const FEATURING: [&str; 6] = [
    " (feat. ",
    " [feat. ",
    " (ft. ",
    " feat. ",
    " ft. ",
    " featuring ",
];

#[derive(Debug, Clone)]
pub enum CreditsMessage {
    /// The list of the artists is on screen with names still to be split.
    Wanted,
    /// What the last launches had learnt.
    Read(HashMap<String, Vec<String>>),
    Answered {
        /// Each text asked about, with the song asked for it.
        asked: Vec<(String, String)>,
        answer: Result<HashMap<String, SongArtists>, ()>,
    },
}

#[derive(Default, PartialEq, Eq)]
enum Store {
    #[default]
    Unread,
    Reading,
    Read,
}

#[derive(Default)]
pub(crate) struct Credits {
    /// Artist names can change after a credit lookup, even with the same songs.
    pub(crate) revision: u64,
    /// Who Apple says is in each text.
    known: HashMap<String, Vec<String>>,
    /// Who is in each text of the library.
    split: HashMap<String, Vec<String>>,
    /// The texts Apple can be asked about, each with a catalog song.
    open: Vec<(String, String)>,
    /// Asked in this run, whatever came of it.
    asked: HashSet<String>,
    store: Store,
    asking: bool,
    pause: Option<Instant>,
}

fn joined(credit: &str) -> bool {
    let lower = credit.to_lowercase();
    SIGNS.iter().any(|sign| lower.contains(sign))
}

/// Splits without Apple: "feat." always, other signs only between names that
/// are all known to be artists on their own.
fn guess(credit: &str, solo: &HashMap<String, String>) -> Vec<String> {
    let lower = credit.to_ascii_lowercase();
    let featuring = FEATURING
        .iter()
        .filter_map(|sign| Some((lower.find(sign)?, sign.len())))
        .min();
    if let Some((at, length)) = featuring {
        let first = credit[..at].trim();
        let others = credit[at + length..].trim().trim_end_matches([')', ']']);
        if !first.is_empty() && !others.is_empty() {
            let mut names = guess(first, solo);
            names.extend(guess(others, solo));
            return names;
        }
    }
    let whole = || vec![credit.to_string()];
    if !joined(credit) || solo.contains_key(&plain_name(credit)) {
        return whole();
    }
    // Where a name may end, and where the next one starts.
    let mut cuts: Vec<(usize, usize)> = [", ", " & "]
        .iter()
        .flat_map(|sign| {
            let length = sign.len();
            credit
                .match_indices(sign)
                .map(move |(at, _)| (at, at + length))
        })
        .collect();
    cuts.sort_unstable();
    cuts.push((credit.len(), credit.len()));
    let mut names = Vec::new();
    let mut start = 0;
    while start < credit.len() {
        // The longest known name: "Tyler, The Creator" before "Tyler".
        let found = cuts
            .iter()
            .rev()
            .find(|(end, _)| *end > start && solo.contains_key(&plain_name(&credit[start..*end])));
        let Some(&(end, next)) = found else {
            return whole();
        };
        names.push(credit[start..end].to_string());
        start = next;
    }
    names
}

impl Credits {
    /// The songs of the library have changed, or what is known of them.
    fn follow(&mut self, tracks: &[Track], account: &[Track]) {
        self.revision = self.revision.wrapping_add(1);
        let credits: HashSet<&str> = tracks
            .iter()
            .map(|track| track.artist.as_str())
            .filter(|credit| !credit.is_empty())
            .collect();
        // How each artist that needs no splitting is written: as Apple does,
        // or as the first of their songs by name.
        let mut alone: Vec<&str> = credits.iter().copied().filter(|c| !joined(c)).collect();
        alone.sort_unstable();
        let mut told: Vec<&str> = self.known.values().flatten().map(String::as_str).collect();
        told.sort_unstable();
        let mut solo = HashMap::new();
        for name in told.into_iter().chain(alone) {
            solo.entry(plain_name(name))
                .or_insert_with(|| name.to_string());
        }
        self.split = credits
            .iter()
            .map(|&credit| {
                let names = match self.known.get(credit) {
                    Some(names) => names.clone(),
                    None => guess(credit, &solo),
                };
                let mut seen = HashSet::new();
                let names = names
                    .into_iter()
                    .map(|name| solo.get(&plain_name(&name)).cloned().unwrap_or(name))
                    .filter(|name| seen.insert(name.clone()))
                    .collect();
                (credit.to_string(), names)
            })
            .collect();

        let mut open = HashMap::new();
        for track in account {
            let id = &track.id.0;
            // A file or an upload is not in the catalog.
            let catalog = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
            if catalog && joined(&track.artist) && !self.known.contains_key(&track.artist) {
                open.entry(track.artist.clone())
                    .or_insert_with(|| id.clone());
            }
        }
        // Drop unanswered credits we have already tried here, so checking
        // for work on every frame never scans the whole list.
        self.open = open
            .into_iter()
            .filter(|(credit, _)| !self.asked.contains(credit))
            .collect();
        self.open.sort_unstable();
    }

    /// The artists of a song that names them as `credit`.
    pub(crate) fn names<'a>(&'a self, credit: &'a str) -> Vec<&'a str> {
        match self.split.get(credit) {
            Some(names) => names.iter().map(String::as_str).collect(),
            None if credit.is_empty() => Vec::new(),
            None => vec![credit],
        }
    }

    fn includes(&self, credit: &str, artist: &str) -> bool {
        credit == artist || {
            let artist = plain_name(artist);
            self.names(credit)
                .iter()
                .any(|name| plain_name(name) == artist)
        }
    }

    /// Those who made songs of `tracks` together with `artist`, the ones with
    /// the most songs first.
    pub(crate) fn collaborators(&self, tracks: &[Track], artist: &str) -> Vec<String> {
        let artist = plain_name(artist);
        let mut songs: HashMap<&str, usize> = HashMap::new();
        for track in tracks {
            let names = self.names(&track.artist);
            if names.iter().any(|name| plain_name(name) == artist) {
                for name in names {
                    if plain_name(name) != artist {
                        *songs.entry(name).or_default() += 1;
                    }
                }
            }
        }
        let mut found: Vec<_> = songs.into_iter().collect();
        found.sort_by_cached_key(|(name, songs)| {
            (std::cmp::Reverse(*songs), name.to_lowercase(), *name)
        });
        found
            .into_iter()
            .map(|(name, _)| name.to_string())
            .collect()
    }

    /// Whether the list of the artists has to ask for something.
    pub(crate) fn wants(&self) -> bool {
        !self.asking
            && self.store != Store::Reading
            && self.pause.is_none_or(|until| until <= Instant::now())
            && !self.open.is_empty()
    }

    fn learn(&mut self, asked: Vec<(String, String)>, found: &HashMap<String, SongArtists>) {
        for (credit, song) in asked {
            if let Some(names) = found.get(&song).and_then(|song| song.split(&credit)) {
                self.known.insert(credit.clone(), names);
            }
            self.asked.insert(credit);
        }
    }
}

/// Every artist of `tracks` once, by name.
fn artists_of(credits: &Credits, tracks: &[Track]) -> Vec<am_core::Artist> {
    let mut seen = HashSet::new();
    let mut artists: Vec<am_core::Artist> = tracks
        .iter()
        .flat_map(|track| credits.names(&track.artist))
        .filter(|name| seen.insert(plain_name(name)))
        .map(|name| am_core::Artist {
            id: Id::new(format!("local:{name}")),
            name: name.to_string(),
        })
        .collect();
    artists.sort_by_cached_key(|artist| artist.name.to_lowercase());
    artists
}

impl App {
    pub(crate) fn rebuild_library_artists(&mut self) {
        self.credits
            .follow(&self.library.tracks, &self.library.account_tracks);
        self.library.artists = artists_of(&self.credits, &self.library.tracks);
        self.artist_pictures.follow(
            &self.library.account_tracks,
            &self.credits,
            self.library_lists.songs_are_fresh(),
        );
    }

    /// The songs of the library by `artist`, alone or with others.
    pub(crate) fn tracks_of_artist(&self, artist: &str) -> Vec<Track> {
        self.library
            .tracks
            .iter()
            .filter(|track| self.credits.includes(&track.artist, artist))
            .cloned()
            .collect()
    }

    pub(crate) fn update_artist_credits(&mut self, message: CreditsMessage) -> Task<Message> {
        match message {
            CreditsMessage::Wanted => self.ask_artist_credits(),
            CreditsMessage::Read(known) => {
                self.credits.store = Store::Read;
                self.credits.known.extend(known);
                self.credits_changed();
                self.ask_artist_credits()
            }
            CreditsMessage::Answered { asked, answer } => {
                self.credits.asking = false;
                let Ok(found) = answer else {
                    self.credits.pause = Some(Instant::now() + RETRY_DELAY);
                    return Task::none();
                };
                self.credits.learn(asked, &found);
                self.credits_changed();
                Task::batch([self.keep_artist_credits(), self.ask_artist_credits()])
            }
        }
    }

    fn credits_changed(&mut self) {
        self.rebuild_library_artists();
        // The page of an artist of the library, open while the answer came.
        if let Screen::Artist(name) = &self.screen {
            if !self.artists.pages.contains_key(name) && self.artists.loading.as_ref() != Some(name)
            {
                self.detail_tracks = self.tracks_of_artist(&name.clone()).into();
            }
        }
    }

    fn ask_artist_credits(&mut self) -> Task<Message> {
        if !self.credits.wants() {
            return Task::none();
        }
        if self.credits.store == Store::Unread {
            self.credits.store = Store::Reading;
            let db = self.services.catalog.db().clone();
            return Task::perform(
                async move {
                    let saved = db.get_kv(KEY).await.ok().flatten();
                    let known = saved.and_then(|text| serde_json::from_str(&text).ok());
                    known.unwrap_or_default()
                },
                |known| Message::ArtistCredits(CreditsMessage::Read(known)),
            );
        }
        let Some(client) = self.services.apple.read().clone() else {
            self.credits.pause = Some(Instant::now() + RETRY_DELAY);
            return Task::none();
        };
        let asked: Vec<_> = self
            .credits
            .open
            .iter()
            .take(SONGS_PER_REQUEST)
            .cloned()
            .collect();
        let songs: Vec<String> = asked.iter().map(|(_, song)| song.clone()).collect();
        self.credits.asking = true;
        Task::perform(
            async move {
                client.song_artists(&songs).await.map_err(|error| {
                    tracing::warn!(%error, "names of the artists not available");
                })
            },
            move |answer| Message::ArtistCredits(CreditsMessage::Answered { asked, answer }),
        )
    }

    fn keep_artist_credits(&self) -> Task<Message> {
        let db = self.services.catalog.db().clone();
        let Ok(text) = serde_json::to_string(&self.credits.known) else {
            return Task::none();
        };
        Task::perform(
            async move {
                if let Err(error) = db.set_kv(KEY, &text).await {
                    tracing::warn!(%error, "names of the artists not saved");
                }
            },
            |()| Message::Tick,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: &str, artist: &str) -> Track {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": id, "artist": artist, "album": "Album",
            "qualities": [], "has_lyrics": false, "is_favourite": false
        }))
        .expect("track")
    }

    fn names(credits: &Credits, tracks: &[Track]) -> Vec<String> {
        artists_of(credits, tracks)
            .into_iter()
            .map(|artist| artist.name)
            .collect()
    }

    #[test]
    fn each_artist_is_listed_once() {
        let tracks = [
            song("1", "21 Savage"),
            song("2", "21 Savage & Doja Cat"),
            song("3", "21 savage, Metro Boomin"),
            song("4", "Metro Boomin"),
            song("5", "Earth, Wind & Fire"),
            song("6", "Doja Cat (feat. SZA)"),
        ];
        let mut credits = Credits::default();
        credits.follow(&tracks, &tracks);
        // Without Apple, a name that was never seen alone stays as it is.
        assert_eq!(
            names(&credits, &tracks),
            [
                "21 Savage",
                "21 Savage & Doja Cat",
                "Doja Cat",
                "Earth, Wind & Fire",
                "Metro Boomin",
                "SZA"
            ]
        );
        let answer = |names: &[&str]| SongArtists {
            credit: String::new(),
            artists: names.iter().map(|n| (n.to_string(), None)).collect(),
        };
        let found = HashMap::from([
            ("2".to_string(), answer(&["21 Savage", "Doja Cat"])),
            ("5".to_string(), answer(&["Earth, Wind & Fire"])),
        ]);
        let revision = credits.revision;
        let asked = credits.open.clone();
        credits.learn(asked, &found);
        credits.follow(&tracks, &tracks);
        assert_ne!(credits.revision, revision);
        assert!(!credits.wants());
        assert_eq!(
            names(&credits, &tracks),
            [
                "21 Savage",
                "Doja Cat",
                "Earth, Wind & Fire",
                "Metro Boomin",
                "SZA"
            ]
        );
        assert!(!credits.wants());
        assert_eq!(
            credits.collaborators(&tracks, "21 Savage"),
            ["Doja Cat", "Metro Boomin"]
        );
        assert_eq!(
            credits.collaborators(&tracks, "Doja Cat"),
            ["21 Savage", "SZA"]
        );
        assert!(credits.includes("21 Savage & Doja Cat", "Doja Cat"));
        assert!(!credits.includes("Earth, Wind & Fire", "Fire"));
    }

    #[test]
    fn a_known_name_with_signs_is_not_cut() {
        let tracks = [
            song("1", "Tyler, The Creator"),
            song("2", "Kali Uchis"),
            song("3", "Tyler, The Creator & Kali Uchis"),
        ];
        let mut credits = Credits::default();
        credits.known.insert(
            "Tyler, The Creator".into(),
            vec!["Tyler, The Creator".into()],
        );
        credits.follow(&tracks, &[]);
        assert_eq!(
            names(&credits, &tracks),
            ["Kali Uchis", "Tyler, The Creator"]
        );
    }
}
