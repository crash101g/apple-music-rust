use super::*;
use am_config::{DiscordDisplay, DiscordFormat};
use am_core::{Artwork, Id};
use serde_json::Value;
use std::time::Duration;

fn source() -> SourceQuality {
    am_core::SourceQuality::new(
        am_core::Codec::Alac,
        am_core::SampleKind::S24,
        48_000,
        am_core::ChannelLayout::Stereo,
    )
}

fn activity(
    track: &Track,
    settings: &DiscordConfig,
    country: &str,
    paused: bool,
    times: Option<(i64, i64)>,
) -> Value {
    let progress = if paused {
        Progress::Paused(None)
    } else {
        Progress::Playing(times.filter(|_| settings.progress))
    };
    Content::song(track, settings, &source(), progress, None, &[]).activity(country, progress)
}

fn track(id: &str) -> Track {
    Track {
        id: Id::new(id),
        title: "Song 🎧".into(),
        artist: "Someone".into(),
        album: "An album".into(),
        album_id: None,
        artist_id: None,
        artwork: Some(Artwork {
            url_template: "https://is1-ssl.mzstatic.com/image/thumb/Music/example/{w}x{h}bb.jpg"
                .into(),
            width: None,
            height: None,
        }),
        duration_ms: Some(180_000),
        disc_number: None,
        track_number: None,
        qualities: vec![],
        has_lyrics: false,
        is_favourite: false,
        info: Default::default(),
    }
}

#[test]
fn only_a_public_application_id_is_accepted() {
    assert!(valid_id("123456789012345678"));
    for invalid in [
        "",
        "0",
        "000000000000000000",
        "1234567890123456X",
        "18446744073709551616",
        "x:123456789012345678",
    ] {
        assert!(!valid_id(invalid));
    }
}

#[test]
fn the_player_has_its_own_application_id_unless_another_is_saved() {
    let mut config = DiscordConfig::default();
    if option_env!("AM_DISCORD_APPLICATION_ID").is_none() {
        assert_eq!(application_id(&config), "1588044532501577780");
    }
    assert!(valid_id(application_id(&config)));
    config.application_id = "123456789012345678".into();
    assert_eq!(application_id(&config), "123456789012345678");
}

#[test]
fn listening_payload_is_configurable_and_truncates_on_character_boundaries() {
    let mut config = DiscordConfig::default();
    let mut song = track("1234");
    let data = activity(&song, &config, "de", false, Some((1_200_000, 1_800_000)));
    assert_eq!(data["type"], 2);
    assert_eq!(data["status_display_type"], 2);
    assert_eq!(data["details"], "Song 🎧");
    assert_eq!(data["state"], "Someone");
    assert_eq!(data["timestamps"]["end"], 1800);
    assert_eq!(
        data["buttons"][0]["url"],
        "https://music.apple.com/de/song/1234"
    );
    assert!(data["assets"]["large_image"]
        .as_str()
        .unwrap()
        .ends_with("512x512bb.jpg"));
    config.display = DiscordDisplay::Artist;
    config.artwork = false;
    config.link = false;
    config.progress = false;
    song.title = "𝄞".repeat(135);
    let data = activity(&song, &config, "de", false, Some((10, 11)));
    assert_eq!(data["details"].as_str().unwrap().chars().count(), 128);
    assert_eq!(data["status_display_type"], 1);
    for key in ["assets", "timestamps", "buttons"] {
        assert!(data.get(key).is_none());
    }
}

#[test]
fn a_title_of_one_character_is_padded_for_discord() {
    let mut song = track("1");
    song.title = " 愛 ".into();
    let config = DiscordConfig::default();
    let sent = activity(&song, &config, "us", false, None);
    assert_eq!(sent["details"], "愛\u{200B}");
    song.title = "7/11".into();
    let sent = activity(&song, &config, "us", false, None);
    assert_eq!(sent["details"], "7/11");
}

#[test]
fn library_identifiers_and_nonpublic_images_never_leave_the_player() {
    let mut song = track("i.private");
    for src in [
        "file:C:/Music/cover.jpg",
        "https://example.org/image/thumb/1.jpg",
        "https://is1.mzstatic.com.example.org/image/thumb/1.jpg",
        "https://is1.mzstatic.com/image/thumb/Music123/a.jpg?signature=private",
        "https://is1.mzstatic.com/image/thumb/Music123/a.jpg#private",
        "https://is1.mzstatic.com:8080/image/thumb/Music123/a.jpg",
        "https://private@is1.mzstatic.com/image/thumb/Music123/a.jpg",
        "https://is1.mzstatic.com.example.org/image/thumb/Music123/a.jpg",
        "https://store-023.blobstore.apple.com/picture",
        "https://is1.mzstatic.com/image/thumb/PersonalData/private.jpg",
        "http://is1.mzstatic.com/image/thumb/1.jpg",
    ] {
        song.artwork.as_mut().unwrap().url_template = src.into();
        let json = activity(&song, &DiscordConfig::default(), "us", true, Some((1, 2)));
        assert!(json.get("buttons").is_none());
        assert!(json["assets"]["large_image"]
            .as_str()
            .unwrap()
            .ends_with("/app-icon.png"));
        assert!(!json.to_string().contains("An album"));
        assert!(json.get("timestamps").is_none());
        assert!(!json.to_string().contains("private"));
    }
}

