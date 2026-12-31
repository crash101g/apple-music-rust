use super::*;

/// The list of the artists with made-up pictures, some of them missing.
#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn render_library_artists() {
    const NAMES: [&str; 12] = [
        "$NOT",
        "21 Savage",
        "21 Savage & Doja Cat",
        "21 Savage, Travis Scott & Metro Boomin with a Very Long Name for a Narrow Window",
        "Beyoncé",
        "Björk",
        "Uploaded",
        "宇多田ヒカル",
        "فيروز",
        "Artist 10",
        "Artist 11",
        "Artist 12",
    ];
    let services = services().await;
    for (width, height, dark, name) in [
        (1280, 900, true, "artists-desktop-dark"),
        (1280, 900, false, "artists-desktop-light"),
        (390, 844, true, "artists-narrow-dark"),
        (390, 844, false, "artists-narrow-light"),
    ] {
        let mut app = preview_app(services.clone());
        let (sender, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = sender;
        let mut host = Headless::new(width, height, 1.0).expect("preview renderer");
        app.setup(&mut host.ctx);
        {
            let mut state = app.app.lock();
            state.screen = Screen::Artists;
            state.dark = dark;
            // More rows than the window has room for.
            let more = (0..2_000).map(|n| format!("Zoe {n:04}"));
            let names = NAMES.iter().map(|name| name.to_string()).chain(more);
            state.library.account_tracks = names
                .enumerate()
                .map(|(index, name)| {
                    let mut song = track(0);
                    song.id = am_core::Id::new(index.to_string());
                    song.artist = name;
                    song
                })
                .collect();
            state.rebuild_library_tracks();
        }
        for (index, artist) in NAMES.iter().enumerate().filter(|(index, _)| index % 4 != 2) {
            let picture = am_core::Artwork {
                url_template: format!("preview://artist-{index}/{{w}}/{{h}}"),
                width: None,
                height: None,
            };
            let hue = (index * 15) as u8;
            let pixels = image::RgbaImage::from_fn(256, 256, |x, y| {
                let (dx, dy) = (x as f32 - 128.0, y as f32 - 100.0);
                let face = dx * dx + dy * dy < 55.0 * 55.0 || (y > 170 && dx.abs() < 80.0);
                let shade = if face { 235 } else { 60 + (y / 4) as u8 };
                image::Rgba([shade, 230 - hue, 40 + hue, 255])
            });
            let image = host.ctx.add_image(256, 256, pixels.into_raw());
            let url = picture.sized(crate::ARTWORK_THUMBNAIL_SIZE);
            app.covers.insert(url, image, None);
            let mut state = app.app.lock();
            state
                .artist_pictures
                .show_for_test(artist, &index.to_string(), picture);
        }
        host.settle(&mut app, 0.6);
        save_preview(&host, width, height, name);

        // Only the rows on screen are asked for.
        let mut wanted = Vec::new();
        while let Ok(message) = sent.try_recv() {
            if let Message::ArtistPictures(
                crate::artist_pictures::ArtistPicturesMessage::OnScreen(names),
            ) = message
            {
                wanted = names;
            }
        }
        assert!(wanted.len() < 20, "{} artists asked for", wanted.len());
        assert!(wanted.iter().any(|name| name == "Uploaded"));

        // Every row can be named and reached.
        host.ctx.set_accessibility(true);
        host.settle(&mut app, 0.1);
        let nodes = host.ctx.access_nodes();
        for label in ["21 Savage & Doja Cat", "Zoe 1999"] {
            assert!(nodes.iter().any(|node| node.label == label), "{label}");
        }
    }
    services.engine.shutdown();
}

/// An artist of the library: their songs and those they made some with.
#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn render_artist_collaborations() {
    const CREDITS: [&str; 7] = [
        "21 Savage",
        "21 Savage (feat. Doja Cat)",
        "Metro Boomin",
        "21 Savage & Metro Boomin",
        "Travis Scott",
        "21 Savage, Travis Scott & Metro Boomin",
        "Doja Cat",
    ];
    let services = services().await;
    for (width, height, dark, name) in [
        (1280, 900, true, "artist-with-desktop-dark"),
        (390, 844, false, "artist-with-narrow-light"),
    ] {
        let mut app = preview_app(services.clone());
        let mut host = Headless::new(width, height, 1.0).expect("preview renderer");
        app.setup(&mut host.ctx);
        {
            let mut state = app.app.lock();
            state.dark = dark;
            state.library.account_tracks = CREDITS
                .iter()
                .enumerate()
                .map(|(index, credit)| {
                    let mut song = track(0);
                    song.id = am_core::Id::new(index.to_string());
                    song.title = format!("Song {index}");
                    song.artist = credit.to_string();
                    song
                })
                .collect();
            state.rebuild_library_tracks();
            let _ = state.update(Message::OpenArtist("21 Savage".into()));
            assert_eq!(state.detail_tracks.len(), 4);
        }
        host.settle(&mut app, 0.6);
        save_preview(&host, width, height, name);
    }
    services.engine.shutdown();
}
