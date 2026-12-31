use super::*;
use rust_glass::accessibility::Role;
use rust_glass::input::Event;

/// The button puts the whole lyrics in the immersive player and takes them away,
/// and a line of them moves the song.
#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn the_lyrics_button_opens_them_in_the_immersive_player() {
    let services = services().await;
    for (width, height) in [(430, 860), (1000, 700), (1440, 900), (1920, 1080)] {
        let mut app = preview_app(services.clone());
        let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = input;
        {
            let mut state = app.app.lock();
            state.lyrics = am_applemusic::lyrics::parse_ttml(&preview_lyrics());
            state.position_ms = 68_000;
        }
        let mut host = Headless::new(width, height, 1.0).expect("GPU headless renderer");
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        app.covers = Default::default();
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        app.big_player.open = true;
        host.settle(&mut app, 5.0);

        let screen = host.ctx.screen;
        let button = |host: &Headless, name: &str| {
            let nodes = host.ctx.access_nodes();
            let found = nodes
                .iter()
                .rfind(|node| node.role == Role::Button && node.label == name);
            found.map(|node| node.rect)
        };
        let click = |host: &mut Headless, app: &mut GlassApp, at| {
            for event in [
                Event::PointerMoved(at),
                Event::PointerDown,
                Event::PointerUp,
            ] {
                host.step(app, 1.0 / 60.0, &[event]);
            }
            host.settle(app, 2.0);
        };
        let show = button(&host, tr("Show Lyrics")).expect("the button of the lyrics");
        let options = button(&host, tr("Customize the Player")).expect("the options");
        assert!(screen.contains(options.min) && options.max.x <= show.min.x);
        click(&mut host, &mut app, show.center());
        assert!(app.big_player.immersive.full_lyrics, "at {width}");
        save_preview(&host, width, height, &format!("full-lyrics-{width}"));

        // In the middle of the lines, clear of the queue.
        while sent.try_recv().is_ok() {}
        let x = if width < 900 { 0.4 } else { 0.62 };
        let mut sought = false;
        for y in 40..70 {
            let at = vec2(width as f32 * x, height as f32 * y as f32 / 100.0);
            click(&mut host, &mut app, at);
            sought |= std::iter::from_fn(|| sent.try_recv().ok())
                .any(|message| matches!(message, Message::Seek(_)));
            if sought {
                break;
            }
        }
        assert!(sought, "no line moves the song at {width}");

        let hide = button(&host, tr("Hide Lyrics")).expect("the same button");
        click(&mut host, &mut app, hide.center());
        assert!(!app.big_player.immersive.full_lyrics);
        assert!(app.big_player.open, "still in the player");
    }
    services.engine.shutdown();
}
