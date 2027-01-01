use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use am_applemusic::{Session, SessionStore};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use super::test_server::{serve, Library, FOLDERS};
use super::*;
use crate::{Screen, Services};

const LIMIT: Duration = Duration::from_secs(20);

/// The app of `user` with its files in `dir`, and the messages of its tasks.
struct Launch {
    app: App,
    send: UnboundedSender<Message>,
    receive: UnboundedReceiver<Message>,
}

async fn services(dir: &Path, library: &Arc<Library>, user: &str) -> Arc<Services> {
    let mut services = crate::glass::preview_tests::services().await;
    let own = Arc::get_mut(&mut services).expect("one owner");
    own.paths.data_dir = dir.join("data");
    own.paths.cache_dir = dir.join("cache");
    // Apart from the data, so nothing looks for the cloud library with it.
    own.session = SessionStore::new(dir.join(user).join("session.json"));
    let session = Session::new(user, "developer");
    own.session.save(&session).expect("session");
    *own.apple.write() = Some(Arc::new(serve(library.clone(), user).await));
    services
}

impl Launch {
    async fn new(dir: &Path, library: &Arc<Library>, user: &str) -> Self {
        let app = App::new(services(dir, library, user).await).0;
        let (send, receive) = unbounded_channel();
        app.library_cache.restore().spawn(send.clone());
        Self { app, send, receive }
    }

    fn open(&mut self, screen: Screen) {
        self.app.screen = screen.clone();
        self.app.load_screen(&screen).spawn(self.send.clone());
    }

    /// The button of the account page.
    fn update_everything(&mut self) {
        self.app.screen = Screen::Account;
        let task = self.app.update(Message::SyncAccount);
        task.spawn(self.send.clone());
    }

    /// Runs the app until `done`. Gives how long it took and what arrived.
    async fn until(&mut self, done: impl Fn(&App) -> bool) -> (Duration, Vec<Message>) {
        let start = Instant::now();
        let mut messages = Vec::new();
        while !done(&self.app) {
            let left = LIMIT.saturating_sub(start.elapsed());
            let message = tokio::time::timeout(left, self.receive.recv());
            let message = message.await.expect("in time").expect("message");
            messages.push(message.clone());
            self.app.update(message).spawn(self.send.clone());
        }
        (start.elapsed(), messages)
    }

    async fn settle(&mut self) {
        self.until(|app| {
            let asked = app.library_lists.states.iter().any(|s| s.asked.is_some());
            asked && !app.account_sync_running && !app.library_lists.reading()
        })
        .await;
    }

    /// The timer of the app, until each list was read.
    async fn tick_until_synced(&mut self) {
        while !matches!(self.app.sync_status(), SyncStatus::Updated(_)) {
            self.app.read_changed_lists().spawn(self.send.clone());
            self.settle().await;
        }
    }

    /// Waits for the saved lists to be on the disk.
    async fn end(self) {
        self.app.library_cache.saved().await;
        self.app.services.engine.shutdown();
    }
}

fn quick() -> Arc<Library> {
    Arc::new(Library::new(Duration::from_millis(2)))
}

#[tokio::test]
async fn lists_come_without_waiting_for_pins_and_folders() {
    let dir = tempfile::tempdir().expect("folder");
    let mut library = Library::new(Duration::from_millis(2));
    library.slow = &["library/pins", "/children"];
    let library = Arc::new(library);
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.open(Screen::RecentlyAdded);
    let (_, messages) = run.until(|app| app.library.account_albums.is_some()).await;
    assert_eq!(run.app.library.recent_albums.len(), crate::RECENT_ALBUMS);
    assert_eq!(run.app.library.recent_albums[0].id.0, "l.399");
    assert!(
        run.app.account_sync_running,
        "pins and folders still to come"
    );
    assert!(!messages
        .iter()
        .any(|message| matches!(message, Message::AccountSyncLoaded { .. })));
    // So does the list of a page opened while they are being read.
    run.open(Screen::Favourites);
    run.until(|app| app.account_favourites.is_some()).await;
    assert!(run.app.account_sync_running);
    assert!(run.app.account_favourites_complete);
    let rows = run.app.account_favourites.as_deref().unwrap_or_default();
    let ids: Vec<_> = rows.iter().map(|track| track.id.0.clone()).collect();
    assert_eq!(ids, (0..800).map(|n| format!("i.{n}")).collect::<Vec<_>>());
    run.end().await;
}

