//! Keeps the connections with the other devices and decides whom to trust.

use std::collections::{HashMap, HashSet};
use std::future::pending;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::crypto::{new_pin, show_pin, type_pin, Binding, PinShown, PinTyped};
use crate::error::Result;
use crate::identity::{clean_name, now_unix_ms, DeviceIdentity, TrustedPeer, TrustedStore};
use crate::lan::{is_nearby, Discovery, Found, LanEvent};
use crate::link::{Link, LinkEvent, Opened, HELLO_TIME};
use crate::protocol::{
    Cleaner, DevicePlatform, DeviceStatus, DeviceSummary, PlaybackProgress, PlaybackSnapshot,
    Refusal, RemoteCommand, Wire,
};

const KEY_FILE: &str = "connect-key.dat";
const PEERS_FILE: &str = "connect-peers.dat";

/// How long the pairing stays open while nobody asks.
const PAIRING_TIME: Duration = Duration::from_secs(120);
/// How long a code can be typed.
const CODE_TIME: Duration = Duration::from_secs(120);
/// Wrong codes before the pairing closes by itself.
const MOST_WRONG_CODES: u32 = 5;
const MOST_INBOUND: usize = 16;
const MOST_FOUND: usize = 64;
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LAST_RETRY: Duration = Duration::from_secs(60);

pub struct ConnectConfig {
    pub data_dir: PathBuf,
    pub device_name: String,
    /// 0 for any free one.
    pub port: u16,
    /// Look for the other devices of the network, and be found.
    pub discovery: bool,
}

/// Why a device could not be reached or paired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Unreachable,
    /// The pairing is not open on the other device.
    Closed,
    Busy,
    /// Another code is about to be shown.
    WrongCode,
    Cancelled,
    /// The other device could not prove that it showed the code.
    NotGenuine,
}

#[derive(Debug, Clone)]
pub enum ConnectEvent {
    Devices(Vec<DeviceSummary>),
    Trusted(Vec<TrustedPeer>),
    /// The list of trusted devices could not be saved.
    NotSaved(String),

    /// This device accepts another one, that has not asked yet.
    PairingOpen,
    /// The code to type on the other device.
    PairingCode {
        name: String,
        pin: String,
    },
    PairingClosed,
    /// The other device shows a code to type here.
    PairingAsks {
        device_id: String,
        name: String,
    },
    Paired {
        device_id: String,
        name: String,
    },
    Failed {
        device_id: String,
        name: String,
        failure: Failure,
    },

    /// A device joined, or started to follow this one: send it the state again.
    StateWanted,
    State {
        from: String,
        snapshot: Box<PlaybackSnapshot>,
    },
    Progress {
        from: String,
        progress: PlaybackProgress,
    },
    Command(RemoteCommand),
    /// Another device hands its playback to this one.
    Transfer {
        from: String,
        snapshot: Box<PlaybackSnapshot>,
    },
    TransferAnswer {
        from: String,
        ok: bool,
    },
    /// Another device wants the playback of this one.
    TakeRequest {
        from: String,
    },
    Handoff {
        from: String,
        snapshot: Box<PlaybackSnapshot>,
    },
    /// The other device plays now.
    HandoffDone,
}

enum Order {
    Rename(String),
    Reach(String),
    TypePin(String),
    StopAsking,
    OpenPairing,
    ClosePairing,
    Unpair(String),
    Send(String, Wire),
    Status(DeviceStatus),
    State(PlaybackSnapshot),
    Progress(PlaybackProgress),
    Found(Found),
    Shutdown,
}

#[derive(Default)]
struct Counts {
    peers: AtomicUsize,
    watchers: AtomicUsize,
}

/// What the app holds. When the last one goes, everything closes.
#[derive(Clone)]
pub struct ConnectHandle {
    device_id: Arc<str>,
    port: u16,
    orders: mpsc::UnboundedSender<Order>,
    counts: Arc<Counts>,
}

impl std::fmt::Debug for ConnectHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectHandle").finish_non_exhaustive()
    }
}

impl ConnectHandle {
    fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Paired devices connected now.
    pub fn peers(&self) -> usize {
        self.counts.peers.load(Ordering::Relaxed)
    }

    /// Devices that follow the playback of this one.
    pub fn watchers(&self) -> usize {
        self.counts.watchers.load(Ordering::Relaxed)
    }

    pub fn rename(&self, name: &str) {
        self.order(Order::Rename(name.into()));
    }

    /// Connects to a device, pairing with it first if needed.
    pub fn reach(&self, device_id: &str) {
        self.order(Order::Reach(device_id.into()));
    }

