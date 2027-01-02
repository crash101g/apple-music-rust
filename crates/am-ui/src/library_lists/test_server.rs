//! A small stand-in for Apple's library, which takes its time to answer.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) const FOLDERS: usize = 40;

/// What the library holds and how it behaves; it can change while it runs.
pub(crate) struct Library {
    pub songs: Mutex<usize>,
    pub albums: usize,
    pub favourites: usize,
    pub delay: Duration,
    /// Answers whose path contains one of these take two seconds more.
    pub slow: &'static [&'static str],
    /// Paths that contain one of these are refused.
    pub refuse: Mutex<Vec<&'static str>>,
    pub requests: Mutex<Vec<String>>,
    running: AtomicUsize,
    /// The most requests answered at the same time.
    pub peak: AtomicUsize,
}

impl Library {
    pub fn new(delay: Duration) -> Self {
        Self {
            songs: Mutex::new(3_000),
            albums: 400,
            favourites: 800,
            delay,
            slow: &[],
            refuse: Default::default(),
            requests: Default::default(),
            running: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    /// How many requests had `text` in their path.
    pub fn asked(&self, text: &str) -> usize {
        let requests = self.requests.lock();
        requests.iter().filter(|path| path.contains(text)).count()
    }

    fn status(&self, path: &str) -> u16 {
        let refused = self.refuse.lock();
        if refused.iter().any(|text| path.contains(text)) {
            400
        } else {
            200
        }
    }

    fn answer(&self, path: &str) -> Value {
        let song = |n: usize| {
            json!({"id": format!("i.{n}"), "type": "library-songs", "attributes": {
                "name": format!("Song {n}"), "artistName": format!("Artist {}", n % 300),
                "albumName": format!("Album {}", n % 400), "durationInMillis": 200_000}})
        };
        if path.contains("/children") {
            if path.contains("playlistsroot") {
                let folders = (0..FOLDERS).map(|n| {
                    json!({"id": format!("p.folder{n}"), "type": "library-playlist-folders",
                        "attributes": {"name": format!("Folder {n}")}})
                });
                return json!({"data": folders.collect::<Vec<_>>()});
            }
            return json!({"data": [{"id": "p.1", "type": "library-playlists"}]});
        }
        if path.contains("/library/songs") {
            return page(path, *self.songs.lock(), song);
        }
        if path.contains("/library/albums") {
            return page(path, self.albums, |n| {
                json!({"id": format!("l.{n}"), "attributes": {"name": format!("Album {n}"),
                    "artistName": "Artist", "trackCount": 8,
                    "dateAdded": format!("2026-01-01T00:{:02}:{:02}Z", n / 60, n % 60)}})
            });
        }
        if path.contains("p.fav/tracks") {
            return page(path, self.favourites, song);
        }
        if path.contains("p.fav") {
            let tracks = page(
                "/v1/me/library/playlists/p.fav/tracks",
                self.favourites,
                song,
            );
            return json!({"data": [{"id": "p.fav", "attributes": {"name": "Favourite Songs",
                "trackCount": self.favourites}, "relationships": {"tracks": tracks}}]});
        }
        // An album of the catalog, in the library under another id.
        if path.contains("/albums/7?") {
            return json!({"data": [{"id": "7", "attributes": {"name": "Album 7"},
                "relationships": {"library": {"data": [
                    {"id": "l.7", "type": "library-albums"}]}}}]});
        }
        if path.contains("/library/playlists") {
            return json!({"data": [
                {"id": "p.1", "attributes": {"name": "Mine"}},
                {"id": "p.fav", "attributes": {"name": "Favourite Songs", "tags": ["favorited"]}}
            ]});
        }
        json!({"data": []})
    }
}

/// The hundred items `path` asks for, as Apple pages them.
fn page(path: &str, count: usize, item: impl Fn(usize) -> Value) -> Value {
    let (base, query) = path.split_once('?').unwrap_or((path, ""));
    let from: usize = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("offset="))
        .map_or(0, |offset| offset.parse().expect("offset"));
    let to = (from + 100).min(count);
    let data: Vec<Value> = (from.min(to)..to).map(item).collect();
    let mut answer = json!({"data": data, "meta": {"total": count}});
    if to < count {
        answer["next"] = format!("{base}?offset={to}").into();
    }
    answer
}

/// Runs `library` on this computer; the client is signed in to it as `user`.
pub(crate) async fn serve(library: Arc<Library>, user: &str) -> am_applemusic::AppleClient {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("test server");
    let address = listener.local_addr().expect("address");
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let library = library.clone();
            tokio::spawn(async move {
                let mut buffer = [0u8; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buffer[..read]);
                let path = text.split(' ').nth(1).unwrap_or_default().to_string();
                library.requests.lock().push(path.clone());
                let running = library.running.fetch_add(1, Ordering::SeqCst) + 1;
                library.peak.fetch_max(running, Ordering::SeqCst);
                tokio::time::sleep(library.delay).await;
                if library.slow.iter().any(|text| path.contains(text)) {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                let status = library.status(&path);
                let body = match status {
                    200 => library.answer(&path).to_string(),
                    _ => "{}".into(),
                };
                library.running.fetch_sub(1, Ordering::SeqCst);
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(body.as_bytes()).await;
            });
        }
    });
    let client = am_applemusic::AppleClient::new(am_applemusic::ClientConfig {
        host: format!("http://{address}"),
        base_backoff: Duration::from_millis(10),
        ..Default::default()
    })
    .expect("client");
    client.set_credentials(am_applemusic::auth::Credentials::new("developer"));
    client.set_user_token(user);
    client
}
