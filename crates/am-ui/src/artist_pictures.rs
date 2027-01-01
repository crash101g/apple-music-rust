//! The pictures of the artists of the library. They are found through the songs
//! the library has of each one, asked for in batches while the list is on
//! screen, and kept in the database for the next launches.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use am_applemusic::song_artists::{SongArtists, SONGS_PER_REQUEST};
use am_applemusic::AppleError;
use am_core::{Artwork, Track};
use serde::{Deserialize, Serialize};

use crate::library_artists::Credits;
use crate::{App, Message, Screen, Task};

/// Where they are kept in the `key_value` table.
const KEY: &str = "artist_pictures";
/// Songs asked for an artist: one alone may have left the catalog.
const SONGS_EACH: usize = 3;
const NAMES_PER_REQUEST: usize = SONGS_PER_REQUEST / SONGS_EACH;
const PARALLEL_REQUESTS: usize = 2;
/// The rows of a list being scrolled are gathered for this long.
const GATHER: Duration = Duration::from_millis(200);
/// After a failure; it doubles with each one that follows.
const FIRST_WAIT: Duration = Duration::from_secs(30);
const LONGEST_WAIT: Duration = Duration::from_secs(15 * 60);
const DAY: i64 = 24 * 60 * 60;
/// Artists change their picture now and then.
const FOUND_FOR: i64 = 30 * DAY;
const MISSING_FOR: i64 = 7 * DAY;

#[derive(Debug, Clone)]
pub enum ArtistPicturesMessage {
    /// These artists are on screen without a picture.
    OnScreen(Vec<String>),
    /// What the last launches had found.
    Read {
        account: u64,
        known: HashMap<String, Known>,
    },
    /// The time to ask has come.
    Ask { account: u64 },
    Answered {
        account: u64,
        /// The songs asked for each artist.
        asked: Vec<(String, Vec<String>)>,
        answer: Result<HashMap<String, SongArtists>, Failure>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The same request may work later.
    Later,
    /// Apple does not take the request: it would refuse it again.
    Refused,
}

/// What Apple told about an artist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// The songs it was learnt from. It counts only while the library has them
    /// under the same name, which may be another artist for another account.
    songs: Vec<String>,
    /// `None` when Apple has no picture, or it is not sure whose it is.
    picture: Option<Artwork>,
    /// Seconds since 1970.
    at: i64,
}

impl Known {
    fn fresh(&self, now: i64) -> bool {
        let lasts = match self.picture {
            Some(_) => FOUND_FOR,
            None => MISSING_FOR,
        };
        (0..lasts).contains(&(now - self.at))
    }
}

#[derive(Default, PartialEq, Eq)]
enum Store {
    #[default]
    Unread,
    Reading,
    Read,
}

#[derive(Default)]
pub(crate) struct ArtistPictures {
    /// The catalog songs of each artist of the library.
    songs: HashMap<String, Vec<String>>,
    /// A saved or partial song list cannot tell us who has left.
    confirmed: bool,
    known: HashMap<String, Known>,
    store: Store,
    /// The artists last seen on screen without a picture.
    wanted: Vec<String>,
    asking: HashSet<String>,
    refused: HashSet<String>,
    requests: usize,
    waiting: bool,
    failures: u32,
    /// Nothing is asked before this moment.
    pause: Option<Instant>,
    /// Counts the accounts, to leave out the answers about another one.
    account: u64,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The ids that are of the catalog: not a file, nor an upload.
fn in_catalog(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
}

/// A few songs far from each other in the library, so of different albums.
fn sample(songs: &[String]) -> Vec<String> {
    let step = songs.len().div_ceil(SONGS_EACH).max(1);
    songs.iter().step_by(step).cloned().collect()
}

impl ArtistPictures {
    /// The songs of the library have changed.
    pub(crate) fn follow(&mut self, account: &[Track], credits: &Credits, confirmed: bool) {
        self.songs.clear();
        for track in account.iter().filter(|track| in_catalog(&track.id.0)) {
            for name in credits.names(&track.artist) {
                match self.songs.get_mut(name) {
                    Some(songs) => songs.push(track.id.0.clone()),
                    None => {
                        let songs = vec![track.id.0.clone()];
                        self.songs.insert(name.to_string(), songs);
                    }
                }
            }
        }
        if confirmed {
            self.confirm();
        } else {
            self.confirmed = false;
        }
    }

