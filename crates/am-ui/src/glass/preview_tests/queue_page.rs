use super::*;
use rust_glass::input::Event;

const FRAME: f64 = 1.0 / 60.0;

fn save(pixels: &[u8], size: (u32, u32), name: &str) {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-previews");
    std::fs::create_dir_all(&folder).expect("preview folder");
    let path = folder.join(format!("{name}.png"));
    image::save_buffer(path, pixels, size.0, size.1, image::ColorType::Rgba8).expect("preview");
}

/// How many pixels differ inside `area`.
fn changed(a: &[u8], b: &[u8], width: u32, area: Rect) -> usize {
    (area.min.y as usize..area.max.y as usize)
        .flat_map(|y| (area.min.x as usize..area.max.x as usize).map(move |x| (x, y)))
        .filter(|(x, y)| {
            let at = (y * width as usize + x) * 4;
            (0..3).any(|i| a[at + i].abs_diff(b[at + i]) > 3)
        })
        .count()
}

fn node(host: &Headless, label: &str) -> Rect {
    let nodes = host.ctx.access_nodes();
    let found = nodes.iter().find(|n| n.label == label);
    found.unwrap_or_else(|| panic!("no {label}")).rect
}

async fn queue_page(dark: bool, size: (u32, u32)) -> (GlassApp, Headless) {
    let mut app = preview_app(services().await);
    {
        let mut state = app.app.lock();
        state.dark = dark;
        state.screen = Screen::Queue;
        state.queue = (0..40).map(track).collect();
        state.number_received_queue();
        state.queue_source = Some("Studio Aurora".into());
        state.mark_similar((50..60).map(track).collect());
    }
    let mut host = Headless::new(size.0, size.1, 1.0).expect("GPU headless renderer");
    app.setup(&mut host.ctx);
    host.ctx.set_accessibility(true);
    host.settle(&mut app, 1.0);
    (app, host)
}

#[cfg(windows)]
fn middle_button(host: &mut Headless, app: &mut GlassApp, at: Vec2) {
    host.step(app, FRAME, &[Event::PointerMoved(at)]);
    host.step(app, FRAME, &[Event::Middle(true)]);
    host.step(app, FRAME, &[Event::PointerMoved(at + vec2(0.0, 90.0))]);
    for _ in 0..40 {
        host.step(app, FRAME, &[]);
    }
    host.step(app, FRAME, &[Event::Middle(false)]);
}

/// Only the songs scroll beside the cover: with the wheel over the songs or
/// over the cover, at the end of the list, and with the middle button.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn only_the_songs_of_the_queue_scroll() {
    for (size, dark) in [
        ((1280u32, 800u32), true),
        ((1920, 1080), false),
        ((1010, 640), true),
        ((1280, 480), true),
    ] {
        let (mut app, mut host) = queue_page(dark, size).await;
        let name = format!("queue-page-{}x{}", size.0, size.1);
        let rest = host.pixels();
        save(&rest, size, &format!("{name}-top"));
        let clear = node(&host, tr("Clear Queue"));
        let back = node(&host, tr("Back"));
        let songs = app.drag_rows[0].1;
        // Everything left of the songs, and what is above them.
        let mut cover = rect(
            back.min.x,
            back.min.y,
            songs.min.x - 20.0 - back.min.x,
            size.1 as f32 - back.min.y - 100.0,
        );
        if size.1 < 500 {
            // Names that do not fit under a small cover move by themselves.
            cover.max.y = back.min.y + 220.0;
        }
        let modes = rect(
            songs.min.x,
            back.min.y,
            songs.width(),
            clear.min.y - 2.0 - back.min.y,
        );
        let wheel = |host: &mut Headless, app: &mut GlassApp, at: Vec2, by: f32| {
            host.step(app, FRAME, &[Event::PointerMoved(at)]);
            for _ in 0..10 {
                host.step(app, FRAME, &[Event::Scroll(vec2(0.0, by))]);
            }
            // Away from everything, so that nothing is lit in the picture.
            host.step(app, FRAME, &[Event::PointerLeft]);
            host.settle(app, 1.5);
        };
        let still = |now: &[u8], what: &str| {
            assert_eq!(
                changed(&rest, now, size.0, cover),
                0,
                "{name}: cover, {what}"
            );
            assert_eq!(
                changed(&rest, now, size.0, modes),
                0,
                "{name}: modes, {what}"
            );
        };
        let over = songs.center() + vec2(0.0, 20.0);
        wheel(&mut host, &mut app, over, -40.0);
        let now = host.pixels();
        save(&now, size, &format!("{name}-scrolled"));
        still(&now, "wheel over the songs");
        assert!(app.drag_rows[0].1.min.y < songs.min.y || app.drag_rows[0].0 > 0);
        assert_eq!(node(&host, tr("Clear Queue")), clear);
        // Over the cover nothing moves.
        let before = app.drag_rows[0];
        wheel(&mut host, &mut app, cover.center(), -40.0);
        still(&host.pixels(), "wheel over the cover");
        assert_eq!(app.drag_rows[0], before, "{name}");
        // Past the end.
        for _ in 0..12 {
            wheel(&mut host, &mut app, over, -120.0);
        }
        let now = host.pixels();
        save(&now, size, &format!("{name}-end"));
        still(&now, "at the end");
        let last = *app.drag_rows.last().expect("songs");
        assert_eq!(last.0, app.app.lock().upcoming().len() - 1, "{name}");
        let bar = node(&host, tr("Queue")).min.y;
        assert!(last.1.max.y < bar, "{name}: the last song is under the bar");
        for _ in 0..12 {
            wheel(&mut host, &mut app, over, 120.0);
        }
        assert_eq!(app.drag_rows[0].1, songs, "{name}: back at the top");
        #[cfg(windows)]
        middle_button(&mut host, &mut app, over);
        #[cfg(windows)]
        assert_ne!(app.drag_rows[0], (0, songs), "{name}: middle button");
        app.app.lock().services.engine.shutdown();
    }
}

