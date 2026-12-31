use super::*;
use rust_glass::input::Event;

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn a_tap_on_the_cover_opens_the_immersive_player_in_a_narrow_window() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let mut host = Headless::new(390, 844, 1.0).expect("GPU headless renderer");
    host.ctx.set_accessibility(true);
    app.setup(&mut host.ctx);
    app.covers = Default::default();
    let cover = host.ctx.add_image(256, 256, cover_pixels());
    app.covers
        .insert("preview://cover/800/800".into(), cover, None);
    host.settle(&mut app, 0.5);
    let press = |app: &mut GlassApp, host: &mut Headless, label: &str| {
        let nodes = host.ctx.access_nodes();
        let node = nodes.iter().find(|node| node.label == label);
        let at = node.unwrap_or_else(|| panic!("no {label}")).rect.center();
        for event in [Event::PointerMoved(at), Event::TouchDown, Event::PointerUp] {
            host.step(app, 1.0 / 60.0, &[event]);
        }
        host.settle(app, 2.0);
    };
    press(&mut app, &mut host, tr("Open the Immersive Player"));
    assert!(app.big_player.open && app.big_player.covers);
    assert!(!app.big_player.fullscreen, "it stays in its window");
    save_preview(&host, 390, 844, "immersive-phone");
    press(&mut app, &mut host, tr("Full Screen"));
    assert!(app.big_player.fullscreen);
    assert!(!services.config.lock().ui.immersive.fullscreen);
    press(&mut app, &mut host, tr("Exit Full Screen"));
    assert!(app.big_player.open && !app.big_player.fullscreen);
    press(&mut app, &mut host, tr("Close the Player"));
    assert!(!app.big_player.open);
    services.engine.shutdown();
}
