use super::*;
use crate::smart_playlists::{Comparison, Order, Playlist, Rule, Rules, Tag};
use am_config::DesignStyle::{Frosted, LiquidGlass, Solid};
use rust_glass::input::{Event, Key};

fn click(host: &mut Headless, app: &mut GlassApp, label: &str) {
    let nodes = host.ctx.access_nodes();
    let node = nodes
        .iter()
        .find(|node| node.label == label && node.focusable)
        .unwrap_or_else(|| {
            panic!(
                "missing {label}: {:?}",
                nodes
                    .iter()
                    .filter(|n| n.focusable)
                    .map(|n| &n.label)
                    .collect::<Vec<_>>()
            )
        });
    let at = node.rect.center();
    for event in [
        Event::PointerMoved(at),
        Event::PointerDown,
        Event::PointerUp,
    ] {
        host.step(app, 1.0 / 60.0, &[event]);
    }
    host.settle(app, 0.5);
}

#[tokio::test]
#[ignore = "requires a GPU; synthetic library and headless input only"]
async fn smart_playlists_render_and_queue_in_filtered_order() {
    let root = tempfile::tempdir().unwrap();
    let mut service = services().await;
    Arc::get_mut(&mut service).unwrap().paths.data_dir = root.path().to_path_buf();
    crate::lang::tests::only_here("en-GB");
    for (w, h, dark, design) in [
        (1280, 820, true, LiquidGlass),
        (390, 844, false, Frosted),
        (800, 700, true, Solid),
    ] {
        let mut app = preview_app(service.clone());
        let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = input;
        {
            let mut state = app.app.lock();
            state.dark = dark;
            state.services.config.lock().ui.design = design;
            state.library.tracks = (0..8).map(track).collect();
            state.library.tracks[6].info.genre = Some("Jazz".into());
            state.smart.lists = vec![Playlist {
                id: 9,
                name: "After Hours".into(),
                rules: Rules {
                    rows: vec![
                        Rule::Text(Tag::Genre, Comparison::Contains, "electronic".into()),
                        Rule::Duration {
                            longer: false,
                            seconds: 300,
                        },
                    ],
                    order: Order::Title,
                    limit: Some(6),
                    ..Default::default()
                },
            }];
            state.screen = Screen::SmartPlaylist(Some(9));
        }
        let mut host = Headless::new(w, h, 1.).expect("GPU headless renderer");
        app.setup(&mut host.ctx);
        host.ctx.set_accessibility(true);
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        host.settle(&mut app, 0.8);
        save_preview(&host, w, h, &format!("smart-list-{w}"));
        let expected = [2, 1, 5, 3, 7, 0].map(track);
        for (label, index) in [
            (tr("Play"), Some(0)),
            (tr("Shuffle"), None),
            ("Night Drive", Some(3)),
        ] {
            click(&mut host, &mut app, label);
            let action = std::iter::from_fn(|| sent.try_recv().ok())
                .find(|msg| matches!(msg, Message::PlayTracks { .. } | Message::PlayShuffled(_)));
            match (action, index) {
                (Some(Message::PlayTracks { tracks, start }), Some(row)) => {
                    assert_eq!(tracks, expected);
                    assert_eq!(start, row);
                }
                (Some(Message::PlayShuffled(tracks)), None) => assert_eq!(tracks, expected),
                _ => panic!("unexpected action for {label} at {w}"),
            }
        }
        click(&mut host, &mut app, tr("Edit Rules"));
        save_preview(&host, w, h, &format!("smart-editor-{w}"));
        click(&mut host, &mut app, tr("Name"));
        host.step(&mut app, 1. / 60., &[Event::Text("!".into())]);
        host.step(&mut app, 1. / 60., &[Event::Key(Key::Enter)]);
        let saved = std::iter::from_fn(|| sent.try_recv().ok())
            .find_map(|msg| match msg {
                Message::SmartPlaylist(edit) => Some(edit),
                _ => None,
            })
            .expect("Enter saves the rule editor");
        assert_eq!(saved.id, Some(9));
        assert!(saved.edit.unwrap().name.contains('!'));
        click(&mut host, &mut app, tr("Cancel"));
        click(&mut host, &mut app, tr("Delete Playlist"));
        save_preview(&host, w, h, &format!("smart-confirm-{w}"));
        click(&mut host, &mut app, tr("Cancel"));
        assert!(!std::iter::from_fn(|| sent.try_recv().ok())
            .any(|msg| matches!(msg, Message::SmartPlaylist(_))));
        {
            let mut state = app.app.lock();
            state.library.tracks.clear();
            state.smart.library_changed();
        }
        host.settle(&mut app, 0.5);
        assert!(host
            .ctx
            .access_nodes()
            .iter()
            .any(|n| n.label == tr("No Matching Songs")));
        save_preview(&host, w, h, &format!("smart-empty-{w}"));
        app.app.lock().screen = Screen::Playlists;
        host.settle(&mut app, 0.6);
        save_preview(&host, w, h, &format!("smart-overview-{w}"));
        click(&mut host, &mut app, tr("New Smart Playlist"));
        assert!(std::iter::from_fn(|| sent.try_recv().ok())
            .any(|msg| matches!(msg, Message::Navigate(Screen::SmartPlaylist(None)))));
        app.app.lock().screen = Screen::SmartPlaylist(None);
        host.settle(&mut app, 0.6);
        save_preview(&host, w, h, &format!("smart-new-{w}"));
    }
    service.engine.shutdown();
}

