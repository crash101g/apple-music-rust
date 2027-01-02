//! Platform integration.
//!
//! Small and explicit: what the rest of the app needs to know about the machine it runs
//! on, plus a media-session hook that a future SMTC/MPRIS backend can implement without
//! the player learning about either.

pub mod secret;

use std::process::Stdio;
use std::sync::Arc;

use thiserror::Error;

/// Operating system family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Linux,
    MacOs,
    Android,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    pub os: Os,
    pub arch: &'static str,
    /// Whether the current desktop prefers a dark theme.
    pub dark_preferred: bool,
}

impl PlatformInfo {
    pub fn current() -> Self {
        let os = match std::env::consts::OS {
            "windows" => Os::Windows,
            "linux" => Os::Linux,
            "macos" => Os::MacOs,
            "android" => Os::Android,
            _ => Os::Other,
        };
        Self {
            os,
            arch: std::env::consts::ARCH,
            dark_preferred: true,
        }
    }

    /// Whether exclusive output is compiled for this target.
    pub fn supports_exclusive(&self) -> bool {
        matches!(self.os, Os::Windows | Os::Linux | Os::MacOs)
    }

    pub fn label(&self) -> String {
        format!("{:?} / {}", self.os, self.arch)
    }
}

/// One media-control message.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaUpdate {
    Track {
        title: String,
        artist: String,
        album: String,
        cover_url: Option<String>,
    },
    Position {
        position_ms: u64,
        duration_ms: Option<u64>,
    },
    Playing(bool),
    Stopped,
}

/// Receiver for media-session updates.
pub trait MediaControls: Send + Sync {
    fn push(&self, update: MediaUpdate);
    fn describe(&self) -> String;
}

/// Does nothing; the app always works without an OS media session.
#[derive(Debug, Default)]
pub struct NullMediaControls;

impl MediaControls for NullMediaControls {
    fn push(&self, _update: MediaUpdate) {
        tracing::trace!("media update (no backend)");
    }

    fn describe(&self) -> String {
        "none".to_string()
    }
}

/// Shared handle used by the player.
pub type MediaSink = Arc<dyn MediaControls>;

/// Opens a url in the system browser/association.
pub fn open_url(url: &str) -> Result<(), PlatformError> {
    let allowed = ["https://", "http://", "ms-settings:"];
    if !allowed.iter().any(|start| url.starts_with(start)) {
        return Err(PlatformError::Unsupported);
    }
    let child = match PlatformInfo::current().os {
        // Asked directly, without a shell that would read the address, and
        // without waiting for the browser to come up.
        Os::Windows => std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn(),
        Os::Linux => std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn(),
        Os::MacOs => std::process::Command::new("open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn(),
        Os::Android => return open_url_android(url),
        Os::Other => return Err(PlatformError::Unsupported),
    };
    let child = child?;
    // rundll32 says nothing about the browser.
    if cfg!(windows) {
        return Ok(());
    }
    opened(child)
}

#[cfg(target_os = "android")]
static ANDROID_ACTIVITY: std::sync::Mutex<Option<(usize, usize)>> = std::sync::Mutex::new(None);

/// Records the `(JavaVM*, MainActivity jobject)` pointers from `android_main`.
/// `ndk_context` holds the `Application` object under `android-activity` 0.6,
/// not the active `MainActivity` instance.
#[cfg(target_os = "android")]
pub fn set_android_activity(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) {
    *ANDROID_ACTIVITY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        Some((vm as usize, activity as usize));
}

/// Returns the `(JavaVM*, MainActivity jobject)` pointers registered by `android_main`.
#[cfg(target_os = "android")]
pub fn android_activity() -> Option<(*mut std::ffi::c_void, *mut std::ffi::c_void)> {
    let (vm, activity) = (*ANDROID_ACTIVITY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))?;
    Some((
        vm as *mut std::ffi::c_void,
        activity as *mut std::ffi::c_void,
    ))
}

