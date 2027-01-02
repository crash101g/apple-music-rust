//! The songs of the library, next to the same page of Music on a Mac.
use super::*;
use rust_glass::input::Event;

#[tokio::test]
#[ignore = "requires a GPU; writes ../../target/ui-previews/song-table-*.png"]
async fn the_songs_of_the_library_are_a_table() {
    let services = services().await;
    services.config.lock().ui.interface = am_config::InterfaceStyle::Golden;
    for (name, dark, width) in [("light", false, 1180), ("dark", true, 900)] {
        let mut app = preview_app(services.clone());
        let mut host = Headless::new(width, 760, 1.0).expect("GPU headless renderer");
        app.setup(&mut host.ctx);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        app.input = tx;
        {
            let mut state = app.app.lock();
            state.dark = dark;
            state.screen = Screen::Songs;
            state.library.tracks = (0..1852).map(track).collect();
            for (day, track) in (1..).zip(&mut state.library.tracks) {
                track.info.added_at = std::num::NonZeroI64::new(day * 86_400_000);
            }
            state.now = Some(state.library.tracks[3].clone());
        }
        host.settle(&mut app, 0.5);
        host.ctx.set_accessibility(true);
        host.step(&mut app, 1. / 60., &[]);
        let at = |host: &Headless, label: &str| {
            let nodes = host.ctx.access_nodes();
            let node = nodes.iter().find(|node| node.label == label);
            node.expect("a part of the table").rect
        };
        let head = at(&host, "Sort by Artist");
        let title = app.app.lock().library.tracks[2].title.clone();
        let row = at(&host, &title).min + vec2(60.0, 12.0);
        let artist = vec2(head.min.x + 10.0, row.y);
        host.ctx.set_accessibility(false);
        let mut press = |at: Vec2| {
            for event in [
                Event::PointerMoved(at),
                Event::PointerDown,
                Event::PointerUp,
            ] {
                host.step(&mut app, 1. / 60., &[event]);
            }
            std::iter::from_fn(|| rx.try_recv().ok()).collect::<Vec<_>>()
        };
        let sent = press(head.center());
        assert!(sent.iter().any(|message| matches!(
            message,
            Message::SetSongSort(sort) if sort.key == am_config::SongKey::Artist
        )));
        let sent = press(artist);
        assert!(sent
            .iter()
            .any(|message| matches!(message, Message::OpenTrackArtist { .. })));
        let sent = press(row);
        assert!(sent
            .iter()
            .any(|message| matches!(message, Message::PlayTracks { .. })));
        // The song that was clicked stays lit where another order puts it.
        app.app.lock().library.tracks.swap(2, 9);
        host.settle(&mut app, 0.4);
        save_preview(&host, width, 760, &format!("song-table-{name}"));
        host.step(
            &mut app,
            1. / 60.,
            &[Event::Scroll(vec2(0.0, -400.0)), Event::PointerMoved(row)],
        );
        host.settle(&mut app, 0.6);
        save_preview(&host, width, 760, &format!("song-table-{name}-further"));
    }
    services.engine.shutdown();
    crate::theme::set_interface(am_config::InterfaceStyle::Classic);
}
