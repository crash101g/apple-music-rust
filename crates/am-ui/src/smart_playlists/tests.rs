use super::*;
use crate::glass::preview_tests::services;

fn song(index: usize) -> Track {
    Track {
        id: am_core::Id::new(format!("local:{index}")),
        title: format!("Track {index:04}"),
        artist: "Café Nord".into(),
        album: "Echo".into(),
        album_id: None,
        artist_id: None,
        artwork: None,
        duration_ms: Some(100_000 + index as u64 * 1000),
        disc_number: None,
        track_number: None,
        qualities: Vec::new(),
        has_lyrics: false,
        is_favourite: false,
        info: am_core::TrackInfo {
            genre: Some("Electronic".into()),
            ..Default::default()
        },
    }
}

fn playlist(name: &str) -> Playlist {
    Playlist {
        name: name.into(),
        ..Default::default()
    }
}

#[test]
fn all_any_exact_and_negative_rules_use_the_library_metadata() {
    let mut songs = [song(0), song(1), song(2)];
    songs[1].title = "Echoes".into();
    songs[1].album = "Split".into();
    songs[2].info.genre = None;
    let mut rules = Rules {
        rows: vec![
            Rule::Text(Tag::Artist, Comparison::Contains, " CAFE ".into()),
            Rule::Text(Tag::Genre, Comparison::Equals, "electronic".into()),
            Rule::Text(Tag::Title, Comparison::Excludes, "echo".into()),
            Rule::Text(Tag::Album, Comparison::Differs, "Split".into()),
        ],
        ..Default::default()
    };
    let select = |r: &Rules| r.select(&songs, &HashSet::new(), &HashSet::new());
    assert_eq!(select(&rules), [0]);
    rules.any = true;
    assert_eq!(select(&rules), [0, 1, 2]);
    rules
        .rows
        .push(Rule::Text(Tag::Genre, Comparison::Contains, "   ".into()));
    assert!(!rules.valid());
    assert!(select(&rules).is_empty());
}

#[test]
fn duration_is_strict_and_limits_are_applied_after_ordering() {
    let mut songs = [song(0), song(1), song(2), song(3)];
    songs[3].duration_ms = None;
    let select = |r: &Rules| r.select(&songs, &HashSet::new(), &HashSet::new());
    let mut rules = Rules {
        rows: vec![Rule::Duration {
            longer: true,
            seconds: 101,
        }],
        ..Default::default()
    };
    assert_eq!(select(&rules), [2]);
    rules.rows = vec![Rule::Duration {
        longer: false,
        seconds: 101,
    }];
    assert_eq!(select(&rules), [0]);
    rules.rows = vec![Rule::Favourite(false)];
    rules.order = Order::Longest;
    assert_eq!(select(&rules), [2, 1, 0, 3]);
    rules.limit = Some(2);
    assert_eq!(select(&rules), [2, 1]);
    rules.order = Order::Shortest;
    assert_eq!(select(&rules), [0, 1]);
    let mut partial = songs.clone();
    partial[0].info.unavailable = true;
    assert_eq!(
        rules.select(&partial, &HashSet::new(), &HashSet::new()),
        [1, 2]
    );
    rules.limit = Some(0);
    assert!(!rules.valid());
}