    fn confirm(&mut self) {
        self.confirmed = true;
        // A request already sent still owns its slot until the reply arrives.
        self.known.retain(|name, _| self.songs.contains_key(name));
        self.refused.retain(|name| self.songs.contains_key(name));
    }

    fn restore(&mut self, saved: HashMap<String, Known>) {
        self.store = Store::Read;
        for (name, known) in saved {
            if !self.confirmed || self.songs.contains_key(&name) {
                self.known.entry(name).or_insert(known);
            }
        }
    }

    /// Another account, or none.
    pub(crate) fn forget(&mut self) {
        *self = Self {
            account: self.account + 1,
            ..Self::default()
        };
    }

    fn known(&self, name: &str) -> Option<&Known> {
        let known = self.known.get(name)?;
        let songs = self.songs.get(name)?;
        known
            .songs
            .iter()
            .all(|song| songs.contains(song))
            .then_some(known)
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Artwork> {
        self.known(name)?.picture.as_ref()
    }

    /// Whether Apple has something to be asked about the artist.
    fn unknown(&self, name: &str) -> bool {
        self.songs.contains_key(name)
            && !self.asking.contains(name)
            && !self.refused.contains(name)
            && !self.known(name).is_some_and(|known| known.fresh(now()))
    }

    /// Whether the list has to tell that the artist is on screen.
    pub(crate) fn missing(&self, name: &str) -> bool {
        self.unknown(name) && !self.wanted.iter().any(|wanted| wanted == name)
    }

    /// The next request: each artist with the songs to ask for.
    fn next_batch(&mut self) -> Vec<(String, Vec<String>)> {
        let names = self.wanted.iter().filter(|name| self.unknown(name));
        let batch: Vec<_> = names
            .take(NAMES_PER_REQUEST)
            .map(|name| (name.clone(), sample(&self.songs[name])))
            .collect();
        self.asking
            .extend(batch.iter().map(|(name, _)| name.clone()));
        batch
    }

    fn pause(&mut self) {
        let wait = FIRST_WAIT * 2u32.pow(self.failures.min(8));
        self.failures += 1;
        self.pause = Some(Instant::now() + wait.min(LONGEST_WAIT));
    }

    /// Whether this reply supplied a record worth saving.
    fn learn(
        &mut self,
        mut asked: Vec<(String, Vec<String>)>,
        answer: Result<HashMap<String, SongArtists>, Failure>,
    ) -> bool {
        self.requests -= 1;
        for (name, _) in &asked {
            self.asking.remove(name);
        }
        if self.confirmed {
            // The list may have changed while the request was away. Never
            // keep a refusal for a different artist with the same name.
            asked.retain_mut(|(name, ids)| {
                let Some(current) = self.songs.get(name) else {
                    return false;
                };
                ids.retain(|id| current.contains(id));
                !ids.is_empty()
            });
        }
        let found = match answer {
            Ok(found) => found,
            Err(Failure::Later) => {
                self.pause();
                return false;
            }
            Err(Failure::Refused) => {
                self.refused.extend(asked.into_iter().map(|(name, _)| name));
                return false;
            }
        };
        self.failures = 0;
        self.pause = None;
        if asked.is_empty() {
            return false;
        }
        for (name, songs) in asked {
            let picture = songs.iter().find_map(|song| {
                let picture = found.get(song)?.first_of(&name)?.1.clone()?;
                Some((song.clone(), picture))
            });
            let (songs, picture) = match picture {
                Some((song, picture)) => (vec![song], Some(picture)),
                None => (songs, None),
            };
            let at = now();
            self.known.insert(name, Known { songs, picture, at });
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn show_for_test(&mut self, name: &str, song: &str, picture: Artwork) {
        let known = Known {
            songs: vec![song.into()],
            picture: Some(picture),
            at: now(),
        };
        self.known.insert(name.into(), known);
    }

    /// Until the live list arrives, don't overwrite the saved pictures with
    /// just those of the first rows. Display still requires matching songs.
    fn to_keep(&self) -> HashMap<&str, &Known> {
        self.known
            .iter()
            .filter(|(name, _)| !self.confirmed || self.known(name).is_some())
            .map(|(name, known)| (name.as_str(), known))
            .collect()
    }
}

fn message(message: ArtistPicturesMessage) -> Message {
    Message::ArtistPictures(message)
}

impl App {
    pub(crate) fn update_artist_pictures(
        &mut self,
        update: ArtistPicturesMessage,
    ) -> Task<Message> {
        // A live list identical to the saved one needs no artist rebuild.
        if !self.artist_pictures.confirmed && self.library_lists.songs_are_fresh() {
            self.artist_pictures.confirm();
        }
        match update {
            ArtistPicturesMessage::OnScreen(names) => {
                self.artist_pictures.wanted = names;
                return self.wait_for_artist_pictures();
            }
            ArtistPicturesMessage::Read { account, known } => {
                let pictures = &mut self.artist_pictures;
                if account != pictures.account {
                    return Task::none();
                }
                pictures.restore(known);
                return self.wait_for_artist_pictures();
            }
            ArtistPicturesMessage::Ask { account } => {
                if account == self.artist_pictures.account {
                    self.artist_pictures.waiting = false;
                    return self.ask_artist_pictures();
                }
            }
            ArtistPicturesMessage::Answered {
                account,
                asked,
                answer,
            } => {
                let pictures = &mut self.artist_pictures;
                if account != pictures.account {
                    return Task::none();
                }
                let learnt = pictures.learn(asked, answer);
                let next = self.wait_for_artist_pictures();
                if learnt {
                    return Task::batch([self.keep_artist_pictures(), next]);
                }
                return next;
            }
        }
        Task::none()
    }

    /// Asks in a moment, or when the pause after a failure is over.
    fn wait_for_artist_pictures(&mut self) -> Task<Message> {
        let pictures = &mut self.artist_pictures;
        let account = pictures.account;
        if pictures.store == Store::Unread {
            pictures.store = Store::Reading;
            let db = self.services.catalog.db().clone();
            return Task::perform(
                async move {
                    let saved = db.get_kv(KEY).await.ok().flatten();
                    let known = saved.and_then(|text| serde_json::from_str(&text).ok());
                    known.unwrap_or_default()
                },
                move |known| message(ArtistPicturesMessage::Read { account, known }),
            );
        }
        let nothing = !pictures.wanted.iter().any(|name| pictures.unknown(name));
        let busy = pictures.waiting || pictures.requests >= PARALLEL_REQUESTS;
        if pictures.store == Store::Reading || nothing || busy {
            return Task::none();
        }
        pictures.waiting = true;
        let pause = pictures
            .pause
            .map(|until| until.saturating_duration_since(Instant::now()));
        let wait = pause.unwrap_or_default().max(GATHER);
        Task::perform(tokio::time::sleep(wait), move |()| {
            message(ArtistPicturesMessage::Ask { account })
        })
    }

    fn ask_artist_pictures(&mut self) -> Task<Message> {
        let pictures = &mut self.artist_pictures;
        // The page of an artist shows those they made songs with.
        if !matches!(self.screen, Screen::Artists | Screen::Artist(_)) {
            pictures.wanted.clear();
            return Task::none();
        }
        // A request that was under way may have failed while this one waited.
        if pictures.pause.is_some_and(|until| until > Instant::now()) {
            return self.wait_for_artist_pictures();
        }
        let Some(client) = self.services.apple.read().clone() else {
            pictures.pause();
            return self.wait_for_artist_pictures();
        };
        let account = pictures.account;
        let mut requests = Vec::new();
        while pictures.requests < PARALLEL_REQUESTS {
            let asked = pictures.next_batch();
            if asked.is_empty() {
                break;
            }
            pictures.requests += 1;
            let client = client.clone();
            let songs: Vec<String> = asked.iter().flat_map(|(_, songs)| songs.clone()).collect();
            requests.push(Task::perform(
                async move {
                    client.song_artists(&songs).await.map_err(|error| {
                        tracing::warn!(%error, "pictures of the artists not available");
                        failure(&error)
                    })
                },
                move |answer| {
                    message(ArtistPicturesMessage::Answered {
                        account,
                        asked,
                        answer,
                    })
                },
            ));
        }
        Task::batch(requests)
    }

    fn keep_artist_pictures(&self) -> Task<Message> {
        let db = self.services.catalog.db().clone();
        let Ok(text) = serde_json::to_string(&self.artist_pictures.to_keep()) else {
            return Task::none();
        };
        Task::perform(
            async move {
                if let Err(error) = db.set_kv(KEY, &text).await {
                    tracing::warn!(%error, "pictures of the artists not saved");
                }
            },
            |()| Message::Tick,
        )
    }
}

fn failure(error: &AppleError) -> Failure {
    match error {
        AppleError::Rejected { status, .. }
            if (400..500).contains(status) && ![401, 403, 408, 429].contains(status) =>
        {
            Failure::Refused
        }
        _ => Failure::Later,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use am_applemusic::{auth::Credentials, AppleClient, ClientConfig};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    use super::*;
    use crate::Services;

    fn song(id: &str, artist: &str) -> Track {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": id, "artist": artist, "album": "Album",
            "qualities": [], "has_lyrics": false, "is_favourite": false
        }))
        .expect("track")
    }

    fn picture(song: &str) -> Known {
        Known {
            songs: vec![song.into()],
            picture: Some(Artwork {
                url_template: format!("preview://{song}"),
                width: None,
                height: None,
            }),
            at: now(),
        }
    }

    #[test]
    fn saved_pictures_wait_for_the_complete_library_in_either_order() {
        let saved = HashMap::from([("A".into(), picture("1")), ("B".into(), picture("2"))]);
        let credits = Credits::default();
        let tracks = [song("2", "B")];
        for early in [true, false] {
            let mut pictures = ArtistPictures::default();
            if early {
                pictures.restore(saved.clone());
                pictures.follow(&[song("1", "A")], &credits, false);
                assert!(pictures.get("B").is_none());
                assert_eq!(pictures.to_keep().len(), 2);
            }
            pictures.follow(&tracks, &credits, true);
            if !early {
                pictures.restore(saved.clone());
            }
            assert_eq!(pictures.known.len(), 1);
            assert_eq!(pictures.get("B"), saved["B"].picture.as_ref());
        }

        // The first live list can match the saved list, with no rebuild.
        let mut pictures = ArtistPictures::default();
        pictures.follow(&tracks, &credits, false);
        pictures.restore(saved);
        pictures.confirm();
        assert!(!pictures.known.contains_key("A"));
        assert!(pictures.get("B").is_some());
        pictures.follow(&[song("3", "B")], &credits, true);
        assert!(pictures.get("B").is_none(), "same name, different source");
        assert!(pictures.to_keep().is_empty());
    }

    #[test]
    fn replacing_the_library_does_not_retain_departed_artists() {
        let mut pictures = ArtistPictures::default();
        let credits = Credits::default();
        for i in 0..100 {
            let name = format!("Artist {i}");
            let other = format!("Other {i}");
            let id = (2 * i + 1).to_string();
            let other_id = (2 * i + 2).to_string();
            let tracks = [song(&id, &name), song(&other_id, &other)];
            pictures.follow(&tracks, &credits, true);
            pictures.requests = 2;
            pictures.learn(vec![(name.clone(), vec![id])], Ok(HashMap::new()));
            pictures.learn(vec![(other.clone(), vec![other_id])], Err(Failure::Refused));
            assert_eq!(pictures.requests, 0);
            assert_eq!(pictures.known.len(), 1);
            assert!(pictures.known.contains_key(&name));
            assert_eq!(pictures.refused.len(), 1);
            assert!(pictures.refused.contains(&other));
        }
        pictures.follow(&[], &credits, true);
        assert!(pictures.known.is_empty() && pictures.refused.is_empty());
    }

    #[test]
    fn late_picture_replies_release_their_slots_without_reviving_old_names() {
        let credits = Credits::default();
        for result in [
            Ok(HashMap::new()),
            Err(Failure::Refused),
            Err(Failure::Later),
        ] {
            let mut pictures = ArtistPictures::default();
            pictures.follow(&[song("1", "A"), song("2", "B")], &credits, true);
            pictures.wanted = vec!["A".into(), "B".into()];
            let asked = pictures.next_batch();
            pictures.requests = 1;
            pictures.follow(&[song("2", "B")], &credits, true);
            assert_eq!(pictures.requests, 1);
            assert_eq!(pictures.asking.len(), 2);
            let failure = result.as_ref().err().copied();
            assert_eq!(pictures.learn(asked, result), failure.is_none());
            assert_eq!(pictures.requests, 0);
            assert!(pictures.asking.is_empty());
            assert!(!pictures.known.contains_key("A") && !pictures.refused.contains("A"));
            assert_eq!(pictures.known.contains_key("B"), failure.is_none());
            assert_eq!(
                pictures.refused.contains("B"),
                failure == Some(Failure::Refused)
            );
            assert_eq!(pictures.pause.is_some(), failure == Some(Failure::Later));
        }
    }

    #[test]
    fn a_late_answer_for_a_namesake_does_not_write_or_block_a_new_picture() {
        let credits = Credits::default();
        for result in [Ok(HashMap::new()), Err(Failure::Refused)] {
            let mut pictures = ArtistPictures::default();
            pictures.follow(&[song("1", "A")], &credits, true);
            pictures.wanted = vec!["A".into()];
            let batch = pictures.next_batch();
            pictures.requests = 1;
            pictures.follow(&[song("2", "A")], &credits, true);
            assert!(!pictures.learn(batch, result));
            assert!(pictures.to_keep().is_empty());
            assert_eq!(pictures.next_batch(), vec![("A".into(), vec!["2".into()])]);
        }
    }

    /// Answers every request with `status`, and with an artist for each song:
    /// the song 7 is of “Artist 7”. The requests are told as they come.
    async fn server(status: &'static str) -> (Arc<AppleClient>, UnboundedReceiver<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = vec![0u8; 16 * 1024];
                let read = socket.read(&mut buffer).await.unwrap();
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let line = request.lines().next().unwrap();
                let url = line.split(' ').nth(1).unwrap();
                assert!(url.starts_with("/v1/catalog/us/songs?"), "{url}");
                assert!(url.contains("include=artists"), "{url}");
                let ids = url.split_once("ids=").unwrap().1;
                let ids = ids.split('&').next().unwrap().replace("%2C", ",");
                let ids: Vec<String> = ids.split(',').map(String::from).collect();
                let songs = ids.iter().map(|id| {
                    serde_json::json!({"id": id, "relationships": {"artists": {"data": [
                        {"id": id, "attributes": {"name": format!("Artist {id}"),
                            "artwork": {"url": format!("https://pictures.test/{id}/{{w}}x{{h}}bb.jpg")}}}
                    ]}}})
                });
                let body = serde_json::json!({"data": songs.collect::<Vec<_>>()}).to_string();
                let _ = sender.send(ids);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let client = AppleClient::new(ClientConfig {
            host: format!("http://{address}"),
            storefront: am_core::Storefront::new("us"),
            timeout: Duration::from_secs(2),
            ..ClientConfig::default()
        })
        .unwrap();
        client.set_credentials(Credentials::new("developer"));
        (Arc::new(client), receiver)
    }

    fn open(services: &Arc<Services>, tracks: Vec<Track>) -> App {
        let (mut app, _) = App::new(services.clone());
        app.screen = Screen::Artists;
        app.library.account_tracks = tracks;
        app.rebuild_library_tracks();
        app
    }

    /// Runs the tasks and the messages they lead to, until nothing is left or
    /// what is left is a long wait.
    async fn settle(app: &mut App, first: Task<Message>) {
        let (sender, mut receiver) = unbounded_channel();
        first.spawn(sender.clone());
        while let Ok(Some(message)) =
            tokio::time::timeout(Duration::from_millis(700), receiver.recv()).await
        {
            if !matches!(message, Message::Tick) {
                app.update(message).spawn(sender.clone());
            }
        }
    }

    async fn show(app: &mut App, names: &[String]) {
        let missing: Vec<String> = names
            .iter()
            .filter(|name| app.artist_pictures.missing(name))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let task = app.update(message(ArtistPicturesMessage::OnScreen(missing)));
            settle(app, task).await;
        }
    }

