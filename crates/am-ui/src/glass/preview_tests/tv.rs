//! The app on a TV, used with nothing but a remote.

use super::*;
use am_applemusic::home::{HomeItem, HomeSection, ItemKind};
use rust_glass::input::{Event, Key};
use tokio::sync::mpsc::UnboundedReceiver;

const MENU: Option<u8> = Some(1);
const PAGE: Option<u8> = Some(2);
const BAR: Option<u8> = Some(3);
const PLAYER: Option<u8> = Some(4);
const FOOT: Option<u8> = Some(5);
const SECTIONS: Option<u8> = Some(6);

struct Remote {
    app: GlassApp,
    host: Headless,
    sent: UnboundedReceiver<Message>,
    asked: Vec<String>,
}

impl Remote {
    async fn new() -> Self {
        let mut app = preview_app(services().await);
        let (input, sent) = tokio::sync::mpsc::unbounded_channel();
        app.input = input;
        {
            let mut state = app.app.lock();
            state.screen = Screen::Home;
            let shelf = |title: &str| HomeSection {
                title: title.into(),
                hero: false,
                recent: false,
                items: (0..9)
                    .map(|n| HomeItem {
                        kind: ItemKind::Playlist,
                        id: format!("pl.{title}-{n}"),
                        title: format!("{title} {n}"),
                        subtitle: "Studio Aurora".into(),
                        artwork: Some(artwork()),
                        motion: None,
                    })
                    .collect(),
                tracks: Vec::new(),
            };
            state.home.sections = ["Top Picks", "Recently Played", "Made for You"]
                .map(shelf)
                .into();
        }
        let mut host = Headless::new(1280, 720, 4.0 / 3.0).expect("GPU headless renderer");
        host.ctx.remote = true;
        host.ctx.solid_glass = true;
        host.ctx.quality = rust_glass::Quality::Low;
        app.setup(&mut host.ctx);
        let cover = host.ctx.add_image(256, 256, cover_pixels());
        let soft = lyrics::backdrop(&image::DynamicImage::ImageRgba8(
            image::RgbaImage::from_raw(256, 256, cover_pixels()).expect("cover"),
        ));
        let soft = host.ctx.add_image(64, 64, soft.into_raw());
        app.covers
            .insert("preview://cover/800/800".into(), cover, Some(soft));
        let mut remote = Self {
            app,
            host,
            sent,
            asked: Vec::new(),
        };
        remote.settle();
        remote
    }

    fn settle(&mut self) {
        for _ in 0..30 {
            self.host.step(&mut self.app, 1.0 / 60.0, &[]);
            self.answer();
        }
    }

    fn answer(&mut self) {
        while let Ok(message) = self.sent.try_recv() {
            self.asked
                .push(format!("{message:?}").chars().take(40).collect());
            if matches!(
                message,
                Message::Navigate(_)
                    | Message::Back
                    | Message::ToggleShuffle
                    | Message::CycleRepeat
                    | Message::OpenSettings(..)
                    | Message::SetTransition(_)
                    | Message::SetFade(_)
                    | Message::Sound(_)
                    | Message::SetTvPlayer(_)
                    | Message::PointerKnown
            ) {
                let next = self.app.app.lock().dispatch(message);
                drop(next);
            }
        }
    }

    /// Presses the keys one after another, and returns the part of the screen it ends in.
    fn press(&mut self, keys: &[Key]) -> Option<u8> {
        self.asked.clear();
        for key in keys {
            self.host
                .step(&mut self.app, 1.0 / 60.0, &[Event::Key(*key)]);
            self.answer();
            self.settle();
        }
        self.host.ctx.zone_in_use()
    }

    fn section(&self) -> Option<crate::preferences::Page> {
        self.app.app.lock().preferences.page
    }

    fn screen(&self) -> Screen {
        self.app.app.lock().screen.clone()
    }

    /// The value of the slider the remote is on.
    fn slider(&self) -> Option<(String, f64)> {
        let at = self.host.ctx.focused()?;
        let nodes = self.host.ctx.access_nodes();
        let node = nodes
            .iter()
            .find(|n| n.id == at && n.role == rust_glass::accessibility::Role::Slider)?;
        Some((node.label.clone(), node.numeric?.value))
    }

    fn audio(&self) -> am_config::AudioConfig {
        self.app.app.lock().config().audio
    }

