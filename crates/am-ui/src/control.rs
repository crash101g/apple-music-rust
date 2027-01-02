//! A channel for other programs on the same computer, off until the setting is on:
//! an owner-only named pipe on Windows, a Unix socket elsewhere. One JSON message
//! per line, described in `docs/LOCAL_CONTROL.md`.
//!
//! It carries only what the system's media controls have no place for: whether the
//! song is a favourite, and the playlists. The messages between devices of
//! `am-connect` are not used here: they have neither.

use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use am_core::Track;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch, Semaphore};

use crate::{App, Message, Task};

/// Where the channel can be: the other systems don't let programs talk like this.
pub(crate) const AVAILABLE: bool = cfg!(any(windows, target_os = "linux", target_os = "macos"));

/// Raised when a change would break the programs already made.
const PROTOCOL: u32 = 1;
/// The longest line a program can send.
const LONGEST: usize = 4 * 1024;
/// Programs connected at the same time.
const MOST_CLIENTS: usize = 8;
/// A program that doesn't read is let go after this time.
const WRITE_TIME: Duration = Duration::from_secs(5);
/// How long the app has to answer.
const ANSWER_TIME: Duration = Duration::from_secs(5);
/// Another copy of the app may hold the channel until it closes.
const AGAIN: Duration = Duration::from_secs(5);

