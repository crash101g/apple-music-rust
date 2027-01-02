//! The long lists of the account library, read a few pages at a time.

use futures_util::{stream, StreamExt};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::model::{AlbumResource, ResourceList, SongResource};
use crate::{AppleClient, AppleError, Result};

/// The most items Apple puts in one page.
const PAGE: u32 = 100;
/// Requests for the library running at once, whatever the lists being read: a
/// request that waits to be sent again keeps its place.
pub(crate) const AT_ONCE: usize = 4;

#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
struct Page<T> {
    #[serde(default = "Vec::new")]
    data: Vec<T>,
    next: Option<String>,
    meta: Option<Meta>,
}

#[derive(Deserialize)]
struct Meta {
    total: Option<u32>,
}

/// Where the next page starts. A full page that announces no other may still
/// have one, unless the total says that the list ends there.
fn after<T>(page: &ResourceList<T>, offset: u32, total: Option<u32>) -> Option<u32> {
    let end = total.is_some_and(|total| offset.saturating_add(PAGE) >= total);
    page.next_offset(offset, PAGE)
        .filter(|_| page.next.is_some() || !end)
}

impl AppleClient {
    /// Every song of the account library, in Apple's order.
    pub async fn every_library_song(&self) -> Result<Vec<SongResource>> {
        self.every_item("/v1/me/library/songs").await
    }

    /// Every album of the account library, in Apple's order.
    pub async fn every_library_album(&self) -> Result<Vec<AlbumResource>> {
        self.every_item("/v1/me/library/albums").await
    }

    /// The first page tells how many items there are, so the others are asked
    /// for side by side; without a total they are followed one by one. A page
    /// that cannot be read fails the whole list: half a library would look
    /// like one that lost its songs.
    async fn every_item<T: DeserializeOwned>(&self, path: &str) -> Result<Vec<T>> {
        let first: Page<T> = self.library_page(path, 0).await?;
        let total = first.meta.and_then(|meta| meta.total);
        let mut page = ResourceList {
            data: first.data,
            next: first.next,
            href: None,
        };
        let mut next = after(&page, 0, total);
        let mut items = std::mem::take(&mut page.data);
        if let (Some(start), Some(total)) = (next, total) {
            let offsets = (start..total).step_by(start as usize);
            let mut pages = stream::iter(offsets)
                .map(|offset| async move { (offset, self.library_page::<T>(path, offset).await) })
                .buffered(AT_ONCE);
            // A page with nothing in it: the end, unless more comes after it.
            let mut ended = false;
            while let Some((offset, page)) = pages.next().await {
                let page = match page {
                    Ok(page) => page,
                    // The total can count more than Apple lists.
                    Err(AppleError::Rejected { status: 404, .. }) if next != Some(offset) => {
                        ended = true;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                if page.data.is_empty() {
                    ended = true;
                    next = None;
                    continue;
                }
                if ended {
                    return Err(AppleError::IncompleteList);
                }
                let mut page = ResourceList {
                    data: page.data,
                    next: page.next,
                    href: None,
                };
                next = after(&page, offset, Some(total));
                items.append(&mut page.data);
            }
        }
        // Items added in the meantime, or a list of unknown length.
        while let Some(offset) = next {
            let page: Page<T> = self.library_page(path, offset).await?;
            let mut page = ResourceList {
                data: page.data,
                next: page.next,
                href: None,
            };
            next = after(&page, offset, total);
            items.append(&mut page.data);
        }
        if items.is_empty() && total.is_some_and(|total| total > 0) {
            return Err(AppleError::IncompleteList);
        }
        Ok(items)
    }

    async fn library_page<T: DeserializeOwned>(&self, path: &str, offset: u32) -> Result<Page<T>> {
        let _place = self.library_places.acquire().await;
        let mut query = vec![("limit", PAGE.to_string()), ("offset", offset.to_string())];
        if path == "/v1/me/library/songs" {
            query.push(("sort", "-dateAdded".to_string()));
        }
        self.request(Method::GET, path, &query, true, None).await
    }

    /// The ratings of many songs, one answer for each batch and in their order.
    /// The first goes alone, so that an account Apple refuses is not asked for
    /// four times at once.
    pub async fn song_ratings_batches(
        &self,
        batches: &[Vec<String>],
    ) -> Vec<Result<serde_json::Value>> {
        let Some((first, others)) = batches.split_first() else {
            return Vec::new();
        };
        let ask = |ids: Vec<String>| async move {
            let _place = self.library_places.acquire().await;
            self.song_ratings(&ids).await
        };
        let mut answers = vec![ask(first.clone()).await];
        let others: Vec<_> = others.iter().cloned().map(ask).collect();
        answers.extend(
            stream::iter(others)
                .buffered(AT_ONCE)
                .collect::<Vec<_>>()
                .await,
        );
        answers
    }

    /// The songs of a playlist of the account, its pages read side by side.
    pub async fn library_playlist_songs(&self, id: &str) -> Result<Vec<SongResource>> {
        let first = self.library_playlist_first_page(id).await?;
        let total = first.attributes.track_count;
        let tracks = first.track_list().clone();
        let mut songs = tracks.data;
        let mut next = tracks.next;
        let mut seen = std::collections::HashSet::new();
        while let Some(path) = next.filter(|path| seen.insert(path.clone())) {
            let block = self.playlist_track_block(&path, total, true).await?;
            songs.extend(block.data);
            next = block.next;
        }
        Ok(songs)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use parking_lot::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::{auth::Credentials, AppleClient, AppleError, ClientConfig};

    /// Songs `0..songs` in pages, with a total of `total`. `status` holds what
    /// is answered at an offset, one after the other, before the page itself.
    struct Server {
        songs: usize,
        total: Option<usize>,
        status: Mutex<HashMap<usize, Vec<u16>>>,
        asked: Mutex<Vec<usize>>,
        running: AtomicUsize,
        peak: AtomicUsize,
    }

    async fn server(
        songs: usize,
        total: Option<usize>,
        status: &[(usize, &[u16])],
    ) -> (Arc<Server>, AppleClient) {
        let server = Arc::new(Server {
            songs,
            total,
            status: Mutex::new(status.iter().map(|(at, s)| (*at, s.to_vec())).collect()),
            asked: Default::default(),
            running: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test server");
        let address = listener.local_addr().expect("address");
        let shared = server.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let server = shared.clone();
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    let text = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let from: usize = text
                        .split_once("offset=")
                        .and_then(|(_, rest)| rest.split([' ', '&']).next()?.parse().ok())
                        .unwrap_or(0);
                    server.asked.lock().push(from);
                    let running = server.running.fetch_add(1, Ordering::SeqCst) + 1;
                    server.peak.fetch_max(running, Ordering::SeqCst);
                    // The later a page is, the sooner it comes.
                    let wait = 40u64.saturating_sub(from as u64 / 50);
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    let status = server
                        .status
                        .lock()
                        .get_mut(&from)
                        .filter(|status| !status.is_empty())
                        .map_or(200, |status| status.remove(0));
                    let to = (from + 100).min(server.songs);
                    // 299 stands for a page Apple sends with nothing in it.
                    let data: Vec<_> = (from.min(to)..to)
                        .filter(|_| status != 299)
                        .map(|n| serde_json::json!({"id": format!("i.{n}"), "attributes": {"name": "Song"}}))
                        .collect();
                    let mut body = serde_json::json!({"data": data});
                    if let Some(total) = server.total {
                        body["meta"] = serde_json::json!({"total": total});
                    }
                    if to < server.songs {
                        body["next"] = format!("/v1/me/library/songs?offset={to}").into();
                    }
                    let body = body.to_string();
                    server.running.fetch_sub(1, Ordering::SeqCst);
                    let answer = format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(answer.as_bytes()).await;
                });
            }
        });
        let client = AppleClient::new(ClientConfig {
            host: format!("http://{address}"),
            base_backoff: Duration::from_millis(5),
            ..Default::default()
        })
        .expect("client");
        client.set_credentials(Credentials::new("developer"));
        client.set_user_token("user");
        (server, client)
    }