    /// Answers `PairingAsks`.
    pub fn type_pin(&self, pin: &str) {
        self.order(Order::TypePin(pin.into()));
    }

    /// Gives up on the device being reached or paired from here.
    pub fn stop_asking(&self) {
        self.order(Order::StopAsking);
    }

    /// Lets another device pair with this one, for a short time.
    pub fn open_pairing(&self) {
        self.order(Order::OpenPairing);
    }

    pub fn close_pairing(&self) {
        self.order(Order::ClosePairing);
    }

    pub fn unpair(&self, device_id: &str) {
        self.order(Order::Unpair(device_id.into()));
    }

    /// Starts or stops following the playback of a device.
    pub fn watch(&self, device_id: &str, on: bool) {
        self.order(Order::Send(device_id.into(), Wire::Watch { on }));
    }

    pub fn command(&self, device_id: &str, command: RemoteCommand) {
        self.order(Order::Send(device_id.into(), Wire::Command(command)));
    }

    pub fn transfer(&self, device_id: &str, snapshot: PlaybackSnapshot) {
        let message = Wire::Transfer(Box::new(snapshot));
        self.order(Order::Send(device_id.into(), message));
    }

    pub fn answer_transfer(&self, device_id: &str, ok: bool) {
        self.order(Order::Send(device_id.into(), Wire::TransferAnswer { ok }));
    }

    pub fn take(&self, device_id: &str) {
        self.order(Order::Send(device_id.into(), Wire::Take));
    }

    pub fn hand_over(&self, device_id: &str, snapshot: PlaybackSnapshot) {
        let message = Wire::Handoff(Box::new(snapshot));
        self.order(Order::Send(device_id.into(), message));
    }

    pub fn handoff_done(&self, device_id: &str) {
        self.order(Order::Send(device_id.into(), Wire::HandoffDone));
    }

    pub fn publish_status(&self, status: DeviceStatus) {
        self.order(Order::Status(status));
    }

    pub fn publish_state(&self, snapshot: PlaybackSnapshot) {
        self.order(Order::State(snapshot));
    }

    pub fn publish_progress(&self, progress: PlaybackProgress) {
        self.order(Order::Progress(progress));
    }

    /// For the tests, that don't look for devices on the network: there is one at
    /// `port` of this computer.
    #[doc(hidden)]
    pub fn found(&self, device_id: &str, port: u16) {
        self.order(Order::Found(Found {
            device_id: device_id.into(),
            name: "Found".into(),
            platform: DevicePlatform::Linux,
            addrs: vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port))],
        }));
    }

    pub fn shutdown(&self) {
        self.order(Order::Shutdown);
    }
}

type Waker = Arc<dyn Fn() + Send + Sync>;

pub struct ConnectManager;

impl ConnectManager {
    /// Opens the port and starts looking for the other devices. `waker` is called
    /// after each event.
    pub async fn spawn(
        config: ConnectConfig,
        waker: Option<Waker>,
    ) -> Result<(ConnectHandle, mpsc::Receiver<ConnectEvent>)> {
        let dir = config.data_dir;
        let (identity, trusted) = tokio::task::spawn_blocking(move || {
            let identity = DeviceIdentity::load_or_create(&dir.join(KEY_FILE))?;
            let trusted = TrustedStore::load(dir.join(PEERS_FILE))?;
            Result::Ok((identity, trusted))
        })
        .await
        .map_err(std::io::Error::other)??;
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.port)).await?;
        let port = listener.local_addr()?.port();
        let name = clean_name(&config.device_name);
        let device_id = identity.device_id();

        let (orders, orders_rx) = mpsc::unbounded_channel();
        let (events, events_rx) = mpsc::channel(256);
        let (link_tx, link_rx) = mpsc::channel(64);
        let (lan_tx, lan_rx) = mpsc::channel(64);
        let discovery = config
            .discovery
            .then(|| Discovery::start(&device_id, &name, port, lan_tx.clone()))
            .and_then(|started| {
                started
                    .inspect_err(|error| tracing::warn!(%error, "mDNS is not available"))
                    .ok()
            });
        let counts = Arc::new(Counts::default());
        let handle = ConnectHandle {
            device_id: device_id.as_str().into(),
            port,
            orders,
            counts: counts.clone(),
        };
        let actor = Actor {
            identity: Arc::new(identity),
            device_id,
            name,
            trusted,
            discovery,
            events,
            waker,
            counts,
            link_tx,
            tasks: JoinSet::new(),
            links: HashMap::new(),
            next_link: 0,
            found: HashMap::new(),
            retries: HashMap::new(),
            forgotten: HashSet::new(),
            statuses: HashMap::new(),
            watchers: HashSet::new(),
            asking: None,
            open: None,
            shown: Vec::new(),
        };
        // `lan_tx` stays alive with the loop, also when there is no discovery.
        tokio::spawn(actor.run(listener, orders_rx, link_rx, (lan_tx, lan_rx)));
        Ok((handle, events_rx))
    }
}