/// What a program asks.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
enum Command {
    SetFavourite {
        favourite: bool,
        /// The song it is about: nothing happens if another one is playing.
        #[serde(default)]
        song: Option<String>,
    },
    Playlists,
    PlayPlaylist {
        playlist: String,
        #[serde(default)]
        shuffle: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ListedPlaylist {
    id: String,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Done,
    Playlists(Vec<ListedPlaylist>),
    Refused(&'static str),
}

/// A command and where its answer goes.
struct Request {
    command: Command,
    answer: oneshot::Sender<Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Song {
    id: String,
    title: String,
    artist: String,
}

/// What the programs are told, at once and when it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
struct State {
    song: Option<Song>,
    favourite: bool,
    /// Not so for a station.
    can_favourite: bool,
}

impl State {
    fn of(app: &App) -> Self {
        let Some(track) = &app.now else {
            return Self::default();
        };
        Self {
            song: Some(Song {
                id: track.id.0.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
            }),
            favourite: app.favourite_ids.contains(&track.id.0),
            can_favourite: kept(app).is_some(),
        }
    }

    fn line(&self) -> String {
        let mut message = serde_json::json!({"type": "state", "protocol": PROTOCOL});
        if let (Some(message), Ok(serde_json::Value::Object(state))) =
            (message.as_object_mut(), serde_json::to_value(self))
        {
            message.extend(state);
        }
        format!("{message}\n")
    }
}

/// The song that plays, when it can be a favourite here.
fn kept(app: &App) -> Option<&Track> {
    let track = app.now.as_ref().filter(|_| !app.on_radio())?;
    (!am_connect::protocol::is_elsewhere(&track.id.0)).then_some(track)
}

fn answer_line(id: &serde_json::Value, answer: &Answer) -> String {
    let message = match answer {
        Answer::Done => serde_json::json!({"type": "answer", "id": id, "ok": true}),
        Answer::Playlists(playlists) => {
            serde_json::json!({"type": "answer", "id": id, "ok": true, "playlists": playlists})
        }
        Answer::Refused(error) => {
            serde_json::json!({"type": "answer", "id": id, "ok": false, "error": error})
        }
    };
    format!("{message}\n")
}

/// Reads a line. The number the program gave it goes back with the answer.
fn read_command(line: &[u8]) -> (serde_json::Value, Result<Command, &'static str>) {
    let Ok(message) = serde_json::from_slice::<serde_json::Value>(line) else {
        return (serde_json::Value::Null, Err("not_json"));
    };
    let id = match message.get("id") {
        Some(id) if id.is_u64() => id.clone(),
        _ => serde_json::Value::Null,
    };
    (
        id,
        serde_json::from_value(message).map_err(|_| "unknown_command"),
    )
}

async fn write(stream: &mut (impl AsyncWrite + Unpin), line: &str) -> io::Result<()> {
    tokio::time::timeout(WRITE_TIME, async {
        stream.write_all(line.as_bytes()).await?;
        stream.flush().await
    })
    .await?
}

/// Talks with one program until it leaves.
async fn client(
    stream: impl AsyncRead + AsyncWrite,
    mut state: watch::Receiver<String>,
    requests: mpsc::Sender<Request>,
) -> io::Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let now = state.borrow_and_update().clone();
    write(&mut writer, &now).await?;
    let mut read = Vec::with_capacity(512);
    loop {
        tokio::select! {
            changed = state.changed() => {
                if changed.is_err() {
                    return Ok(());
                }
                let now = state.borrow_and_update().clone();
                write(&mut writer, &now).await?;
                continue;
            }
            got = reader.read_buf(&mut read) => {
                if got? == 0 {
                    return Ok(());
                }
            }
        }
        while let Some(end) = read.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = read.drain(..=end).collect();
            if line.len() > LONGEST {
                return too_long(&mut writer).await;
            }
            if line.trim_ascii().is_empty() {
                continue;
            }
            let (id, command) = read_command(&line);
            let answer = match command {
                Ok(command) => ask(&requests, command).await,
                Err(error) => Answer::Refused(error),
            };
            write(&mut writer, &answer_line(&id, &answer)).await?;
        }
        if read.len() > LONGEST {
            return too_long(&mut writer).await;
        }
    }
}

async fn too_long(writer: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
    let answer = Answer::Refused("too_long");
    write(writer, &answer_line(&serde_json::Value::Null, &answer)).await
}

async fn ask(requests: &mpsc::Sender<Request>, command: Command) -> Answer {
    let (answer, answered) = oneshot::channel();
    let asked = async {
        requests.send(Request { command, answer }).await.ok()?;
        answered.await.ok()
    };
    tokio::time::timeout(ANSWER_TIME, asked)
        .await
        .ok()
        .flatten()
        .unwrap_or(Answer::Refused("busy"))
}

/// Everything a connection needs. Those over the limit are closed at once.
#[derive(Clone)]
struct Door {
    state: watch::Receiver<String>,
    requests: mpsc::Sender<Request>,
    places: Arc<Semaphore>,
}

impl Door {
    fn open(
        &self,
        clients: &mut tokio::task::JoinSet<()>,
        stream: impl AsyncRead + AsyncWrite + Send + 'static,
    ) {
        while clients.try_join_next().is_some() {}
        let Ok(place) = self.places.clone().try_acquire_owned() else {
            return;
        };
        let (state, requests) = (self.state.clone(), self.requests.clone());
        clients.spawn(async move {
            let _place = place;
            if let Err(error) = client(stream, state, requests).await {
                tracing::debug!(%error, "a program left the control channel");
            }
        });
    }
}

#[cfg(windows)]
#[cfg_attr(test, allow(dead_code))]
fn address() -> Option<String> {
    Some(crate::link_handler::user_pipe("apple-music-rust-control"))
}

/// In a folder that only the user can open.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[cfg_attr(test, allow(dead_code))]
fn address() -> Option<String> {
    let folder = if cfg!(target_os = "macos") {
        "TMPDIR"
    } else {
        "XDG_RUNTIME_DIR"
    };
    let folder = std::path::PathBuf::from(std::env::var_os(folder)?);
    let socket = folder.join("apple-music-rust-control.sock");
    (folder.is_absolute()).then(|| socket.to_str().map(str::to_owned))?
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn address() -> Option<String> {
    None
}

/// Serves until an error. Whoever drops it closes every connection.
#[cfg(windows)]
async fn serve(address: &str, door: &Door, ready: impl FnOnce()) -> io::Result<()> {
    use crate::link_handler::pipe_security::OwnerSecurityDescriptor;
    use tokio::net::windows::named_pipe::ServerOptions;

    let owner = OwnerSecurityDescriptor::current_user()?;
    let make = |first: bool| {
        let mut options = ServerOptions::new();
        options
            .first_pipe_instance(first)
            .reject_remote_clients(true);
        let mut attributes = owner.security_attributes();
        // SAFETY: `attributes` points to `owner`, which outlives the call.
        unsafe {
            options.create_with_security_attributes_raw(
                address,
                std::ptr::from_mut(&mut attributes).cast(),
            )
        }
    };
    let mut clients = tokio::task::JoinSet::new();
    // Fails when the name is taken, by another copy or by someone who pretends.
    let mut pipe = make(true)?;
    ready();
    loop {
        // One that connected and left before it was seen is an error of its own.
        let connected = pipe.connect().await.is_ok();
        let next = make(false)?;
        let client = std::mem::replace(&mut pipe, next);
        if connected {
            door.open(&mut clients, client);
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn serve(address: &str, door: &Door, ready: impl FnOnce()) -> io::Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    use tokio::net::{UnixListener, UnixStream};

    struct Socket<'a>(&'a str);
    impl Drop for Socket<'_> {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(self.0);
        }
    }

    // One left by a copy of the app that crashed.
    if let Ok(found) = std::fs::symlink_metadata(address) {
        if !found.file_type().is_socket() || UnixStream::connect(address).await.is_ok() {
            return Err(io::ErrorKind::AddrInUse.into());
        }
        std::fs::remove_file(address)?;
    }
    let mut clients = tokio::task::JoinSet::new();
    let listener = UnixListener::bind(address)?;
    let _socket = Socket(address);
    std::fs::set_permissions(address, std::fs::Permissions::from_mode(0o600))?;
    let owner = std::fs::symlink_metadata(address)?.uid();
    ready();
    loop {
        let (client, _) = listener.accept().await?;
        // Also whoever connected before the permissions were in place.
        if client.peer_cred().is_ok_and(|peer| peer.uid() == owner) {
            door.open(&mut clients, client);
        }
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
async fn serve(_address: &str, _door: &Door, _ready: impl FnOnce()) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The channel while it is open.
struct Running {
    shown: State,
    state: watch::Sender<String>,
    requests: mpsc::Receiver<Request>,
    /// Why it isn't open yet.
    error: Arc<Mutex<Option<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Running {
    fn new(address: Option<String>, shown: State, wake: Wake) -> Self {
        let (state, told) = watch::channel(shown.line());
        let (sender, requests) = mpsc::channel(MOST_CLIENTS);
        let error = Arc::new(Mutex::new(None));
        let said = error.clone();
        let task = tokio::spawn(async move {
            let (relay, mut relayed) = mpsc::channel(MOST_CLIENTS);
            let door = Door {
                state: told,
                requests: relay,
                places: Arc::new(Semaphore::new(MOST_CLIENTS)),
            };
            let Some(address) = address else {
                *said.lock() = Some(io::Error::from(io::ErrorKind::NotFound).to_string());
                return;
            };
            let served = async {
                loop {
                    let result = serve(&address, &door, || *said.lock() = None).await;
                    if let Err(error) = result {
                        tracing::info!(%error, "the control channel isn't open");
                        *said.lock() = Some(error.to_string());
                    }
                    tokio::time::sleep(AGAIN).await;
                }
            };
            // The app reads the commands at its own pace: each one wakes it.
            let passed = async {
                while let Some(request) = relayed.recv().await {
                    if sender.send(request).await.is_err() {
                        return;
                    }
                    if let Some(wake) = &wake {
                        wake();
                    }
                }
            };
            tokio::join!(served, passed);
        });
        Self {
            shown,
            state,
            requests,
            error,
            task,
        }
    }

    fn tell(&mut self, state: State) {
        if state != self.shown {
            self.state.send_replace(state.line());
            self.shown = state;
        }
    }
}

type Wake = Option<Arc<dyn Fn() + Send + Sync>>;

#[derive(Default)]
pub(crate) struct Control {
    running: Option<Running>,
    /// The error last shown in the settings.
    said: Option<String>,
    /// The tests never use the channel of the app.
    #[cfg(test)]
    address: Option<String>,
}

impl Control {
    pub fn error(&self) -> Option<String> {
        self.said.clone()
    }

    #[cfg(not(test))]
    fn address(&self) -> Option<String> {
        address()
    }

    #[cfg(test)]
    fn address(&self) -> Option<String> {
        self.address.clone()
    }
}

impl App {
    /// Follows the setting, tells what changed and does what was asked. Runs on
    /// every tick.
    pub(crate) fn poll_control(&mut self) -> Task<Message> {
        if !AVAILABLE || !self.services.config.lock().connect.local_programs {
            if self.control.running.take().is_some() {
                self.control.said = None;
            }
            return Task::none();
        }
        let state = State::of(self);
        if self.control.running.is_none() {
            let address = self.control.address();
            let wake = self.connect.waker.clone();
            self.control.running = Some(Running::new(address, state.clone(), wake));
        }
        let mut tasks = Vec::new();
        for _ in 0..MOST_CLIENTS {
            let request = self.control.running.as_mut();
            let Some(Ok(request)) = request.map(|running| running.requests.try_recv()) else {
                break;
            };
            // Given up on: what it asked must not happen later.
            if request.answer.is_closed() {
                continue;
            }
            let (answer, task) = self.control_command(request.command);
            let _ = request.answer.send(answer);
            tasks.push(task);
        }
        let state = if tasks.is_empty() {
            state
        } else {
            State::of(self)
        };
        if let Some(running) = &mut self.control.running {
            running.tell(state);
            let error = running.error.lock().clone();
            if error != self.control.said {
                self.control.said = error;
                self.connect.touch();
            }
        }
        Task::batch(tasks)
    }

    fn control_command(&mut self, command: Command) -> (Answer, Task<Message>) {
        match command {
            Command::SetFavourite { favourite, song } => {
                let playing = self.now.as_ref().map(|track| track.id.as_str());
                if playing.is_none() || song.is_some_and(|song| playing != Some(song.as_str())) {
                    return (Answer::Refused("not_playing"), Task::none());
                }
                let Some(track) = kept(self).cloned() else {
                    return (Answer::Refused("not_a_song"), Task::none());
                };
                let task = if self.favourite_ids.contains(&track.id.0) == favourite {
                    Task::none()
                } else {
                    self.update_collections(Message::ToggleFavourite(Box::new(track)))
                };
                (Answer::Done, task)
            }
            Command::Playlists => (Answer::Playlists(self.controlled_playlists()), Task::none()),
            Command::PlayPlaylist { playlist, shuffle } => {
                if !self.controlled_playlists().iter().any(|p| p.id == playlist) {
                    return (Answer::Refused("no_such_playlist"), Task::none());
                }
                (Answer::Done, self.request_playlist_play(playlist, shuffle))
            }
        }
    }

    /// The playlists of the sidebar, without the smart ones.
    fn controlled_playlists(&self) -> Vec<ListedPlaylist> {
        let here = self.visible_local_playlists().map(|playlist| {
            let id = crate::local_playlist_id(playlist.id);
            (id, playlist.name.clone())
        });
        let account = self.playlists.iter();
        let account = account.map(|playlist| (playlist.id.0.clone(), playlist.name.clone()));
        let mut seen = HashSet::new();
        here.chain(account)
            .filter(|(id, _)| seen.insert(id.clone()))
            .map(|(id, name)| ListedPlaylist { id, name })
            .collect()
    }
}

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
mod tests;
