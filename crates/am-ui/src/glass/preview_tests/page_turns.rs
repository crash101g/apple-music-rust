//! The pages on their way in and out, for the eye, and what is left after.
use super::*;
use rust_glass::input::Event;

/// Moments of a page that turns, in frames of a 60th of a second.
const MOMENTS: [usize; 6] = [1, 4, 7, 10, 15, 40];

fn press(host: &mut Headless, app: &mut GlassApp, at: Vec2) {
    for event in [
        Event::PointerMoved(at),
        Event::PointerDown,
        Event::PointerUp,
    ] {
        host.step(app, 1.0 / 60.0, &[event]);
    }
}

fn go(app: &GlassApp, to: Screen) {
    let mut state = app.app.lock();
    let from = std::mem::replace(&mut state.screen, to);
    state.history.push(from);
}

fn back(app: &GlassApp) {
    let mut state = app.app.lock();
    state.screen = state.history.pop().expect("a page before");
}

fn film(host: &mut Headless, app: &mut GlassApp, (w, h): (u32, u32), name: &str) {
    let mut frame = 0;
    for moment in MOMENTS {
        while frame < moment {
            host.step(app, 1.0 / 60.0, &[]);
            frame += 1;
        }
        save_preview(host, w, h, &format!("turn-{name}-{w}-{moment:02}"));
    }
    assert!(app.page_turn.is_none(), "{name} at {w} is over");
}

fn stage(services: Arc<Services>, size: (u32, u32)) -> (GlassApp, Headless) {
    let mut app = preview_app(services);
    app.app.lock().dark = true;
    let mut host = Headless::new(size.0, size.1, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    let cover = host.ctx.add_image(256, 256, cover_pixels());
    app.covers
        .insert("preview://cover/800/800".into(), cover, None);
    (app, host)
}

#[tokio::test]
#[ignore = "requires a GPU; writes ../../target/ui-previews/turn-*.png"]
async fn pages_on_their_way() {
    let services = services().await;
    services.config.lock().ui.interface = am_config::InterfaceStyle::Golden;
    for size in [(390, 844), (1207, 840)] {
        let (mut app, mut host) = stage(services.clone(), size);
        {
            let mut state = app.app.lock();
            let album = state.library.albums[0].clone();
            state.detail_title = album.title.clone();
            state.detail_tracks = Arc::new((0..9).map(|index| track(index % 4)).collect());
            state.detail_album = Some(album);
        }
        host.settle(&mut app, 1.0);
        let album = Screen::Album(app.app.lock().library.albums[0].id.0.clone());
        let card = vec2(size.0 as f32 * 0.3, 600.0);
        press(&mut host, &mut app, card);
        go(&app, album);
        film(&mut host, &mut app, size, "card");
        back(&app);
        film(&mut host, &mut app, size, "back");
        app.app.lock().screen = Screen::Library;
        film(&mut host, &mut app, size, "tab");
        press(&mut host, &mut app, vec2(40.0, 200.0));
        go(&app, Screen::Albums);
        film(&mut host, &mut app, size, "row");
    }
    services.engine.shutdown();
    crate::theme::set_interface(am_config::InterfaceStyle::Classic);
}