#[test]
fn pause_badge_leaves_custom_lines_and_buttons_alone() {
    lang::tests::only_here(lang::DEFAULT);
    let song = track("123");
    let config = DiscordConfig {
        format: DiscordFormat::Custom,
        first_line: "{song}".into(),
        second_line: "{artist}".into(),
        display: DiscordDisplay::Artist,
        artwork: false,
        ..Default::default()
    };
    let progress = Progress::Paused(Some((143_000, Some(163_000))));
    let content = Content::song(&song, &config, &source(), progress, None, &[]);
    assert_eq!(content.status(), song.artist);
    let data = content.activity("us", progress);
    let playing = activity(&song, &config, "us", false, Some((1000, 164000)));
    for key in ["details", "state", "status_display_type", "buttons"] {
        assert_eq!(data[key], playing[key]);
    }
    let assets = &data["assets"];
    assert!(assets["small_image"]
        .as_str()
        .unwrap()
        .ends_with("/discord-pause.png"));
    assert_eq!(assets["small_text"], "Paused · 2:23 / 2:43");
    assert_eq!(assets["large_text"], assets["small_text"]);
    assert!(!data.to_string().contains("An album"));
    assert!(!data.to_string().contains("mzstatic.com"));
    assert!(data.get("timestamps").is_none());
    assert!(playing.get("assets").is_none());
}

#[test]
fn missing_cover_uses_only_a_public_exact_album_match() {
    let mut song = track("i.private");
    let mut album = am_core::Album {
        id: Id::new("l.other"),
        title: song.album.clone(),
        artist: song.artist.clone(),
        artwork: song.artwork.take(),
        track_count: Some(1),
        release_date: None,
        best_quality: None,
        about: Default::default(),
    };
    song.album_id = Some(Id::new("l.private"));
    let settings = DiscordConfig::default();
    let progress = Progress::Playing(None);
    let payload = |item: &am_core::Album| {
        Content::song(
            &song,
            &settings,
            &source(),
            progress,
            None,
            std::slice::from_ref(item),
        )
        .activity("us", progress)
    };
    let fallback = payload(&album);
    assert!(fallback["assets"]["large_image"]
        .as_str()
        .unwrap()
        .ends_with("/app-icon.png"));
    album.id = Id::new("l.private");
    let matched = payload(&album);
    assert_eq!(
        matched["assets"]["large_image"],
        album.artwork.as_ref().unwrap().sized(512)
    );
    assert!(!matched.to_string().contains("private"));
    album
        .artwork
        .as_mut()
        .unwrap()
        .url_template
        .push_str("?signature=private");
    assert_eq!(payload(&album), fallback);
}

#[test]
fn restoring_paused_does_not_publish_and_pauses_expire() {
    let mut clock = Clock::default();
    let now = Instant::now();
    assert!(!clock.visible("a", false, DiscordPause::Extended, now));
    assert!(clock.visible("a", true, DiscordPause::Brief, now));
    assert!(clock.visible("a", false, DiscordPause::Brief, now));
    assert!(!clock.visible(
        "a",
        false,
        DiscordPause::Brief,
        now + Duration::from_secs(30)
    ));
    assert!(clock.visible("a", true, DiscordPause::Hide, now));
    assert!(!clock.visible("a", false, DiscordPause::Hide, now));
    assert!(!clock.visible("b", false, DiscordPause::Extended, now));
}

#[test]
fn timestamps_are_stable_until_a_seek_or_a_speed_change() {
    let mut clock = Clock::default();
    let t = 1_800_000_000_000;
    let baseline = clock.timeline(10_000, 60_000, 1.0, t);
    assert_eq!(baseline, Some((t - 10_000, t + 50_000)));
    for ms in 0..10_000 {
        assert_eq!(
            clock.timeline(10_000 + ms, 60_000, 1.0, t + ms as i64 + 300),
            baseline
        );
    }
    assert_eq!(
        clock.timeline(50_000, 60_000, 1.0, t),
        Some((t - 50_000, t + 10_000))
    );
    assert_eq!(
        clock.timeline(50_000, 60_000, 0.5, t),
        Some((t - 100_000, t + 20_000))
    );
    assert_eq!(clock.timeline(0, 0, 1.0, t), None);
    assert_eq!(clock.timeline(10, 100, 0.0, t), None);
}