#[tokio::test]
async fn the_lists_of_the_last_launch_are_shown_until_apple_answers() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.update_everything();
    run.settle().await;
    run.end().await;

    *library.songs.lock() = 2_990;
    library.requests.lock().clear();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    let (_, messages) = run
        .until(|app| app.account_songs_read && app.library.account_albums.is_some())
        .await;
    assert!(messages
        .iter()
        .all(|message| matches!(message, Message::LibraryCache(_))));
    assert!(library.requests.lock().is_empty());
    assert_eq!(run.app.library.account_tracks.len(), 3_000);
    // The favourites wait for a page that asks for them, see `restore_favourites`.
    assert!(run.app.account_favourites.is_none());
    run.open(Screen::Songs);
    assert!(run.app.library_wait(run.app.account_songs_read).is_none());
    run.until(|app| app.library_lists.songs_are_fresh()).await;
    assert_eq!(run.app.library.account_tracks.len(), 2_990);
    assert!(run.app.account_sync_changed);
    run.end().await;

    // Without a connection they stay.
    *library.refuse.lock() = vec!["/v1/"];
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.update_everything();
    run.until(|app| {
        app.library_lists
            .states
            .iter()
            .all(|s| s.retry_at.is_some())
    })
    .await;
    // Favourites restore independently and can finish before the songs.
    run.until(|app| app.account_songs_read && app.account_favourites.is_some())
        .await;
    assert_eq!(run.app.library.account_tracks.len(), 2_990);
    assert_eq!(run.app.account_favourites.as_ref().map(Vec::len), Some(800));
    // They may be out of date: nothing is concluded from what they lack.
    assert!(!run.app.account_favourites_complete);
    run.end().await;
}

#[tokio::test]
async fn another_account_never_sees_the_saved_lists() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.update_everything();
    run.settle().await;
    run.end().await;
    library.requests.lock().clear();
    let mut run = Launch::new(dir.path(), &library, "two").await;
    // Nothing is found, so no message comes.
    let task = Task::batch([
        run.app.library_cache.restore(),
        run.app.library_cache.restore_favourites(),
    ]);
    let (send, mut receive) = unbounded_channel();
    task.spawn(send);
    assert!(receive.recv().await.is_none());
    assert!(!run.app.account_songs_read && run.app.library.account_albums.is_none());
    // An answer asked for by the previous account is dropped.
    run.open(Screen::Songs);
    run.until(|app| app.library_lists.reading()).await;
    run.app.forget_account_library();
    let late = ListRead {
        account: run.app.library_lists.account - 1,
        list: List::Songs,
        result: Ok(Items::Songs(Vec::new())),
    };
    drop(run.app.library_list_read(late));
    assert!(!run.app.account_songs_read);
    run.end().await;
}

#[tokio::test]
async fn a_list_with_a_failed_page_leaves_the_old_one() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.open(Screen::Songs);
    run.settle().await;
    assert_eq!(run.app.library.tracks.len(), 3_000);
    run.tick_until_synced().await;
    *library.songs.lock() = 2_000;
    *library.refuse.lock() = vec!["songs?limit=100&offset=1500"];
    run.app.library_lists.library_changed();
    run.app.read_changed_lists().spawn(run.send.clone());
    run.until(|app| app.library_lists.failing(SyncScope::of(&Screen::Songs)))
        .await;
    assert_eq!(run.app.library.tracks.len(), 3_000);
    // Not before the pause is over, then until it comes.
    assert!(!run.app.library_lists.reading());
    drop(run.app.read_changed_lists());
    assert!(!run.app.library_lists.reading());
    library.refuse.lock().clear();
    run.app.library_lists.fail(List::Songs);
    run.app.read_changed_lists().spawn(run.send.clone());
    run.settle().await;
    assert_eq!(run.app.library.tracks.len(), 2_000);
    run.end().await;
}