    async fn read(client: &AppleClient) -> Vec<String> {
        let songs = client.every_library_song().await.expect("songs");
        songs.into_iter().map(|song| song.id).collect()
    }

    fn songs(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("i.{n}")).collect()
    }

    #[tokio::test]
    async fn pages_read_side_by_side_keep_their_order() {
        let (server, client) = server(1_250, Some(1_250), &[(300, &[429, 503])]).await;
        assert_eq!(read(&client).await, songs(1_250));
        // Each page once, and the refused one until it came.
        assert_eq!(server.asked.lock().len(), 13 + 2);
        let peak = server.peak.load(Ordering::SeqCst);
        assert!((2..=super::AT_ONCE).contains(&peak), "{peak}");
    }

    #[tokio::test]
    async fn two_lists_share_the_same_few_places() {
        let (server, client) = server(900, Some(900), &[]).await;
        let (one, two) = tokio::join!(read(&client), read(&client));
        assert_eq!((one, two), (songs(900), songs(900)));
        assert!(server.peak.load(Ordering::SeqCst) <= super::AT_ONCE);
    }

    #[tokio::test]
    async fn a_list_of_unknown_length_is_followed_page_by_page() {
        let (server, client) = server(450, None, &[]).await;
        assert_eq!(read(&client).await, songs(450));
        assert_eq!(*server.asked.lock(), [0, 100, 200, 300, 400]);
        // Songs added while the total was already known are not left out.
        let (_, client) = self::server(450, Some(200), &[]).await;
        assert_eq!(read(&client).await, songs(450));
    }

    #[tokio::test]
    async fn a_list_with_a_missing_page_is_no_list() {
        // Refused for good, or sent with nothing in it.
        for status in [400, 404, 299] {
            let (_, client) = server(900, Some(900), &[(300, &[status])]).await;
            assert!(client.every_library_song().await.is_err(), "{status}");
        }
        let (_, client) = server(0, Some(900), &[]).await;
        let read = client.every_library_song().await;
        assert!(matches!(read, Err(AppleError::IncompleteList)));
    }

    #[tokio::test]
    async fn a_total_that_counts_too_much_ends_with_the_list() {
        let (_, client) = server(350, Some(600), &[(500, &[404])]).await;
        assert_eq!(read(&client).await, songs(350));
        let (_, client) = server(0, Some(0), &[]).await;
        assert!(read(&client).await.is_empty());
        // Full pages up to the total: there is no other to ask for.
        let (server, client) = server(300, Some(300), &[]).await;
        assert_eq!(read(&client).await, songs(300));
        assert_eq!(server.asked.lock().len(), 3);
    }
}