    fn save(&self, name: &str) {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-previews");
        std::fs::create_dir_all(&directory).expect("preview directory");
        let pixels = self.host.pixels();
        let path = directory.join(format!("{name}.png"));
        image::save_buffer(path, &pixels, 1280, 720, image::ColorType::Rgba8).expect("preview");
    }
}

#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn every_part_of_the_app_is_a_few_presses_away() {
    use Key::{Down, Enter, Escape, Left, Right, Up};
    let mut tv = Remote::new().await;
    assert_eq!(tv.press(&[]), PAGE, "the remote starts in the page");
    tv.save("tv-home");

    // Settings is one press up from the first row.
    let first = tv.host.ctx.focused();
    assert_eq!(tv.press(&[Up]), PAGE);
    tv.save("tv-gear");
    assert_eq!(tv.press(&[Enter]), SECTIONS);
    assert_eq!(tv.screen(), Screen::Settings);
    assert_eq!(tv.press(&[Escape, Escape]), PAGE);
    assert_eq!(tv.screen(), Screen::Home);
    // Down leads to the card below it, in the same row.
    tv.press(&[Up, Down, Left, Left, Left]);
    assert_eq!(tv.host.ctx.focused(), first);

    // Along a shelf, past what fits on the screen, and back out to the menu.
    assert_eq!(tv.press(&[Right; 8]), PAGE);
    tv.save("tv-shelf-end");
    assert_eq!(tv.press(&[Left; 8]), PAGE);
    assert_eq!(tv.press(&[Left]), MENU);
    tv.save("tv-menu");
    assert_eq!(tv.press(&[Right]), PAGE);

    // From a row far down in the sidebar, Settings is one press to the left.
    assert_eq!(tv.press(&[Right, Down, Escape]), MENU);
    assert_eq!(tv.press(&[Down; 12]), MENU);
    tv.save("tv-sidebar-low");
    assert_eq!(tv.press(&[Left]), FOOT);
    assert_eq!(tv.press(&[Up, Enter]), PAGE);
    assert_eq!(tv.screen(), Screen::Account);
    tv.save("tv-account");
    assert_eq!(tv.press(&[Escape]), FOOT);
    assert_eq!(tv.press(&[Down, Enter]), SECTIONS);
    assert_eq!(tv.screen(), Screen::Settings);
    tv.save("tv-settings");
    // Not in the search above the list, which is one up, and down comes out of it again.
    let first = tv.host.ctx.focused();
    tv.press(&[Up]);
    assert_ne!(tv.host.ctx.focused(), first);
    tv.press(&[Down]);
    assert_eq!(tv.host.ctx.focused(), first);

    // The list shows each section as the remote goes along it. Right and OK lead into the
    // section, Left and Back to the same row of the list again.
    use crate::preferences::Page;
    for page in [Page::Appearance, Page::Playback] {
        assert_eq!(tv.press(&[Down]), SECTIONS);
        assert_eq!(tv.section(), Some(page));
    }
    let row = tv.host.ctx.focused();
    for (there, back) in [(Right, Escape), (Enter, Escape), (Right, Left)] {
        assert_eq!(tv.press(&[there]), PAGE);
        assert_eq!(tv.section(), Some(Page::Playback));
        // A row with several choices is left at its first one.
        let mut presses = 0;
        while tv.press(&[back]) != SECTIONS {
            presses += 1;
            assert!(back == Left && presses < 3, "the section keeps the remote");
        }
        assert_eq!(tv.host.ctx.focused(), row, "back on the same row");
    }
    assert_eq!(tv.press(&[Down; 10]), BAR);
    assert_eq!(tv.section(), Some(Page::About));
    assert_eq!(tv.press(&[Up]), SECTIONS);
    assert_eq!(tv.section(), Some(Page::About));

    // Back in the sidebar goes home. Up from there is its lower end too.
    assert_eq!(tv.press(&[Escape]), FOOT);
    tv.press(&[Escape]);
    assert_eq!(tv.screen(), Screen::Home);
    assert_eq!(tv.press(&[Escape]), MENU);
    assert_eq!(tv.press(&[Up]), FOOT);
    // To the right is where the remote came from, and below is the bar.
    assert_eq!(tv.press(&[Right]), PAGE);
    // Exit is between Settings and the bar.
    assert_eq!(tv.press(&[Escape, Up, Down]), FOOT);
    assert_eq!(tv.press(&[Down]), BAR);
    assert_eq!(tv.press(&[Left, Left, Left]), FOOT);
    assert_eq!(tv.press(&[Right]), BAR);
    assert_eq!(tv.press(&[Left, Left, Left]), FOOT);

    // A page to search from begins with its field.
    assert_eq!(tv.press(&[Up, Up]), MENU);
    assert_eq!(tv.press(&[Down, Down, Down, Enter]), PAGE);
    assert_eq!(tv.screen(), Screen::Search);
    tv.save("tv-search");
    assert_eq!(tv.press(&[Escape]), MENU);
    for _ in 0..4 {
        tv.press(&[Down]);
    }
    assert_eq!(tv.press(&[Enter]), PAGE);
    assert_eq!(tv.screen(), Screen::Albums);
    tv.save("tv-albums");

    // Home from the menu with Back.
    tv.press(&[Escape, Escape]);
    assert_eq!(tv.screen(), Screen::Home);

    // Down from the last shelf is the bar, on Play.
    let mut presses = 0;
    while tv.press(&[Down]) != BAR {
        presses += 1;
        assert!(presses < 12, "the bar is never reached");
    }
    tv.save("tv-bar");
    tv.press(&[Enter]);
    assert!(tv.asked.iter().any(|m| m.starts_with("TogglePlay")));

    // The song on the bar opens the player, on Play too. Back closes it.
    let mut steps = 0;
    while !tv.app.big_player.open {
        // To the right of the buttons of the song is its cover.
        assert_eq!(tv.press(&[Right]), BAR);
        let before = tv.host.ctx.focused();
        if steps == 2 {
            tv.save("tv-bar-cover");
            assert_eq!(tv.press(&[Enter]), PLAYER);
        }
        steps += 1;
        assert!(steps < 6 && before.is_some(), "the cover is never reached");
    }
    tv.save("tv-player");
    tv.press(&[Enter]);
    assert!(tv.asked.iter().any(|m| m.starts_with("TogglePlay")));
    assert_eq!(
        tv.press(&[Right, Right, Right, Down, Down, Left, Left, Left]),
        PLAYER
    );
    // The line below the buttons moves the song.
    tv.press(&[Down, Down, Right]);
    tv.save("tv-player-seek");
    assert!(
        tv.asked.iter().any(|m| m.starts_with("Seek")),
        "{:?}",
        tv.asked
    );
    assert_eq!(tv.press(&[Escape]), BAR);
    assert!(!tv.app.big_player.open);
    assert_eq!(tv.press(&[Up]), PAGE);
    tv.app.app.lock().services.engine.shutdown();
}