#[cfg(target_os = "android")]
fn open_url_android(url: &str) -> Result<(), PlatformError> {
    use jni::objects::{JObject, JValue};
    use jni::JavaVM;

    let (vm_ptr, act_ptr) = android_activity().ok_or(PlatformError::Unsupported)?;
    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }
        .map_err(|e| PlatformError::Io(std::io::Error::other(e)))?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| PlatformError::Io(std::io::Error::other(e)))?;
    let activity = unsafe { JObject::from_raw(act_ptr.cast()) };
    let jurl = env
        .new_string(url)
        .map_err(|e| PlatformError::Io(std::io::Error::other(e)))?;
    let ok = env
        .call_method(
            &activity,
            "openUrl",
            "(Ljava/lang/String;)Z",
            &[JValue::Object(&jurl)],
        )
        .map_err(|e| {
            let _ = env.exception_clear();
            PlatformError::Io(std::io::Error::other(e))
        })?
        .z()
        .map_err(|e| PlatformError::Io(std::io::Error::other(e)))?;
    if ok {
        Ok(())
    } else {
        Err(PlatformError::Unsupported)
    }
}

#[cfg(not(target_os = "android"))]
fn open_url_android(_url: &str) -> Result<(), PlatformError> {
    Err(PlatformError::Unsupported)
}

/// Whether the program that opens an address or a folder has refused it. One
/// that goes on for longer has found what to open, and is left to itself.
fn opened(mut child: std::process::Child) -> Result<(), PlatformError> {
    const STEP: std::time::Duration = std::time::Duration::from_millis(20);
    for _ in 0..25 {
        match child.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(PlatformError::Exit(status.code().unwrap_or(-1))),
            None => std::thread::sleep(STEP),
        }
    }
    // Waited for elsewhere, so that it doesn't stay in the list of processes.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Selects a local file in Explorer or Finder. On Linux open its directory.
/// The file itself must never be launched through its default application.
pub fn reveal_file(path: &std::path::Path) -> Result<(), PlatformError> {
    let path = std::path::absolute(path)?;
    if !path.metadata()?.is_file() {
        return Err(PlatformError::Unsupported);
    }
    #[cfg(windows)]
    return select_in_explorer(&path);
    #[cfg(not(windows))]
    reveal_path(&path)
}

#[cfg(windows)]
fn select_in_explorer(path: &std::path::Path) -> Result<(), PlatformError> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the terminated path and the item stay alive for both shell
    // calls. Every successful COM initialization and allocation is balanced.
    unsafe {
        let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        if hr < 0 {
            return Err(PlatformError::Shell(hr));
        }
        let item = ILCreateFromPathW(wide.as_ptr());
        let result = if item.is_null() {
            Err(PlatformError::Unsupported)
        } else {
            // With zero children the shell selects the item in its parent.
            let hr = SHOpenFolderAndSelectItems(item, 0, null(), 0);
            ILFree(item);
            if hr < 0 {
                Err(PlatformError::Shell(hr))
            } else {
                Ok(())
            }
        };
        CoUninitialize();
        result
    }
}

