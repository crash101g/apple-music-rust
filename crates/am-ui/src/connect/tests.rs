use super::*;
use crate::glass::preview_tests::{services, track};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// An app with its event loop.
struct Side {
    app: App,
    tx: UnboundedSender<Message>,
    rx: UnboundedReceiver<Message>,
    /// Each device has its own key and its own saved queue.
    _dir: tempfile::TempDir,
}

impl Side {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut services = services().await;
        let paths = &mut Arc::get_mut(&mut services).unwrap().paths;
        paths.data_dir = dir.path().into();
        paths.config_file = dir.path().join("config.toml");
        let app = App::new(services).0;
        let (tx, rx) = unbounded_channel();
        Self {
            app,
            tx,
            rx,
            _dir: dir,
        }
    }

    fn act(&mut self, action: ConnectAction) {
        self.app.update_connect(action).spawn(self.tx.clone());
    }

    fn send(&mut self, message: Message) {
        self.app.update(message).spawn(self.tx.clone());
    }

    fn tick(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            // The rest would ask Apple.
            if let Message::Connect(action) = message {
                self.act(action);
            }
        }
        self.app.poll_connect().spawn(self.tx.clone());
    }

    fn id(&self) -> String {
        self.handle().device_id().into()
    }

    fn handle(&self) -> &ConnectHandle {
        self.app.connect.handle.as_ref().unwrap()
    }

    fn ids(&self) -> Vec<String> {
        self.app.queue.iter().map(|t| t.id.0.clone()).collect()
    }
}

