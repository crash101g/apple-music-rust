use super::*;
use rust_glass::input::Event;

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn one_click_in_the_menu_of_a_song_plays_it_next() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
    app.input = input;
    {
        let mut state = app.app.lock();
        state.trust_library();
        state.screen = Screen::Songs;
        state.library.tracks[2].info.unavailable = true;
    }
    let mut host = Headless::new(1280, 900, 1.0).expect("GPU headless renderer");
    host.ctx.set_accessibility(true);
    app.setup(&mut host.ctx);
    host.settle(&mut app, 0.5);
    let find = |host: &Headless, label: &str| {
        let nodes = host.ctx.access_nodes();
        let node = nodes.iter().find(|node| node.label == label);
        node.map(|node| node.rect.center())
    };
    let open = |app: &mut GlassApp, host: &mut Headless, title: &str| {
        let at = find(host, title).unwrap_or_else(|| panic!("no {title}"));
        for event in [Event::PointerMoved(at), Event::SecondaryDown] {
            host.step(app, 1.0 / 60.0, &[event]);
        }
        host.settle(app, 0.6);
    };

    let song = track(1);
    open(&mut app, &mut host, &song.title);
    save_preview(&host, 1280, 900, "song-menu");
    assert!(
        find(&host, tr("Add to Queue")).is_some(),
        "it is still there"
    );
    while sent.try_recv().is_ok() {}
    let at = find(&host, tr("Play Next")).expect("Play Next");
    for event in [
        Event::PointerMoved(at),
        Event::PointerDown,
        Event::PointerUp,
    ] {
        host.step(&mut app, 1.0 / 60.0, &[event]);
    }
    let added: Vec<_> = std::iter::from_fn(|| sent.try_recv().ok())
        .filter(|message| matches!(message, Message::QueueAddFirst(_)))
        .collect();
    assert!(matches!(added.as_slice(), [Message::QueueAddFirst(next)] if next.id == song.id));
    host.settle(&mut app, 0.6);
    assert!(find(&host, tr("Play Next")).is_none(), "the menu closes");

    open(&mut app, &mut host, &track(2).title);
    assert!(
        find(&host, tr("Play Next")).is_none(),
        "it cannot be played"
    );
    services.engine.shutdown();
}

/// The first face stays short and nothing is lost: what it does not show is
/// one click away.
#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn every_action_of_a_song_is_in_the_menu_or_one_step_away() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
    app.input = input;
    let id = "1440000001";
    {
        let mut state = app.app.lock();
        state.trust_library();
        state.screen = Screen::Songs;
        state.library.tracks[1].id = am_core::Id::new(id);
        state.track_links.insert(
            id.into(),
            am_applemusic::client::SongLinks {
                artists: vec![
                    ("1".into(), "Studio Aurora".into()),
                    ("2".into(), "Mira".into()),
                ],
                ..Default::default()
            },
        );
        let video = am_applemusic::link::Video {
            id: "7".into(),
            post: false,
        };
        state.video.known.insert(id.into(), Some(video));
    }
    let mut host = Headless::new(1280, 900, 1.0).expect("GPU headless renderer");
    host.ctx.set_accessibility(true);
    app.setup(&mut host.ctx);
    host.settle(&mut app, 0.5);
    let find = |host: &Headless, label: &str| {
        let nodes = host.ctx.access_nodes();
        // The menu is drawn after the page under it.
        let node = nodes.iter().rev().find(|node| node.label == label);
        node.map(|node| node.rect.center())
    };
    let press = |app: &mut GlassApp, host: &mut Headless, label: &str| {
        let at = find(host, label).unwrap_or_else(|| panic!("no {label}"));
        for event in [
            Event::PointerMoved(at),
            Event::PointerDown,
            Event::PointerUp,
        ] {
            host.step(app, 1.0 / 60.0, &[event]);
        }
        host.settle(app, 0.6);
    };
    let open = |app: &mut GlassApp, host: &mut Headless| {
        let at = find(host, &track(1).title).expect("the song");
        for event in [Event::PointerMoved(at), Event::SecondaryDown] {
            host.step(app, 1.0 / 60.0, &[event]);
        }
        host.settle(app, 0.6);
    };

    open(&mut app, &mut host);
    save_preview(&host, 1280, 900, "song-menu-short");
    for label in [
        "Play",
        "Play Next",
        "Add to Queue",
        "Add to Playlist",
        "Download",
        "Add to Favourites",
        "Go to",
        "Share",
        "Create Station",
        "Suggest Less and Block",
        "Properties…",
    ] {
        assert!(find(&host, tr(label)).is_some(), "no {label}");
    }
    let faces: [(&str, &str, &[&str]); 3] = [
        ("Add to Queue", "queue", &["Last", "At Random"]),
        (
            "Go to",
            "pages",
            &["Studio Aurora", "Mira", "Show Album", "Watch the video"],
        ),
        (
            "Suggest Less and Block",
            "block",
            &["Suggest Less", "Block from Stations"],
        ),
    ];
    for (row, name, inside) in faces {
        for label in inside.iter().filter(|label| **label != "Studio Aurora") {
            assert!(find(&host, tr(label)).is_none(), "{label} is too early");
        }
        press(&mut app, &mut host, tr(row));
        save_preview(&host, 1280, 900, &format!("song-menu-{name}"));
        for label in inside {
            assert!(find(&host, tr(label)).is_some(), "no {label} in {row}");
        }
        press(&mut app, &mut host, tr("Back"));
        assert!(find(&host, tr("Play Next")).is_some(), "back from {row}");
    }

    while sent.try_recv().is_ok() {}
    press(&mut app, &mut host, tr("Suggest Less and Block"));
    press(
        &mut app,
        &mut host,
        &crate::lang::fill("Block {0}", &[&"Mira"]),
    );
    press_sent(
        &mut sent,
        |message| matches!(message, Message::Blocking(crate::blocking::Change::Block(crate::blocking::Block::Artist(name))) if name == "Mira"),
    );
    open(&mut app, &mut host);
    press(&mut app, &mut host, tr("Go to"));
    press(&mut app, &mut host, "Mira");
    press_sent(
        &mut sent,
        |message| matches!(message, Message::OpenArtistPage { id, .. } if id == "2"),
    );

    // A song of this computer has more than its properties, and no Apple
    // suggestions to ask less of.
    app.app.lock().library.tracks[1].id = am_core::Id::new("local:1");
    host.settle(&mut app, 0.3);
    open(&mut app, &mut host);
    save_preview(&host, 1280, 900, "song-menu-local");
    assert!(find(&host, tr("Properties…")).is_none());
    assert!(find(&host, tr("Suggest Less and Block")).is_none());
    assert!(find(&host, tr("Delete from Library")).is_some());
    press(&mut app, &mut host, tr("More Actions"));
    save_preview(&host, 1280, 900, "song-menu-more");
    assert!(find(&host, tr("Properties…")).is_some());
    services.engine.shutdown();
}

fn press_sent(
    sent: &mut tokio::sync::mpsc::UnboundedReceiver<Message>,
    wanted: impl Fn(&Message) -> bool,
) {
    let found = std::iter::from_fn(|| sent.try_recv().ok()).any(|message| wanted(&message));
    assert!(found, "the action was not sent");
}