/// A connection, from when it starts.
struct Peer {
    out: mpsc::Sender<Wire>,
    called: Option<String>,
    paired: Arc<AtomicBool>,
    /// After the hello.
    known: Option<Known>,
    /// Whether the other device trusts this one, once it said so. It could only
    /// say it with the key of its hello.
    trusts_us: Option<bool>,
    /// When to give up on a device that is not paired.
    deadline: Option<Instant>,
    /// Closing: nothing it says counts any more.
    dropped: bool,
}

struct Known {
    device_id: String,
    name: String,
    platform: DevicePlatform,
    public_key: [u8; 32],
    binding: Binding,
}

impl Peer {
    fn device(&self) -> Option<&str> {
        self.known.as_ref().map(|known| known.device_id.as_str())
    }
}

/// The device this one wants to reach.
struct Asking {
    device_id: String,
    stage: Stage,
}

enum Stage {
    Reaching,
    Requested,
    /// The other device shows a code: its message, until the code is typed.
    Typing(Vec<u8>),
    Proved(PinTyped),
}

/// The pairing is open on this device.
struct Open {
    until: Instant,
    wrong: u32,
    /// The connection the code on the screen is for. A code is used once.
    showing: Option<(u64, PinShown)>,
}

struct Actor {
    identity: Arc<DeviceIdentity>,
    device_id: String,
    name: String,
    trusted: TrustedStore,
    discovery: Option<Discovery>,
    events: mpsc::Sender<ConnectEvent>,
    waker: Option<Waker>,
    counts: Arc<Counts>,
    link_tx: mpsc::Sender<(u64, LinkEvent)>,
    tasks: JoinSet<()>,
    links: HashMap<u64, Peer>,
    next_link: u64,
    found: HashMap<String, Found>,
    retries: HashMap<String, (Instant, Duration)>,
    /// Trusted here, but they removed this device.
    forgotten: HashSet<String>,
    statuses: HashMap<String, DeviceStatus>,
    watchers: HashSet<String>,
    asking: Option<Asking>,
    open: Option<Open>,
    shown: Vec<DeviceSummary>,
}

