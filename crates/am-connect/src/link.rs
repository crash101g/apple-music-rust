//! One connection: the hello of both sides, then encrypted messages.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use crate::crypto::{agree, Binding, EphemeralKeypair, Hello, Opener, Sealer};
use crate::identity::{clean_name, DeviceIdentity};
use crate::protocol::{DevicePlatform, Wire};

pub const HELLO_TIME: Duration = Duration::from_secs(10);
const SEND_TIME: Duration = Duration::from_secs(20);
const PING_EVERY: Duration = Duration::from_secs(15);
const SILENCE: Duration = Duration::from_secs(45);
/// A message travels in pieces of this size, so that a stranger can't have more
/// than a piece kept in memory.
const PIECE: usize = 32 * 1024;
const MOST_FROM_STRANGER: usize = 16 * 1024;
const MOST_FROM_PAIRED: usize = 16 * 1024 * 1024;

pub enum LinkEvent {
    /// Both hellos are good. Whoever is there has not proved yet to hold the key
    /// of the hello: only the first message does.
    Opened(Box<Opened>),
    Message(Wire),
    Closed,
}

pub struct Opened {
    pub hello: Hello,
    pub name: String,
    pub binding: Binding,
}

pub struct Link {
    pub id: u64,
    pub identity: Arc<DeviceIdentity>,
    pub name: String,
    /// The device that was called, when it was this one to call.
    pub called: Option<String>,
    /// Set once the other device is a paired one.
    pub paired: Arc<AtomicBool>,
    pub outgoing: mpsc::Receiver<Wire>,
    pub events: mpsc::Sender<(u64, LinkEvent)>,
}

type Socket = WebSocketStream<TcpStream>;

fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(2 * PIECE))
        .max_frame_size(Some(2 * PIECE))
}

impl Link {
    pub async fn answer(self, tcp: TcpStream) {
        let accepted = tokio_tungstenite::accept_async_with_config(tcp, Some(config()));
        if let Ok(Ok(socket)) = timeout(HELLO_TIME, accepted).await {
            self.run(socket).await;
        } else {
            self.closed().await;
        }
    }

    pub async fn call(self, addrs: Vec<SocketAddr>) {
        for addr in addrs {
            let connect = async {
                let tcp = TcpStream::connect(addr).await.ok()?;
                let url = format!("ws://{addr}/");
                tokio_tungstenite::client_async_with_config(url, tcp, Some(config()))
                    .await
                    .ok()
            };
            if let Ok(Some((socket, _))) = timeout(HELLO_TIME / 2, connect).await {
                return self.run(socket).await;
            }
        }
        self.closed().await;
    }

    async fn closed(&self) {
        let _ = self.events.send((self.id, LinkEvent::Closed)).await;
    }

    async fn run(mut self, mut socket: Socket) {
        let _ = socket.get_ref().set_nodelay(true);
        let greeted = timeout(HELLO_TIME, self.greet(&mut socket)).await;
        if let Ok(Some((sealer, opener, opened))) = greeted {
            let opened = LinkEvent::Opened(Box::new(opened));
            if self.events.send((self.id, opened)).await.is_ok() {
                let (sink, stream) = socket.split();
                // Side by side, so that two devices that both send a lot don't
                // wait for each other.
                tokio::select! {
                    () = write(sink, sealer, &mut self.outgoing) => {}
                    () = read(stream, opener, &self.paired, self.id, &self.events) => {}
                }
            }
        }
        self.closed().await;
    }

    async fn greet(&self, socket: &mut Socket) -> Option<(Sealer, Opener, Opened)> {
        let eph = EphemeralKeypair::generate();
        let platform = DevicePlatform::current();
        let ours = Hello::build(&self.identity, &self.name, platform, &eph);
        let bytes = serde_json::to_vec(&ours).ok()?;
        socket.send(Message::Binary(bytes.into())).await.ok()?;
        let hello: Hello = loop {
            match socket.next().await?.ok()? {
                Message::Binary(bytes) => break serde_json::from_slice(&bytes).ok()?,
                Message::Close(_) => return None,
                _ => {}
            }
        };
        hello.verify().ok()?;
        let device_id = hello.device_id();
        let expected = self.called.as_ref().is_none_or(|id| *id == device_id);
        if !expected || device_id == self.identity.device_id() {
            return None;
        }
        let (sealer, opener, binding) = agree(&eph, &ours, &hello, self.called.is_some()).ok()?;
        let name = clean_name(&hello.name);
        let opened = Opened {
            hello,
            name,
            binding,
        };
        Some((sealer, opener, opened))
    }
}

/// Sends until nothing more can come, what was already waiting included.
async fn write(
    mut sink: impl SinkExt<Message> + Unpin,
    mut sealer: Sealer,
    outgoing: &mut mpsc::Receiver<Wire>,
) {
    loop {
        let message = match timeout(PING_EVERY, outgoing.recv()).await {
            Ok(Some(message)) => message,
            Ok(None) => break,
            Err(_) => Wire::Ping,
        };
        let Ok(bytes) = serde_json::to_vec(&message) else {
            continue;
        };
        let mut pieces = bytes.chunks(PIECE).peekable();
        while let Some(piece) = pieces.next() {
            // The first byte says whether the message ends here.
            let mut plain = Vec::with_capacity(piece.len() + 1);
            plain.push(u8::from(pieces.peek().is_none()));
            plain.extend_from_slice(piece);
            let Ok(sealed) = sealer.seal(&plain) else {
                return;
            };
            let sent = sink.send(Message::Binary(sealed.into()));
            if !matches!(timeout(SEND_TIME, sent).await, Ok(Ok(()))) {
                return;
            }
        }
    }
    let _ = timeout(Duration::from_secs(1), sink.close()).await;
}

async fn read<E>(
    mut stream: impl StreamExt<Item = Result<Message, E>> + Unpin,
    mut opener: Opener,
    paired: &AtomicBool,
    id: u64,
    events: &mpsc::Sender<(u64, LinkEvent)>,
) {
    let mut message = Vec::new();
    while let Ok(Some(Ok(frame))) = timeout(SILENCE, stream.next()).await {
        let sealed = match frame {
            Message::Binary(sealed) => sealed,
            Message::Close(_) => return,
            _ => continue,
        };
        let Ok(plain) = opener.open(&sealed) else {
            return;
        };
        let Some((last, piece)) = plain.split_first() else {
            return;
        };
        let most = if paired.load(Ordering::Relaxed) {
            MOST_FROM_PAIRED
        } else {
            MOST_FROM_STRANGER
        };
        if message.len() + piece.len() > most {
            return;
        }
        message.extend_from_slice(piece);
        if *last == 0 {
            continue;
        }
        // One this version doesn't know is skipped.
        let parsed = serde_json::from_slice::<Wire>(&message);
        message = Vec::new();
        match parsed {
            Ok(wire) => {
                if events.send((id, LinkEvent::Message(wire))).await.is_err() {
                    return;
                }
            }
            Err(error) => tracing::debug!(%error, "unknown message of a device"),
        }
    }
}
