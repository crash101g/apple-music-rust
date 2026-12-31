use super::*;
use am_config::ImmersiveLyrics;
use rust_glass::accessibility::Role;
use rust_glass::input::Event;

/// The button offers the whole lyrics, the words being sung or none, and a line of
/// the whole ones moves the song.
#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn the_lyrics_button_offers_both_kinds() {
    let services = services().await;
    for (width, height) in [(430, 860), (1000, 700), (1440, 900), (1920, 1080)] {
        services.config.lock().ui.immersive = Default::default();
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
        // The menu asks for it, and the app would write it in the settings.
        let mut choose = |host: &mut Headless, app: &mut GlassApp, name: &'static str| {
            let at = button(host, tr("Lyrics")).expect("the button of the lyrics");
            click(host, app, at.center());
            save_preview(host, width, height, &format!("lyrics-choice-{width}"));
            let nodes = host.ctx.access_nodes();
            let row = nodes.iter().rfind(|node| node.label == tr(name));
            let row = row.unwrap_or_else(|| panic!("no {name} at {width}")).rect;
            assert!(screen.contains(row.min) && screen.contains(row.max));
            click(host, app, row.center());
            let asked = std::iter::from_fn(|| sent.try_recv().ok())
                .filter_map(|message| match message {
                    Message::SetImmersive(shown) => Some(shown),
                    _ => None,
                })
                .last()
                .unwrap_or_else(|| panic!("{name} does nothing at {width}"));
            services.config.lock().ui.immersive = asked;
            host.settle(app, 2.0);
            asked.shown_lyrics()
        };
        let options = button(&host, tr("Customize the Player")).expect("the options");
        assert!(screen.contains(options.min));
        let words = choose(&mut host, &mut app, "Lyrics in the Middle");
        assert_eq!(words, ImmersiveLyrics::Words);
        let hidden = choose(&mut host, &mut app, "Hide Lyrics");
        assert_eq!(hidden, ImmersiveLyrics::Hidden);
        let full = choose(&mut host, &mut app, "Full Lyrics");
        assert_eq!(full, ImmersiveLyrics::Full);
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

        assert!(app.big_player.open, "still in the player");
    }
    services.engine.shutdown();
}