impl Actor {
    async fn run(
        mut self,
        listener: TcpListener,
        mut orders: mpsc::UnboundedReceiver<Order>,
        mut link_rx: mpsc::Receiver<(u64, LinkEvent)>,
        (_lan_tx, mut lan_rx): (mpsc::Sender<LanEvent>, mpsc::Receiver<LanEvent>),
    ) {
        self.tell_trusted().await;
        loop {
            let wake = self.next_time();
            tokio::select! {
                order = orders.recv() => match order {
                    None | Some(Order::Shutdown) => break,
                    Some(order) => self.obey(order).await,
                },
                Some((id, event)) = link_rx.recv() => self.link_event(id, event).await,
                Some(event) = lan_rx.recv() => self.lan_event(event),
                accepted = listener.accept() => match accepted {
                    Ok((tcp, from)) => {
                        let inbound = self.links.values().filter(|l| l.called.is_none());
                        if is_nearby(from.ip()) && inbound.count() < MOST_INBOUND {
                            let link = self.new_link(None);
                            self.tasks.spawn(link.answer(tcp));
                        }
                    }
                    Err(error) => {
                        tracing::debug!(%error, "accepting a connection failed");
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                },
                Some(_) = self.tasks.join_next(), if !self.tasks.is_empty() => {}
                () = async {
                    match wake {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => pending().await,
                    }
                } => {}
            }
            self.on_time().await;
            self.call_trusted();
            self.refresh().await;
            if self.events.is_closed() {
                break;
            }
        }
        // The port, the announcement and every connection go with `self`.
        self.counts.peers.store(0, Ordering::Relaxed);
        self.counts.watchers.store(0, Ordering::Relaxed);
    }

    async fn emit(&self, event: ConnectEvent) {
        if self.events.send(event).await.is_ok() {
            if let Some(waker) = &self.waker {
                waker();
            }
        }
    }

    async fn tell_trusted(&self) {
        let list = self.trusted.list().to_vec();
        self.emit(ConnectEvent::Trusted(list)).await;
    }

    fn new_link(&mut self, called: Option<String>) -> Link {
        let id = self.next_link;
        self.next_link += 1;
        let (out, outgoing) = mpsc::channel(64);
        let paired = Arc::new(AtomicBool::new(false));
        let peer = Peer {
            out,
            called: called.clone(),
            paired: paired.clone(),
            known: None,
            trusts_us: None,
            deadline: None,
            dropped: false,
        };
        self.links.insert(id, peer);
        Link {
            id,
            identity: self.identity.clone(),
            name: self.name.clone(),
            called,
            paired,
            outgoing,
            events: self.link_tx.clone(),
        }
    }

    /// Calls a device that was found. False if it wasn't.
    fn call(&mut self, device_id: &str) -> bool {
        let Some(found) = self.found.get(device_id) else {
            return false;
        };
        let addrs = found.addrs.clone();
        let link = self.new_link(Some(device_id.to_string()));
        self.tasks.spawn(link.call(addrs));
        true
    }

    fn trusts(&self, known: &Known) -> bool {
        self.trusted
            .get(&known.device_id)
            .is_some_and(|peer| peer.public_key == known.public_key)
    }

    /// Whether commands can go through this connection: each device trusts the
    /// other one, and the other one proved who it is.
    fn active(&self, peer: &Peer) -> bool {
        peer.trusts_us == Some(true) && peer.known.as_ref().is_some_and(|k| self.trusts(k))
    }

    /// The last active connection with a device.
    fn active_link(&self, device_id: &str) -> Option<u64> {
        self.links
            .iter()
            .filter(|(_, peer)| peer.device() == Some(device_id) && self.active(peer))
            .map(|(id, _)| *id)
            .max()
    }

    /// Any connection with a device, also one that is starting.
    fn any_link(&self, device_id: &str) -> Option<u64> {
        self.links
            .iter()
            .filter(|(_, p)| p.device().or(p.called.as_deref()) == Some(device_id))
            .map(|(id, _)| *id)
            .max()
    }

    fn name_of(&self, device_id: &str) -> String {
        self.links
            .values()
            .filter_map(|peer| peer.known.as_ref())
            .find(|known| known.device_id == device_id)
            .map(|known| known.name.clone())
            .or_else(|| self.found.get(device_id).map(|found| found.name.clone()))
            .or_else(|| self.trusted.get(device_id).map(|peer| peer.name.clone()))
            .unwrap_or_default()
    }

    /// Sends on a connection. One that can't keep up is closed.
    fn send(&mut self, link: u64, message: Wire) {
        if let Some(peer) = self.links.get(&link) {
            if peer.out.try_send(message).is_err() {
                self.drop_link(link);
            }
        }
    }

    /// Lets what is waiting go out, then closes. `Closed` still arrives.
    fn drop_link(&mut self, link: u64) {
        if let Some(peer) = self.links.get_mut(&link) {
            peer.out = mpsc::channel(1).0;
            peer.dropped = true;
            peer.trusts_us = None;
            peer.deadline = None;
        }
    }

    async fn obey(&mut self, order: Order) {
        match order {
            Order::Rename(name) => {
                self.name = clean_name(&name);
                if let Some(discovery) = &mut self.discovery {
                    discovery.announce(&self.name);
                }
            }
            Order::Reach(device_id) => self.reach(device_id).await,
            Order::TypePin(pin) => self.type_pin(&pin),
            Order::StopAsking => self.stop_asking(),
            Order::OpenPairing => {
                self.close_pairing();
                self.open = Some(Open {
                    until: Instant::now() + PAIRING_TIME,
                    wrong: 0,
                    showing: None,
                });
                self.emit(ConnectEvent::PairingOpen).await;
            }
            Order::ClosePairing => self.close_pairing(),
            Order::Unpair(device_id) => {
                let saved = self.trusted.remove(&device_id);
                self.forgotten.remove(&device_id);
                self.statuses.remove(&device_id);
                self.retries.remove(&device_id);
                let links: Vec<u64> = self
                    .links
                    .iter()
                    .filter(|(_, peer)| peer.device() == Some(&device_id))
                    .map(|(id, _)| *id)
                    .collect();
                for link in links {
                    self.send(link, Wire::Unknown);
                    self.drop_link(link);
                }
                if let Err(error) = saved {
                    self.emit(ConnectEvent::NotSaved(error.to_string())).await;
                }
                self.tell_trusted().await;
            }
            Order::Send(device_id, message) => {
                if let Some(link) = self.active_link(&device_id) {
                    self.send(link, message);
                }
            }
            Order::Status(status) => {
                for device in self.active_devices() {
                    if let Some(link) = self.active_link(&device) {
                        self.send(link, Wire::Status(status.clone()));
                    }
                }
            }
            Order::State(snapshot) => self.tell_watchers(&Wire::State(Box::new(snapshot))),
            Order::Progress(progress) => self.tell_watchers(&Wire::Progress(progress)),
            Order::Found(found) => self.lan_event(LanEvent::Up(found)),
            Order::Shutdown => {}
        }
    }

    fn tell_watchers(&mut self, message: &Wire) {
        for device in self.watchers.clone() {
            if let Some(link) = self.active_link(&device) {
                self.send(link, message.clone());
            }
        }
    }

    fn active_devices(&self) -> HashSet<String> {
        self.links
            .values()
            .filter(|peer| self.active(peer))
            .filter_map(|peer| peer.device().map(str::to_string))
            .collect()
    }

    // ---- Reaching a device and pairing with it ----

    async fn reach(&mut self, device_id: String) {
        self.stop_asking();
        if self.active_link(&device_id).is_some() {
            return;
        }
        self.asking = Some(Asking {
            device_id: device_id.clone(),
            stage: Stage::Reaching,
        });
        match self.any_link(&device_id) {
            Some(link) => self.request_pairing(link),
            None if self.call(&device_id) => {}
            None => self.asking_failed(Failure::Unreachable).await,
        }
    }

    /// Asks for a code, once each device said whether it trusts the other one.
    fn request_pairing(&mut self, link: u64) {
        let Some(peer) = self.links.get(&link) else {
            return;
        };
        let wanted = self.asking.as_ref().is_some_and(|asking| {
            matches!(asking.stage, Stage::Reaching) && peer.device() == Some(&asking.device_id)
        });
        if !wanted || peer.trusts_us.is_none() || self.active(peer) {
            return;
        }
        self.wait_for_code(link);
        self.send(link, Wire::PairRequest);
        if let Some(asking) = &mut self.asking {
            asking.stage = Stage::Requested;
        }
    }

    fn wait_for_code(&mut self, link: u64) {
        if let Some(peer) = self.links.get_mut(&link) {
            peer.deadline = Some(Instant::now() + CODE_TIME);
        }
    }

    async fn asking_failed(&mut self, failure: Failure) {
        if let Some(asking) = self.asking.take() {
            self.emit(ConnectEvent::Failed {
                name: self.name_of(&asking.device_id),
                device_id: asking.device_id,
                failure,
            })
            .await;
        }
    }

    fn stop_asking(&mut self) {
        let Some(asking) = self.asking.take() else {
            return;
        };
        if matches!(asking.stage, Stage::Reaching) {
            return;
        }
        if let Some(link) = self.any_link(&asking.device_id) {
            let reason = Refusal::Cancelled;
            self.send(link, Wire::PairRefused { reason });
            self.drop_link(link);
        }
    }

    fn type_pin(&mut self, pin: &str) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        let Stage::Typing(challenge) = &asking.stage else {
            return;
        };
        let known = self
            .links
            .iter()
            .filter(|(_, peer)| peer.device() == Some(&asking.device_id))
            .max_by_key(|(id, _)| **id)
            .and_then(|(id, peer)| Some((*id, peer.known.as_ref()?)));
        let Some((link, known)) = known else {
            return;
        };
        let typed = type_pin(
            pin,
            &self.device_id,
            &known.device_id,
            challenge,
            &known.binding,
        );
        if let Some((kept, message, proof)) = typed {
            asking.stage = Stage::Proved(kept);
            let proof = proof.to_vec();
            self.send(link, Wire::PairProof { message, proof });
        } else {
            self.drop_link(link);
        }
    }