#[tokio::test]
async fn a_page_reopened_at_once_is_read_again_only_after_a_change() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.open(Screen::Songs);
    run.settle().await;
    run.tick_until_synced().await;
    assert_eq!(library.asked("library/songs"), 30);
    assert_eq!(library.asked("/children"), FOLDERS + 1);
    library.requests.lock().clear();
    run.open(Screen::Songs);
    // `Artists` shows the same list.
    run.open(Screen::Artists);
    let opened = std::cell::Cell::new(0);
    run.until(|_| opened.replace(opened.get() + 1) == 4).await;
    assert!(library.requests.lock().is_empty());

    // Another device changed the library while a page without lists was open.
    run.app.screen = Screen::Settings;
    run.app.library_lists.library_changed();
    drop(run.app.read_changed_lists());
    assert!(!run.app.library_lists.reading());
    run.open(Screen::Songs);
    run.until(|app| app.library_lists.reading()).await;
    // Once more, for a change that comes while it is being read.
    run.app.library_lists.library_changed();
    drop(run.app.read_changed_lists());
    run.settle().await;
    run.app.read_changed_lists().spawn(run.send.clone());
    run.settle().await;
    assert_eq!(library.asked("library/songs"), 60);
    assert_eq!(library.asked("/children"), 0);
    run.end().await;
}

#[tokio::test]
async fn song_and_favourite_lists_leave_artwork_for_visible_rows() {
    let services = crate::glass::preview_tests::services().await;
    let (mut app, _) = App::new(services.clone());
    let mut song = crate::account_sync_tests::track("123", "Song", 120_000);
    song.artwork = Some(am_core::Artwork {
        url_template: "preview://song/{w}/{h}".into(),
        width: None,
        height: None,
    });
    app.receive(List::Songs, Ok(Items::Songs(vec![song.clone()])));
    assert!(app.account_sync_changed);
    assert!(app.artwork_pending.is_empty());
    assert_eq!(app.library.account_tracks[0].artwork, song.artwork);
    app.receive(List::Songs, Ok(Items::Songs(vec![song.clone()])));
    assert!(!app.account_sync_changed);

    app.receive(
        List::Favourites,
        Ok(Items::Favourites(AppleFavourites {
            tracks: vec![song],
            complete: true,
        })),
    );
    assert!(app.account_sync_changed);
    assert!(app.artwork_pending.is_empty());
    assert!(app.account_favourites.as_ref().unwrap()[0]
        .artwork
        .is_some());
    services.engine.shutdown();
}

#[tokio::test]
async fn a_list_that_did_not_come_says_so() {
    let services = crate::glass::preview_tests::services().await;
    let (mut app, _) = App::new(services.clone());
    app.screen = Screen::Songs;
    app.receive(List::Songs, Err("429".into()));
    assert!(app.library_lists.failing(SyncScope::of(&app.screen)) && app.account_sync_changed);
    assert!(!app.account_songs_read);
    app.receive(List::Songs, Ok(Items::Songs(Vec::new())));
    assert!(!app.library_lists.failing(SyncScope::of(&app.screen)) && app.account_songs_read);
    services.engine.shutdown();
}

#[tokio::test]
async fn hearts_are_known_on_every_page() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    // The page the app starts on does not list the favourites.
    run.app.screen = Screen::Home;
    run.app.poll_lists().spawn(run.send.clone());
    run.until(|app| app.account_favourites.is_some()).await;
    assert!(run.app.favourite_ids.contains("i.0"));
    run.settle().await;
    assert_eq!(library.asked("p.fav/tracks"), 7);
    // The albums, which this page does not show, come after the rest.
    assert_eq!(library.asked("library/albums"), 0);
    assert_eq!(run.app.sync_status(), SyncStatus::Updating);
    run.app.read_changed_lists().spawn(run.send.clone());
    run.settle().await;
    assert_eq!(library.asked("library/albums"), 4);
    assert!(matches!(run.app.sync_status(), SyncStatus::Updated(_)));

    // They are not read again without a change, nor at once after one.
    library.requests.lock().clear();
    let state = |run: &mut Launch| run.app.library_lists.state(List::Favourites).running;
    let long_ago = Instant::now().checked_sub(READ_INTERVAL);
    assert!(long_ago.is_some());
    run.app.screen = Screen::Settings;
    run.app.library_lists.state(List::Favourites).asked = long_ago;
    drop(run.app.poll_lists());
    assert!(!state(&mut run));
    run.app.library_lists.state(List::Favourites).asked = Some(Instant::now());
    run.app.library_lists.playlists_changed();
    drop(run.app.read_changed_lists());
    assert!(!state(&mut run));
    run.app.library_lists.state(List::Favourites).asked = long_ago;
    run.app.read_changed_lists().spawn(run.send.clone());
    assert!(state(&mut run));
    run.settle().await;
    run.end().await;
}