#[tokio::test]
async fn smart_editor_fits_every_language_and_can_be_used_from_the_keyboard() {
    let service = services().await;
    let mut app = preview_app(service.clone());
    let mut ctx = Context::new();
    ctx.set_accessibility(true);
    app.setup(&mut ctx);
    let mut time = 0.0;
    let mut frame = |ctx: &mut Context, app: &mut GlassApp, width, events: &[Event]| {
        for n in 0..4 {
            time += 1. / 60.;
            ctx.begin_frame(
                vec2(width, 960.),
                1.,
                time,
                if n == 0 { events } else { &[] },
            );
            app.update(ctx, &FrameInfo::default());
            ctx.end_frame();
        }
    };
    let find = |ctx: &Context, text: &str| {
        ctx.access_nodes()
            .iter()
            .find(|node| node.label == text && node.focusable)
            .unwrap_or_else(|| panic!("missing {text}"))
            .clone()
    };
    for width in [390., 1280.] {
        for lang in LANGUAGES {
            crate::lang::tests::only_here(lang.tag);
            app.smart_page = None;
            app.app.lock().screen = Screen::SmartPlaylist(None);
            frame(&mut ctx, &mut app, width, &[]);
            ctx.move_focus_to(find(&ctx, tr("Name")).id);
            frame(
                &mut ctx,
                &mut app,
                width,
                &[Event::Text("After Hours".into())],
            );
            ctx.move_focus_to(find(&ctx, tr("Add Rule")).id);
            frame(&mut ctx, &mut app, width, &[Event::Key(Key::Enter)]);
            let nodes = ctx.access_nodes();
            assert!(
                nodes.iter().any(|n| n.label == tr("Match Any")),
                "{}",
                lang.tag
            );
            let hint = nodes
                .iter()
                .find(|n| n.label == tr("Complete the rules to see matches."))
                .unwrap();
            let cancel = find(&ctx, tr("Cancel"));
            assert!(
                hint.rect.max.y <= cancel.rect.min.y,
                "{} at {width}",
                lang.tag
            );
            for label in [
                tr("Favourite"),
                tr("Yes"),
                tr("Artist"),
                tr("Contains"),
                tr("As in Songs"),
                tr("Song Limit"),
                tr("Cancel"),
            ] {
                let item = find(&ctx, label);
                assert!(
                    item.rect.min.x >= 0. && item.rect.max.x <= width,
                    "{label} {:?} at {width}",
                    item.rect
                );
            }
            ctx.move_focus_to(find(&ctx, tr("Remove Rule")).id);
            frame(&mut ctx, &mut app, width, &[Event::Key(Key::Enter)]);
            assert!(!ctx
                .access_nodes()
                .iter()
                .any(|n| n.label == tr("Match Any")));
        }
    }
    service.engine.shutdown();
}
