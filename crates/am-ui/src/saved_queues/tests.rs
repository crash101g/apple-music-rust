//! No account, player, or real library needed.
use super::*;
use am_core::{Artwork, TrackInfo};

fn song(id: &str) -> Track {
    Track {
        id: Id::new(id),
        title: "This song".into(),
        artist: "Artist".into(),
        album: "Album".into(),
        album_id: None,
        artist_id: None,
        artwork: Some(Artwork {
            url_template: "https://example.invalid/private-artwork".into(),
            width: None,
            height: None,
        }),
        duration_ms: Some(123_000),
        disc_number: None,
        track_number: None,
        qualities: Vec::new(),
        has_lyrics: true,
        is_favourite: false,
        info: TrackInfo::default(),
    }
}

#[test]
fn only_known_identifiers_and_display_fields_travel() {
    let mut input = song("123");
    for id in [
        "",
        "ra.32",
        "file:/example",
        "https://example.invalid",
        "local:-1",
        "i.",
    ] {
        input.id = Id::new(id);
        assert!(matches!(
            Song::capture(&input, false),
            Err(Failure::Unsupported)
        ));
    }
    input.id = Id::new("i.Example");
    assert!(Song::capture(&input, true).is_err());
    let streaming = serde_json::to_string(&Song::capture(&input, false).unwrap()).unwrap();
    assert!(!streaming.contains("example.invalid"));
    input.id = Id::new("local:16");
    input.title = "example-folder/private-name".into();
    let local = serde_json::to_string(&Song::capture(&input, true).unwrap()).unwrap();
    assert!(!local.contains("private-name") && !local.contains("example.invalid"));
}

#[tokio::test]
async fn keep_order_and_duplicates_but_skip_unavailable_copies() {
    let db = am_db::Db::open_memory().await.unwrap();
    let mut unavailable = song("20");
    unavailable.info.unavailable = true;
    db.set_kv(
        &am_db::track_metadata_key("20"),
        &serde_json::to_string(&unavailable).unwrap(),
    )
    .await
    .unwrap();
    let list = Saved {
        name: "Morning".into(),
        songs: ["10", "20", "10", "25"]
            .map(|id| Song::capture(&song(id), false).unwrap())
            .into(),
    };
    let catalog = am_catalog::Catalog::new(db, None);
    let ready = list.resolve(&catalog).await.unwrap();
    assert_eq!(list.count(), 4);
    assert_eq!(
        ready.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["10", "10", "25"]
    );
    assert!(ready.iter().all(|song| song.artwork.is_none()));
}

#[tokio::test]
async fn opening_an_empty_shelf_does_not_create_files() {
    let root = tempfile::tempdir().unwrap();
    assert!(Store::for_login(root.path(), true, None).is_none());
    let only_here = Store::for_login(root.path(), false, None).unwrap();
    let empty = only_here.open(None).await.unwrap();
    assert!(empty.lists.is_empty());
    assert!(empty.can_name("Weekend"));
    assert!(!empty.can_name("  "));
    assert!(!empty.can_name(&"a".repeat(65)));
    assert!(!root.path().join("saved-queues").exists());
}

#[cfg(windows)]
#[tokio::test]
async fn an_older_window_cannot_overwrite_a_newer_save() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::for_login(root.path(), false, None).unwrap();
    let list = || Saved {
        name: "Morning".into(),
        songs: vec![Song::capture(&song("local:1"), true).unwrap()],
    };
    let first = store
        .clone()
        .open(Some((None, WriteBook::Save(list()))))
        .await
        .unwrap();
    assert!(!first.can_name(" morning "));
    assert!(matches!(
        store
            .clone()
            .open(Some((None, WriteBook::Save(list()))))
            .await,
        Err(Failure::Changed)
    ));
    assert_eq!(
        store.clone().open(None).await.unwrap().lists[0].name,
        "Morning"
    );
    let removed = store
        .clone()
        .open(Some((first.stamp, WriteBook::Delete(0))))
        .await
        .unwrap();
    assert!(removed.lists.is_empty());
    assert!(!store.current(first.stamp).await);
}

#[tokio::test]
async fn loading_a_queue_does_not_start_or_replace_the_current_song() {
    let (mut app, _) = App::new(crate::glass::preview_tests::services().await);
    app.shuffle = true;
    let rows = [song("10"), song("20"), song("10")];
    app.add_saved_queue(rows.to_vec());
    assert_eq!(app.queue, rows);
    assert_eq!(app.unshuffled.as_deref(), Some(rows.as_slice()));
    assert_eq!(app.transport, am_audio::Transport::Idle);
    assert_eq!(app.now.as_ref(), Some(&rows[0]));
    assert_eq!(app.position_ms, 0);
    assert_ne!(app.queue_key(0), app.queue_key(2));
    app.transport = am_audio::Transport::Paused;
    app.position_ms = 12_000;
    app.append_tracks(vec![song("40")], true);
    // Without the preference, a saved queue goes at the end of the chosen songs.
    app.set_queue_first(false);
    let before = Before::capture(&app);
    app.add_saved_queue(vec![song("30")]);
    assert!(!before.matches(&app));
    assert_eq!(app.transport, am_audio::Transport::Paused);
    assert_eq!(app.position_ms, 12_000);
    assert_eq!(app.now.as_ref(), Some(&rows[0]));
    assert_eq!(
        app.upcoming(),
        &[song("20"), song("10"), song("30"), song("40")]
    );
    // With it, it is a request like any other added song.
    app.set_queue_first(true);
    app.add_saved_queue(vec![song("50")]);
    assert_eq!(app.upcoming()[0], song("50"));
    app.services.engine.shutdown();
}
