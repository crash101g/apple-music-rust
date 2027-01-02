use super::*;
use rust_glass::context::HostCommand;
use rust_glass::input::{Event, Key, Modifiers};

fn told(ctx: &mut Context) -> Vec<Option<Vec2>> {
    let commands = std::mem::take(&mut ctx.host_commands);
    let sizes = commands.into_iter().filter_map(|command| match command {
        HostCommand::Mini(size) => Some(size),
        _ => None,
    });
    sizes.collect()
}

fn step(app: &mut GlassApp, ctx: &mut Context, width: f32, events: &[Event]) {
    ctx.begin_frame(vec2(width, 700.0), 1.0, 0.0, events);
    app.follow_mini(ctx);
    ctx.end_frame();
}

#[tokio::test]
async fn the_keys_open_and_close_the_mini_player() {
    if !super::super::mini::OFFERED {
        return;
    }
    let services = services().await;
    let mut app = preview_app(services.clone());
    let mut ctx = Context::new();
    let held = Modifiers {
        command: true,
        shift: true,
        ..Default::default()
    };
    let keys = [
        Event::Modifiers(held),
        Event::Key(Key::Char('m')),
        Event::Modifiers(Modifiers::default()),
    ];
    step(&mut app, &mut ctx, 1200.0, &keys);
    assert!(app.is_mini());
    assert!(matches!(told(&mut ctx)[..], [Some(_)]));
    step(&mut app, &mut ctx, 320.0, &keys);
    assert_eq!(told(&mut ctx), [None]);
    // Its size is not saved as the one of the window until that is back.
    step(&mut app, &mut ctx, 320.0, &[]);
    assert!(app.is_mini());
    step(&mut app, &mut ctx, 1200.0, &[]);
    assert!(!app.is_mini());
    services.engine.shutdown();
}