/// Every control of every page of the settings is reached with the arrows alone, and none of them
/// keeps the remote.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn every_setting_can_be_reached() {
    use crate::preferences::Page;
    use Key::{Down, Left, Right, Up};
    let mut tv = Remote::new().await;
    let mut missed = Vec::new();
    // No TV has a mini player.
    let pages = Page::CATEGORIES.into_iter();
    for page in pages.filter(|page| *page != Page::MiniPlayer) {
        tv.host.ctx.enter_zone(2, None);
        drop(
            tv.app
                .app
                .lock()
                .dispatch(Message::OpenSettings(page, None)),
        );
        tv.settle();
        tv.save(&format!("tv-settings-{page:?}"));
        let first = tv.host.ctx.focus_rect();
        // A search or a path may be above where the remote starts.
        tv.press(&[Up, Up]);
        let mut seen = std::collections::HashSet::new();
        let mut all = std::collections::HashMap::new();
        let mut steps = 0;
        loop {
            for (id, area) in tv.host.ctx.in_zone(2) {
                all.entry(id).or_insert((steps, area));
            }
            let at = tv.host.ctx.focused();
            seen.extend(at);
            // What is beside it in the same row.
            for (there, back) in [(Right, Left), (Left, Right)] {
                let mut moved = 0;
                let mut last = at;
                while moved < 16 && tv.press(&[there]) == PAGE && tv.host.ctx.focused() != last {
                    let new = tv.host.ctx.focused();
                    last = new;
                    moved += 1;
                    seen.extend(new);
                }
                for _ in 0..moved {
                    tv.press(&[back]);
                }
                if tv.host.ctx.zone_in_use() != PAGE {
                    tv.press(&[Right]);
                }
            }
            let before = tv.host.ctx.focused();
            if tv.press(&[Down]) != PAGE || tv.host.ctx.focused() == before {
                break;
            }
            steps += 1;
            assert!(steps < 60, "{page:?} goes round in circles");
        }
        // Left and Right go along a row, so one of it is enough.
        let rows: Vec<_> = all
            .iter()
            .filter(|(id, _)| seen.contains(id))
            .map(|(_, at)| *at)
            .collect();
        all.retain(|_, (step, area)| {
            let middle = area.center().y;
            !rows
                .iter()
                .any(|(s, row)| s == step && row.min.y < middle && row.max.y > middle)
        });
        println!(
            "{page:?}: starts at {first:?}, {steps} steps, {} seen, {} missed",
            seen.len(),
            all.len()
        );
        for (step, area) in all.values() {
            missed.push(format!("{page:?} near step {step}: {area:?}"));
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
    tv.app.app.lock().services.engine.shutdown();
}

/// A choice from a menu: OK opens it, the arrows stay in it, OK takes the choice and Back leaves
/// it. Either way the remote is on the same row again.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn a_menu_opens_with_ok_and_gives_the_remote_back() {
    use crate::preferences::Page;
    use Key::{Down, Enter, Escape, Right, Up};
    let mut tv = Remote::new().await;
    tv.host.ctx.enter_zone(2, None);
    let open = Message::OpenSettings(Page::General, None);
    drop(tv.app.app.lock().dispatch(open));
    tv.settle();
    let language = tv.host.ctx.focused();
    tv.press(&[Enter, Down, Down]);
    tv.save("tv-menu-open");
    assert_ne!(tv.host.ctx.focused(), language, "in the menu");
    tv.press(&[Escape]);
    assert_eq!(tv.host.ctx.focused(), language, "Back closes only the menu");
    assert!(tv.app.app.lock().preferences.page.is_some());
    tv.press(&[Enter, Down, Enter]);
    assert!(
        tv.asked
            .iter()
            .any(|m| m.starts_with("SetInterfaceLanguage") || m.contains("anguage")),
        "{:?}",
        tv.asked
    );
    assert_eq!(tv.host.ctx.focused(), language);
    // A switch turns with OK, and a choice of a few with the arrows beside it.
    tv.press(&[Down, Enter]);
    assert_eq!(tv.asked.len(), 1, "{:?}", tv.asked);
    let open = Message::OpenSettings(Page::Playback, None);
    drop(tv.app.app.lock().dispatch(open));
    tv.settle();
    tv.press(&[Right]);
    assert_eq!(tv.asked.len(), 1, "{:?}", tv.asked);
    tv.press(&[Up]);
    tv.app.app.lock().services.engine.shutdown();
}