#[test]
fn groups_combine_terms_before_sorting_and_limiting() {
    let mut songs = [song(0), song(1), song(2), song(3), song(4)];
    songs[1].info.genre = Some("Soul".into());
    songs[2].info.genre = Some("Jazz".into());
    songs[3].info.genre = Some("Jazz".into());
    songs[4].info.genre = Some("Jazz".into());
    songs[4].info.unavailable = true;
    let likes = HashSet::from([0, 1, 2, 4].map(|i| songs[i].id.0.clone()));
    let shared = HashSet::new();
    let genre = |name: &str| Rule::Text(Tag::Genre, Comparison::Equals, name.into());
    let mut rules = Rules {
        rows: vec![
            Rule::Favourite(true),
            Rule::Group {
                any: true,
                rows: vec![genre(" jazz "), genre("SOUL")],
            },
        ],
        order: Order::Longest,
        ..Default::default()
    };
    assert_eq!(rules.select(&songs, &likes, &shared), [2, 1]);
    rules.limit = Some(1);
    assert_eq!(rules.select(&songs, &likes, &shared), [2]);
    rules.limit = None;
    rules.any = true;
    rules.rows[0] = Rule::Group {
        any: false,
        rows: vec![Rule::Favourite(true), genre("Electronic")],
    };
    assert!(rules.rows[0].needs_favourites());
    assert!(!rules.rows[1].needs_favourites());
    assert_eq!(rules.select(&songs, &likes, &shared), [3, 2, 1, 0]);
}

#[test]
fn unfinished_groups_never_match_or_bypass_the_nesting_limit() {
    let wrap = |rule| Rule::Group {
        any: true,
        rows: vec![rule],
    };
    let mut rule = Rule::Favourite(true);
    for _ in 0..GROUP_DEPTH {
        rule = wrap(rule);
    }
    assert!(rule.valid(0));
    assert!(!wrap(rule).valid(0));
    for bad in [
        Rule::Group {
            any: false,
            rows: Vec::new(),
        },
        wrap(Rule::Text(Tag::Artist, Comparison::Contains, " ".into())),
        wrap(Rule::Duration {
            longer: false,
            seconds: 0,
        }),
    ] {
        let rules = Rules {
            any: true,
            rows: vec![Rule::Shared(false), bad],
            ..Default::default()
        };
        assert!(!rules.valid());
        assert!(rules
            .select(&[song(0)], &HashSet::new(), &HashSet::new())
            .is_empty());
    }
}