#[tokio::test]
async fn off_does_not_start_a_worker_and_private_sources_are_ineligible() {
    let services = crate::glass::preview_tests::services().await;
    let (mut app, _) = App::new(services.clone());
    let mut presence = Presence::default();
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    for _ in 0..100 {
        presence.sync(&app, &tx);
    }
    assert!(presence.worker.is_none());
    *services.apple.write() = Some(std::sync::Arc::new(
        am_applemusic::AppleClient::new(Default::default()).unwrap(),
    ));
    app.trust_library();
    app.now = Some(track("123"));
    app.transport = Transport::Playing;
    assert!(eligible(&app).is_none());
    app.path.source = Some(am_core::SourceQuality::new(
        am_core::Codec::Pcm,
        am_core::SampleKind::S16,
        48_000,
        am_core::ChannelLayout::Stereo,
    ));
    app.position_ms = 500;
    assert!(eligible(&app).is_some());
    for id in ["local:3", "ra.live"] {
        app.now = Some(track(id));
        assert!(eligible(&app).is_none());
    }
    app.now = Some(track("123"));
    app.transport = Transport::Ended;
    assert!(eligible(&app).is_none());
    services.engine.shutdown();
}

#[test]
fn custom_text_does_not_expand_tags_in_song_titles_or_disclose_omitted_fields() {
    let mut song = track("123");
    song.title = "A {quality} name".into();
    song.album_id = Some(Id::new("6789"));
    let mut settings = DiscordConfig {
        format: DiscordFormat::Custom,
        first_line: "{artist} / {song}".into(),
        second_line: "{quality}".into(),
        album_link: true,
        artwork: false,
        ..Default::default()
    };
    let mut measured = source();
    let playing = Progress::Playing(None);
    let listing = |source| Content::song(&song, &settings, &source, playing, None, &[]);
    let content = listing(measured);
    assert_eq!(content.details, "Someone / A {quality} name");
    assert_eq!(content.status(), content.details);
    assert_eq!(content.state, "Lossless");
    let data = content.activity("fr", playing);
    assert!(!data.to_string().contains("An album"));
    assert_eq!(
        data["buttons"][1]["url"],
        "https://music.apple.com/fr/album/6789"
    );
    measured.sample_rate = 96_000;
    assert_eq!(listing(measured).state, "Hi-Res Lossless");
    measured.codec = am_core::Codec::Aac;
    assert_eq!(listing(measured).state, "AAC");
    measured.dolby = true;
    assert_eq!(listing(measured).state, "Dolby Atmos");
    settings.first_line = "".into();
    settings.link = false;
    song.album_id = Some(Id::new("l.private"));
    let data = activity(&song, &settings, "fr", false, None);
    assert_eq!(data["status_display_type"], 0);
    for field in ["details", "buttons", "assets"] {
        assert!(data.get(field).is_none());
    }
    for invalid in ["{unknown}", "{", "}", "{album", "{song}}", "{{song}"] {
        assert!(!valid_template(invalid));
    }
    assert!(valid_template("{song} · {artist} / {album} [{quality}]"));
    assert!(!valid_template(&"x".repeat(129)));
}

#[test]
fn exclusions_use_original_titles_and_include_collaborators() {
    let mut song = track("i.library");
    song.title = "  ÉTÉ ".into();
    song.artist = "One & Two".into();
    let mut settings = DiscordConfig {
        public_only: true,
        ..Default::default()
    };
    assert!(excluded(&song, &settings));
    settings.public_only = false;
    settings.hide_explicit = true;
    song.info.explicit = true;
    assert!(excluded(&song, &settings));
    song.info.explicit = false;
    settings.excluded_songs = " ; été ;  ".into();
    assert!(excluded(&song, &settings));
    settings.excluded_songs = "ét".into();
    assert!(!excluded(&song, &settings));
    settings.excluded_artists = "missing; two ".into();
    assert!(excluded(&song, &settings));
}