/// The crossfade, from the page the app starts with to another length, by the remote alone.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn the_crossfade_is_changed_with_the_remote() {
    use crate::preferences::Page;
    use am_config::Transition;
    use Key::{Down, Enter, Left, Right};
    let mut tv = Remote::new().await;
    tv.host.ctx.set_accessibility(true);
    assert_eq!(tv.press(&[Left]), MENU);
    assert_eq!(tv.press(&[Left]), FOOT);
    assert_eq!(tv.press(&[Enter]), SECTIONS);
    assert_eq!(tv.press(&[Down, Down, Right]), PAGE);
    assert_eq!(tv.section(), Some(Page::Playback));
    let mut presses = 0;
    while tv.audio().transition != Transition::Fade {
        tv.press(&[Right]);
        presses += 1;
        assert!(presses < 4, "{:?}", tv.audio().transition);
    }
    while tv.slider().is_none() {
        assert_eq!(tv.press(&[Down]), PAGE);
        presses += 1;
        assert!(presses < 8, "the length is never reached");
    }
    let start = tv.audio().fade_secs;
    for n in 1..=3 {
        tv.press(&[Right]);
        assert_eq!(tv.audio().fade_secs, start + n as f32);
    }
    tv.save("tv-crossfade");
    for n in (0..3).rev() {
        tv.press(&[Left]);
        assert_eq!(tv.audio().fade_secs, start + n as f32);
    }
    // To both ends, and never out of the row.
    assert_eq!(tv.press(&[Right; 13]), PAGE);
    assert_eq!(tv.audio().fade_secs, 12.0);
    assert_eq!(tv.press(&[Left; 13]), PAGE);
    assert_eq!(tv.audio().fade_secs, 1.0);
    tv.app.app.lock().services.engine.shutdown();
}