#[test]
fn saving_a_group_preserves_the_older_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mix.json");
    let open = || Playlists::open(Some(path.clone()));
    let mut lists = open();
    lists.apply(None, Some(playlist("Flat"))).unwrap();
    let before = fs::read(&path).unwrap();
    let mut stale = open();
    let mut draft = playlist("Grouped");
    draft.rules.rows.push(Rule::Group {
        any: true,
        rows: vec![Rule::Shared(false)],
    });
    lists.apply(None, Some(draft)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(open().lists, lists.lists);
    assert!(stale.apply(None, Some(playlist("Stale"))).is_err());
    lists.apply(Some(lists.lists[1].id), None).unwrap();
    lists.apply(None, Some(playlist("Later"))).unwrap();
    assert_eq!(open().lists, lists.lists);
    assert_eq!(fs::read(&path).unwrap(), before);
    fs::write(path.with_extension("groups.json"), b"[").unwrap();
    assert!(!open().available());
    assert!(lists.apply(None, Some(playlist("Incomplete"))).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn a_large_view_follows_the_library_not_the_queue() {
    let services = services().await;
    let (mut app, _) = App::new(services.clone());
    app.library.local_tracks = (0..1852).rev().map(song).collect();
    app.rebuild_library_tracks();
    app.now = Some(song(1613));
    let mut view = Matches::default();
    let mut rules = Rules {
        rows: vec![Rule::Shared(false)],
        order: Order::Title,
        ..Default::default()
    };
    let cold = std::time::Instant::now();
    let (rows, current) = view.rows(&app, &rules);
    let elapsed = cold.elapsed();
    assert_eq!(rows.len(), 1852);
    assert_eq!(current, Some(1613));
    let address = rows.as_ptr();
    let playing = queue(&app, rows);
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        assert_eq!(view.rows(&app, &rules).0.as_ptr(), address);
    }
    eprintln!(
        "1852 songs, first match and sort: {elapsed:?}, 1000 cached lookups: {:?}",
        start.elapsed()
    );
    // Same length, changed metadata. Equal titles keep source order and IDs.
    app.library.local_tracks[0].title = song(0).title;
    app.rebuild_library_tracks();
    let (rows, _) = view.rows(&app, &rules);
    assert_eq!(rows[..2], [0, 1851]);
    assert_eq!(playing[0].id, song(0).id);
    assert_eq!(playing.last().unwrap().title, song(1851).title);
    // A cloud twin stays one song and moves to All Devices.
    let mut twin = song(1000);
    twin.id = am_core::Id::new("cloud-twin");
    app.library.account_tracks = vec![twin.clone()];
    app.rebuild_library_tracks();
    assert_eq!(view.rows(&app, &rules).0.len(), 1851);
    rules.rows = vec![Rule::Shared(true)];
    assert_eq!(view.rows(&app, &rules).0, &[851]);
    app.account_favourites = Some(vec![twin]);
    app.rebuild_favourites();
    rules.rows = vec![Rule::Favourite(true)];
    assert_eq!(view.rows(&app, &rules).0, &[851]);
    app.account_favourites = Some(vec![]);
    app.rebuild_favourites();
    assert_eq!(view.rows(&app, &rules), (&[][..], None));
    app.local_favourites.push(song(1));
    app.rebuild_favourites();
    assert_eq!(view.rows(&app, &rules).0, &[1850]);
    app.library.local_tracks.clear();
    app.library.account_tracks.clear();
    app.rebuild_library_tracks();
    assert!(view.rows(&app, &rules).0.is_empty());
    services.engine.shutdown();
}

#[test]
fn rules_round_trip_and_stay_with_one_login() {
    let root = tempfile::tempdir().unwrap();
    let first = sign_in("listener-a", "111");
    let second = sign_in("listener-b", "222");
    let open = || Playlists::for_login(root.path(), true, Some(&first));
    let mut lists = open();
    let mut stale = open();
    let mut draft = playlist(" Morning ");
    draft.rules.rows = vec![Rule::Text(Tag::Genre, Comparison::Contains, "Pop".into())];
    let page = lists.apply(None, Some(draft)).unwrap();
    let mut restored = open();
    let id = restored.lists[0].id;
    assert_eq!(page, Screen::SmartPlaylist(Some(id)));
    assert_eq!(restored.lists[0].name, "Morning");
    assert_eq!(restored.lists, lists.lists);
    let path = restored.path.as_ref().unwrap();
    assert!(!path.to_string_lossy().contains("listener-a"));
    let text = fs::read_to_string(path).unwrap();
    assert!(!text.contains("listener-a") && !text.contains("tracks"));
    assert!(Playlists::for_login(root.path(), false, None)
        .lists
        .is_empty());
    assert!(Playlists::for_login(root.path(), true, Some(&second))
        .lists
        .is_empty());
    assert!(!Playlists::for_login(root.path(), true, None).available());
    assert!(stale.apply(None, Some(playlist("old"))).is_err());
    restored.apply(Some(id), Some(playlist("Evening"))).unwrap();
    assert_eq!(open().lists[0].name, "Evening");
    assert_eq!(open().lists[0].id, id);
    restored.apply(Some(id), None).unwrap();
    assert!(open().lists.is_empty());
}

/// A sign-in of the account `dsid`, which gives a new `token` every time.
fn sign_in(token: &str, dsid: &str) -> am_applemusic::Session {
    let mut session = am_applemusic::Session::new(token, "example");
    session.store = Some(am_auth::store::StoreSession::new("g", dsid, "t", "s"));
    session
}

#[test]
fn signing_in_again_keeps_the_lists_of_the_account() {
    let root = tempfile::tempdir().unwrap();
    let open = |session| Playlists::for_login(root.path(), true, Some(&session));
    let mut lists = open(sign_in("token-1", "111"));
    lists.apply(None, Some(playlist("Morning"))).unwrap();
    assert_eq!(open(sign_in("token-2", "111")).lists, lists.lists);
    assert!(open(sign_in("token-3", "222")).lists.is_empty());
}

#[test]
fn web_access_keeps_its_lists_and_hands_them_to_the_full_sign_in() {
    let root = tempfile::tempdir().unwrap();
    let web = |token| {
        let session = am_applemusic::Session::new(token, "example");
        Playlists::for_login(root.path(), true, Some(&session))
    };
    let full = |dsid| Playlists::for_login(root.path(), true, Some(&sign_in("full", dsid)));
    let mut lists = web("token-1");
    lists.apply(None, Some(playlist("Morning"))).unwrap();
    assert_eq!(web("token-2").lists, lists.lists);
    assert_eq!(full("111").lists, lists.lists);
    // They are of that account from now on, and nothing replaces its lists.
    assert!(full("222").lists.is_empty());
    assert!(web("token-3").lists.is_empty());
    let mut later = web("token-3");
    later.apply(None, Some(playlist("Evening"))).unwrap();
    assert_eq!(full("111").lists, lists.lists);
    assert_eq!(web("token-4").lists, later.lists);
}

#[test]
fn lists_saved_under_a_token_are_kept() {
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("smart-playlists").join(format!(
        "{:x}.json",
        Sha256::digest(b"am-smart-playlists-v1\0token-1")
    ));
    let mut lists = Playlists::open(Some(old));
    lists.apply(None, Some(playlist("Morning"))).unwrap();
    let session = sign_in("token-1", "111");
    let kept = Playlists::for_login(root.path(), true, Some(&session));
    assert_eq!(kept.lists, lists.lists);
}

#[test]
fn invalid_rules_and_unreadable_files_are_never_overwritten() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("lists.json");
    let open = || Playlists::open(Some(path.clone()));
    let mut clean = open();
    assert!(clean.apply(None, Some(playlist("  "))).is_err());
    assert!(!path.exists());
    for invalid in ["[", r#"[{"future":"format"}]"#] {
        fs::write(&path, invalid).unwrap();
        let mut lists = open();
        assert!(!lists.available());
        assert!(lists.apply(None, Some(playlist("New"))).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
    }
}

#[tokio::test]
async fn changing_logins_closes_the_editor_and_rejects_stale_saves() {
    let root = tempfile::tempdir().unwrap();
    let mut svc = services().await;
    let fixture = std::sync::Arc::get_mut(&mut svc).unwrap();
    fixture.paths.data_dir = root.path().to_path_buf();
    fixture.session = am_applemusic::SessionStore::new(root.path().join("session.json"));
    let (mut app, _) = App::new(svc.clone());
    let account = am_applemusic::Session::new("first-listener", "example");
    app.smart = Playlists::for_login(root.path(), true, Some(&account));
    app.screen = Screen::SmartPlaylist(None);
    let change = Change {
        login: app.library_cache.login,
        revision: app.smart.revision,
        id: None,
        edit: Some(playlist("Evenings")),
    };
    drop(app.dispatch(Message::SmartPlaylist(change.clone())));
    let id = app.smart.lists[0].id;
    assert_eq!(app.screen, Screen::SmartPlaylist(Some(id)));
    assert_eq!(app.page_title().as_deref(), Some("Evenings"));
    let state = app.session_state();
    let bytes = serde_json::to_vec(&state).unwrap();
    let restored: crate::session::SessionState = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(restored.screen, Screen::Playlists);
    assert_eq!(state.screen, app.screen);
    app.history.push(app.screen.clone());
    drop(app.dispatch(Message::DisconnectAccount));
    assert_eq!(app.screen, Screen::Playlists);
    assert!(!app.history.contains(&Screen::SmartPlaylist(Some(id))));
    assert!(app.smart.lists.is_empty());
    app.screen = Screen::SmartPlaylist(None);
    drop(app.dispatch(Message::SmartPlaylist(change)));
    assert!(app.smart.lists.is_empty());
    assert_eq!(
        Playlists::for_login(root.path(), true, Some(&account)).lists[0].id,
        id
    );
    svc.engine.shutdown();
}
