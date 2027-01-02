//! Vertical slice: a real file goes through scan -> database -> catalog -> engine.
//!
//! This is the local-library counterpart of the Apple path, and it exercises the same
//! engine contract the streaming path uses. If this breaks, playback breaks everywhere.

use std::time::Duration;

use am_audio::{Engine, EngineConfig, Event};
use am_catalog::Catalog;
use am_db::{CustomInfo, Db};
use am_local::ScanConfig;

fn write_wav(path: &std::path::Path, frames: u32) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 44_100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("wav");
    for i in 0..frames {
        let value = ((i as f32 * 0.01).sin() * 20_000.0) as i16;
        writer.write_sample(value).expect("left");
        writer.write_sample(-value).expect("right");
    }
    writer.finalize().expect("finalize");
}

#[tokio::test]
async fn import_search_and_play() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Integration Track.wav");
    write_wav(&file, 44_100);

    let db = Db::open_memory().await.expect("db");
    let report = am_local::scan_folder(&db, dir.path(), &ScanConfig::default())
        .await
        .expect("scan");
    assert_eq!(report.imported, 1, "the file should be imported");

    let rows = db.list_local_tracks().await.expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sample_rate, 44_100);
    assert_eq!(rows[0].channels, 2);

    let catalog = Catalog::new(db.clone(), None);
    let results = catalog.search("integration", 10).await.expect("search");
    assert_eq!(results.tracks.len(), 1);
    let track = results.tracks.first().expect("track clone").clone();
    assert!(track.qualities[0].is_lossless());

    let (engine, events) = Engine::spawn(EngineConfig::default()).expect("engine");
    engine.load_file(&file, true);

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut progressed = false;
    while std::time::Instant::now() < deadline {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(Event::Position { position_ms, .. }) if position_ms > 0 => {
                progressed = true;
                break;
            }
            Ok(Event::Error(_) | Event::TrackFailed(_) | Event::OutputFailed(_)) => break,
            _ => {}
        }
    }
    engine.shutdown();
    assert!(progressed, "playback did not advance");

    let played = db.recent_ids("local", 5).await.expect("history");
    assert!(
        played.is_empty(),
        "history is written by the UI layer, not the engine"
    );
}

#[tokio::test]
async fn a_new_scan_keeps_one_of_two_names_that_differ_by_capitals() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_wav(&dir.path().join("small.wav"), 4_410);
    // A file that can't be read keeps no other song from being forgotten.
    std::fs::write(dir.path().join("broken.wav"), b"not music").expect("write");

    let db = Db::open_memory().await.expect("db");
    let config = ScanConfig::default();
    am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    let before = db.local_track_count().await.expect("count");
    std::fs::rename(dir.path().join("small.wav"), dir.path().join("SMALL.wav")).expect("rename");
    let report = am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    assert_eq!(report.removed, 1);
    assert_eq!(db.local_track_count().await.expect("count"), before);
    let rows = db.list_local_tracks().await.expect("rows");
    assert!(rows.iter().any(|row| row.path.ends_with("SMALL.wav")));
}

#[tokio::test]
async fn a_new_scan_forgets_only_the_missing_songs_of_its_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let other = tempfile::tempdir().expect("tempdir");
    for name in ["keep.wav", "deleted.wav", "old name.wav"] {
        write_wav(&dir.path().join(name), 4_410);
    }
    write_wav(&other.path().join("elsewhere.wav"), 4_410);

    let db = Db::open_memory().await.expect("db");
    let config = ScanConfig::default();
    for folder in [dir.path(), other.path()] {
        am_local::scan_folder(&db, folder, &config)
            .await
            .expect("scan");
    }

    std::fs::remove_file(dir.path().join("deleted.wav")).expect("remove");
    std::fs::rename(
        dir.path().join("old name.wav"),
        dir.path().join("new name.wav"),
    )
    .expect("rename");
    std::fs::remove_file(other.path().join("elsewhere.wav")).expect("remove");
    let report = am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    assert_eq!(report.removed, 2);

    let mut names: Vec<_> = db
        .list_local_tracks()
        .await
        .expect("rows")
        .iter()
        .map(|row| {
            let name = std::path::Path::new(&row.path).file_name();
            name.expect("name").to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    assert_eq!(names, ["elsewhere.wav", "keep.wav", "new name.wav"]);
}

#[tokio::test]
async fn a_folder_without_music_keeps_its_songs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("on a drive.wav");
    write_wav(&file, 4_410);

    let db = Db::open_memory().await.expect("db");
    let config = ScanConfig::default();
    am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    std::fs::remove_file(&file).expect("remove");
    let report = am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    assert_eq!(report.removed, 0);
    assert_eq!(db.local_track_count().await.expect("count"), 1);
}

#[tokio::test]
async fn files_that_are_not_songs_do_not_start_the_cleanup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("on a drive.wav");
    write_wav(&file, 4_410);

    let db = Db::open_memory().await.expect("db");
    let config = ScanConfig::default();
    am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    std::fs::remove_file(&file).expect("remove");
    std::fs::write(dir.path().join("empty.mp3"), b"").expect("write");
    let report = am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    assert_eq!((report.visited, report.skipped), (1, 1));
    assert!(report.errors.is_empty());
    assert_eq!(report.removed, 0);
    assert_eq!(db.local_track_count().await.expect("count"), 1);
}

#[tokio::test]
async fn a_song_edited_by_hand_counts_as_found() {
    let dir = tempfile::tempdir().expect("tempdir");
    let edited = dir.path().join("edited.wav");
    let gone = dir.path().join("gone.wav");
    write_wav(&edited, 4_410);
    write_wav(&gone, 4_410);

    let db = Db::open_memory().await.expect("db");
    let config = ScanConfig::default();
    am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    db.set_custom_info(&edited.display().to_string(), &CustomInfo::default())
        .await
        .expect("custom tags");
    std::fs::remove_file(&gone).expect("remove");
    let report = am_local::scan_folder(&db, dir.path(), &config)
        .await
        .expect("scan");
    assert_eq!((report.imported, report.skipped), (0, 1));
    assert_eq!(report.removed, 1);
    let rows = db.list_local_tracks().await.expect("rows");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].path.ends_with("edited.wav"));
}

#[tokio::test]
async fn unsupported_files_are_skipped_not_fatal() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("notes.txt"), b"text").expect("write");
    std::fs::write(dir.path().join("broken.flac"), b"not really a flac").expect("write");

    let db = Db::open_memory().await.expect("db");
    let report = am_local::scan_folder(&db, dir.path(), &ScanConfig::default())
        .await
        .expect("scan");
    assert_eq!(report.imported, 0);
}