/// One press on any slider of the settings changes what it stands for, and one the other way
/// takes it back: a value that is rounded must not swallow the press.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn every_slider_of_the_settings_moves() {
    use crate::preferences::Page;
    use Key::{Down, Left, Right, Up};
    let mut tv = Remote::new().await;
    tv.host.ctx.set_accessibility(true);
    {
        let state = tv.app.app.lock();
        let mut config = state.services.config.lock();
        config.audio.transition = am_config::Transition::Fade;
        config.audio.equalizer_on = true;
    }
    let mut moved = std::collections::BTreeSet::new();
    // No TV has a mini player.
    let pages = Page::CATEGORIES.into_iter();
    for page in pages.filter(|page| *page != Page::MiniPlayer) {
        drop(
            tv.app
                .app
                .lock()
                .dispatch(Message::OpenSettings(page, None)),
        );
        tv.host.ctx.enter_zone(2, None);
        tv.settle();
        tv.press(&[Up, Up]);
        for _ in 0..40 {
            if let Some((name, before)) = tv.slider() {
                for (there, back) in [(Right, Left), (Left, Right)] {
                    if there == Left && before == 0.0 && name == crate::lang::tr("Reverb") {
                        // Already at its lower end.
                        continue;
                    }
                    tv.press(&[there]);
                    let (_, after) = tv.slider().expect("still on the slider");
                    assert!(
                        (after - before).abs() > 0.001,
                        "{page:?}: {name} at {before}"
                    );
                    tv.press(&[back]);
                    let (_, again) = tv.slider().expect("still on the slider");
                    assert!(
                        (again - before).abs() < 0.02,
                        "{name}: {before} then {again}"
                    );
                }
                moved.insert(name);
            }
            let at = tv.host.ctx.focused();
            if tv.press(&[Down]) != PAGE || tv.host.ctx.focused() == at {
                break;
            }
        }
    }
    println!("{moved:?}");
    assert!(moved.len() >= 4, "{moved:?}");
    tv.app.app.lock().services.engine.shutdown();
}

/// The player that fills the screen has on a TV what it has on a computer, and all of it is reached
/// with the remote.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn the_player_offers_what_it_has_on_a_computer() {
    use am_config::{ImmersiveConfig, ImmersiveLyrics};
    use Key::{Down, Enter, Escape, Right, Up};
    let mut tv = Remote::new().await;
    {
        let mut state = tv.app.app.lock();
        state.lyrics = am_applemusic::lyrics::parse_ttml(&preview_lyrics());
        state.position_ms = 68_000;
    }
    tv.app.big_player.open = true;
    tv.settle();
    let look = |tv: &Remote| tv.app.app.lock().config().ui.tv_player;
    assert_eq!(look(&tv), ImmersiveConfig::tv());
    assert_eq!(tv.press(&[]), PLAYER);
    tv.save("tv-full-words");

    // Along the buttons to the one called `name`, and OK.
    let open = |tv: &mut Remote, name: &'static str| {
        for _ in 0..14 {
            let at = tv.host.ctx.focused();
            let nodes = tv.host.ctx.access_nodes();
            if nodes
                .iter()
                .any(|n| Some(n.id) == at && n.label == tr(name))
            {
                tv.press(&[Enter]);
                return;
            }
            tv.press(&[Right]);
        }
        panic!("{name} is never reached");
    };
    tv.host.ctx.set_accessibility(true);
    tv.settle();

    open(&mut tv, "Lyrics");
    tv.save("tv-full-lyrics-menu");
    // Back closes the menu and not the player.
    tv.press(&[Escape]);
    assert!(tv.app.big_player.open && !tv.host.ctx.popup_shown());
    open(&mut tv, "Lyrics");
    // It starts on the choice of now, with the whole lyrics above it.
    tv.press(&[Up, Enter]);
    assert_eq!(look(&tv).shown_lyrics(), ImmersiveLyrics::Full);
    assert_eq!(tv.press(&[]), PLAYER);
    tv.save("tv-full-lyrics");

    open(&mut tv, "Customize the Player");
    tv.save("tv-full-options");
    tv.press(&[Down; 5]);
    tv.save("tv-full-options-low");
    tv.press(&[Escape]);
    assert!(tv.app.big_player.open);

    open(&mut tv, "Lounge Mode");
    assert!(look(&tv).lounge);
    for _ in 0..3 {
        tv.settle();
    }
    tv.save("tv-full-lounge");
    // The lyrics chosen before are there too, and another choice stays in the lounge.
    assert_eq!(look(&tv).shown_lyrics(), ImmersiveLyrics::Full);
    tv.press(&[Key::Left; 5]);
    open(&mut tv, "Lyrics");
    tv.press(&[Down, Enter]);
    assert!(look(&tv).lounge);
    assert_eq!(look(&tv).shown_lyrics(), ImmersiveLyrics::Words);
    tv.save("tv-full-lounge-words");
    open(&mut tv, "Exit Lounge Mode");
    assert!(!look(&tv).lounge);

    // Everything at once.
    drop(
        tv.app
            .app
            .lock()
            .dispatch(Message::SetTvPlayer(ImmersiveConfig {
                still: false,
                edge_light: true,
                queue: true,
                ..ImmersiveConfig::tv()
            })),
    );
    tv.app.app.lock().position_ms = 0;
    for _ in 0..3 {
        tv.settle();
    }
    tv.save("tv-full-all");
    tv.host.ctx.set_remote_pointer(true);
    tv.settle();
    tv.save("tv-full-pointer");
    tv.host.ctx.set_remote_pointer(false);
    tv.press(&[Escape]);
    assert!(!tv.app.big_player.open);
    assert!(tv.app.app.lock().config().ui.pointer_known);
    tv.app.app.lock().services.engine.shutdown();
}

