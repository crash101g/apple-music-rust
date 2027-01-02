use super::*;

#[tokio::test]
#[ignore = "requires a GPU; follows Settings controls using simulated input only"]
async fn settings_drill_down_and_search() {
    use crate::preferences::Page;
    use rust_glass::input::{Event, Key, Modifiers};
    let services = services().await;
    for (w, h) in [(390, 844), (1280, 900), (2100, 900), (2560, 720)] {
        let mut app = preview_app(services.clone());
        let (tx, mut sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = tx;
        {
            let mut state = app.app.lock();
            state.screen = Screen::Settings;
            state.preferences.page = Some(Page::About);
            state.dark = w > 400;
        }
        let mut host = Headless::new(w, h, 1.0).unwrap();
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        host.settle(&mut app, 0.5);
        let locate = |host: &Headless, label: &str| {
            host.ctx
                .access_nodes()
                .iter()
                .find(|n| n.label == label)
                .or_else(|| {
                    host.ctx
                        .access_nodes()
                        .iter()
                        .find(|n| n.label.starts_with(&format!("{label}, ")))
                })
                .unwrap_or_else(|| panic!("No {label} at {w}"))
                .rect
                .center()
        };
        let mut run = |app: &mut GlassApp, host: &mut Headless, events: Vec<Event>| {
            for event in events {
                host.step(app, 1. / 60., &[event]);
                while let Ok(msg) = sent.try_recv() {
                    if matches!(
                        msg,
                        Message::OpenSettings(..)
                            | Message::Back
                            | Message::Navigate(Screen::Settings)
                            | Message::KeysPressed(_)
                    ) {
                        let next = app.app.lock().dispatch(msg);
                        drop(next);
                    }
                }
            }
            host.settle(app, 0.5);
        };
        let click = |host: &Headless, label: &str| {
            let at = locate(host, label);
            assert!(
                at.x >= 0. && at.x < w as f32 && at.y > 0. && at.y < h as f32,
                "{label} at {at:?}"
            );
            vec![
                Event::PointerMoved(at),
                Event::PointerDown,
                Event::PointerUp,
            ]
        };
        let command = Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        // The modifier can be released before the next redraw.
        let command_key = |key| {
            [
                Event::Modifiers(command),
                Event::Key(Key::Char(key)),
                Event::Modifiers(Modifiers::default()),
            ]
        };
        host.step(&mut app, 1. / 60., &command_key(','));
        run(
            &mut app,
            &mut host,
            vec![Event::Modifiers(Modifiers::default())],
        );
        assert!(app.app.lock().preferences.page.is_none());
        let events = click(&host, tr("Playback"));
        run(&mut app, &mut host, events);
        assert_eq!(app.app.lock().preferences.page, Some(Page::Playback));
        if w == 390 {
            let events = click(&host, tr("Back"));
            run(&mut app, &mut host, events);
            assert_eq!(app.app.lock().preferences.page, None);
            let events = click(&host, tr("Appearance"));
            run(&mut app, &mut host, events);
            assert_eq!(app.app.lock().preferences.page, Some(Page::Appearance));
        }
        host.step(&mut app, 1. / 60., &command_key('f'));
        run(
            &mut app,
            &mut host,
            vec![Event::Modifiers(Modifiers::default())],
        );
        run(&mut app, &mut host, vec![Event::Text("wasapi".into())]);
        let events = if w == 1280 || w == 2100 {
            vec![Event::Key(Key::Enter)]
        } else {
            click(&host, "Bit-perfect")
        };
        run(&mut app, &mut host, events);
        let route = app.app.lock().preferences;
        assert_eq!(route.page, Some(Page::Quality));
        assert_eq!(route.target, Some("Bit-perfect"));
        let at = host
            .ctx
            .access_nodes()
            .iter()
            .find(|node| node.label == "Bit-perfect")
            .expect("named control on the detail page")
            .rect
            .center();
        assert!(
            at.y > 90. && at.y < h as f32 - 90.0,
            "target out of view at {at:?}"
        );
        save_preview(&host, w, h, &format!("settings-search-{w}"));
    }
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU; tests the Settings index and each detail pane"]
async fn render_preference_pages() {
    use crate::preferences::Page;
    let services = services().await;
    use am_config::DesignStyle::{Frosted, LiquidGlass, Solid};
    for (width, height, dark, design, key) in [
        (390, 844, false, LiquidGlass, "compact"),
        (1280, 900, true, LiquidGlass, "desktop"),
        (2100, 900, false, Frosted, "wide"),
        (2560, 720, true, Solid, "ultrawide"),
    ] {
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.screen = Screen::Settings;
            state.dark = dark;
            let mut config = state.services.config.lock();
            config.ui.design = design;
            config.audio.equalizer_on = true;
        }
        let mut host = Headless::new(width, height, 1.0).expect("preview renderer");
        app.setup(&mut host.ctx);
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        for (page, kind) in [
            (None, "index"),
            (Some(Page::General), "general"),
            (Some(Page::Shortcuts), "shortcuts"),
            (Some(Page::Advanced), "advanced"),
            (Some(Page::Appearance), "appearance"),
            (Some(Page::Quality), "quality"),
            (Some(Page::Effects), "effects"),
            (Some(Page::Immersive), "immersive"),
            (Some(Page::Playback), "playback"),
            (Some(Page::Library), "library"),
            (Some(Page::Integrations), "integrations"),
            (Some(Page::About), "about"),
        ] {
            drop(app.app.lock().open_settings(page, None));
            host.settle(&mut app, 0.8);
            save_preview(&host, width, height, &format!("prefs-{key}-{kind}"));
        }
    }
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU; exercises selection while hovering another group"]
async fn settings_selection_stays_with_the_detail_on_neutral_artwork() {
    use crate::preferences::Page;
    use rust_glass::input::Event;

    let services = services().await;
    let mut app = preview_app(services.clone());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.input = tx;
    let (w, h) = (1764, 1100);
    let mut host = Headless::new(w, h, 1.).unwrap();
    host.ctx.set_accessibility(true);
    app.setup(&mut host.ctx);
    let rect_for = |host: &Headless, title: &str| {
        host.ctx
            .access_nodes()
            .iter()
            .find(|node| node.label == title)
            .unwrap()
            .rect
    };
    for (dark, grey, theme) in [(true, 246, "dark"), (false, 12, "light")] {
        let art = image::RgbaImage::from_pixel(64, 64, image::Rgba([grey, grey, grey, 255]));
        let tone = crate::song_tone::dominant(&art);
        let key = "preview://cover/800/800";
        app.covers = Default::default();
        let cover = host.ctx.add_image(64, 64, art.clone().into_raw());
        let back = host.ctx.add_image(64, 64, art.into_raw());
        app.covers.insert(key.into(), cover, Some(back));
        app.covers.set_color(key, tone);
        {
            let mut state = app.app.lock();
            state.screen = Screen::Settings;
            state.dark = dark;
            drop(state.open_settings(Some(Page::Effects), None));
        }
        host.settle(&mut app, 1.5);
        let effects = rect_for(&host, tr("Audio Effects"));
        let immersive = rect_for(&host, tr("Immersive Player"));
        for event in [
            Event::PointerMoved(immersive.center()),
            Event::PointerDown,
            Event::PointerUp,
        ] {
            host.step(&mut app, 1. / 60., &[event]);
            while let Ok(msg) = rx.try_recv() {
                if matches!(msg, Message::OpenSettings(..)) {
                    drop(app.app.lock().dispatch(msg));
                }
            }
        }
        assert_eq!(app.app.lock().preferences.page, Some(Page::Immersive));
        host.step(&mut app, 1. / 60., &[]);
        save_preview(&host, w, h, &format!("settings-selection-{theme}-click"));
        host.settle(&mut app, 0.7);
        host.step(&mut app, 1. / 60., &[Event::PointerMoved(effects.center())]);
        host.settle(&mut app, 0.5);
        save_preview(&host, w, h, &format!("settings-selection-{theme}-hover"));
        let selected: Vec<_> = host
            .ctx
            .access_nodes()
            .iter()
            .filter(|n| {
                n.selected == Some(true)
                    && n.rect.min.x < immersive.max.x
                    && n.rect.min.x >= immersive.min.x
            })
            .map(|n| n.label.as_str())
            .collect();
        assert_eq!(selected, [tr("Immersive Player")]);
        // Both rows sit on the same flat artwork. Sample between the icon
        // and the label, away from text and rounded corners.
        let pixels = host.pixels();
        let contrast = |area: Rect| {
            let x = area.min.x as usize + 40;
            let at = |y: f32| (y as usize * w as usize + x) * 4;
            let a = at(area.center().y);
            let b = at(area.min.y + 1.);
            (0..3)
                .map(|i| pixels[a + i].abs_diff(pixels[b + i]) as usize)
                .sum::<usize>()
        };
        let (active, hover) = (contrast(immersive), contrast(effects));
        assert!(
            active > hover + 12,
            "{theme} active {active}, hover {hover}"
        );
    }
    services.engine.shutdown();
}

/// Run the layout itself so CI also checks headers without a graphics device.
#[tokio::test]
async fn compact_settings_headings_use_the_space_beside_back() {
    use crate::preferences::Page;
    use rust_glass::accessibility::Role;
    let services = services().await;
    let mut app = preview_app(services.clone());
    for width in [320.0, 390.0] {
        let mut ctx = Context::new();
        ctx.set_accessibility(true);
        app.setup(&mut ctx);
        ctx.theme.reduce_motion = true;
        let mut time = 0.0;
        for language in crate::glass::LANGUAGES {
            crate::lang::tests::only_here(language.tag);
            for page in Page::CATEGORIES {
                {
                    let mut state = app.app.lock();
                    state.screen = Screen::Settings;
                    drop(state.open_settings(Some(page), None));
                }
                time += 1.0 / 60.0;
                ctx.begin_frame(vec2(width, 620.0), 1.0, time, &[]);
                app.update(&mut ctx, &rust_glass::FrameInfo::default());
                ctx.end_frame();
                let nodes = ctx.access_nodes();
                let back = nodes.iter().find(|n| n.label == tr("Back")).unwrap().rect;
                let title = nodes
                    .iter()
                    .find(|n| n.role == Role::Heading && n.label == page.title())
                    .unwrap()
                    .rect;
                let edge = width - spacing::XL;
                assert!(
                    title.min.x >= back.max.x && title.max.x <= edge + 0.5,
                    "{} at {width}: {title:?}",
                    page.title()
                );
                assert!(title.max.y <= back.min.y + 70.0);
                let style = TextStyle::new(23.0)
                    .weight(Weight::Bold)
                    .wrap(edge - title.min.x);
                let uncut = ctx.text.layout(page.title(), &style).size;
                assert!(
                    (title.size() - uncut).length() < 0.5,
                    "{} at {width}",
                    page.title()
                );
            }
        }
    }
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU; exercises the control through Settings"]
async fn integrations_pause_is_reachable_in_both_settings_layouts() {
    use crate::preferences::Page;
    use rust_glass::input::Event;
    let services = services().await;
    for (w, h) in [(390, 844), (1280, 900)] {
        let mut app = preview_app(services.clone());
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        app.input = tx;
        {
            let mut state = app.app.lock();
            state.screen = Screen::Settings;
            state.preferences.page = Some(Page::Integrations);
        }
        let mut host = Headless::new(w, h, 1.).unwrap();
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        host.settle(&mut app, 0.6);
        for paused in [true, false] {
            let at = host
                .ctx
                .access_nodes()
                .iter()
                .find(|n| n.label.starts_with(tr("Pause Sharing")))
                .expect("sharing switch")
                .rect
                .center();
            assert!(host.ctx.screen.contains(at));
            for event in [Event::PointerMoved(at), Event::TouchDown, Event::PointerUp] {
                host.step(&mut app, 1. / 60., &[event]);
            }
            let mut state = app.app.lock();
            let toggles: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok())
                .filter_map(|m| match m {
                    Message::PauseSharing(on) => Some(on),
                    _ => None,
                })
                .collect();
            assert_eq!(toggles, [paused]);
            drop(state.dispatch(Message::PauseSharing(paused)));
            assert_eq!(state.lastfm.sharing_paused, paused);
            assert_eq!(state.config().paused_sharing, paused);
            drop(state);
            host.settle(&mut app, 0.4);
            save_preview(&host, w, h, &format!("integrations-paused-{paused}-{w}"));
        }
    }
    services.engine.shutdown();
}
