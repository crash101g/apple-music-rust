//! Android `MediaSession` and `PlaybackService` JNI bridge.
//!
//! Keeps `PlaybackService` updated with the current track metadata, cover URL,
//! playback state and position, and forwards media button / notification /
//! lock-screen commands into the UI dispatcher.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use jni::objects::{GlobalRef, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use parking_lot::Mutex;
use tokio::sync::mpsc::UnboundedSender;

use super::Shown;
use crate::Message;

const REFRESH: Duration = Duration::from_secs(5);

pub const CMD_PLAY: i32 = 1;
pub const CMD_PAUSE: i32 = 2;
pub const CMD_TOGGLE_PLAY: i32 = 3;
pub const CMD_NEXT: i32 = 4;
pub const CMD_PREVIOUS: i32 = 5;
pub const CMD_STOP: i32 = 6;

struct ServiceRef {
    vm: JavaVM,
    service: GlobalRef,
}

struct SessionState {
    shown: Option<Shown>,
    at: Instant,
    force_metadata: bool,
}

static SENDER: Mutex<Option<UnboundedSender<Message>>> = Mutex::new(None);
static SERVICE: Mutex<Option<ServiceRef>> = Mutex::new(None);
static SESSION: OnceLock<Mutex<SessionState>> = OnceLock::new();
static DUCKED: AtomicBool = AtomicBool::new(false);
static AIRPLAY: AtomicBool = AtomicBool::new(false);

fn session_state() -> &'static Mutex<SessionState> {
    SESSION.get_or_init(|| {
        Mutex::new(SessionState {
            shown: None,
            at: Instant::now(),
            force_metadata: true,
        })
    })
}

pub(crate) fn install_sender(send: UnboundedSender<Message>) {
    *SENDER.lock() = Some(send);
}

pub fn attach_service(env: &mut JNIEnv<'_>, service: JObject<'_>) {
    let Ok(vm) = env.get_java_vm() else {
        tracing::warn!("failed to get JavaVM from PlaybackService");
        return;
    };
    let Ok(global) = env.new_global_ref(service) else {
        tracing::warn!("failed to create GlobalRef for PlaybackService");
        return;
    };
    *SERVICE.lock() = Some(ServiceRef {
        vm,
        service: global,
    });
    set_airplay(AIRPLAY.load(Ordering::Acquire));
    // Re-push current metadata and playback state when the service attaches.
    session_state().lock().force_metadata = true;
}

/// Android hides what the speakers announce until an app asks for it.
pub(crate) fn search_speakers() {
    tell_service("searchSpeakers", "()V", &[]);
}

/// Whether the music goes to a speaker: the Wi-Fi then stays awake while it plays.
pub(crate) fn set_airplay(on: bool) {
    AIRPLAY.store(on, Ordering::Release);
    tell_service("setAirPlay", "(Z)V", &[JValue::Bool(on.into())]);
}

fn tell_service(method: &str, signature: &str, values: &[JValue<'_, '_>]) {
    let guard = SERVICE.lock();
    let Some(service) = guard.as_ref() else {
        return;
    };
    let Ok(mut env) = service.vm.attach_current_thread() else {
        return;
    };
    if let Err(error) = env.call_method(service.service.as_obj(), method, signature, values) {
        tracing::warn!(%error, method, "PlaybackService did not answer");
        let _ = env.exception_clear();
    }
}

pub fn detach_service() {
    *SERVICE.lock() = None;
}

pub fn handle_command(cmd: i32) {
    let msg = match cmd {
        CMD_PLAY => Message::Play,
        CMD_PAUSE | CMD_STOP => Message::Pause,
        CMD_TOGGLE_PLAY => Message::TogglePlay,
        CMD_NEXT => Message::Next,
        CMD_PREVIOUS => Message::Previous,
        _ => return,
    };
    if let Some(sender) = SENDER.lock().as_ref() {
        let _ = sender.send(msg);
    }
}

pub fn handle_seek(position_ms: i64) {
    if let Some(sender) = SENDER.lock().as_ref() {
        let _ = sender.send(Message::Seek(position_ms.max(0) as f32));
    }
}

pub fn set_ducked(ducked: bool) {
    DUCKED.store(ducked, Ordering::Release);
}

pub fn is_ducked() -> bool {
    DUCKED.load(Ordering::Acquire)
}

fn sync(shown: Option<Shown>) {
    let mut state = session_state().lock();
    let passed = state.at.elapsed();
    let force = state.force_metadata;
    let same = !force
        && match (&shown, &state.shown) {
            (Some(now), Some(before)) => {
                now.follows(before, passed.as_millis() as u64) && (passed < REFRESH || !now.playing)
            }
            (None, None) => true,
            _ => false,
        };
    if same {
        return;
    }

    let metadata_changed = force
        || match (&shown, &state.shown) {
            (Some(now), Some(before)) => {
                now.title != before.title
                    || now.artist != before.artist
                    || now.album != before.album
                    || now.cover != before.cover
                    || now.duration != before.duration
            }
            (Some(_), None) => true,
            _ => false,
        };

    state.shown.clone_from(&shown);
    state.at = Instant::now();
    state.force_metadata = false;
    drop(state);

    push_to_java(shown.as_ref(), metadata_changed);
}

fn push_to_java(shown: Option<&Shown>, metadata_changed: bool) {
    let guard = SERVICE.lock();
    let Some(service) = guard.as_ref() else {
        return;
    };
    let Ok(mut env) = service.vm.attach_current_thread() else {
        return;
    };
    let obj = service.service.as_obj();

    let Some(shown) = shown else {
        if let Err(error) = env.call_method(obj, "clearSession", "()V", &[]) {
            tracing::debug!(%error, "PlaybackService.clearSession failed");
            let _ = env.exception_clear();
        }
        return;
    };

    if metadata_changed {
        let result: Result<(), jni::errors::Error> = (|| {
            let title = env.new_string(&shown.title)?;
            let artist = env.new_string(&shown.artist)?;
            let album = env.new_string(&shown.album)?;
            let cover = env.new_string(shown.cover.as_deref().unwrap_or(""))?;
            let duration = i64::try_from(shown.duration).unwrap_or(0);
            env.call_method(
                obj,
                "updateMetadata",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V",
                &[
                    JValue::Object(&title),
                    JValue::Object(&artist),
                    JValue::Object(&album),
                    JValue::Object(&cover),
                    JValue::Long(duration),
                ],
            )?;
            Ok(())
        })();
        if let Err(error) = result {
            tracing::debug!(%error, "PlaybackService.updateMetadata failed");
            let _ = env.exception_clear();
        }
    }

    let position = i64::try_from(shown.position.min(shown.duration)).unwrap_or(0);
    let duration = i64::try_from(shown.duration).unwrap_or(0);
    let playing = jni::sys::jboolean::from(shown.playing);
    if let Err(error) = env.call_method(
        obj,
        "updatePlaybackState",
        "(ZJJF)V",
        &[
            JValue::Bool(playing),
            JValue::Long(position),
            JValue::Long(duration),
            JValue::Float(shown.speed),
        ],
    ) {
        tracing::debug!(%error, "PlaybackService.updatePlaybackState failed");
        let _ = env.exception_clear();
    }
}

pub(crate) fn install(
    _window: &rust_glass::winit::window::Window,
    _send: impl Fn(Message) + Send + Sync + 'static,
) {
    // Command routing on Android is registered per-session via install_sender.
}

pub(crate) fn sync_app(app: &crate::App) {
    sync(Shown::of(app));
}
