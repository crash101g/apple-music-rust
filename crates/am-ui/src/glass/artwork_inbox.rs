//! The renderer doesn't take frames while the window is hidden. Keep only
//! the keys it needs to request again, never a backlog of full-size pixels.
use super::{DecodedArtwork, GlassApp, Message};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Inbox {
    pub ready: Vec<DecodedArtwork>,
    deferred: Option<HashSet<String>>,
}

impl Inbox {
    pub fn suspended(&self) -> bool {
        self.deferred.is_some()
    }

    /// A worker queued before suspension may only start after it.
    pub fn defer(&mut self, key: &str) -> bool {
        let Some(deferred) = &mut self.deferred else {
            return false;
        };
        deferred.insert(key.to_owned());
        true
    }

    /// The window may also have disappeared during decoding.
    pub fn push(&mut self, cover: DecodedArtwork) -> bool {
        if let Some(deferred) = &mut self.deferred {
            deferred.insert(cover.url);
            false
        } else {
            self.ready.push(cover);
            true
        }
    }

    fn suspend(&mut self) {
        let deferred = self.deferred.get_or_insert_with(HashSet::new);
        deferred.extend(self.ready.drain(..).map(|cover| cover.url));
    }
}

impl GlassApp {
    pub(super) fn artwork_visibility(&mut self, visible: bool) {
        if !visible {
            self.pending_artwork.lock().suspend();
            // Requests in flight can finish while hidden. Let the next
            // frame retry missing images, including disk-only thumbnails.
            let cache = &self.covers;
            self.artwork_requested.get_mut().retain(|url| {
                cache.contains(
                    url.strip_prefix(crate::library_cache::DISK_ART)
                        .unwrap_or(url),
                )
            });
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
        inbox.suspend();
        assert!(inbox.ready.is_empty());
        assert!(!inbox.push(cover("during")));
        assert!(inbox.defer("after"));
        inbox.suspend();
        assert!(inbox.ready.is_empty());
        assert_eq!(
            inbox.deferred.take().unwrap(),
            ["before", "during", "after"].map(String::from).into()
        );
        assert!(inbox.push(cover("back")));
        assert_eq!(inbox.ready.len(), 1);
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
