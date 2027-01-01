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