    fn requests(receiver: &mut UnboundedReceiver<Vec<String>>) -> Vec<Vec<String>> {
        std::iter::from_fn(|| receiver.try_recv().ok()).collect()
    }

    #[tokio::test]
    async fn artists_on_screen_are_asked_for_together_and_once() {
        let services = crate::glass::preview_tests::services().await;
        let (client, mut asked) = server("200 OK").await;
        *services.apple.write() = Some(client);
        let tracks = (0..200).map(|n| song(&n.to_string(), &format!("Artist {n}")));
        let mut tracks: Vec<Track> = tracks.collect();
        tracks.push(song("i.upload", "Uploaded"));
        let mut app = open(&services, tracks.clone());
        let mut names: Vec<String> = (0..80).map(|n| format!("Artist {n}")).collect();
        names.push("Uploaded".into());

        show(&mut app, &names).await;
        let sent = requests(&mut asked);
        assert_eq!(sent.len(), 80usize.div_ceil(NAMES_PER_REQUEST));
        assert!(sent.iter().all(|songs| songs.len() <= SONGS_PER_REQUEST));
        // Those on screen and no other, none twice.
        let mut songs: Vec<u32> = sent.concat().iter().map(|id| id.parse().unwrap()).collect();
        songs.sort_unstable();
        assert_eq!(songs, (0..80).collect::<Vec<_>>());
        let picture = app.artist_pictures.get("Artist 7").expect("picture");
        assert_eq!(picture.sized(256), "https://pictures.test/7/256x256cc.jpg");
        assert!(app.artist_pictures.get("Uploaded").is_none());
        assert!(app.error.is_none());

        show(&mut app, &names).await;
        // The next launch has them at once.
        let mut app = open(&services, tracks);
        show(&mut app, &names).await;
        assert!(app.artist_pictures.get("Artist 7").is_some());
        assert!(requests(&mut asked).is_empty());

        // The same name in the library of someone else is asked for again.
        app.forget_account_library();
        assert!(app.artist_pictures.get("Artist 7").is_none());
        app.library.account_tracks = vec![song("900", "Artist 7")];
        app.rebuild_library_tracks();
        show(&mut app, &["Artist 7".into()]).await;
        assert_eq!(requests(&mut asked), [["900"]]);
        assert!(app.artist_pictures.get("Artist 7").is_none(), "not theirs");
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_failure_is_followed_by_a_growing_pause() {
        let services = crate::glass::preview_tests::services().await;
        let tracks = || vec![song("1", "Artist 1"), song("2", "Artist 2")];
        for status in ["429 Too Many Requests", "503 Service Unavailable"] {
            let (client, mut asked) = server(status).await;
            *services.apple.write() = Some(client);
            let mut app = open(&services, tracks());
            show(&mut app, &["Artist 1".into()]).await;
            assert_eq!(requests(&mut asked).len(), 1, "{status}");
            // Neither the same row nor another one.
            show(&mut app, &["Artist 1".into(), "Artist 2".into()]).await;
            assert!(requests(&mut asked).is_empty(), "{status}");
            assert!(app.error.is_none());

            let left = |app: &App| {
                let until = app.artist_pictures.pause.expect("a pause");
                until.saturating_duration_since(Instant::now())
            };
            assert!(left(&app) > FIRST_WAIT / 2 && left(&app) <= FIRST_WAIT);
            // Once it is over the rows still there are asked for.
            app.artist_pictures.pause = None;
            let account = app.artist_pictures.account;
            let task = app.update(message(ArtistPicturesMessage::Ask { account }));
            settle(&mut app, task).await;
            assert_eq!(requests(&mut asked).len(), 1, "{status}");
            assert!(left(&app) > FIRST_WAIT && left(&app) <= FIRST_WAIT * 2);
        }

        // Refused for good.
        let (client, mut asked) = server("400 Bad Request").await;
        *services.apple.write() = Some(client);
        let mut app = open(&services, tracks());
        for _ in 0..2 {
            show(&mut app, &["Artist 1".into()]).await;
        }
        assert_eq!(requests(&mut asked).len(), 1);
        assert!(!app.artist_pictures.missing("Artist 1"));
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn nothing_is_asked_without_an_account_or_away_from_the_list() {
        let services = crate::glass::preview_tests::services().await;
        let mut app = open(&services, vec![song("1", "Artist 1")]);
        show(&mut app, &["Artist 1".into()]).await;
        assert!(app.error.is_none() && app.artist_pictures.pause.is_some());

        let (client, mut asked) = server("200 OK").await;
        *services.apple.write() = Some(client);
        let mut app = open(&services, vec![song("1", "Artist 1")]);
        app.screen = Screen::Songs;
        show(&mut app, &["Artist 1".into()]).await;
        assert!(requests(&mut asked).is_empty());

        // An answer for the account that was left.
        app.forget_account_library();
        let late = ArtistPicturesMessage::Answered {
            account: 0,
            asked: vec![("Artist 1".into(), vec!["1".into()])],
            answer: Ok(HashMap::new()),
        };
        drop(app.update(message(late)));
        assert!(app.artist_pictures.known.is_empty());
        services.engine.shutdown();
    }

    #[test]
    fn a_few_songs_speak_for_an_artist() {
        let songs = |count: usize| (0..count).map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(sample(&[]).is_empty());
        assert_eq!(sample(&songs(1)), ["0"]);
        assert_eq!(sample(&songs(3)), ["0", "1", "2"]);
        assert_eq!(sample(&songs(4)), ["0", "2"]);
        assert_eq!(sample(&songs(100)), ["0", "34", "68"]);
    }

    #[test]
    fn what_was_found_is_checked_again_after_a_while() {
        let known = |picture: bool, days: i64| Known {
            songs: Vec::new(),
            picture: picture.then(|| Artwork {
                url_template: String::new(),
                width: None,
                height: None,
            }),
            at: -days * DAY,
        };
        assert!(known(true, 29).fresh(0) && !known(true, 31).fresh(0));
        assert!(known(false, 6).fresh(0) && !known(false, 8).fresh(0));
        // The clock was wrong when it was found.
        assert!(!known(true, -2).fresh(0));
    }
}