#[tokio::test]
async fn the_mini_player_waits_for_the_full_screen_to_end() {
    if !super::super::mini::OFFERED {
        return;
    }
    let services = services().await;
    let mut app = preview_app(services.clone());
    let mut ctx = Context::new();
    app.enter_full_screen(&mut ctx);
    app.open_mini(&mut ctx);
    assert!(!app.fills_screen() && !app.is_mini());
    assert!(told(&mut ctx).is_empty(), "not while the window comes back");
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU; writes visual previews under target/ui-previews"]
async fn a_double_click_changes_the_form_of_the_mini_player() {
    if !super::super::mini::OFFERED {
        return;
    }
    let services = services().await;
    for dark in [true, false] {
        let mut app = preview_app(services.clone());
        app.app.lock().dark = dark;
        let look = if dark { "dark" } else { "light" };
        for (name, width, height) in [("bar", 320, 72), ("cover", 240, 340)] {
            let mut host = Headless::new(width * 2, height * 2, 2.0).expect("GPU renderer");
            host.ctx.set_accessibility(true);
            app.setup(&mut host.ctx);
            let cover = host.ctx.add_image(256, 256, cover_pixels());
            app.covers = Default::default();
            app.covers
                .insert("preview://cover/800/800".into(), cover, None);
            if name == "bar" {
                app.open_mini(&mut host.ctx);
            }
            let on_text = if name == "bar" {
                vec2(120.0, 40.0)
            } else {
                vec2(120.0, 120.0)
            };
            host.step(&mut app, 1.0 / 60.0, &[Event::PointerMoved(on_text)]);
            host.settle(&mut app, 1.0);
            save_preview(&host, width * 2, height * 2, &format!("mini-{name}-{look}"));
            let labels: Vec<_> = host
                .ctx
                .access_nodes()
                .iter()
                .map(|n| n.label.clone())
                .collect();
            for label in ["Show Window", "Play", "Next", "Add to Favourites"] {
                assert!(labels.iter().any(|l| l == tr(label)), "{label} in {name}");
            }
            told(&mut host.ctx);
            for _ in 0..2 {
                for event in [Event::PointerDown, Event::PointerUp] {
                    host.step(&mut app, 1.0 / 60.0, &[event]);
                }
            }
            assert!(matches!(told(&mut host.ctx)[..], [Some(_)]), "{name}");
        }
    }
    services.engine.shutdown();
}

/// Clicks the middle of the control called `label`.
fn click(host: &mut Headless, app: &mut GlassApp, label: &'static str) {
    let nodes = host.ctx.access_nodes();
    let node = nodes.iter().find(|node| node.label == tr(label));
    let at = node.unwrap_or_else(|| panic!("no {label}")).rect.center();
    click_at(host, app, at, Modifiers::default());
}

/// Clicks at a point, with `held` keys down.
fn click_at(host: &mut Headless, app: &mut GlassApp, at: Vec2, held: Modifiers) {
    for event in [
        Event::Modifiers(held),
        Event::PointerMoved(at),
        Event::PointerDown,
        Event::PointerUp,
    ] {
        host.step(app, 1.0 / 60.0, &[event]);
    }
    host.settle(app, 0.7);
    host.step(app, 1.0 / 60.0, &[Event::Modifiers(Modifiers::default())]);
}

fn commands(host: &mut Headless) -> Vec<String> {
    let all = std::mem::take(&mut host.ctx.host_commands);
    all.iter().map(|command| format!("{command:?}")).collect()
}

/// A cover of our own: a soft picture of one colour with some shapes on it.
fn painted(name: &str) -> (Vec<u8>, Color) {
    let (ground, shape, light) = match name {
        "pink" => ([240, 150, 175], [214, 30, 36], [255, 222, 228]),
        "pale" => ([246, 241, 228], [226, 205, 170], [255, 255, 255]),
        "dark" => ([22, 24, 32], [60, 66, 92], [120, 130, 160]),
        _ => ([20, 60, 235], [255, 60, 190], [90, 190, 255]),
    };
    let mut pixels = Vec::with_capacity(512 * 512 * 4);
    for y in 0..512 {
        for x in 0..512 {
            let (x, y) = (x as f32 / 512.0, y as f32 / 512.0);
            let wave = (x * 7.0 + (y * 5.0).sin() * 1.5).sin();
            let round = ((x - 0.62).powi(2) + (y - 0.42).powi(2)).sqrt();
            let color = if round < 0.24 {
                shape
            } else if y > 0.72 + 0.04 * wave {
                light
            } else {
                ground
            };
            let shade = 1.0 - 0.14 * y - 0.05 * wave;
            pixels.extend(color.map(|channel: i32| (channel as f32 * shade).min(255.0) as u8));
            pixels.push(255);
        }
    }
    let image = image::RgbaImage::from_raw(512, 512, pixels.clone()).unwrap();
    let small = image::DynamicImage::ImageRgba8(image);
    let soft = crate::glass::lyrics::backdrop(&small);
    (pixels, crate::song_tone::dominant(&soft))
}

#[tokio::test]
#[ignore = "requires a GPU; writes Mini Player visual previews under target/ui-previews"]
async fn render_mini_player_previews() {
    use crate::glass::mini_player::Panel;
    use am_applemusic::lyrics::LyricLine;
    use am_config::{MiniLayout, MiniLyricsStyle, MiniPlayerConfig};

    let services = services().await;
    // Words made up for this test.
    let words = [
        "Paper boats along the river",
        "Every window holds a light",
        "I was counting all the bridges",
        "You were counting down the night",
        "Morning finds us on the corner",
        "With the music still on our side",
    ];
    let lyrics: Vec<_> = words
        .iter()
        .enumerate()
        .map(|(index, text)| LyricLine {
            begin: 10.0 + index as f64 * 4.0,
            end: Some(14.0 + index as f64 * 4.0),
            text: (*text).into(),
            ..Default::default()
        })
        .collect();

    let card = MiniLayout::Card;
    let strip = MiniLayout::Strip;
    let (lyric, queue, settings) = (Panel::Lyrics, Panel::Queue, Panel::Settings);
    type Case = (
        &'static str,
        &'static str,
        MiniLayout,
        Option<Panel>,
        (u32, u32),
    );
    let cases: [Case; 21] = [
        ("card-pink", "pink", card, None, (332, 650)),
        ("card-pale", "pale", card, None, (332, 650)),
        ("card-dark", "dark", card, None, (332, 650)),
        ("card-vivid", "vivid", card, None, (332, 650)),
        ("no-lyrics", "pink", card, None, (332, 650)),
        ("hover", "pink", card, None, (332, 650)),
        ("menu", "pink", card, None, (332, 650)),
        ("output", "pink", card, None, (332, 650)),
        ("lyrics", "pink", card, Some(lyric), (332, 650)),
        ("lyrics-pale", "pale", card, Some(lyric), (332, 650)),
        ("lyrics-single", "vivid", card, Some(lyric), (332, 650)),
        ("queue", "pink", card, Some(queue), (332, 650)),
        ("minimum-queue", "pink", card, Some(queue), (280, 408)),
        ("settings", "vivid", card, Some(settings), (332, 650)),
        ("minimum", "pink", card, None, (280, 408)),
        ("minimum-lyrics", "pink", card, Some(lyric), (280, 408)),
        ("old-size", "pale", card, None, (360, 520)),
        ("large", "pink", card, None, (480, 900)),
        ("strip", "pink", strip, None, (368, 76)),
        ("strip-hover", "pale", strip, None, (368, 76)),
        ("opening", "pink", card, None, (332, 650)),
    ];
    for (name, picture, layout, panel, (w, h)) in cases {
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            // The card is the same in the light theme.
            state.dark = name != "card-pale";
            state.lyrics_missing = name == "no-lyrics";
            state.lyrics = if state.lyrics_missing {
                Vec::new()
            } else {
                lyrics.clone()
            };
            if name.ends_with("queue") {
                state.queue = (0..9).map(track).collect();
            }
            state.position_ms = 19_500;
            state.duration_ms = Some(160_000);
            state.volume = 0.19;
            state.shuffle = true;
            state.transport = am_audio::Transport::Playing;
        }
        let cfg = MiniPlayerConfig {
            layout,
            lyrics_style: if name == "lyrics-single" {
                MiniLyricsStyle::Single
            } else {
                MiniLyricsStyle::Full
            },
            ..MiniPlayerConfig::default()
        };
        app.app.lock().services.config.lock().ui.mini_player = cfg;
        let mut host = Headless::new(w * 2, h * 2, 2.0).expect("GPU renderer");
        host.set_full_redraw(true);
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        let (pixels, color) = painted(picture);
        let cover = host.ctx.add_image(512, 512, pixels);
        app.covers = Default::default();
        let url = "preview://cover/800/800";
        app.covers.insert(url.into(), cover, None);
        app.covers.set_color(url, color);
        app.mini_player.enter(&mut host.ctx, cfg, None);
        app.mini_player.panel = panel;
        host.settle(&mut app, 2.5);
        match name {
            "hover" | "strip-hover" => {
                let at = Event::PointerMoved(vec2(40.0, 30.0));
                host.step(&mut app, 1.0 / 60.0, &[at]);
                host.settle(&mut app, 0.3);
            }
            "menu" => click(&mut host, &mut app, "More Options"),
            "output" => click(&mut host, &mut app, "Audio Output"),
            "opening" => {
                app.mini_player.panel = Some(Panel::Queue);
                for _ in 0..8 {
                    host.step(&mut app, 1.0 / 60.0, &[]);
                }
            }
            _ => {}
        }
        save_preview(&host, w * 2, h * 2, &format!("mini-{name}"));
    }
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU"]
async fn every_control_of_the_mini_player_answers_the_mouse() {
    if !super::super::mini::OFFERED {
        return;
    }
    let services = services().await;
    let mut app = preview_app(services.clone());
    let (input, mut sent) = tokio::sync::mpsc::unbounded_channel();
    app.input = input;
    let mut large = Headless::new(1440, 900, 1.0).expect("GPU renderer");
    large.ctx.set_accessibility(true);
    app.setup(&mut large.ctx);
    large.settle(&mut app, 0.5);
    commands(&mut large);
    click(&mut large, &mut app, "Mini Player");
    assert!(app.is_mini(), "the button of the player bar");
    assert!(commands(&mut large)[0].starts_with("Mini(Some"));

    let bar = ["Play", "Next", "Add to Favourites"];
    let cover = ["Shuffle", "Previous", "Play", "Next", "Add to Favourites"];
    for (size, labels) in [((320, 72), &bar[..]), ((240, 340), &cover[..])] {
        let mut host = Headless::new(size.0, size.1, 1.0).expect("GPU renderer");
        host.ctx.set_accessibility(true);
        app.setup(&mut host.ctx);
        host.settle(&mut app, 0.5);
        for label in labels {
            while sent.try_recv().is_ok() {}
            commands(&mut host);
            click(&mut host, &mut app, label);
            let mut got = Vec::new();
            while let Ok(message) = sent.try_recv() {
                got.push(match message {
                    Message::TogglePlay => "Play",
                    Message::Next => "Next",
                    Message::Previous => "Previous",
                    Message::ToggleShuffle => "Shuffle",
                    Message::ToggleFavourite(_) => "Add to Favourites",
                    _ => continue,
                });
            }
            assert_eq!(got, [*label], "once, and nothing else");
            let told = commands(&mut host);
            assert!(told.is_empty(), "{label} moved the window: {told:?}");
        }
        // The titles move it, and twice in a row change its form.
        let title = if size.0 == 320 {
            vec2(120.0, 30.0)
        } else {
            vec2(120.0, 262.0)
        };
        host.step(&mut app, 0.7, &[Event::PointerMoved(title)]);
        host.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        assert_eq!(commands(&mut host), ["Drag"]);
        host.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
        host.step(&mut app, 1.0 / 60.0, &[Event::PointerDown]);
        let told = commands(&mut host);
        assert!(
            told.len() == 1 && told[0].starts_with("Mini(Some"),
            "{told:?}"
        );
        host.step(&mut app, 1.0 / 60.0, &[Event::PointerUp]);
    }
    let mut host = Headless::new(320, 72, 1.0).expect("GPU renderer");
    host.ctx.set_accessibility(true);
    app.setup(&mut host.ctx);
    host.settle(&mut app, 0.5);
    commands(&mut host);
    click(&mut host, &mut app, "Show Window");
    assert_eq!(commands(&mut host), ["Mini(None)"]);
    services.engine.shutdown();
}

#[tokio::test]
#[ignore = "requires a GPU"]
async fn the_green_button_fills_the_screen_and_option_only_enlarges() {
    if !super::super::mini::OFFERED {
        return;
    }
    let services = services().await;
    let mut app = preview_app(services.clone());
    let none = Modifiers::default();
    let option = Modifiers {
        alt: true,
        ..Default::default()
    };
    // The dots at the top left.
    let [red, yellow, green] = [22.0, 44.0, 66.0].map(|x| vec2(x, 20.0));
    let mut host = Headless::new(1440, 900, 1.0).expect("GPU renderer");
    host.ctx.set_accessibility(true);
    app.setup(&mut host.ctx);
    host.settle(&mut app, 0.5);
    commands(&mut host);
    click_at(&mut host, &mut app, green, option);
    assert_eq!(commands(&mut host), ["ToggleMaximize"]);
    assert!(!app.fills_screen());
    app.window_maximized = false;
    click_at(&mut host, &mut app, green, none);
    assert_eq!(commands(&mut host), ["Fullscreen(true)"]);
    click_at(&mut host, &mut app, yellow, none);
    assert!(commands(&mut host).is_empty(), "no place for it");
    click_at(&mut host, &mut app, green, none);
    assert_eq!(commands(&mut host), ["Fullscreen(false)"]);
    // The red button: the window comes back, and is hidden only later.
    click_at(&mut host, &mut app, green, none);
    commands(&mut host);
    click_at(&mut host, &mut app, red, none);
    assert_eq!(commands(&mut host), ["Close"]);
    assert!(app.leaves_before_hiding(&mut host.ctx));
    host.step(&mut app, 1.0 / 60.0, &[]);
    assert_eq!(commands(&mut host), ["Fullscreen(false)"]);
    assert!(!app.hide_after_full_screen(&mut host.ctx), "too early");
    std::thread::sleep(std::time::Duration::from_millis(1300));
    assert!(app.hide_after_full_screen(&mut host.ctx));
    services.engine.shutdown();
}
