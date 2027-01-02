//! The small subset of https://docs.discord.com/developers/topics/rpc
//! required for Rich Presence. Local desktop IPC only. No account tokens.
use std::io;
use std::time::Duration;

use am_config::DiscordClient;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc::UnboundedSender, watch};
use tokio::time::{sleep_until, timeout, Instant};

use super::{Message, Status};

#[cfg(test)]
mod tests;

const WAIT: Duration = Duration::from_secs(4);
/// Another Discord than the one that was chosen has answered.
const OTHER_CLIENT: io::ErrorKind = io::ErrorKind::Unsupported;
const MAX_FRAME: usize = 64 * 1024;
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

pub(super) struct Worker {
    pub id: String,
    pub client: DiscordClient,
    tx: watch::Sender<Option<Value>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Worker {
    pub fn new(id: &str, client: DiscordClient, output: UnboundedSender<Message>) -> Self {
        let (tx, mut rx) = watch::channel(None);
        let key = id.to_owned();
        let handle = tokio::spawn(async move {
            let report = |state| {
                let _ = output.send(Message::DiscordStatus(key.clone(), state));
            };
            let mut previous = None;
            let mut status = |state| {
                if previous != Some(state) {
                    previous = Some(state);
                    report(state);
                }
            };
            while rx.has_changed().is_ok() {
                let mut result = Err(io::ErrorKind::NotConnected.into());
                for place in places() {
                    let Ok(Ok(stream)) = timeout(WAIT, open(&place)).await else {
                        continue;
                    };
                    result = session(stream, client, &key, &mut rx, &mut status).await;
                    // The one that was chosen may listen at the next place.
                    if !matches!(&result, Err(e) if e.kind() == OTHER_CLIENT) {
                        break;
                    }
                }
                if rx.has_changed().is_err() {
                    break;
                }
                let rejected = result.is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
                status(if rejected {
                    Status::Rejected
                } else {
                    Status::Waiting
                });
                // Keep only the latest song while the desktop client is closed.
                let retry = Instant::now() + Duration::from_secs(if rejected { 60 } else { 10 });
                loop {
                    tokio::select! {
                        _ = sleep_until(retry) => break,
                        changed = rx.changed() => if changed.is_err() { return; },
                    }
                }
            }
        });
        Self {
            id: id.into(),
            client,
            tx,
            handle,
        }
    }

    /// Observe the dispatcher's output without opening a pipe.
    #[cfg(test)]
    pub(super) fn simulated(id: &str) -> (Self, watch::Receiver<Option<Value>>) {
        let (tx, rx) = watch::channel(None);
        (
            Self {
                id: id.to_owned(),
                client: DiscordClient::Any,
                tx,
                handle: tokio::spawn(async {}),
            },
            rx,
        )
    }

    pub fn publish(&self, value: Option<Value>) {
        self.tx.send_replace(value);
    }

    pub async fn shutdown(self) {
        drop(self.tx);
        let _ = timeout(Duration::from_millis(250), self.handle).await;
    }
}

/// Where a Discord can listen: each takes the first place that is free.
#[cfg(windows)]
fn places() -> Vec<String> {
    let place = |n| format!(r"\\?\pipe\discord-ipc-{n}");
    (0..10).map(place).collect()
}

#[cfg(windows)]
async fn open(place: &str) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    tokio::net::windows::named_pipe::ClientOptions::new().open(place)
}

#[cfg(unix)]
fn places() -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .into_iter()
        .flat_map(|name| socket_directories(name, std::env::var_os(name)))
        .map(PathBuf::from)
        .chain([PathBuf::from("/tmp")])
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| (0..10).map(move |n| dir.join(format!("discord-ipc-{n}"))))
        .collect()
}

#[cfg(unix)]
async fn open(place: &std::path::Path) -> io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(place).await
}

/// Whether the Discord that said `hello` is the one that was chosen.
fn chosen(client: DiscordClient, hello: &Value) -> bool {
    let server = hello["data"]["config"]["api_endpoint"].as_str();
    let server = server.unwrap_or_default().trim_start_matches('/');
    let test = |name| server.starts_with(name);
    match client {
        DiscordClient::Any => true,
        DiscordClient::Stable => !test("ptb.") && !test("canary."),
        DiscordClient::Ptb => test("ptb."),
        DiscordClient::Canary => test("canary."),
    }
}

async fn send(writer: &mut (impl AsyncWrite + Unpin), op: u32, data: &Value) -> io::Result<()> {
    // Keep the header with its body, including on message-mode pipes.
    let mut frame = Vec::with_capacity(512);
    frame.resize(8, 0);
    serde_json::to_writer(&mut frame, data)?;
    send_frame(writer, op, frame).await
}

async fn send_frame(
    writer: &mut (impl AsyncWrite + Unpin),
    op: u32,
    mut frame: Vec<u8>,
) -> io::Result<()> {
    let size = frame.len() - 8;
    if size > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    frame[..4].copy_from_slice(&op.to_le_bytes());
    frame[4..8].copy_from_slice(&(size as u32).to_le_bytes());
    timeout(WAIT, async {
        writer.write_all(&frame).await?;
        writer.flush().await
    })
    .await?
}

