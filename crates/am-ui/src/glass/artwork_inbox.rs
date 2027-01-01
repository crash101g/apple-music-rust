//! Limit artwork between the download and the next frame. While hidden,
//! keep only the keys the renderer needs to request again.
use super::{decode_artwork, DecodedArtwork, GlassApp, Message, PendingArtwork, SharedWaker};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use tokio::sync::{mpsc::UnboundedSender, Semaphore};

// Independent of the number of download batches. Keep the blocking pool
// available for playback and disk reads even on a fast cache hit.
const DECODERS: usize = 2;
const FRAME_SLOTS: usize = 8;
const WAITING_COVERS: usize = 256;
const WAITING_BYTES: usize = 8 * 1024 * 1024;

pub(super) struct Inbox {
    pub ready: Vec<DecodedArtwork>,
    deferred: Option<HashSet<String>>,
    waiting: VecDeque<(String, Vec<u8>)>,
    bytes: usize,
    skipped: bool,
    workers: usize,
    slots: Arc<Semaphore>,
    /// The window the covers are for. Android opens another one in the same process.
    window: u64,
}

impl Default for Inbox {
    fn default() -> Self {
        Self {
            ready: Vec::new(),
            deferred: None,
            waiting: VecDeque::new(),
            bytes: 0,
            skipped: false,
            workers: 0,
            slots: Arc::new(Semaphore::new(FRAME_SLOTS)),
            window: 0,
        }
    }
}

impl Inbox {
    /// Release older keys straight away. A single large local cover can
    /// still make progress on its own.
    fn enqueue(&mut self, url: String, bytes: Vec<u8>) -> Vec<String> {
        let mut dropped = Vec::new();
        while self.waiting.len() >= WAITING_COVERS
            || self.bytes.saturating_add(bytes.len()) > WAITING_BYTES
        {
            let Some((old, contents)) = self.waiting.pop_front() else {
                break;
            };
            self.bytes -= contents.len();
            self.skipped = true;
            dropped.push(old);
        }
        self.bytes += bytes.len();
        self.waiting.push_back((url, bytes));
        dropped
    }

    fn next(&mut self) -> Option<(String, Vec<u8>)> {
        if let Some((key, bytes)) = self.waiting.pop_front() {
            self.bytes -= bytes.len();
            Some((key, bytes))
        } else {
            self.workers -= 1;
            None
        }
    }

    pub fn take_frame(&mut self) -> (Vec<DecodedArtwork>, bool) {
        (
            std::mem::take(&mut self.ready),
            std::mem::take(&mut self.skipped),
        )
    }

    /// Only the first picture for a frame needs to ask for one.
    pub fn push(&mut self, cover: DecodedArtwork) -> bool {
        if let Some(deferred) = &mut self.deferred {
            deferred.insert(cover.url);
            false
        } else {
            self.ready.push(cover);
            self.ready.len() == 1
        }
    }

    /// A new window takes the covers over from the one before, which may have
    /// been hidden and can still be closing.
    #[cfg(any(test, target_os = "android"))]
    pub fn open_window(&mut self) -> u64 {
        self.window += 1;
        self.deferred = None;
        self.window
    }

    #[cfg(target_os = "android")]
    pub fn window(&self) -> u64 {
        self.window
    }

    fn suspend(&mut self) {
        let deferred = self.deferred.get_or_insert_with(HashSet::new);
        deferred.extend(self.ready.drain(..).map(|cover| cover.url));
        deferred.extend(self.waiting.drain(..).map(|(key, _)| key));
        self.skipped = false;
        self.bytes = 0;
    }
}

/// Take ownership of a download and return the keys it displaced.
/// An empty response or a hidden window leaves the image unloaded.
pub(super) fn submit(
    url: &str,
    bytes: Vec<u8>,
    pending: &PendingArtwork,
    waker: &SharedWaker,
    input: &UnboundedSender<Message>,
) -> Option<Vec<String>> {
    if bytes.is_empty() {
        return None;
    }
    let (slots, dropped) = {
        let mut inbox = pending.lock();
        if inbox.deferred.is_some() {
            return None;
        }
        let dropped = inbox.enqueue(url.to_owned(), bytes);
        if inbox.workers >= DECODERS {
            return Some(dropped);
        }
        inbox.workers += 1;
        (inbox.slots.clone(), dropped)
    };
    let (pending, waker, input) = (pending.clone(), waker.clone(), input.clone());
    tokio::spawn(async move {
        // Wait off the blocking pool. A slot stays with its pixels until
        // upload, suspension, or a failed decode releases it.
        while let Ok(slot) = slots.clone().acquire_owned().await {
            let Some((key, bytes)) = pending.lock().next() else {
                break;
            };
            let url = key.clone();
            let Ok(Some(mut cover)) =
                tokio::task::spawn_blocking(move || decode_artwork(url, &bytes)).await
            else {
                let _ = input.send(Message::ArtworksEvicted(vec![key]));
                continue;
            };
            cover.slot = Some(slot);
            if pending.lock().push(cover) {
                if let Some(waker) = waker.lock().clone() {
                    waker.wake();
                }
            }
        }
    });
    Some(dropped)
}