#[tokio::test]
async fn preview_matches_sending_and_private_changes_clear_once() {
    let services = crate::glass::preview_tests::services().await;
    let (mut app, _) = App::new(services.clone());
    *services.apple.write() = Some(std::sync::Arc::new(
        am_applemusic::AppleClient::new(Default::default()).unwrap(),
    ));
    app.trust_library();
    let mut settings = DiscordConfig {
        application_id: "123456789012345678".into(),
        paused: DiscordPause::Extended,
        format: DiscordFormat::Album,
        quality: true,
        ..Default::default()
    };
    assert!(preview(&app, &settings).sample);
    app.now = Some(track("123"));
    app.transport = Transport::Playing;
    app.path.source = Some(source());
    app.position_ms = 62_000;
    let local = preview(&app, &settings);
    assert!(!local.sample);
    assert_eq!(local.time, Some((62_000, 180_000)));
    let (worker, mut updates) = ipc::Worker::simulated(&settings.application_id);
    let mut presence = Presence {
        worker: Some(worker),
        ..Default::default()
    };
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    settings.enabled = true;
    services.config.lock().discord = settings.clone();
    presence.sync(&app, &tx);
    let shared = updates.borrow_and_update().clone().unwrap();
    assert_eq!(shared["details"], local.content.details);
    assert_eq!(shared["state"], local.content.state);
    assert_eq!(shared["state"], "Someone · An album · Lossless");
    assert!(shared["timestamps"]["end"].as_i64().unwrap() < 10_000_000_000);
    for _ in 0..100 {
        presence.sync(&app, &tx);
    }
    assert!(!updates.has_changed().unwrap());

    // The application can start playing before the recent albums arrive.
    let song = app.now.as_mut().unwrap();
    let album = am_core::Album {
        id: Id::new("l.private"),
        title: song.album.clone(),
        artist: song.artist.clone(),
        artwork: song.artwork.take(),
        track_count: Some(1),
        release_date: None,
        best_quality: None,
        about: Default::default(),
    };
    song.album_id = Some(album.id.clone());
    presence.sync(&app, &tx);
    let fallback = updates.borrow_and_update().clone().unwrap();
    assert_ne!(
        fallback["assets"]["large_image"],
        shared["assets"]["large_image"]
    );
    app.library.recent_albums = vec![album];
    app.library_revision += 1;
    presence.sync(&app, &tx);
    let arrived = updates.borrow_and_update().clone().unwrap();
    assert_eq!(
        arrived["assets"]["large_image"],
        shared["assets"]["large_image"]
    );
    presence.sync(&app, &tx);
    assert!(!updates.has_changed().unwrap());

    app.transport = Transport::Paused;
    presence.sync(&app, &tx);
    let paused = updates.borrow_and_update().clone().unwrap();
    assert!(paused.get("timestamps").is_none());
    assert_eq!(paused["state"], shared["state"]);
    assert_eq!(paused["details"], shared["details"]);
    assert_eq!(paused["assets"]["small_text"], "Paused · 1:02 / 3:00");
    assert!(preview(&app, &settings).time.is_none());
    assert_eq!(paused["state"], preview(&app, &settings).content.state);
    lang::tests::only_here("it");
    presence.sync(&app, &tx);
    assert!(updates.has_changed().unwrap());
    let localized = updates.borrow_and_update().clone().unwrap();
    assert_eq!(localized["assets"]["small_text"], "In pausa · 1:02 / 3:00");
    assert_eq!(localized["buttons"][0]["label"], "Ascolta su Apple Music");
    lang::tests::only_here(lang::DEFAULT);
    settings.progress = false;
    services.config.lock().discord = settings.clone();
    presence.sync(&app, &tx);
    let private = updates.borrow_and_update().clone().unwrap();
    assert!(!private.to_string().contains("1:02"));
    assert_eq!(private["assets"]["small_text"], "Paused");
    app.transport = Transport::Playing;
    presence.sync(&app, &tx);
    let resumed = updates.borrow_and_update().clone().unwrap();
    assert_eq!(resumed["assets"]["small_text"], "Apple Music");
    assert_eq!(resumed["assets"]["large_text"], "An album");
    settings.excluded_artists = "someone".into();
    services.config.lock().discord = settings.clone();
    let hidden = preview(&app, &settings);
    assert!(hidden.sample && hidden.hidden);
    assert!(!hidden.content.state.contains("Someone"));
    presence.sync(&app, &tx);
    assert!(updates.borrow_and_update().is_none());
    app.transport = Transport::Playing;
    presence.sync(&app, &tx);
    assert!(!updates.has_changed().unwrap());
    services.config.lock().discord.excluded_artists.clear();
    presence.sync(&app, &tx);
    assert!(updates.borrow_and_update().is_some());
    for stopped in [Transport::Idle, Transport::Ended] {
        app.transport = stopped;
        presence.sync(&app, &tx);
        assert!(updates.borrow_and_update().is_none());
        // A stale paused cursor cannot restore a stopped activity.
        app.transport = Transport::Paused;
        presence.sync(&app, &tx);
        assert!(!updates.has_changed().unwrap());
        app.transport = Transport::Playing;
        presence.sync(&app, &tx);
        assert!(updates.borrow_and_update().is_some());
    }
    services.config.lock().discord.enabled = false;
    presence.sync(&app, &tx);
    assert!(presence.worker.is_none());
    services.engine.shutdown();
}

