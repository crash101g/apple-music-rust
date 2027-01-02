use super::*;
use rust_glass::input::{Event, Key, Modifiers};

fn step(app: &mut GlassApp, ctx: &mut Context, events: &[Event]) {
    ctx.begin_frame(vec2(900.0, 700.0), 1.0, 0.0, events);
    app.full_screen_key(ctx);
    app.follow_fullscreen(ctx, Some(false));
    ctx.end_frame();
}

#[tokio::test]
async fn the_keys_of_the_mac_fill_the_screen_and_bring_the_window_back() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let mut ctx = Context::new();
    let held = Modifiers {
        command: true,
        ctrl: true,
        ..Default::default()
    };
    let keys = [
        Event::Modifiers(held),
        Event::Key(Key::Char('f')),
        Event::Modifiers(Modifiers::default()),
    ];
    let mac = cfg!(target_os = "macos");
    step(&mut app, &mut ctx, &keys);
    assert_eq!(app.fills_screen(), mac);
    assert!(!app.big_player.fullscreen, "the player is closed");
    // The immersive player closes without taking the window out.
    step(&mut app, &mut ctx, &[]);
    assert_eq!(app.fills_screen(), mac);
    step(&mut app, &mut ctx, &keys);
    assert!(!app.fills_screen());
    services.engine.shutdown();
}

#[tokio::test]
async fn command_and_f_alone_still_searches() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let mut ctx = Context::new();
    let held = Modifiers {
        command: true,
        ..Default::default()
    };
    let keys = [Event::Modifiers(held), Event::Key(Key::Char('f'))];
    ctx.begin_frame(vec2(900.0, 700.0), 1.0, 0.0, &keys);
    app.full_screen_key(&mut ctx);
    assert!(!app.fills_screen());
    assert!(ctx.input.take_key(Key::Char('f')), "left to the search");
    ctx.end_frame();
    services.engine.shutdown();
}

#[tokio::test]
async fn the_window_comes_back_before_it_is_hidden() {
    let services = services().await;
    let mut app = preview_app(services.clone());
    let mut ctx = Context::new();
    assert!(!app.leaves_before_hiding(&mut ctx), "nothing to leave");
    app.enter_full_screen(&mut ctx);
    assert_eq!(
        app.leaves_before_hiding(&mut ctx),
        cfg!(target_os = "macos")
    );
    assert!(!app.hide_after_full_screen(&mut ctx), "not yet");
    services.engine.shutdown();
}
