use super::*;
use am_config::MouseButtons;
use rust_glass::input::{Event, SideButton};

#[tokio::test]
#[ignore = "requires a GPU; presses the side buttons of a simulated mouse"]
async fn side_buttons_leave_alone_what_is_behind_a_menu_or_a_question() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let (tx, mut sent) = tokio::sync::mpsc::unbounded_channel();
    app.input = tx;
    let mut host = Headless::new(1280, 800, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    host.settle(&mut app, 0.5);
    let mut press = |app: &mut GlassApp, host: &mut Headless, button: SideButton| {
        while sent.try_recv().is_ok() {}
        host.step(app, 1.0 / 60.0, &[Event::SideDown(button)]);
        let asked: Vec<_> = std::iter::from_fn(|| sent.try_recv().ok())
            .filter_map(|message| match message {
                Message::Back => Some("back"),
                Message::Forward => Some("forward"),
                Message::Previous => Some("previous"),
                Message::Next => Some("next"),
                _ => None,
            })
            .collect();
        host.settle(app, 0.8);
        asked
    };
    use SideButton::{Back, Forward};
    assert_eq!(press(&mut app, &mut host, Back), ["back"]);
    assert_eq!(press(&mut app, &mut host, Forward), ["forward"]);

    // A menu only closes.
    let menu = Id::new("player-effects").with("bar");
    host.ctx.set_popup(menu, true);
    host.settle(&mut app, 0.8);
    assert!(press(&mut app, &mut host, Back).is_empty());
    assert!(!host.ctx.popup_open(menu));
    assert_eq!(press(&mut app, &mut host, Back), ["back"]);

    app.confirm = Some(Confirm::ResetSettings(crate::preferences::Page::Playback));
    host.settle(&mut app, 0.8);
    assert!(press(&mut app, &mut host, Back).is_empty());
    assert!(app.confirm.is_some(), "the question waits for its answer");
    app.confirm = None;
    host.settle(&mut app, 0.8);

    app.big_player.open = true;
    host.settle(&mut app, 1.5);
    assert!(app.big_player.covers && !app.big_player.fullscreen);
    assert!(press(&mut app, &mut host, Forward).is_empty());
    assert!(app.big_player.open);
    services.config.lock().ui.mouse_buttons = MouseButtons::Song;
    assert_eq!(press(&mut app, &mut host, Forward), ["next"]);
    assert_eq!(press(&mut app, &mut host, Back), ["previous"]);
    services.config.lock().ui.mouse_buttons = MouseButtons::Off;
    assert!(press(&mut app, &mut host, Back).is_empty());
    assert!(app.big_player.open);
    services.config.lock().ui.mouse_buttons = MouseButtons::Page;
    assert!(press(&mut app, &mut host, Back).is_empty());
    assert!(!app.big_player.open, "the player closes");
    services.engine.shutdown();
}
