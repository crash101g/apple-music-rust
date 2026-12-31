//! Persistent interface state, kept separate from Apple's credentials.
//!
//! The queue and its optional progress file contain no tokens or cookies.
//! Each is replaced atomically, with a shared ID to reject stale progress.

use std::path::{Path, PathBuf};

use am_audio::Transport;
use am_core::Track;
use serde::{Deserialize, Serialize};

use crate::{Repeat, Screen, StationPlayback};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionTransport {
    Idle,
    Playing,
    Paused,
    Ended,
}

impl From<Transport> for SessionTransport {
    fn from(transport: Transport) -> Self {
        match transport {
            Transport::Idle => Self::Idle,
            Transport::Playing => Self::Playing,
            Transport::Paused => Self::Paused,
            Transport::Ended => Self::Ended,
        }
    }
}

impl From<SessionTransport> for Transport {
    fn from(transport: SessionTransport) -> Self {
        match transport {
            SessionTransport::Idle => Self::Idle,
            SessionTransport::Playing => Self::Playing,
            SessionTransport::Paused => Self::Paused,
            SessionTransport::Ended => Self::Ended,
        }
    }
}

/// Stable keys for the sidebar, independent of the language of the labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSection {
    Library,
    Downloads,
    Stations,
    Playlists,
}

// The last page may belong to another login when the player next starts.
// Keep the session readable by builds without Smart Playlists, too.
fn saved_screen<S: serde::Serializer>(screen: &Screen, serializer: S) -> Result<S::Ok, S::Error> {
    match screen {
        Screen::SmartPlaylist(_) => Screen::Playlists.serialize(serializer),
        _ => screen.serialize(serializer),
    }
}

/// What the interface restores on the next start.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    /// Logical client size, in the same units used by rust-glass `Options`.
    pub window_size: Option<(f32, f32)>,
    /// Last visible page, restored together with the player.
    #[serde(serialize_with = "saved_screen")]
    pub screen: Screen,
    pub queue: Vec<Track>,
    pub queue_index: usize,
    pub current_track: Option<Track>,
    pub position_ms: u64,
    /// Links a small periodic playback checkpoint to this exact snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_id: Option<u64>,
    pub shuffle: bool,
    pub unshuffled: Option<Vec<Track>>,
    pub repeat: Repeat,
    pub transport: SessionTransport,
    /// Station continuation is restored with the queue, without credentials.
    pub(crate) station: Option<StationPlayback>,
    /// Album or playlist the queue was started from.
    pub queue_source: Option<String>,
    /// The songs added from this computer are not sent to the account.
    pub add_only_here: bool,
    pub collapsed_sections: std::collections::BTreeSet<SidebarSection>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            window_size: None,
            screen: Screen::Home,
            queue: Vec::new(),
            queue_index: 0,
            current_track: None,
            position_ms: 0,
            progress_id: None,
            shuffle: false,
            unshuffled: None,
            repeat: Repeat::Off,
            transport: SessionTransport::Idle,
            station: None,
            queue_source: None,
            add_only_here: false,
            collapsed_sections: Default::default(),
        }
    }
}

// A large or shuffled queue can be megabytes. The playhead changes every
// two seconds, even when the entire rest of the saved state stays the same.
#[derive(Serialize, Deserialize)]
struct Progress {
    id: u64,
    position_ms: u64,
    transport: SessionTransport,
}

impl SessionState {
    pub fn allow_checkpoints(&mut self) {
        self.progress_id = (self.queue.len() >= 100).then(rand::random);
    }

    fn restore_progress(&mut self, path: &Path) {
        let Some(id) = self.progress_id else { return };
        let Ok(file) = std::fs::File::open(path.with_extension("progress.json")) else {
            return;
        };
        if file.metadata().map_or(true, |data| data.len() > 1024) {
            return;
        }
        let Ok(saved) = serde_json::from_reader::<_, Progress>(std::io::BufReader::new(file))
        else {
            return;
        };
        if saved.id == id {
            self.position_ms = saved.position_ms;
            self.transport = saved.transport;
        }
    }

    /// Repairs values that could come from an edited or older state file.
    pub fn normalized(mut self) -> Self {
        self.window_size = window_size(self.window_size);
        self.queue_index = queue_index(self.queue_index, self.queue.len());
        self
    }
}

pub(super) fn queue_index(index: usize, len: usize) -> usize {
    index.min(len.saturating_sub(1))
}

