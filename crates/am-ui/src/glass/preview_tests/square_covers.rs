use super::*;
use rust_glass::input::{Event, Key};

#[tokio::test]
#[ignore = "requires a GPU; checks the two cover layouts using simulated input"]
async fn square_covers_keep_the_actions_and_track_list_separate() {
    let services = services().await;
    for (w, h, playlist) in [
        (390, 844, false),
        (920, 720, true),
        (1280, 900, false),
        (2100, 900, true),
        (2560, 720, false),
    ] {
        let mut app = preview_app(services.clone());
        let (tx, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = tx;
        {
            let mut state = app.app.lock();
            state.dark = w != 920;
            state.history.push(Screen::Home);
            state.detail_tracks = state.library.tracks.clone().into();
            if playlist {
                std::sync::Arc::make_mut(&mut state.detail_tracks)[0]
                    .info
                    .unavailable = true;
                state.screen = Screen::Playlist("p.example".into());
                state.detail_title = "A long name for a collection of songs from the coast".into();
            } else {
                state.screen = Screen::Album("album-0".into());
                state.detail_album = Some(state.library.albums[0].clone());
                state.detail_title = "Chromatic Studies".into();
            }
            let _ = state.update(Message::SetSquareCovers(true));
        }
        let mut host = Headless::new(w, h, 1.0).unwrap();
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        let image = host.ctx.add_image(256, 256, cover_pixels());
        app.covers
            .insert(artwork().sized(ARTWORK_DETAIL_SIZE), image, None);
        host.settle(&mut app, 0.5);
        let find = |host: &Headless, label: &str| {
            host.ctx
                .access_nodes()
                .iter()
                .find(|node| node.label == label)
                .unwrap_or_else(|| panic!("no {label} at {w}"))
                .rect
        };
        let play = find(&host, tr("Play"));
        let id = host
            .ctx
            .access_nodes()
            .iter()
            .find(|node| node.rect == play && node.label == tr("Play"))
            .unwrap()
            .id;
        let shuffle = find(&host, tr("Shuffle"));
        let menu = find(&host, tr("More Options"));
        assert!(shuffle.max.x <= play.min.x && play.max.x <= menu.min.x);
        assert!(menu.max.x <= w as f32);
        assert!(play.max.y < find(&host, &track(0).title).min.y);
        save_preview(&host, w, h, &format!("square-cover-{w}"));
        if w == 390 {
            services.config.lock().ui.square_covers = false;
            host.settle(&mut app, 0.3);
            assert_eq!(find(&host, tr("Play")), play);
        } else {
            assert!(play.max.y < h as f32 * 0.65);
        }
        for event in [
            Event::PointerMoved(play.center()),
            Event::PointerDown,
            Event::PointerUp,
        ] {
            host.step(&mut app, 1.0 / 60.0, &[event]);
        }
        let mut played = || {
            let commands = std::iter::from_fn(|| sent.try_recv().ok())
                .filter(|msg| matches!(msg, Message::PlayTracks { .. } | Message::KeysPressed(_)))
                .collect::<Vec<_>>();
            let first = if playlist { 1 } else { 0 };
            assert!(matches!(commands.as_slice(),
                [Message::PlayTracks { start, tracks }] if *start == first && tracks.len() == 4
            ));
        };
        played();
        host.ctx.move_focus_to(id);
        host.step(&mut app, 1.0 / 60.0, &[Event::Key(Key::Space)]);
        host.step(&mut app, 1.0 / 60.0, &[Event::KeyRepeat(Key::Space)]);
        played();
    }
    services.engine.shutdown();
}