/// Leave space for the header so a PING, including an empty one, can be
/// echoed byte for byte without parsing or reserializing it as JSON.
async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> io::Result<(u32, Vec<u8>)> {
    let op = reader.read_u32_le().await?;
    let size = reader.read_u32_le().await? as usize;
    if size > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; 8 + size];
    reader.read_exact(&mut bytes[8..]).await?;
    Ok((op, bytes))
}

fn command(nonce: u64, activity: &Option<Value>) -> Value {
    json!({"cmd":"SET_ACTIVITY", "args":{"pid":std::process::id(), "activity":activity}, "nonce":nonce.to_string()})
}

// A client may reject an external badge (for example, before the icon is
// published). Drop it once on invalid payload. The cover tooltip still has
// the pause information. Never restore a superseded or cleared activity.
fn retry_invalid_activity(
    desired: &mut Option<Value>,
    sent: &Option<Value>,
    error: &Value,
) -> bool {
    if error["data"]["code"] != 4000 {
        return false;
    }
    if desired.as_ref() != sent.as_ref() {
        // The update that failed is already obsolete. Send its replacement.
        return true;
    }
    let Some(assets) = desired
        .as_mut()
        .and_then(|value| value.get_mut("assets"))
        .and_then(Value::as_object_mut)
    else {
        return false;
    };
    if assets.remove("small_image").is_none() {
        return false;
    }
    assets.remove("small_text");
    true
}

async fn session(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    client: DiscordClient,
    id: &str,
    rx: &mut watch::Receiver<Option<Value>>,
    mut status: impl FnMut(Status),
) -> io::Result<()> {
    send(&mut stream, HANDSHAKE, &json!({"v":1,"client_id":id})).await?;
    timeout(WAIT, async {
        loop {
            let (op, frame) = read_frame(&mut stream).await?;
            if op == PING {
                send_frame(&mut stream, PONG, frame).await?;
                continue;
            }
            if op == FRAME {
                let hello: Value = serde_json::from_slice(&frame[8..])?;
                if hello["cmd"] == "DISPATCH" && hello["evt"] == "READY" {
                    if chosen(client, &hello) {
                        return Ok(());
                    }
                    return Err(OTHER_CLIENT.into());
                }
            }
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
    })
    .await??;
    if rx.has_changed().is_err() {
        return Ok(());
    }
    status(Status::Ready);
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut desired = rx.borrow_and_update().clone();
    let mut sent = None;
    let mut nonce = 0_u64;
    let mut pending = false;
    let mut next = Instant::now();
    let mut deadline = next;

    loop {
        // Keep the read future across watch updates. Dropping a partially
        // read frame would lose the boundary between two responses.
        let incoming = read_frame(&mut reader);
        tokio::pin!(incoming);
        loop {
            let clear = desired.is_none();
            tokio::select! {
                biased;
                change = rx.changed() => {
                    if change.is_err() {
                        if sent.is_some() {
                            send(&mut writer, FRAME, &command(nonce + 1, &None)).await?;
                        }
                        return Ok(());
                    }
                    desired = rx.borrow_and_update().clone();
                }
                result = &mut incoming => {
                    let (op, frame) = result?;
                    match op {
                        PING => send_frame(&mut writer, PONG, frame).await?,
                        CLOSE => return Err(io::ErrorKind::ConnectionAborted.into()),
                        FRAME if pending => {
                            let data: Value = serde_json::from_slice(&frame[8..])?;
                            if data["nonce"].as_str().and_then(|n| n.parse::<u64>().ok()) != Some(nonce) {
                                break;
                            }
                            if data["evt"] == "ERROR" && data["cmd"] == "SET_ACTIVITY"
                                && retry_invalid_activity(&mut desired, &sent, &data)
                            {
                                pending = false;
                                break;
                            }
                            if data["evt"] == "ERROR" || data["cmd"] != "SET_ACTIVITY" {
                                return Err(io::ErrorKind::PermissionDenied.into());
                            }
                            pending = false;
                            status(if sent.is_some() {Status::Sharing} else {Status::Ready});
                        }
                        _ => {}
                    }
                    break;
                }
                _ = sleep_until(deadline), if pending => return Err(io::ErrorKind::TimedOut.into()),
                _ = sleep_until(if clear {Instant::now()} else {next}),
                    if desired != sent && (!pending || clear) => {
                    nonce += 1;
                    send(&mut writer, FRAME, &command(nonce, &desired)).await?;
                    sent.clone_from(&desired);
                    pending = true;
                    deadline = Instant::now() + WAIT;
                    // Coalesce rapid skips and seeks. Clearing is immediate.
                    next = Instant::now() + Duration::from_secs(4);
                }
            }
        }
    }
}

/// Keep native Discord first. The Linux Flatpak has a private runtime
/// directory under XDG_RUNTIME_DIR, never under the temporary fallbacks.
#[cfg(unix)]
fn socket_directories(
    name: &str,
    value: Option<std::ffi::OsString>,
) -> impl Iterator<Item = std::ffi::OsString> {
    use std::path::Path;
    let flatpak = if cfg!(target_os = "linux") && name == "XDG_RUNTIME_DIR" {
        value
            .as_deref()
            .map(Path::new)
            .filter(|root| root.is_absolute())
            .map(|root| root.join("app/com.discordapp.Discord").into_os_string())
    } else {
        None
    };
    value.into_iter().chain(flatpak)
}