/// Reveals a path in the file manager.
pub fn reveal_path(path: &std::path::Path) -> Result<(), PlatformError> {
    match PlatformInfo::current().os {
        Os::Windows => {
            // Explorer can reuse a window and return a nonzero exit code.
            std::process::Command::new("explorer").arg(path).status()?;
            Ok(())
        }
        Os::Linux => {
            let folder = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            let child = std::process::Command::new("xdg-open")
                .arg(folder)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            opened(child)
        }
        Os::MacOs => {
            let child = std::process::Command::new("open")
                .arg("-R")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            opened(child)
        }
        Os::Android | Os::Other => Err(PlatformError::Unsupported),
    }
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[cfg(windows)]
    #[error("Explorer failed ({0:#x})")]
    Shell(i32),
    #[error("unsupported on this platform")]
    Unsupported,
    #[error("process exited with {0}")]
    Exit(i32),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// Formats a duration as `m:ss`.
pub fn format_duration(ms: Option<u64>) -> String {
    match ms {
        None => "--:--".to_string(),
        Some(ms) => {
            let total = ms / 1000;
            format!("{}:{:02}", total / 60, total % 60)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revealing_a_missing_song_or_a_directory_does_not_open_it() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(reveal_file(root).is_err());
        assert!(reveal_file(&root.join("missing, song.flac")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_address_is_told_and_a_slow_program_is_not_waited_for() {
        let run = |command: &str| {
            let child = std::process::Command::new("sh")
                .args(["-c", command])
                .spawn();
            opened(child.expect("sh"))
        };
        assert!(run("exit 0").is_ok());
        assert!(matches!(run("exit 3"), Err(PlatformError::Exit(3))));
        let start = std::time::Instant::now();
        assert!(run("sleep 5").is_ok());
        assert!(start.elapsed() < std::time::Duration::from_secs(4));
    }

    #[test]
    fn platform_reports_an_os() {
        let info = PlatformInfo::current();
        assert!(matches!(
            info.os,
            Os::Windows | Os::Linux | Os::MacOs | Os::Android | Os::Other
        ));
        assert!(!info.label().is_empty());
    }

    #[test]
    fn duration_formatting_pads() {
        assert_eq!(format_duration(Some(65_000)), "1:05");
        assert_eq!(format_duration(Some(3_600_000)), "60:00");
        assert_eq!(format_duration(None), "--:--");
    }

    #[test]
    fn null_controls_describe_themselves() {
        let sink = NullMediaControls;
        sink.push(MediaUpdate::Stopped);
        assert_eq!(sink.describe(), "none");
    }
}

/// Whether the app may install its own updates on Android. If not, the settings where the listener
/// allows it are opened.
#[cfg(target_os = "android")]
pub fn may_install_android_package() -> bool {
    use jni::{objects::JObject, JavaVM};
    let Some((vm, activity)) = android_activity() else {
        return false;
    };
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm.cast()) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return false;
    };
    let activity = unsafe { JObject::from_raw(activity.cast()) };
    let answer = env
        .call_method(&activity, "mayInstallPackages", "()Z", &[])
        .and_then(|answer| answer.z());
    if answer.is_err() {
        let _ = env.exception_clear();
    }
    std::mem::forget(activity);
    answer.unwrap_or(false)
}

/// Lets Android install the package at `path` in the place of this app, and waits for it. It
/// returns only if that did not happen: with nothing when the listener did not want it.
#[cfg(target_os = "android")]
pub fn install_android_package(path: &std::path::Path) -> Option<String> {
    use jni::objects::{JObject, JString, JValue};
    use jni::JavaVM;
    let failed = || Some("Android".to_string());
    let Some((vm, activity)) = android_activity() else {
        return failed();
    };
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm.cast()) }) else {
        return failed();
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return failed();
    };
    let Ok(path) = env.new_string(path.to_string_lossy()) else {
        return failed();
    };
    let activity = unsafe { JObject::from_raw(activity.cast()) };
    let answer = env
        .call_method(
            &activity,
            "installPackage",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(&path)],
        )
        .and_then(|answer| answer.l());
    std::mem::forget(activity);
    let answer = match answer {
        Ok(answer) => JString::from(answer),
        Err(error) => {
            let _ = env.exception_clear();
            return Some(error.to_string());
        }
    };
    let answer: String = match env.get_string(&answer) {
        Ok(answer) => answer.into(),
        Err(error) => return Some(error.to_string()),
    };
    (answer != "cancelled").then_some(answer)
}

/// Closes the app on Android and ends its process. Returns at once.
#[cfg(target_os = "android")]
pub fn exit_android_app() {
    use jni::{objects::JObject, JavaVM};
    let Some((vm, activity)) = android_activity() else {
        return;
    };
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm.cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let activity = unsafe { JObject::from_raw(activity.cast()) };
    if env.call_method(&activity, "exitApp", "()V", &[]).is_err() {
        let _ = env.exception_clear();
    }
    std::mem::forget(activity);
}

/// Keep lyric reading visible while its Activity is in the foreground.
#[cfg(target_os = "android")]
pub fn keep_screen_awake(awake: bool) {
    use jni::{
        objects::{JObject, JValue},
        JavaVM,
    };
    let Some((vm, activity)) = android_activity() else {
        return;
    };
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm.cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let activity = unsafe { JObject::from_raw(activity.cast()) };
    let _ = env.call_method(
        &activity,
        "keepScreenAwake",
        "(Z)V",
        &[JValue::Bool(awake.into())],
    );
    std::mem::forget(activity);
}