/// Exit is at the end of the sidebar, and where Back has nothing left to go back to. It asks first.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn the_app_is_closed_for_good_from_the_sidebar() {
    use Key::{Down, Enter, Escape, Left, Right, Up};
    let exits = |tv: &Remote| tv.asked.iter().any(|m| m == "Exit");
    let mut tv = Remote::new().await;
    assert_eq!(tv.press(&[Escape]), MENU);
    assert_eq!(tv.press(&[Up, Down]), FOOT);
    tv.save("tv-exit-row");
    tv.press(&[Enter]);
    assert!(tv.app.confirm.is_some() && !exits(&tv));
    tv.save("tv-exit");
    tv.press(&[Escape]);
    assert!(tv.app.confirm.is_none() && !exits(&tv));

    tv.press(&[Right, Escape, Escape]);
    assert!(tv.app.confirm.is_some(), "Back on Home asks too");
    tv.press(&[Left, Enter]);
    assert!(tv.app.confirm.is_none() && !exits(&tv), "Cancel stays");

    while tv.app.confirm.is_none() {
        tv.press(&[Escape]);
    }
    // OK on the question is a yes; an arrow goes to Cancel first.
    tv.press(&[Enter]);
    assert!(exits(&tv), "{:?}", tv.asked);
    tv.app.app.lock().services.engine.shutdown();
}

/// The line of the full-screen player follows the pointer, and shows where AutoMix passes to the
/// next song and that it is mixing.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn the_full_player_is_moved_with_the_pointer_and_shows_the_mix() {
    let mut tv = Remote::new().await;
    let length = {
        let mut state = tv.app.app.lock();
        state.position_ms = 30_000;
        state.expect_mix(150.0);
        state.duration_ms().expect("a length") as f32
    };
    tv.app.big_player.open = true;
    tv.host.ctx.set_accessibility(true);
    tv.settle();
    tv.save("tv-full-mix-ahead");
    let line = {
        let nodes = tv.host.ctx.access_nodes();
        let node = nodes.iter().find(|n| n.label == tr("Position"));
        node.expect("the line").rect
    };
    let at = |part: f32| vec2(line.min.x + line.width() * part, line.min.y + 12.0);
    let step = |tv: &mut Remote, events: &[Event]| {
        tv.host.step(&mut tv.app, 1.0 / 60.0, events);
        tv.answer();
    };
    let moved = |tv: &Remote| -> Vec<f32> {
        let values = tv.asked.iter().filter_map(|m| {
            let value = m.strip_prefix("ScrubberMoved(")?.strip_suffix(')')?;
            value.parse().ok()
        });
        values.map(|ms: f32| ms / length).collect()
    };
    let released = |tv: &Remote| tv.asked.iter().filter(|m| *m == "SeekReleased").count();

    // A press, a drag and the release.
    tv.asked.clear();
    step(&mut tv, &[Event::PointerMoved(at(0.5))]);
    step(&mut tv, &[Event::PointerDown]);
    assert!((moved(&tv)[0] - 0.5).abs() < 0.02, "{:?}", tv.asked);
    step(&mut tv, &[Event::PointerMoved(at(0.25))]);
    tv.save("tv-full-drag");
    assert_eq!(released(&tv), 0);
    step(&mut tv, &[Event::PointerUp]);
    tv.settle();
    assert!((moved(&tv).last().unwrap() - 0.25).abs() < 0.02);
    assert_eq!(released(&tv), 1);

    // A press that begins and ends at once.
    tv.asked.clear();
    step(
        &mut tv,
        &[
            Event::PointerMoved(at(0.75)),
            Event::PointerDown,
            Event::PointerUp,
        ],
    );
    tv.settle();
    assert!((moved(&tv).last().expect("moved") - 0.75).abs() < 0.02);
    assert_eq!(released(&tv), 1);

    tv.app.app.lock().mixing = Some(std::time::Duration::ZERO);
    tv.settle();
    tv.save("tv-full-mixing");
    tv.app.app.lock().services.engine.shutdown();
}