impl GlassApp {
    /// Android has put another window in the place of this one, which is closing:
    /// what the two share is no longer for it to change.
    pub(super) fn replaced(&self) -> bool {
        self.pending_artwork.lock().window != self.artwork_window
    }

    /// The next frame knows which missing covers are still visible. Reuse
    /// its normal request path, including disk-only thumbnails.
    pub(super) fn retry_missing_artwork(&mut self) {
        let cache = &self.covers;
        self.artwork_requested.get_mut().retain(|url| {
            cache.contains(
                url.strip_prefix(crate::library_cache::DISK_ART)
                    .unwrap_or(url),
            )
        });
    }

    pub(super) fn artwork_visibility(&mut self, visible: bool) {
        if self.replaced() {
            return;
        }
        if !visible {
            self.pending_artwork.lock().suspend();
            self.retry_missing_artwork();
            return;
        }
        let deferred = self.pending_artwork.lock().deferred.take();
        if let Some(keys) = deferred {
            // A duplicate completion can refer to an image still on the GPU.
            let missing = keys
                .into_iter()
                .filter(|key| !self.covers.contains(key))
                .collect();
            self.forget_artwork_requests(missing);
        }
    }

    /// Send the eviction ahead of any requests made by the next frame.
    /// The renderer chooses which covers are still visible on its own.
    pub(super) fn forget_artwork_requests(&mut self, urls: Vec<String>) {
        if urls.is_empty() {
            return;
        }
        let requested = self.artwork_requested.get_mut();
        for url in &urls {
            requested.remove(url);
            requested.remove(&format!("{}{url}", crate::library_cache::DISK_ART));
        }
        self.send(Message::ArtworksEvicted(urls));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glass::{
        dispatch_message,
        preview_tests::{preview_app, services, track},
    };
    use crate::ARTWORK_DETAIL_SIZE;
    use rust_glass::{prelude::Context, App as _};

    fn cover(key: &str) -> DecodedArtwork {
        let image = image::RgbaImage::new(4, 4);
        DecodedArtwork {
            url: key.to_string(),
            slot: None,
            color: rust_glass::prelude::Color::WHITE,
            light: crate::song_tone::BackdropLight::new(0.0, 1.0),
            backdrop: image.clone(),
            image,
        }
    }

    #[test]
    fn hiding_drops_ready_and_late_pixels() {
        let mut inbox = Inbox::default();
        assert!(inbox.push(cover("before")));
        assert!(inbox.enqueue("waiting".into(), vec![1, 2]).is_empty());
        inbox.suspend();
        assert!(inbox.ready.is_empty());
        assert!(!inbox.push(cover("during")));
        assert!(inbox.waiting.is_empty());
        assert!(!inbox.skipped);
        assert_eq!(inbox.bytes, 0);
        inbox.suspend();
        assert!(inbox.ready.is_empty());
        assert_eq!(
            inbox.deferred.take().unwrap(),
            ["before", "during", "waiting"].map(String::from).into()
        );
        assert!(inbox.push(cover("back")));
        assert_eq!(inbox.ready.len(), 1);
    }

    #[test]
    fn a_fast_scroll_keeps_only_recent_downloads() {
        let mut inbox = Inbox::default();
        for i in 0..WAITING_COVERS {
            assert!(inbox.enqueue(i.to_string(), vec![1]).is_empty());
        }
        assert_eq!(inbox.enqueue("new".into(), vec![2]), ["0"]);
        assert_eq!(inbox.waiting.len(), WAITING_COVERS);
        assert_eq!(inbox.bytes, WAITING_COVERS);
        assert!(inbox.take_frame().1);
        assert!(!inbox.take_frame().1);
        assert_eq!(
            inbox
                .enqueue("large".into(), vec![0; WAITING_BYTES + 1])
                .len(),
            WAITING_COVERS
        );
        assert_eq!(inbox.enqueue("last".into(), vec![3]), ["large"]);
        assert_eq!(inbox.bytes, 1);
    }

    #[tokio::test]
    async fn paused_rendering_limits_pixels_and_resumes_in_batches() {
        let pending = PendingArtwork::default();
        let waker = SharedWaker::default();
        let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let expected: HashSet<_> = (0..3 * FRAME_SLOTS).map(|i| i.to_string()).collect();
        for key in &expected {
            let dropped = submit(key, png.get_ref().clone(), &pending, &waker, &input);
            assert_eq!(dropped, Some(Vec::new()));
        }
        let mut seen = HashSet::new();
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            for _ in 0..3 {
                while pending.lock().ready.len() < FRAME_SLOTS {
                    tokio::task::yield_now().await;
                }
                let mut inbox = pending.lock();
                assert_eq!(inbox.slots.available_permits(), 0);
                assert_eq!(inbox.ready.len(), FRAME_SLOTS);
                seen.extend(inbox.take_frame().0.into_iter().map(|cover| cover.url));
            }
            while pending.lock().workers != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(seen, expected);
        assert_eq!(pending.lock().slots.available_permits(), FRAME_SLOTS);
        assert!(sent.try_recv().is_err());
    }

    #[tokio::test]
    async fn restoring_releases_missing_keys_before_requesting_visible_artwork() {
        let services = services().await;
        let mut app = preview_app(services.clone());
        let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = input;
        let mut ctx = Context::new();
        let picture = track(0).artwork.unwrap();
        let key = picture.sized(ARTWORK_DETAIL_SIZE);
        let disk = format!("{}{key}", crate::library_cache::DISK_ART);
        let existing = ctx.add_image(1, 1, vec![255; 4]);
        app.covers.insert("resident".into(), existing, None);
        for name in [key.clone(), disk.clone(), "resident".into()] {
            assert!(app.artwork_requested.get_mut().artwork(name));
        }
        app.pending_artwork.lock().push(cover(&key));
        app.app
            .lock()
            .artwork_loaded
            .extend([key.clone(), "resident".into()]);
        app.window_visibility_changed(&mut ctx, false);
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(4, 4)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let png = bytes.into_inner();
        for url in [&key, &key, "resident"] {
            dispatch_message(
                &app.app,
                &app.input,
                &app.waker,
                &app.pending_artwork,
                Message::ArtworkLoaded {
                    url: url.to_string(),
                    bytes: png.clone(),
                },
            );
        }
        let new_covers = (0..256)
            .map(|i| (format!("hidden-{i}"), png.clone()))
            .collect::<Vec<_>>();
        app.app
            .lock()
            .artwork_pending
            .extend(new_covers.iter().map(|(key, _)| key.clone()));
        dispatch_message(
            &app.app,
            &app.input,
            &app.waker,
            &app.pending_artwork,
            Message::ArtworksLoaded(new_covers),
        );
        assert!(app.app.lock().artwork_pending.is_empty());
        assert_eq!(app.app.lock().artwork_loaded.len(), 2);
        assert!(app.pending_artwork.lock().ready.is_empty());
        assert_eq!(
            app.pending_artwork.lock().deferred.as_ref().unwrap().len(),
            1
        );
        app.window_visibility_changed(&mut ctx, true);
        assert!(app.artwork_requested.borrow().contains("resident"));
        assert!(!app.artwork_requested.borrow().contains(&disk));
        assert!(app.large_artwork(Some(&picture)).is_none());
        let eviction = sent.try_recv().unwrap();
        assert!(
            matches!(&eviction, Message::ArtworksEvicted(keys) if keys == std::slice::from_ref(&key))
        );
        let _ = app.app.lock().update(eviction);
        assert!(!app.app.lock().artwork_loaded.contains(&key));
        assert!(app.app.lock().artwork_loaded.contains("resident"));
        assert!(matches!(sent.try_recv().unwrap(), Message::LoadArtwork(art) if art == picture));
        assert!(sent.try_recv().is_err());

        // Complete the requested image without a network or graphics device.
        dispatch_message(
            &app.app,
            &app.input,
            &app.waker,
            &app.pending_artwork,
            Message::ArtworkLoaded {
                url: key,
                bytes: png,
            },
        );
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while app.pending_artwork.lock().ready.is_empty() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        app.upload_artwork(&mut ctx);
        assert!(app.large_artwork(Some(&picture)).is_some());
        assert!(sent.try_recv().is_err());
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_closing_window_leaves_the_covers_to_the_new_one() {
        let services = services().await;
        let mut ctx = Context::new();
        let mut old = preview_app(services.clone());
        old.window_visibility_changed(&mut ctx, false);

        // The covers of a hidden window are not held back from the next one.
        let mut new = preview_app(services.clone());
        new.pending_artwork = old.pending_artwork.clone();
        new.waker = old.waker.clone();
        new.artwork_window = new.pending_artwork.lock().open_window();
        assert!(old.replaced() && !new.replaced());
        assert!(new.pending_artwork.lock().push(cover("first")));

        // Android can close the old one after the new one has started.
        old.window_visibility_changed(&mut ctx, false);
        old.upload_artwork(&mut ctx);
        assert!(new.pending_artwork.lock().deferred.is_none());
        new.upload_artwork(&mut ctx);
        assert!(new.covers.contains("first"));
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn malformed_art_is_released_without_repeating_on_every_frame() {
        let services = services().await;
        let mut view = preview_app(services.clone());
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        view.input = send;
        let picture = track(0).artwork.unwrap();
        let key = picture.sized(ARTWORK_DETAIL_SIZE);
        assert!(view.large_artwork(Some(&picture)).is_none());
        assert!(matches!(receive.try_recv(), Ok(Message::LoadArtwork(_))));
        dispatch_message(
            &view.app,
            &view.input,
            &view.waker,
            &view.pending_artwork,
            Message::ArtworkLoaded {
                url: key.clone(),
                bytes: b"not a picture".to_vec(),
            },
        );
        let released = tokio::time::timeout(std::time::Duration::from_secs(5), receive.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(&released, Message::ArtworksEvicted(keys) if keys == std::slice::from_ref(&key))
        );
        drop(view.app.lock().update(released));
        assert!(!view.app.lock().artwork_loaded.contains(&key));
        assert!(view.pending_artwork.lock().ready.is_empty());
        for _ in 0..100 {
            assert!(view.large_artwork(Some(&picture)).is_none());
        }
        assert!(receive.try_recv().is_err());
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn a_long_browse_sends_one_request_per_size_and_song() {
        let services = services().await;
        let mut view = preview_app(services.clone());
        let state = view.app.clone();
        let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
        view.input = send;
        let mut song = track(0);
        let mut picture = song.artwork.take().unwrap();
        for i in 0..2048 {
            song.id = am_core::Id::new(format!("item-{i}"));
            picture.url_template = format!("preview://missing-{i}/{{w}}/{{h}}");
            for _ in 0..2 {
                assert!(view.artwork(Some(&picture)).is_none());
                assert!(view.large_artwork(Some(&picture)).is_none());
                view.request_links(&state.lock(), &song);
            }
            assert!(matches!(
                receive.try_recv(),
                Ok(Message::PrefetchArtworks(_))
            ));
            assert!(matches!(receive.try_recv(), Ok(Message::LoadArtwork(_))));
            assert!(
                matches!(receive.try_recv(), Ok(Message::LoadTrackLinks(id)) if id == song.id.0)
            );
            assert!(receive.try_recv().is_err());
        }
        assert!(view.artwork_requested.borrow().len() <= 1024);
        assert!(view.links_requested.len() <= 1024);
        services.engine.shutdown();
    }

    #[tokio::test]
    async fn tall_cover_history_evicts_completed_entries_and_protects_pending_ones() {
        let services = services().await;
        let (mut app, _) = crate::App::new(services.clone());
        let limit = crate::TALL_COVERS_KEPT;
        for n in 0..limit {
            drop(app.update(Message::LoadTallCover(n.to_string())));
        }
        assert!(!app.room_for_tall_cover());
        drop(app.update(Message::LoadTallCover("overflow".into())));
        assert_eq!(app.tall_covers.len(), limit);
        for n in 1..(limit * 3) {
            let key = n.to_string();
            drop(app.update(Message::LoadTallCover(key.clone())));
            drop(app.update(Message::TallCoverLoaded(key, Some(Default::default()))));
            assert!(app.tall_covers.len() <= limit);
            assert!(app.tall_cover_order.len() < limit);
        }
        assert!(app.tall_covers.contains_key("0"));
        assert!(!app.tall_covers.contains_key("1"));
        assert!(app.room_for_tall_cover());
        drop(app.update(Message::TallCoverLoaded("0".into(), None)));
        assert!(!app.tall_covers.contains_key("0"));
        drop(app.update(Message::LoadTallCover("0".into())));
        assert!(matches!(app.tall_covers.get("0"), Some(None)));
        services.engine.shutdown();
    }
}