#[track_caller]
fn until<'a, 'b, D: Fn(&[&mut Side]) -> bool>(
    sides: &'a mut [&'b mut Side],
    done: D,
) -> impl std::future::Future<Output = ()> + use<'a, 'b, D> {
    let caller = std::panic::Location::caller();
    async move {
        for _ in 0..500 {
            sides.iter_mut().for_each(|side| side.tick());
            if done(sides) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let shown: Vec<_> = sides.iter().map(|s| (s.ids(), s.app.shuffle)).collect();
        panic!("not in time, line {}: {shown:?}", caller.line());
    }
}

async fn started() -> Side {
    let mut side = Side::new().await;
    side.act(ConnectAction::SetEnabled(true));
    until(&mut [&mut side], |s| s[0].app.connect.handle.is_some()).await;
    side
}

fn plays(side: &mut Side, songs: std::ops::Range<usize>, index: usize) {
    side.app.queue = songs.map(track).collect();
    side.app.queue_index = index;
    side.app.now = Some(side.app.queue[index].clone());
    side.app.duration_ms = Some(200_000);
    side.app.transport = Transport::Playing;
}

/// Chooses `b` on `a`, and goes through the pairing.
async fn choose_and_pair(a: &mut Side, b: &mut Side) {
    let id = b.id();
    a.handle().found(&id, b.handle().port());
    until(&mut [a], |s| !s[0].app.connect.devices.is_empty()).await;
    b.act(ConnectAction::PairDevice);
    a.act(ConnectAction::Select(id));
    until(&mut [a, b], |s| {
        matches!(s[0].app.connect.pairing, Some(Pairing::Asks { .. }))
    })
    .await;
    let Some(Pairing::Code { pin, .. }) = b.app.connect.pairing.clone() else {
        panic!("no code");
    };
    a.act(ConnectAction::PinChanged(pin));
    a.act(ConnectAction::SubmitPin);
    until(&mut [a, b], |s| s[0].app.is_remote_controlling()).await;
    assert!(a.app.connect.pairing.is_none() && b.app.connect.pairing.is_none());
}

#[tokio::test]
async fn nothing_listens_until_it_is_switched_on_and_after_it_is_off() {
    let mut side = Side::new().await;
    side.tick();
    assert!(side.app.connect.handle.is_none() && !side.app.connect.starting);

    let mut side = started().await;
    let port = side.handle().port();
    let connect = || tokio::net::TcpStream::connect(("127.0.0.1", port));
    assert!(connect().await.is_ok());
    side.act(ConnectAction::SetEnabled(false));
    assert!(side.app.connect.handle.is_none());
    for _ in 0..100 {
        if connect().await.is_err() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the port is still open");
}

#[tokio::test]
async fn the_queue_here_comes_back_after_controlling_another_device() {
    let (mut a, mut b) = (started().await, started().await);
    plays(&mut a, 1..5, 1);
    // Leave a local removal available to undo before changing devices.
    assert!(a.app.remove_upcoming_at(3));
    let previous = a.app.queue_history.command(false).unwrap();
    let entries = a.app.queue_entries.clone();
    a.app.position_ms = 60_000;
    a.app.volume = 0.3;
    a.app.shuffle = true;
    let before = a.app.services.config.lock().audio.volume;
    plays(&mut b, 7..9, 0);
    b.app.position_ms = 5_000;
    b.app.volume = 0.8;

    choose_and_pair(&mut a, &mut b).await;
    until(&mut [&mut a, &mut b], |s| s[0].app.queue.len() == 2).await;
    assert_eq!(a.ids(), b.ids());
    assert_eq!(a.app.now.as_ref().unwrap().id, track(7).id);
    assert_eq!((a.app.volume, a.app.shuffle), (0.8, false));
    assert!(a.app.queue_history.is_empty());
    a.send(Message::QueueEdit(previous));
    assert_eq!(a.ids(), b.ids());
    // The remote window has neither the full queue nor its local owner.
    assert!(!a.app.saved_queues_available());
    let remote_queue = a.ids();
    a.app.add_saved_queue(vec![track(37)]);
    assert_eq!(a.ids(), remote_queue);
    let old_row = a.app.queue_row(1).unwrap();
    assert!(a.app.can_remove_queue_row(1));
    assert!((5_000..8_000).contains(&a.app.position_ms));

    // What is saved for the next start is what was here.
    let saved = a.app.session_state();
    assert_eq!(saved.queue.len(), 3);
    assert_eq!((saved.queue_index, saved.position_ms), (1, 60_000));
    assert_eq!(saved.queue_entries, entries);

    // The controls act there and not here.
    a.send(Message::SetVolume(0.5));
    a.send(Message::SetShuffle(true));
    a.send(Message::SetRepeat(Repeat::One));
    a.send(Message::QueueAdd(vec![track(20)]));
    a.send(Message::QueueAddFirst(track(21)));
    a.send(Message::Seek(90_000.0));
    until(&mut [&mut a, &mut b], |s| s[0].app.queue.len() == 4).await;
    until(&mut [&mut a, &mut b], |s| s[0].app.shuffle).await;
    assert!(old_row
        .resolve(&a.app.queue_entries, a.app.queue_index)
        .is_none());
    assert_eq!(a.ids(), b.ids());
    assert!(b.app.shuffle);
    assert_eq!((b.app.volume, b.app.position_ms), (0.5, 90_000));
    assert_eq!(a.app.services.config.lock().audio.volume, before);
    until(&mut [&mut a, &mut b], |s| s[0].app.repeat == Repeat::One).await;
    assert_eq!(b.app.repeat, Repeat::One);
    let first = a.app.upcoming()[0].id.0.clone();
    a.send(Message::QueueRemove(first));
    until(&mut [&mut a, &mut b], |s| s[0].app.queue.len() == 3).await;
    assert!(b.app.queue_history.is_empty());
    a.send(Message::QueueClear);
    until(&mut [&mut a, &mut b], |s| s[0].app.queue.len() == 1).await;
    a.send(Message::PlayTracks {
        tracks: (30..36).map(track).collect(),
        start: 2,
    });
    until(&mut [&mut a, &mut b], |s| s[0].app.queue.len() == 6).await;
    assert_eq!(a.ids(), b.ids());

    a.act(ConnectAction::StopControl);
    assert_eq!(a.app.queue.len(), 3);
    assert!(a.app.queue_history.is_empty());
    a.send(Message::QueueEdit(previous));
    assert_eq!(a.app.queue_entries, entries);
    assert_eq!((a.app.queue_index, a.app.position_ms), (1, 60_000));
    assert_eq!((a.app.volume, a.app.shuffle), (0.3, true));
    assert_eq!(a.app.now.as_ref(), a.app.queue.get(1));
    assert_eq!(a.app.transport, Transport::Paused);
    // Nobody follows the other device any more.
    until(&mut [&mut a, &mut b], |s| s[1].app.connect.told.is_none()).await;
}

#[tokio::test]
async fn the_playback_moves_to_another_device_and_back() {
    let (mut a, mut b) = (started().await, started().await);
    plays(&mut a, 1..5, 2);
    a.app.position_ms = 70_000;
    let sent = a.ids();
    choose_and_pair(&mut a, &mut b).await;
    assert_eq!(b.ids(), sent);
    assert_eq!((b.app.queue_index, b.app.position_ms), (2, 70_000));
    until(&mut [&mut a, &mut b], |s| s[0].app.queue.len() == 4).await;

    // It went on there; the music comes back from that point.
    b.app.queue_index = 3;
    b.app.now = Some(b.app.queue[3].clone());
    b.app.pending_restore = None;
    b.app.position_ms = 11_000;
    a.act(ConnectAction::PlayHere);
    until(&mut [&mut a, &mut b], |s| !s[0].app.is_remote_controlling()).await;
    assert_eq!((a.app.queue_index, a.app.position_ms), (3, 11_000));
    assert_eq!(a.ids(), sent);
}

#[tokio::test]
async fn a_device_that_disappears_gives_the_player_back() {
    let (mut a, mut b) = (started().await, started().await);
    plays(&mut a, 1..4, 0);
    plays(&mut b, 7..9, 0);
    choose_and_pair(&mut a, &mut b).await;
    b.act(ConnectAction::SetEnabled(false));
    until(&mut [&mut a], |s| !s[0].app.is_remote_controlling()).await;
    assert_eq!(a.app.queue.len(), 3);
    assert_eq!(a.app.transport, Transport::Paused);
}

#[tokio::test]
async fn files_of_another_device_are_found_here_or_left_out() {
    let mut side = Side::new().await;
    let mut here = track(1);
    here.id.0 = "local:9".into();
    side.app.library.local_tracks = vec![here.clone()];
    let mut same = here.clone();
    same.id.0 = "elsewhere:aaaa:local:2".into();
    let mut other = same.clone();
    other.title = "Not here".into();
    let mut songs = vec![same, other, track(3)];
    side.app.find_here(&mut songs);
    assert_eq!(songs[0].id, here.id);
    assert!(songs[1].info.unavailable);
    assert!(!songs[2].info.unavailable);
}

#[test]
fn only_real_changes_are_told() {
    let told = PlaybackProgress {
        transport: TransportState::Playing,
        queue_index: 0,
        position_ms: 10_000,
        speed: 1.0,
        volume: 0.5,
        shuffle: false,
        repeat: RepeatMode::Off,
        quality: None,
        bit_perfect: false,
        output: "Speakers".into(),
    };
    let after = |secs, position_ms, change: fn(&mut PlaybackProgress)| {
        let mut now = PlaybackProgress {
            position_ms,
            ..told.clone()
        };
        change(&mut now);
        is_news(&told, Duration::from_secs(secs), &now)
    };
    // It goes on as expected, jumps, changes, and is repeated now and then.
    assert!(!after(3, 13_100, |_| {}));
    assert!(after(3, 40_000, |_| {}));
    assert!(after(1, 11_000, |now| now.volume = 0.6));
    assert!(after(10, 20_000, |_| {}));
    // Paused, it says nothing more.
    let mut paused = told.clone();
    paused.transport = TransportState::Paused;
    assert!(!is_news(&paused, Duration::from_secs(60), &paused));
}