/// One column scrolls whole, as there is no room to keep the cover still.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn the_queue_in_one_column_scrolls_whole() {
    for size in [(390u32, 844u32), (700, 700)] {
        let (mut app, mut host) = queue_page(true, size).await;
        let clear = node(&host, tr("Clear Queue"));
        let first = app.drag_rows[0].1;
        save(&host.pixels(), size, &format!("queue-page-{}-top", size.0));
        host.step(&mut app, FRAME, &[Event::PointerMoved(first.center())]);
        host.step(&mut app, FRAME, &[Event::Scroll(vec2(0.0, -60.0))]);
        host.settle(&mut app, 1.5);
        save(
            &host.pixels(),
            size,
            &format!("queue-page-{}-scrolled", size.0),
        );
        let moved = clear.min.y - node(&host, tr("Clear Queue")).min.y;
        assert!(moved > 20.0, "{size:?}: {moved}");
        app.app.lock().services.engine.shutdown();
    }
}

/// A row is carried to another place, also past the edge of what is in sight.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn songs_of_the_queue_are_dragged_where_they_scroll() {
    for size in [(1280u32, 800u32), (1010, 640), (390, 844)] {
        let (mut app, mut host) = queue_page(true, size).await;
        let (input, mut messages) = tokio::sync::mpsc::unbounded_channel();
        app.input = input;
        let name = format!("queue-page-drag-{}", size.0);
        let first = app.drag_rows[0].1;
        // The places it was moved from and to, among the songs to come.
        let mut moved = |app: &GlassApp| {
            let state = app.app.lock();
            let place = |row: crate::queue::Row| {
                let place = row.upcoming(&state.queue_entries, state.queue_index);
                place.expect("a row")
            };
            std::iter::from_fn(|| messages.try_recv().ok())
                .filter_map(|m| match m {
                    Message::MoveQueueRow { from, to } => Some((place(from), place(to))),
                    _ => None,
                })
                .last()
        };
        let pick = |host: &mut Headless, app: &mut GlassApp, from: Vec2, to: Vec2| {
            host.step(app, FRAME, &[Event::PointerMoved(from)]);
            host.step(app, FRAME, &[Event::PointerDown]);
            for i in 1..=10 {
                let at = from + (to - from) * (i as f32 / 10.0);
                host.step(app, FRAME, &[Event::PointerMoved(at)]);
            }
            assert!(app.track_drag.is_some(), "the row was not picked up");
        };
        // Two places down.
        let grab = first.center();
        pick(&mut host, &mut app, grab, grab + vec2(0.0, 130.0));
        save(&host.pixels(), size, &name);
        host.step(&mut app, FRAME, &[Event::PointerUp]);
        assert_eq!(moved(&app), Some((0, 2)), "{name}");
        // Held at the lower edge, the songs run by themselves.
        let low = vec2(grab.x, size.1 as f32 - 130.0);
        pick(&mut host, &mut app, grab, low);
        for _ in 0..60 {
            host.step(&mut app, FRAME, &[]);
        }
        save(&host.pixels(), size, &format!("{name}-edge"));
        assert!(app.drag_rows[0].0 > 0 || app.drag_rows[0].1.min.y < first.min.y - 200.0);
        // Back in the middle the list waits for the drop.
        let middle = vec2(grab.x, (first.min.y + low.y) * 0.5);
        host.step(&mut app, FRAME, &[Event::PointerMoved(middle)]);
        host.step(&mut app, FRAME, &[]);
        host.step(&mut app, FRAME, &[Event::PointerUp]);
        let (from, to) = moved(&app).expect("a move");
        assert_eq!(from, 0, "{name}");
        assert!(to > 3, "{name}: {to}");
        // And up again, held at the upper edge.
        host.settle(&mut app, 0.5);
        let at = app.drag_rows.iter().find(|(_, r)| r.contains(middle));
        let at = at.expect("a row in the middle").1.center();
        // One column scrolls up to the title bar.
        let high = if size.0 > 700 {
            first.min.y + 10.0
        } else {
            80.0
        };
        pick(&mut host, &mut app, at, vec2(at.x, high));
        for _ in 0..240 {
            host.step(&mut app, FRAME, &[]);
        }
        assert_eq!(
            app.drag_rows[0].1.min.y, first.min.y,
            "{name}: not at the top"
        );
        host.step(&mut app, FRAME, &[Event::PointerMoved(grab)]);
        host.step(&mut app, FRAME, &[]);
        host.step(&mut app, FRAME, &[Event::PointerUp]);
        let (_, to) = moved(&app).expect("a move to the top");
        assert!(to <= 1, "{name}: {to}");
        app.app.lock().services.engine.shutdown();
    }
}
