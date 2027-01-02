use super::*;
use rust_glass::input::Event;

const FRAME: f64 = 1.0 / 60.0;

/// Where the row of the song to come at `place` is seen.
fn row(app: &GlassApp, place: usize) -> Rect {
    let rows = &app.big_player.immersive.reorder.rows;
    rows.iter()
        .find(|row| row.place == place)
        .expect("row")
        .seen
}

fn save(host: &Headless, name: &str) {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-previews");
    std::fs::create_dir_all(&folder).expect("preview folder");
    let path = folder.join(format!("{name}.png"));
    image::save_buffer(path, &host.pixels(), 1440, 900, image::ColorType::Rgba8).expect("preview");
}

/// A row of the immersive queue is carried to another place, also past the
/// rows in sight. A click still plays it.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn songs_of_the_immersive_queue_are_dragged() {
    let services = services().await;
    services.config.lock().ui.immersive = am_config::ImmersiveConfig {
        covers: false,
        lyrics: false,
        ..Default::default()
    };
    let mut app = preview_app(services.clone());
    {
        let mut state = app.app.lock();
        state.queue = (0..30)
            .map(|index| am_core::Track {
                id: am_core::Id::new(format!("queued-{index}")),
                title: format!("Queued {index}"),
                ..track(0)
            })
            .collect();
        state.number_received_queue();
        state.queue_index = 0;
        state.now = state.queue.first().cloned();
    }
    app.big_player.open = true;
    let mut host = Headless::new(1440, 900, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    host.settle(&mut app, 2.0);

    let (input, mut messages) = tokio::sync::mpsc::unbounded_channel();
    app.input = input;
    // The places it was moved from and to, among the songs to come, and
    // whether a song was asked to play.
    let mut sent = |app: &GlassApp| {
        let state = app.app.lock();
        let place = |row: crate::queue::Row| {
            let place = row.upcoming(&state.queue_entries, state.queue_index);
            place.expect("a row")
        };
        let (mut moved, mut played) = (None, false);
        while let Ok(message) = messages.try_recv() {
            match message {
                Message::MoveQueueRow { from, to } => moved = Some((place(from), place(to))),
                Message::PlayQueueRow(_) => played = true,
                _ => {}
            }
        }
        (moved, played)
    };
    let pick = |host: &mut Headless, app: &mut GlassApp, from: Vec2, to: Vec2| {
        host.step(app, FRAME, &[Event::PointerMoved(from)]);
        host.step(app, FRAME, &[Event::PointerDown]);
        for i in 1..=10 {
            let at = from + (to - from) * (i as f32 / 10.0);
            host.step(app, FRAME, &[Event::PointerMoved(at)]);
        }
    };
    let first = row(&app, 0);
    let third = row(&app, 2);
    // Just past the middle of the third row.
    let grab = first.center();
    pick(
        &mut host,
        &mut app,
        grab,
        vec2(grab.x, third.center().y + 4.0),
    );
    assert!(app.big_player.immersive.reorder.carrying());
    save(&host, "immersive-queue-drag");
    host.step(&mut app, FRAME, &[Event::PointerUp]);
    assert_eq!(sent(&app), (Some((0, 2)), false));
    assert!(!app.big_player.immersive.reorder.carrying());

    // Held at the lower end, the list runs by itself.
    let last = app
        .big_player
        .immersive
        .reorder
        .rows
        .last()
        .expect("rows")
        .seen;
    let low = vec2(grab.x, last.max.y + 10.0);
    pick(&mut host, &mut app, grab, low);
    for _ in 0..90 {
        host.step(&mut app, FRAME, &[]);
    }
    save(&host, "immersive-queue-drag-edge");
    host.step(&mut app, FRAME, &[Event::PointerUp]);
    let (moved, played) = sent(&app);
    let (from, to) = moved.expect("a move");
    assert!(from == 0 && to > 10 && !played, "{from} {to} {played}");

    // A click still plays.
    host.settle(&mut app, 0.5);
    let middle = vec2(grab.x, third.center().y);
    for event in [
        Event::PointerMoved(middle),
        Event::PointerDown,
        Event::PointerUp,
    ] {
        host.step(&mut app, FRAME, &[event]);
    }
    assert_eq!(sent(&app), (None, true));
    services.engine.shutdown();
}
