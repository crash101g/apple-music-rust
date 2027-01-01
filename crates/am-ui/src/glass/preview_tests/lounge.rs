use super::*;
use rust_glass::accessibility::Role;
use rust_glass::input::Event;

/// The sparkles leave only the lights and the controls, which still work, and bring
/// the rest back.
#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn the_lounge_has_only_its_lights_and_the_controls() {
    let services = services().await;
    for (width, height) in [(430, 860), (1000, 700), (1920, 1080)] {
        services.config.lock().ui.immersive = Default::default();
        let mut app = preview_app(services.clone());
        let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = input;
        let mut host = Headless::new(width, height, 1.0).expect("GPU headless renderer");
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        app.covers = Default::default();
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        app.big_player.open = true;
        host.settle(&mut app, 2.0);

        let button = |host: &Headless, name: &str| {
            let nodes = host.ctx.access_nodes();
            let found = nodes
                .iter()
                .rfind(|node| node.role == Role::Button && node.label == name);
            found.map(|node| node.rect)
        };
        let mut click = |host: &mut Headless, app: &mut GlassApp, name: &str| {
            let at = button(host, name).unwrap_or_else(|| panic!("no {name} at {width}"));
            assert!(host.ctx.screen.contains(at.min) && host.ctx.screen.contains(at.max));
            for event in [
                Event::PointerMoved(at.center()),
                Event::PointerDown,
                Event::PointerUp,
            ] {
                host.step(app, 1.0 / 60.0, &[event]);
            }
            let asked: Vec<_> = std::iter::from_fn(|| sent.try_recv().ok()).collect();
            for message in &asked {
                if let Message::SetImmersive(shown) = message {
                    services.config.lock().ui.immersive = *shown;
                }
            }
            host.step(app, 1.0 / 60.0, &[Event::PointerMoved(vec2(5.0, 300.0))]);
            host.settle(app, 2.0);
            asked
        };
        click(&mut host, &mut app, tr("Lounge Mode"));
        assert!(services.config.lock().ui.immersive.lounge, "at {width}");
        save_preview(&host, width, height, &format!("lounge-{width}"));
        for gone in ["Customize the Player", "Hide Queue", "Lounge Mode"] {
            assert!(button(&host, tr(gone)).is_none(), "{gone} at {width}");
        }
        let next = click(&mut host, &mut app, tr("Next"));
        assert!(next.iter().any(|message| matches!(message, Message::Next)));

        host.settle(&mut app, 9.0);
        save_preview(&host, width, height, &format!("lounge-later-{width}"));
        click(&mut host, &mut app, tr("Exit Lounge Mode"));
        let after = services.config.lock().ui.immersive;
        assert_eq!(after, Default::default(), "the rest is as it was");
        assert!(button(&host, tr("Customize the Player")).is_some());
    }
    services.engine.shutdown();
}