#[tokio::test]
async fn the_library_is_read_at_the_interval_and_on_request() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    run.app.screen = Screen::Settings;
    run.tick_until_synced().await;
    let minute = Duration::from_secs(60);
    let read = |age: Duration, minutes: u32| {
        let asked = Instant::now().checked_sub(age);
        let interval = (minutes > 0).then(|| minute * minutes);
        let state = State {
            asked: Some(asked.expect("time")),
            ..State::default()
        };
        state.wanted_behind(interval)
    };
    assert!(read(minute * 5, 5) && !read(minute * 4, 5) && !read(minute * 5, 0));

    // The button does not wait for any of that.
    library.requests.lock().clear();
    drop(run.app.update(Message::SetSyncMinutes(0)));
    run.app.update(Message::SyncNow).spawn(run.send.clone());
    assert_eq!(run.app.sync_status(), SyncStatus::Updating);
    run.settle().await;
    run.tick_until_synced().await;
    assert_eq!(library.asked("library/songs"), 30);
    assert_eq!(library.asked("library/albums"), 4);

    // A heart changed here is not read back at once, while Apple may still
    // answer with the one from before.
    run.app.library_lists.favourite_changed();
    drop(run.app.read_changed_lists());
    assert!(!run.app.library_lists.reading());
    let state = run.app.library_lists.state(List::Favourites);
    assert_eq!(state.due, Due::WhenOpened);

    // Another account starts from nothing.
    run.app.forget_account_library();
    assert_eq!(run.app.sync_status(), SyncStatus::Waiting);
    drop(run.app.read_changed_lists());
    assert!(run.app.library_lists.reading());
    run.end().await;
}

#[tokio::test]
async fn an_album_page_tells_what_another_device_added() {
    let dir = tempfile::tempdir().expect("folder");
    let library = quick();
    let mut run = Launch::new(dir.path(), &library, "one").await;
    assert!(!run.app.added_to_library("7"));
    run.app
        .update(Message::OpenAlbum("7".into()))
        .spawn(run.send.clone());
    run.until(|app| app.added_to_library("7")).await;
    assert_eq!(library.asked("albums/7?include=library"), 1);
    run.end().await;
}

/// Prints how long the pages wait, with answers that take 300 ms and pins that
/// take two seconds more: `cargo test -p am-ui --lib measure_the_pages -- --ignored
/// --nocapture`.
#[tokio::test]
#[ignore = "takes half a minute"]
async fn measure_the_pages() {
    for (name, screen) in [
        ("Recently Added", Screen::RecentlyAdded),
        ("Songs", Screen::Songs),
        ("Favourites", Screen::Favourites),
    ] {
        let dir = tempfile::tempdir().expect("folder");
        let mut library = Library::new(Duration::from_millis(300));
        library.slow = &["library/pins"];
        let library = Arc::new(library);
        for launch in ["first launch", "later launch"] {
            library.requests.lock().clear();
            library.peak.store(0, Ordering::SeqCst);
            let mut run = Launch::new(dir.path(), &library, "one").await;
            run.open(screen.clone());
            let wait = |app: &App| {
                app.library_wait(match screen {
                    Screen::RecentlyAdded => app.library.account_albums.is_some(),
                    Screen::Songs => app.account_songs_read,
                    _ => app.account_favourites.is_some(),
                })
            };
            let (shown, _) = run.until(|app| wait(app).is_none()).await;
            let start = Instant::now();
            run.until(|app| app.library_lists.asked_and_done()).await;
            let fresh = shown + start.elapsed();
            if launch == "first launch" {
                run.settle().await;
            }
            let requests = library.requests.lock().clone();
            let distinct: HashSet<_> = requests.iter().collect();
            println!(
                "{name}, {launch}: shown after {shown:.2?}, fresh after {fresh:.2?}; \
                 {} requests ({} distinct), at most {} at once",
                requests.len(),
                distinct.len(),
                library.peak.load(Ordering::SeqCst)
            );
            run.end().await;
        }
    }
}
