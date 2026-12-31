use super::*;
use am_config::PlayerSize;
use rust_glass::accessibility::Role;
use rust_glass::input::Event;

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn a_larger_bar_keeps_its_buttons_inside_and_apart() {
    let services = services().await;
    for (width, height) in [
        (390, 844),
        (700, 700),
        (1000, 700),
        (1280, 800),
        (1920, 1080),
    ] {
        let mut play = 0.0;
        for size in [
            PlayerSize::Normal,
            PlayerSize::Large,
            PlayerSize::ExtraLarge,
        ] {
            services.config.lock().ui.player_size = size;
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
            host.settle(&mut app, 0.6);
            save_preview(&host, width, height, &format!("bar-{size:?}-{width}"));

            let metrics = crate::theme::Metrics::new(width as f32, height as f32)
                .with_player_size(size.factor());
            let bar = rect(
                metrics.player_x,
                metrics.player_y,
                metrics.player_width,
                metrics.player_height,
            );
            let names = [
                "Previous", "Play", "Next", "Volume", "Effects", "Queue", "Lyrics",
            ];
            let nodes = host.ctx.access_nodes();
            let buttons: Vec<_> = nodes
                .iter()
                .filter(|node| node.role == Role::Button && bar.contains(node.rect.center()))
                .filter(|node| names.iter().any(|name| node.label == tr(name)))
                .map(|node| (node.label.clone(), node.rect))
                .collect();
            for (index, (name, area)) in buttons.iter().enumerate() {
                assert!(
                    bar.expand(0.5).contains(area.min) && bar.expand(0.5).contains(area.max),
                    "{name} leaves the bar: {size:?} at {width}"
                );
                for (other, place) in &buttons[index + 1..] {
                    let apart = area.max.x <= place.min.x + 0.5 || place.max.x <= area.min.x + 0.5;
                    assert!(apart, "{name} over {other}: {size:?} at {width}");
                }
            }
            let of = |label: &str| {
                let found = buttons.iter().find(|(name, _)| name == label);
                found
                    .unwrap_or_else(|| panic!("no {label}: {size:?} at {width}"))
                    .1
            };
            let wide = of(tr("Play")).width();
            assert!(wide > play, "{size:?} is not larger at {width}");
            play = wide;

            let at = of(tr("Next")).center();
            for event in [
                Event::PointerMoved(at),
                Event::PointerDown,
                Event::PointerUp,
            ] {
                host.step(&mut app, 1.0 / 60.0, &[event]);
            }
            let next = std::iter::from_fn(|| sent.try_recv().ok())
                .any(|message| matches!(message, Message::Next));
            assert!(next, "Next does nothing: {size:?} at {width}");
        }
    }
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn the_immersive_bar_is_as_large_as_the_other_one() {
    let services = services().await;
    for (width, height) in [(700, 700), (1000, 700), (1280, 800), (1920, 1080)] {
        let mut play = 0.0;
        for size in [
            PlayerSize::Normal,
            PlayerSize::Large,
            PlayerSize::ExtraLarge,
        ] {
            services.config.lock().ui.player_size = size;
            let mut app = preview_app(services.clone());
            let mut host = Headless::new(width, height, 1.0).expect("GPU headless renderer");
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            app.covers = Default::default();
            let cover = host.ctx.add_image(256, 256, cover_pixels());
            app.covers
                .insert("preview://cover/800/800".into(), cover, None);
            host.settle(&mut app, 0.3);
            app.big_player.open = true;
            host.settle(&mut app, 2.0);
            save_preview(&host, width, height, &format!("full-{size:?}-{width}"));

            // The other bar is still below, behind this player.
            let screen = host.ctx.screen;
            let nodes = host.ctx.access_nodes();
            let of = |label: &str| {
                let found = nodes.iter().rfind(|node| {
                    node.role == Role::Button
                        && node.label == label
                        && node.rect.center().y > screen.max.y * 0.6
                });
                found
                    .unwrap_or_else(|| panic!("no {label}: {size:?} at {width}"))
                    .rect
            };
            let places = [tr("Previous"), tr("Play"), tr("Next")].map(of);
            assert!(places
                .iter()
                .all(|place| screen.contains(place.min) && screen.contains(place.max)));
            assert!(places
                .windows(2)
                .all(|pair| pair[0].max.x <= pair[1].min.x + 0.5));
            let wide = places[1].width();
            assert!(
                (wide - 32.0 * size.factor()).abs() < 0.5,
                "{wide}: {size:?} at {width}"
            );
            assert!(wide > play);
            play = wide;
        }
    }
    services.engine.shutdown();
}