/// The speakers of the network, in the bar and in the full player, and the volume of the
/// one that plays, which the remote of the TV does not change.
#[tokio::test]
#[ignore = "requires a GPU and an audio device"]
async fn the_remote_reaches_the_airplay_speakers_and_their_volume() {
    let mut tv = Remote::new().await;
    tv.host.ctx.set_accessibility(true);
    {
        let mut state = tv.app.app.lock();
        let kitchen = am_output::DeviceInfo {
            key: "airplay:kitchen".into(),
            name: "Kitchen (AirPlay)".into(),
            is_default: false,
            formats: Vec::new(),
            max_channels: 2,
            exclusive_capable: false,
            open_modes: vec![am_output::OpenMode::Shared],
        };
        let screen = am_output::DeviceInfo {
            key: "airplay:screen".into(),
            name: "Screen (AirPlay)".into(),
            open_modes: Vec::new(),
            ..kitchen.clone()
        };
        state.devices = vec![kitchen, screen];
    }
    let place = |tv: &Remote, name: &str| {
        let nodes = tv.host.ctx.access_nodes();
        let node = nodes.iter().find(|n| n.label == name);
        node.unwrap_or_else(|| panic!("no {name}")).rect.center()
    };
    let click = |tv: &mut Remote, name: &str| {
        let at = place(tv, name);
        let events = [
            Event::PointerMoved(at),
            Event::PointerDown,
            Event::PointerUp,
        ];
        tv.host.step(&mut tv.app, 1.0 / 60.0, &events);
        tv.settle();
    };
    for full in [false, true] {
        tv.app.app.lock().services.config.lock().audio.device = None;
        tv.app.big_player.open = full;
        tv.settle();
        tv.asked.clear();
        click(&mut tv, "AirPlay");
        assert!(
            tv.asked.iter().any(|m| m == "LoadDevices"),
            "{:?}",
            tv.asked
        );
        tv.save(if full {
            "tv-airplay-full"
        } else {
            "tv-airplay-bar"
        });
        click(&mut tv, "Kitchen");
        let chosen = |m: &String| m.starts_with("SelectDevice(Some(\"airplay:kitchen");
        assert!(tv.asked.iter().any(chosen), "{:?}", tv.asked);

        let device = Some("airplay:kitchen".to_string());
        tv.app.app.lock().services.config.lock().audio.device = device;
        tv.app.app.lock().volume = 0.5;
        tv.settle();
        if !tv
            .host
            .ctx
            .access_nodes()
            .iter()
            .any(|n| n.label == tr("Volume Up"))
        {
            click(&mut tv, "AirPlay");
        }
        tv.save(if full {
            "tv-airplay-full-on"
        } else {
            "tv-airplay-bar-on"
        });
        click(&mut tv, tr("Volume Up"));
        assert!(
            tv.asked.iter().any(|m| m == "SetVolume(0.55)"),
            "{:?}",
            tv.asked
        );
        click(&mut tv, tr("Volume Down"));
        assert!(
            tv.asked.iter().any(|m| m == "SetVolume(0.45)"),
            "{:?}",
            tv.asked
        );
        let escape = [Event::Key(Key::Escape)];
        tv.host.step(&mut tv.app, 1.0 / 60.0, &escape);
        tv.settle();
    }
    tv.app.app.lock().services.engine.shutdown();
}
