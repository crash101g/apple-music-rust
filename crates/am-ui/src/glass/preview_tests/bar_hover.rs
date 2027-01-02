use super::*;
use rust_glass::input::Event;

/// Every bare button of the bar lights up alike: a round light as large as the
/// button. Shuffle and repeat had none.
#[tokio::test]
#[ignore = "requires a GPU"]
async fn the_buttons_of_the_bar_light_up_alike() {
    let services = services().await;
    for (width, dark) in [(1280u32, true), (1280, false), (900, true)] {
        let mut app = preview_app(services.clone());
        app.app.lock().dark = dark;
        let mut host = Headless::new(width, 800, 1.0).expect("GPU headless renderer");
        app.setup(&mut host.ctx);
        host.ctx.set_accessibility(true);
        host.settle(&mut app, 1.0);
        let rest = host.pixels();
        let nodes = host.ctx.access_nodes();
        let buttons: Vec<(&str, Rect)> = [
            tr("Shuffle"),
            tr("Don’t Repeat"),
            tr("Previous"),
            tr("Next"),
            tr("Add to Favourites"),
            tr("Effects"),
            tr("Volume"),
            tr("Queue"),
            tr("Lyrics"),
        ]
        .into_iter()
        .filter_map(|name| {
            let y = 700.0;
            let found = |n: &&rust_glass::accessibility::Node| n.label == name && n.rect.min.y > y;
            nodes.iter().find(found).map(|n| (name, n.rect))
        })
        .collect();
        println!("{width}: {buttons:?}");
        assert!(buttons.len() >= 5);
        let mut all = image::RgbaImage::new(100 * buttons.len() as u32, 100);
        for (index, (name, area)) in buttons.iter().enumerate() {
            host.step(&mut app, 1.0 / 60.0, &[Event::PointerMoved(area.center())]);
            // Before the tooltip comes.
            for _ in 0..20 {
                host.step(&mut app, 1.0 / 60.0, &[]);
            }
            let lit = host.pixels();
            let whole = image::RgbaImage::from_raw(width, 800, lit.clone()).expect("picture");
            let c = area.center();
            let part = image::imageops::crop_imm(&whole, c.x as u32 - 25, c.y as u32 - 25, 50, 50);
            let filter = image::imageops::FilterType::Nearest;
            let part = image::imageops::resize(&part.to_image(), 100, 100, filter);
            image::imageops::replace(&mut all, &part, index as i64 * 100, 0);
            let off = |at: Vec2| {
                let at = (at.y as usize * width as usize + at.x as usize) * 4;
                (0..3).map(|i| lit[at + i].abs_diff(rest[at + i])).max()
            };
            let edge = area.width() * 0.5 - 3.0;
            for side in [
                vec2(0.0, -edge),
                vec2(0.0, edge),
                vec2(edge, 0.0),
                vec2(-edge, 0.0),
            ] {
                assert!(
                    off(c + side) > Some(5),
                    "{name} {width}: no light at {side:?}"
                );
            }
            let corner = Vec2::splat(edge);
            assert!(off(c + corner) <= Some(3), "{name} {width}: not round");
            host.step(&mut app, 1.0 / 60.0, &[Event::PointerLeft]);
            host.settle(&mut app, 0.5);
        }
        let folder =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-previews");
        std::fs::create_dir_all(&folder).expect("preview folder");
        all.save(folder.join(format!("bar-hover-{width}-{dark}.png")))
            .expect("preview");
    }
    services.engine.shutdown();
}