pub(super) fn window_size(size: Option<(f32, f32)>) -> Option<(f32, f32)> {
    // Ignore transient native sizes below the minimum window dimensions.
    size.filter(|(width, height)| {
        width.is_finite()
            && height.is_finite()
            && (390.0..=16_384.0).contains(width)
            && (480.0..=16_384.0).contains(height)
    })
}

pub fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("ui-state.json")
}

/// Loads the last interface state. A missing or damaged file never prevents
/// the application from starting.
pub fn load(data_dir: &Path) -> SessionState {
    let path = state_path(data_dir);
    match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<SessionState>(&text) {
            Ok(mut state) => {
                state.restore_progress(&path);
                state.normalized()
            }
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "the UI state can't be read; using the defaults");
                SessionState::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => SessionState::default(),
        Err(error) => {
            tracing::warn!(path = %path.display(), %error, "UI state unavailable; using the defaults");
            SessionState::default()
        }
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&temporary, path).map_err(|error| error.to_string())
}

/// Saves a complete, normalized state. A crash after the rename and before
/// removing the old progress file is harmless because the IDs no longer match.
pub fn save(data_dir: &Path, state: &SessionState) -> Result<(), String> {
    let path = state_path(data_dir);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let body = serde_json::to_vec_pretty(state).map_err(|error| error.to_string())?;
    write(&path, &body)?;
    let _ = std::fs::remove_file(path.with_extension("progress.json"));
    Ok(())
}

