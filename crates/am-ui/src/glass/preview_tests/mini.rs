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

#[tokio::test]
#[ignore = "requires a GPU; writes Mini Player visual previews under target/ui-previews"]
async fn render_mini_player_v2_previews() {
    use am_applemusic::lyrics::{LyricLine, Syllable};
    use am_config::{MiniLayout, MiniLyricsStyle, MiniPlayerConfig};

    let services = services().await;
    let lyrics = vec![
        LyricLine {
            begin: 10.0,
            end: Some(14.0),
            text: "Knock knock let the devil in".into(),
            ..Default::default()
        },
        LyricLine {
            begin: 14.5,
            end: Some(18.5),
            text: "W-w-w-when they get bit with the".into(),
            syllables: vec![
                Syllable {
                    text: "W-w-w-when".into(),
                    begin: 14.5,
                    end: 15.6,
                    space_after: true,
                },
                Syllable {
                    text: "they".into(),
                    begin: 15.6,
                    end: 16.0,
                    space_after: true,
                },
                Syllable {
                    text: "get".into(),
                    begin: 16.0,
                    end: 16.4,
                    space_after: true,
                },
                Syllable {
                    text: "bit".into(),
                    begin: 16.4,
                    end: 16.9,
                    space_after: true,
                },
                Syllable {
                    text: "with".into(),
                    begin: 16.9,
                    end: 17.3,
                    space_after: true,
                },
                Syllable {
                    text: "the".into(),
                    begin: 17.3,
                    end: 17.8,
                    space_after: false,
                },
            ],
            ..Default::default()
        },
        LyricLine {
            begin: 19.0,
            end: Some(23.0),
            text: "Venom, I got that adrenaline momentum".into(),
            ..Default::default()
        },
        LyricLine {
            begin: 23.5,
            end: Some(27.0),
            text: "And I'm not knowin' when I'm ever gonna slow up".into(),
            ..Default::default()
        },
    ];

    struct PreviewCase {
        name: &'static str,
        layout: MiniLayout,
        show_lyrics: bool,
        lyrics_style: MiniLyricsStyle,
        show_queue: bool,
        show_playback: bool,
        show_settings: bool,
        dark: bool,
        w: u32,
        h: u32,
    }
    let cases = [
        PreviewCase {
            name: "mini-v2-card",
            layout: MiniLayout::Card,
            show_lyrics: false,
            lyrics_style: MiniLyricsStyle::Full,
            show_queue: false,
            show_playback: false,
            show_settings: false,
            dark: true,
            w: 332,
            h: 446,
        },
        PreviewCase {
            name: "mini-v2-strip",
            layout: MiniLayout::Strip,
            show_lyrics: false,
            lyrics_style: MiniLyricsStyle::Full,
            show_queue: false,
            show_playback: false,
            show_settings: false,
            dark: true,
            w: 368,
            h: 76,
        },
        PreviewCase {
            name: "mini-v2-lyrics-synced",
            layout: MiniLayout::Card,
            show_lyrics: true,
            lyrics_style: MiniLyricsStyle::Full,
            show_queue: false,
            show_playback: false,
            show_settings: false,
            dark: true,
            w: 332,
            h: 622,
        },
        PreviewCase {
            name: "mini-v2-lyrics-single",
            layout: MiniLayout::Card,
            show_lyrics: true,
            lyrics_style: MiniLyricsStyle::Single,
            show_queue: false,
            show_playback: false,
            show_settings: false,
            dark: true,
            w: 332,
            h: 492,
        },
        PreviewCase {
            name: "mini-v2-playback",
            layout: MiniLayout::Card,
            show_lyrics: false,
            lyrics_style: MiniLyricsStyle::Full,
            show_queue: false,
            show_playback: true,
            show_settings: false,
            dark: true,
            w: 332,
            h: 594,
        },
        PreviewCase {
            name: "mini-v2-settings",
            layout: MiniLayout::Card,
            show_lyrics: true,
            lyrics_style: MiniLyricsStyle::Single,
            show_queue: false,
            show_playback: false,
            show_settings: true,
            dark: true,
            w: 332,
            h: 860,
        },
    ];

    for case in cases {
        let PreviewCase {
            name,
            layout,
            show_lyrics,
            lyrics_style,
            show_queue,
            show_playback,
            show_settings,
            dark,
            w,
            h,
        } = case;
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.dark = dark;
            state.lyrics = lyrics.clone();
            state.position_ms = 16_700;
            state.duration_ms = Some(269_000);
            state.volume = 0.72;
            state.shuffle = true;
            state.repeat = crate::Repeat::All;
            if name == "mini-v2-playback" {
                let _ = state.update(Message::Sound(crate::song_sound::SoundMsg::Sleep(Some(
                    crate::song_sound::Sleep::After(30),
                ))));
            }
        }
        let cfg = MiniPlayerConfig {
            layout,
            show_lyrics,
            lyrics_style,
            show_queue,
            ..MiniPlayerConfig::default()
        };
        app.app.lock().services.config.lock().ui.mini_player = cfg;
        let mut host = Headless::new(w * 2, h * 2, 2.0).expect("GPU renderer");
        host.set_full_redraw(true);
        app.setup(&mut host.ctx);
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers = Default::default();
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        app.mini_player.enter(&mut host.ctx, cfg, None);
        app.mini_player.show_playback = show_playback;
        app.mini_player.show_settings = show_settings;
        host.settle(&mut app, 0.8);
        save_preview(&host, w * 2, h * 2, name);
    }

    // Mid-crossfade frame between Single-Line and Synced Lyrics.
    {
        let mut app = preview_app(services.clone());
        {
            let mut state = app.app.lock();
            state.dark = true;
            state.lyrics = lyrics;
            state.position_ms = 16_700;
            state.duration_ms = Some(269_000);
        }
        let cfg = MiniPlayerConfig {
            layout: MiniLayout::Card,
            show_lyrics: true,
            lyrics_style: MiniLyricsStyle::Single,
            ..MiniPlayerConfig::default()
        };
        app.app.lock().services.config.lock().ui.mini_player = cfg;
        let mut host = Headless::new(332 * 2, 622 * 2, 2.0).expect("GPU renderer");
        host.set_full_redraw(true);
        app.setup(&mut host.ctx);
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        app.covers = Default::default();
        app.covers
            .insert("preview://cover/800/800".into(), cover, None);
        app.mini_player.enter(&mut host.ctx, cfg, None);
        host.settle(&mut app, 0.6);
        app.mini_player.config.lyrics_style = MiniLyricsStyle::Full;
        for _ in 0..6 {
            host.step(&mut app, 1.0 / 60.0, &[]);
        }
        save_preview(&host, 332 * 2, 622 * 2, "mini-v2-lyrics-crossfade");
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