#[tokio::test]
async fn shared_pause_stops_presence_and_survives_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let mut services = crate::glass::preview_tests::services().await;
    let paths = &mut std::sync::Arc::get_mut(&mut services).unwrap().paths;
    paths.data_dir = folder.path().to_owned();
    paths.config_file = folder.path().join("config.toml");
    let settings = DiscordConfig {
        application_id: "123456789012345678".into(),
        enabled: true,
        quality: true,
        ..Default::default()
    };
    services.config.lock().discord = settings.clone();
    let (mut app, _) = App::new(services.clone());
    let (worker, updates) = ipc::Worker::simulated(&settings.application_id);
    let mut presence = Presence {
        worker: Some(worker),
        ..Default::default()
    };
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    drop(app.dispatch(Message::PauseSharing(true)));
    presence.sync(&app, &tx);
    assert!(updates.has_changed().is_err());
    assert!(presence.worker.is_none());
    assert!(app.lastfm.sharing_paused);
    drop(app.dispatch(Message::DiscordStatus(
        settings.application_id.clone(),
        Status::Sharing,
    )));
    assert_eq!(app.discord_status, Status::Waiting);
    app.save_config_if_changed();
    *services.config.lock() = am_config::Config::load_strict(&services.paths.config_file).unwrap();
    let (mut restored, _) = App::new(services.clone());
    assert!(restored.lastfm.sharing_paused);
    assert!(restored.config().paused_sharing);
    assert_eq!(restored.config().discord, settings);
    drop(restored.dispatch(Message::PauseSharing(false)));
    assert!(!restored.lastfm.sharing_paused);
    assert!(!restored.config().paused_sharing);
    assert_eq!(restored.config().discord, settings);
    services.engine.shutdown();
}

#[test]
fn the_words_take_the_place_of_the_album_and_two_buttons_show_at_most() {
    let mut song = track("123");
    song.album_id = Some(Id::new("456"));
    song.artist_id = Some(Id::new("789"));
    let mut settings = DiscordConfig::default();
    let sent = |song: &Track, settings: &DiscordConfig, words| {
        let progress = Progress::Playing(None);
        Content::song(song, settings, &source(), progress, words, &[]).activity("fr", progress)
    };
    let whole = sent(&song, &settings, None);
    assert_eq!(whole["assets"]["large_text"], "An album");
    assert_eq!(whole["assets"]["small_text"], "Apple Music");
    let words = sent(&song, &settings, Some("la la la"));
    assert_eq!(words["assets"]["large_text"], "la la la");
    // Discord refuses a text of one character.
    let short = sent(&song, &settings, Some("愛"));
    assert_eq!(short["assets"]["large_text"], "愛\u{200B}");

    let links = |value: &Value| -> Vec<String> {
        let buttons = value["buttons"].as_array().into_iter().flatten();
        buttons.map(|b| b["url"].as_str().unwrap().into()).collect()
    };
    let artist = "https://music.apple.com/fr/artist/789";
    assert!(!links(&whole).contains(&artist.to_owned()));
    settings.artist_link = true;
    assert_eq!(links(&sent(&song, &settings, None))[1], artist);
    settings.album_link = true;
    let two = links(&sent(&song, &settings, None));
    assert!(two.len() == 2 && !two.contains(&artist.to_owned()));

    // Without a cover, the words come with the icon.
    settings.artwork = false;
    assert!(sent(&song, &settings, None)["assets"].is_null());
    let words = sent(&song, &settings, Some("la la la"));
    assert_eq!(words["assets"]["large_text"], "la la la");
}

#[test]
fn a_composer_takes_the_place_of_the_artist_and_can_be_excluded() {
    let mut song = track("123");
    song.info.composer = Some("Clara Example".into());
    let mut settings = DiscordConfig::default();
    let artist = |settings: &DiscordConfig| {
        let sent = activity(&song, settings, "fr", false, None);
        sent["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(artist(&settings), "Clara Example");
    settings.excluded_artists = "clara".into();
    assert!(excluded(&song, &settings));
    settings.composer = false;
    assert_eq!(artist(&settings), "Someone");
    assert!(!excluded(&song, &settings));
}