pub fn checkpoint(data_dir: &Path, id: u64, position_ms: u64, transport: SessionTransport) -> bool {
    let base = state_path(data_dir);
    if !base.is_file() {
        return false;
    }
    let saved = Progress {
        id,
        position_ms,
        transport,
    };
    let Ok(bytes) = serde_json::to_vec(&saved) else {
        return false;
    };
    write(&base.with_extension("progress.json"), &bytes).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips_and_repairs_the_queue_index() {
        let state = SessionState {
            window_size: Some((1200.0, 800.0)),
            screen: Screen::Playlist("p.1".into()),
            queue_index: 99,
            collapsed_sections: [SidebarSection::Downloads, SidebarSection::Playlists].into(),
            position_ms: 42_000,
            transport: SessionTransport::Paused,
            ..Default::default()
        };
        let encoded = serde_json::to_string(&state).expect("serialize");
        let decoded: SessionState = serde_json::from_str(&encoded).expect("deserialize");
        let decoded = decoded.normalized();
        assert_eq!(decoded.window_size, state.window_size);
        assert_eq!(decoded.screen, state.screen);
        assert_eq!(decoded.collapsed_sections, state.collapsed_sections);
        assert_eq!(decoded.queue_index, 0);
        assert_eq!(decoded.position_ms, 42_000);
        assert_eq!(decoded.transport, SessionTransport::Paused);
    }

    #[test]
    fn invalid_window_dimensions_are_discarded() {
        let state = SessionState {
            window_size: Some((f32::NAN, 800.0)),
            ..Default::default()
        }
        .normalized();
        assert_eq!(state.window_size, None);
    }

    #[test]
    fn transient_tiny_window_dimensions_are_discarded() {
        let state = SessionState {
            window_size: Some((158.0, 26.0)),
            ..Default::default()
        }
        .normalized();
        assert_eq!(state.window_size, None);
    }

    #[test]
    fn old_state_defaults_the_screen_and_ignores_physical_size() {
        let decoded: SessionState = serde_json::from_str(
            r#"{"window_size":[800.0,600.0],"window_physical_size":[1600,1200]}"#,
        )
        .expect("old state");
        assert_eq!(decoded.window_size, Some((800.0, 600.0)));
        assert_eq!(decoded.screen, Screen::Home);
        assert!(decoded.collapsed_sections.is_empty());
    }

    #[test]
    fn pages_that_no_longer_exist_open_another_one() {
        for (old, page) in [("full_player", Screen::Home), ("devices", Screen::Settings)] {
            let text = format!(r#"{{"screen":"{old}","position_ms":42000}}"#);
            let state: SessionState = serde_json::from_str(&text).expect("old state");
            assert_eq!((state.screen, state.position_ms), (page, 42_000));
        }
    }

    #[test]
    fn only_matching_progress_can_update_a_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let path = state_path(folder).with_extension("progress.json");
        let state = SessionState {
            progress_id: Some(7),
            position_ms: 900,
            ..Default::default()
        };
        assert!(!checkpoint(folder, 7, 8100, SessionTransport::Playing));
        save(folder, &state).unwrap();
        assert!(checkpoint(folder, 6, 8100, SessionTransport::Playing));
        assert_eq!(load(folder), state);
        std::fs::write(&path, b"{").unwrap();
        assert_eq!(load(folder), state);
        let body = r#"{"id":7,"position_ms":8100,"transport":"playing"}"#;
        std::fs::write(&path, format!("{body:1025}")).unwrap();
        assert_eq!(load(folder), state);
        assert!(checkpoint(folder, 7, 8100, SessionTransport::Playing));
        let restored = load(folder);
        assert_eq!(restored.position_ms, 8100);
        assert_eq!(restored.transport, SessionTransport::Playing);
        save(folder, &SessionState::default()).unwrap();
        assert!(!path.exists());
        std::fs::write(path, body).unwrap();
        assert_eq!(load(folder), SessionState::default());
    }

    #[tokio::test]
    async fn autosave_keeps_the_queue_until_it_actually_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut services = crate::glass::preview_tests::services().await;
        let paths = &mut std::sync::Arc::get_mut(&mut services).unwrap().paths;
        paths.data_dir = dir.path().to_owned();
        paths.config_file = dir.path().join("config.toml");
        let (mut app, _) = crate::App::new(services.clone());
        let tick = |app: &mut crate::App| {
            app.last_session_save = None;
            app.save_session_state_if_changed();
        };
        let base = state_path(dir.path());
        let progress = base.with_extension("progress.json");
        app.queue = (0..100)
            .map(|i| crate::account_sync_tests::track(&i.to_string(), "Song", 45000))
            .collect();
        app.now = Some(app.queue[0].clone());
        app.unshuffled = Some(app.queue.clone());
        app.shuffle = true;
        tick(&mut app);
        let original = std::fs::read(&base).unwrap();
        app.window_size = Some((158.0, 26.0));
        tick(&mut app);
        assert!(app.last_session_save.is_some());
        assert!(!progress.exists());
        app.position_ms = 7000;
        app.transport = Transport::Paused;
        tick(&mut app);
        assert_eq!(std::fs::read(&base).unwrap(), original);
        assert!(progress.metadata().unwrap().len() < 128);
        assert_eq!(load(dir.path()).position_ms, 7000);

        app.queue.swap(1, 2);
        tick(&mut app);
        assert!(!progress.exists());
        assert_eq!(load(dir.path()).queue, app.queue);
        app.unshuffled.as_mut().unwrap()[8].title = "Edited".into();
        tick(&mut app);
        assert_eq!(load(dir.path()).unshuffled, app.unshuffled);
        app.screen = Screen::Playlist("p.1".into());
        tick(&mut app);
        assert_eq!(load(dir.path()).screen, app.screen);

        app.collapsed_sections.insert(SidebarSection::Downloads);
        tick(&mut app);
        assert_eq!(load(dir.path()).collapsed_sections, app.collapsed_sections);

        // A removed base or a failed checkpoint must fall back to a full save.
        std::fs::remove_file(&base).unwrap();
        app.position_ms = 9000;
        tick(&mut app);
        assert_eq!(load(dir.path()).position_ms, 9000);
        std::fs::create_dir(progress.with_extension("json.tmp")).unwrap();
        app.position_ms = 9500;
        tick(&mut app);
        assert_eq!(load(dir.path()).position_ms, 9500);
        std::fs::remove_dir(progress.with_extension("json.tmp")).unwrap();
        app.position_ms = 10000;
        tick(&mut app);
        assert!(progress.exists());
        app.position_ms = 10500;
        app.save_session_state();
        assert!(!progress.exists());
        assert_eq!(load(dir.path()), app.session_state().normalized());
        app.queue.truncate(3);
        app.unshuffled = None;
        app.shuffle = false;
        tick(&mut app);
        assert_eq!(load(dir.path()).progress_id, None);
        services.engine.shutdown();
    }

    #[test]
    fn transport_conversion_preserves_paused_state() {
        assert_eq!(Transport::from(SessionTransport::Paused), Transport::Paused);
        assert_eq!(
            SessionTransport::from(Transport::Playing),
            SessionTransport::Playing
        );
    }
}