    fn close_pairing(&mut self) {
        if let Some((link, _)) = self.open.take().and_then(|open| open.showing) {
            let reason = Refusal::Cancelled;
            self.send(link, Wire::PairRefused { reason });
        }
    }

    /// Another device asks to pair with this one.
    async fn pairing_requested(&mut self, link: u64) {
        let known = self.links.get(&link).and_then(|peer| peer.known.as_ref());
        let Some(known) = known else {
            return;
        };
        let refused = match &self.open {
            None => Some(Refusal::Closed),
            Some(open) if open.showing.is_some() => Some(Refusal::Busy),
            Some(_) => None,
        };
        if let Some(reason) = refused {
            return self.send(link, Wire::PairRefused { reason });
        }
        let pin = new_pin();
        let (shown, message) = show_pin(&pin, &known.device_id, &self.device_id);
        let name = known.name.clone();
        if let Some(open) = &mut self.open {
            open.showing = Some((link, shown));
        }
        self.wait_for_code(link);
        self.send(link, Wire::PairChallenge { message });
        self.emit(ConnectEvent::PairingCode { name, pin }).await;
    }

    async fn proof_arrived(&mut self, link: u64, message: &[u8], proof: &[u8]) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some((_, shown)) = open.showing.take_if(|(id, _)| *id == link) else {
            return;
        };
        let known = self.links.get(&link).and_then(|peer| peer.known.as_ref());
        let Some(known) = known else {
            return;
        };
        if let Some(answer) = shown.check(message, proof, &known.binding) {
            self.open = None;
            let answer = answer.to_vec();
            self.send(link, Wire::PairAccepted { answer });
            self.trust(link).await;
            return;
        }
        open.wrong += 1;
        let over = open.wrong >= MOST_WRONG_CODES;
        let reason = Refusal::WrongCode;
        self.send(link, Wire::PairRefused { reason });
        if over {
            self.open = None;
            self.emit(ConnectEvent::PairingClosed).await;
        } else {
            self.emit(ConnectEvent::PairingOpen).await;
        }
    }

    async fn answer_arrived(&mut self, link: u64, answer: &[u8]) {
        if !self.asked_through(link) {
            return;
        }
        let known = self.links.get(&link).and_then(|peer| peer.known.as_ref());
        let genuine = match (&self.asking, known) {
            (Some(asking), Some(known)) => match &asking.stage {
                Stage::Proved(kept) => kept.check(answer, &known.binding),
                _ => false,
            },
            _ => return,
        };
        if genuine {
            self.asking = None;
            self.trust(link).await;
        } else {
            self.asking_failed(Failure::NotGenuine).await;
            self.drop_link(link);
        }
    }

    /// Whether the device being asked is on the other end of this connection.
    fn asked_through(&self, link: u64) -> bool {
        let device = self.links.get(&link).and_then(Peer::device);
        let asking = self.asking.as_ref();
        asking.is_some_and(|asking| {
            device == Some(&asking.device_id) && !matches!(asking.stage, Stage::Reaching)
        })
    }

    /// Both devices proved to know the same code.
    async fn trust(&mut self, link: u64) {
        let known = self.links.get(&link).and_then(|peer| peer.known.as_ref());
        let Some(known) = known else {
            return;
        };
        let peer = TrustedPeer {
            device_id: known.device_id.clone(),
            name: known.name.clone(),
            platform: known.platform,
            public_key: known.public_key,
            paired_at_ms: now_unix_ms(),
        };
        let paired = ConnectEvent::Paired {
            device_id: peer.device_id.clone(),
            name: peer.name.clone(),
        };
        self.forgotten.remove(&peer.device_id);
        if let Err(error) = self.trusted.add(peer) {
            self.emit(ConnectEvent::NotSaved(error.to_string())).await;
        }
        self.welcome(link);
        self.tell_trusted().await;
        self.emit(paired).await;
        self.maybe_joined(link).await;
    }

    /// Tells a trusted device that it is one.
    fn welcome(&mut self, link: u64) {
        if let Some(peer) = self.links.get(&link) {
            peer.paired.store(true, Ordering::Relaxed);
        }
        self.send(link, Wire::Ready);
    }

    /// The connection may have just become active.
    async fn maybe_joined(&mut self, link: u64) {
        let Some(peer) = self.links.get(&link).filter(|peer| self.active(peer)) else {
            return;
        };
        let Some(known) = &peer.known else {
            return;
        };
        let (device_id, name) = (known.device_id.clone(), known.name.clone());
        if let Some(peer) = self.links.get_mut(&link) {
            peer.deadline = None;
        }
        self.retries.remove(&device_id);
        let reached = self.asking.as_ref();
        if reached.is_some_and(|asking| asking.device_id == device_id) {
            self.asking = None;
        }
        if self.trusted.rename(&device_id, &name) {
            self.tell_trusted().await;
        }
        self.emit(ConnectEvent::StateWanted).await;
    }

    // ---- What comes from the network ----

    fn lan_event(&mut self, event: LanEvent) {
        match event {
            LanEvent::Up(found) => {
                if self.found.len() < MOST_FOUND || self.found.contains_key(&found.device_id) {
                    self.found.insert(found.device_id.clone(), found);
                }
            }
            LanEvent::Down(device_id) => {
                self.found.remove(&device_id);
            }
        }
    }

    async fn link_event(&mut self, id: u64, event: LinkEvent) {
        match event {
            LinkEvent::Opened(opened) => self.opened(id, *opened),
            LinkEvent::Message(message) => self.message(id, message).await,
            LinkEvent::Closed => self.closed(id).await,
        }
    }

    fn opened(&mut self, id: u64, opened: Opened) {
        let known = Known {
            device_id: opened.hello.device_id(),
            name: opened.name,
            platform: opened.hello.platform,
            public_key: opened.hello.ed25519_pub,
            binding: opened.binding,
        };
        let trusted = self.trusts(&known);
        if let Some(peer) = self.links.get_mut(&id) {
            peer.known = Some(known);
            peer.deadline = Some(Instant::now() + HELLO_TIME);
        }
        if trusted {
            self.welcome(id);
        } else {
            self.send(id, Wire::Unknown);
        }
    }

    async fn closed(&mut self, id: u64) {
        let Some(peer) = self.links.remove(&id) else {
            return;
        };
        if let Some(open) = &mut self.open {
            if open.showing.take_if(|(link, _)| *link == id).is_some() {
                self.emit(ConnectEvent::PairingOpen).await;
            }
        }
        let Some(device_id) = peer.device().or(peer.called.as_deref()) else {
            return;
        };
        if self.any_link(device_id).is_none() {
            let asked = self.asking.as_ref();
            if asked.is_some_and(|asking| asking.device_id == device_id) {
                self.asking_failed(Failure::Unreachable).await;
            }
            let wait = self
                .retries
                .get(device_id)
                .map_or(FIRST_RETRY, |(_, wait)| (*wait * 2).min(LAST_RETRY));
            self.retries
                .insert(device_id.to_string(), (Instant::now() + wait, wait));
        }
    }

    async fn message(&mut self, id: u64, mut message: Wire) {
        let Some((peer, known)) = self
            .links
            .get(&id)
            .filter(|peer| !peer.dropped)
            .and_then(|peer| Some((peer, peer.known.as_ref()?)))
        else {
            return;
        };
        let from = known.device_id.clone();
        // The messages of the pairing are for everybody.
        match &message {
            Wire::Ready | Wire::Unknown => {
                let ready = matches!(message, Wire::Ready);
                if ready {
                    self.forgotten.remove(&from);
                } else if self.trusted.get(&from).is_some() {
                    self.forgotten.insert(from);
                }
                if let Some(peer) = self.links.get_mut(&id) {
                    peer.trusts_us = Some(ready);
                    if !ready && peer.deadline.is_none() {
                        peer.deadline = Some(Instant::now() + HELLO_TIME);
                    }
                }
                self.maybe_joined(id).await;
                self.request_pairing(id);
                return;
            }
            Wire::PairRequest => return self.pairing_requested(id).await,
            Wire::PairProof { message, proof } => {
                return self.proof_arrived(id, message, proof).await;
            }
            Wire::PairChallenge { message } => {
                if !self.asked_through(id) {
                    return;
                }
                let name = self.name_of(&from);
                if let Some(asking) = &mut self.asking {
                    if matches!(asking.stage, Stage::Requested) {
                        asking.stage = Stage::Typing(message.clone());
                        let device_id = from;
                        self.emit(ConnectEvent::PairingAsks { device_id, name })
                            .await;
                    }
                }
                return;
            }
            Wire::PairAccepted { answer } => return self.answer_arrived(id, answer).await,
            Wire::PairRefused { reason } => return self.refused(id, *reason).await,
            Wire::Ping => return,
            _ => {}
        }
        if !self.active(peer) {
            return;
        }
        let cleaner = Cleaner {
            from: &from,
            here: &self.device_id,
        };
        cleaner.clean(&mut message);
        let event = match message {
            Wire::Status(status) => {
                self.statuses.insert(from, status);
                return;
            }
            Wire::Watch { on } => {
                if on {
                    self.watchers.insert(from);
                    self.count();
                    ConnectEvent::StateWanted
                } else {
                    self.watchers.remove(&from);
                    return;
                }
            }
            Wire::State(snapshot) => ConnectEvent::State { from, snapshot },
            Wire::Progress(progress) => ConnectEvent::Progress { from, progress },
            Wire::Command(command) => ConnectEvent::Command(command),
            Wire::Transfer(snapshot) => ConnectEvent::Transfer { from, snapshot },
            Wire::TransferAnswer { ok } => ConnectEvent::TransferAnswer { from, ok },
            Wire::Take => ConnectEvent::TakeRequest { from },
            Wire::Handoff(snapshot) => ConnectEvent::Handoff { from, snapshot },
            Wire::HandoffDone => ConnectEvent::HandoffDone,
            _ => return,
        };
        self.emit(event).await;
    }

    async fn refused(&mut self, id: u64, reason: Refusal) {
        // The other side gave up on the code shown here.
        if let Some(open) = &mut self.open {
            if open.showing.take_if(|(link, _)| *link == id).is_some() {
                return self.emit(ConnectEvent::PairingOpen).await;
            }
        }
        if !self.asked_through(id) {
            return;
        }
        if reason != Refusal::WrongCode {
            let failure = match reason {
                Refusal::Busy => Failure::Busy,
                Refusal::Cancelled => Failure::Cancelled,
                _ => Failure::Closed,
            };
            self.asking_failed(failure).await;
            self.drop_link(id);
            return;
        }
        // The code is used up: ask for another one.
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.stage = Stage::Requested;
        let device_id = asking.device_id.clone();
        let name = self.name_of(&device_id);
        self.wait_for_code(id);
        self.send(id, Wire::PairRequest);
        self.emit(ConnectEvent::Failed {
            device_id,
            name,
            failure: Failure::WrongCode,
        })
        .await;
    }

    // ---- What happens with time ----

    /// Trusted devices that are near and not connected. Only one of the two calls.
    fn to_call(&self) -> impl Iterator<Item = &str> {
        self.found.keys().map(String::as_str).filter(|id| {
            self.device_id.as_str() < *id
                && self.trusted.get(id).is_some()
                && !self.forgotten.contains(*id)
                && self.any_link(id).is_none()
        })
    }

    fn call_trusted(&mut self) {
        let now = Instant::now();
        let due: Vec<String> = self
            .to_call()
            .filter(|id| self.retries.get(*id).is_none_or(|(at, _)| *at <= now))
            .map(str::to_string)
            .collect();
        for device_id in due {
            self.call(&device_id);
        }
    }

    fn next_time(&self) -> Option<Instant> {
        let links = self.links.values().filter_map(|peer| peer.deadline);
        let open = self.open.as_ref().filter(|open| open.showing.is_none());
        let retries = self.to_call().filter_map(|id| self.retries.get(id));
        links
            .chain(open.map(|open| open.until))
            .chain(retries.map(|(at, _)| *at))
            .min()
    }

    async fn on_time(&mut self) {
        let now = Instant::now();
        let late: Vec<u64> = self
            .links
            .iter()
            .filter(|(_, peer)| peer.deadline.is_some_and(|at| at <= now))
            .map(|(id, _)| *id)
            .collect();
        for link in late {
            self.drop_link(link);
        }
        let over = |open: &Open| open.showing.is_none() && open.until <= now;
        if self.open.as_ref().is_some_and(over) {
            self.open = None;
            self.emit(ConnectEvent::PairingClosed).await;
        }
    }

    fn count(&mut self) -> HashSet<String> {
        let active = self.active_devices();
        self.watchers.retain(|device| active.contains(device));
        self.statuses.retain(|device, _| active.contains(device));
        self.counts.peers.store(active.len(), Ordering::Relaxed);
        self.counts
            .watchers
            .store(self.watchers.len(), Ordering::Relaxed);
        active
    }

    /// Tells the app about the devices, when something changed.
    async fn refresh(&mut self) {
        let active = self.count();
        let known: HashSet<&String> = self.found.keys().chain(&active).collect();
        let mut devices: Vec<DeviceSummary> = known
            .into_iter()
            .map(|id| DeviceSummary {
                device_id: id.clone(),
                name: self.name_of(id),
                platform: self
                    .trusted
                    .get(id)
                    .map(|peer| peer.platform)
                    .or_else(|| self.found.get(id).map(|found| found.platform))
                    .unwrap_or(DevicePlatform::Unknown),
                paired: self.trusted.get(id).is_some() && !self.forgotten.contains(id),
                connected: active.contains(id),
                status: self.statuses.get(id).cloned(),
            })
            .collect();
        devices.sort_by(|a, b| {
            (!a.paired, &a.name, &a.device_id).cmp(&(!b.paired, &b.name, &b.device_id))
        });
        if devices != self.shown {
            self.shown = devices.clone();
            self.emit(ConnectEvent::Devices(devices)).await;
        }
    }
}

#[cfg(test)]
mod tests;
