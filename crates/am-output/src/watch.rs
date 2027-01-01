//! Tells when the system changes its default output, for a stream that stays on the
//! device it was opened on.
//!
//! | System | Who tells it |
//! |---|---|
//! | Windows | `IMMNotificationClient` |
//! | Linux, exclusive | `pw-metadata` with PipeWire, `pactl` with PulseAudio |
//! | Linux, shared | nobody: the sound server moves the stream by itself |
//! | macOS, shared | nobody yet: it is asked twice a second |
//! | macOS, exclusive | nobody: a Mac gives itself another default while a device is ours |

use std::sync::mpsc::{Receiver, Sender};

use crate::OpenMode;

/// The default output of the system, if there is one. It is only to be compared with
/// another: it is not a key to open the device with.
type Output = Option<String>;

/// Listens until it is dropped.
pub struct DefaultWatch {
    told: Receiver<Output>,
    _source: system::Source,
}

impl DefaultWatch {
    /// Listens for a stream opened in `mode`, if it has to be moved by hand. The first
    /// answer is the default output of now.
    pub fn start(mode: OpenMode) -> Option<Self> {
        let (tell, told) = std::sync::mpsc::channel();
        let source = system::listen(mode, tell)?;
        Some(Self {
            told,
            _source: source,
        })
    }

    /// The last answer since the one before, without waiting.
    pub fn latest(&self) -> Option<Option<String>> {
        self.told.try_iter().last()
    }
}

#[cfg(windows)]
mod system {
    use windows::core::{implement, PCWSTR};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
        IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

    use super::{OpenMode, Output, Sender};
    use crate::wasapi::{default_id, keep_com_running};

    /// Called by Windows on threads of its own: it must neither wait nor call back.
    #[implement(IMMNotificationClient)]
    struct Listener(Sender<Output>);

    #[allow(non_snake_case)]
    impl IMMNotificationClient_Impl for Listener_Impl {
        fn OnDefaultDeviceChanged(
            &self,
            flow: EDataFlow,
            role: ERole,
            id: &PCWSTR,
        ) -> windows::core::Result<()> {
            if flow == eRender && role == eConsole {
                // SAFETY: Windows lends a whole string, or nothing without any device.
                let id = (!id.is_null()).then(|| unsafe { id.to_string() }.ok());
                let _ = self.0.send(id.flatten());
            }
            Ok(())
        }

        fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
            Ok(())
        }

        fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }

        fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
            Ok(())
        }

        fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
            Ok(())
        }
    }

    pub struct Source {
        devices: IMMDeviceEnumerator,
        listener: IMMNotificationClient,
    }

    impl Drop for Source {
        fn drop(&mut self) {
            // SAFETY: the same listener that was registered.
            let _ = unsafe {
                self.devices
                    .UnregisterEndpointNotificationCallback(&self.listener)
            };
        }
    }

    pub fn listen(_mode: OpenMode, tell: Sender<Output>) -> Option<Source> {
        keep_com_running();
        let listener: IMMNotificationClient = Listener(tell.clone()).into();
        // SAFETY: COM runs for the whole program, and `Source` keeps both alive.
        let registered = unsafe {
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).and_then(
                |devices: IMMDeviceEnumerator| {
                    devices.RegisterEndpointNotificationCallback(&listener)?;
                    Ok(devices)
                },
            )
        };
        match registered {
            Ok(devices) => {
                let _ = tell.send(default_id());
                Some(Source { devices, listener })
            }
            Err(error) => {
                tracing::warn!(%error, "the default output can't be watched");
                None
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::CommandExt;
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    use super::{OpenMode, Output, Sender};

    /// What the user chose. The default output of PipeWire is another thing: it changes
    /// as soon as we take the card.
    const CHOSEN: &str = "default.configured.audio.sink";
    /// How long a sound server that ended has to start again.
    const RESTART: Duration = Duration::from_secs(2);

    /// The program that is listening, for who has to end it.
    #[derive(Default)]
    struct Listening {
        child: Option<Child>,
        over: bool,
    }

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Listening>>);

    pub struct Source(Shared);

    impl Drop for Source {
        fn drop(&mut self) {
            let mut listening = self.0.lock();
            listening.over = true;
            if let Some(mut child) = listening.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    impl Shared {
        fn lock(&self) -> MutexGuard<'_, Listening> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }

        fn start(&self, program: &str, args: &[&str]) -> Option<ChildStdout> {
            let mut listening = self.lock();
            if listening.over {
                return None;
            }
            let mut command = command(program, args);
            // SAFETY: a single system call, allowed between fork and exec. The program
            // ends with the thread that started it, even if we crash.
            unsafe {
                command.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                })
            };
            let mut child = command.stdout(Stdio::piped()).spawn().ok()?;
            let out = child.stdout.take();
            listening.child = Some(child);
            out
        }

        /// Gives each line of `program` to `heard`, until it ends.
        fn follow(&self, program: &str, args: &[&str], mut heard: impl FnMut(&str)) {
            let Some(out) = self.start(program, args) else {
                return;
            };
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                heard(&line);
            }
            if let Some(mut child) = self.lock().child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn command(program: &str, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn run(program: &str, args: &[&str]) -> Option<String> {
        let out = command(program, args).output().ok()?;
        let text = out.status.success().then_some(out.stdout)?;
        String::from_utf8(text).ok()
    }

    pub fn listen(mode: OpenMode, tell: Sender<Output>) -> Option<Source> {
        if mode == OpenMode::Shared {
            return None;
        }
        let shared = Shared::default();
        let source = Source(shared.clone());
        let thread = std::thread::Builder::new().name("audio-default".into());
        let started = thread.spawn(move || {
            while pipewire(&shared, &tell) || pulseaudio(&shared, &tell) {
                std::thread::sleep(RESTART);
                if shared.lock().over {
                    break;
                }
            }
        });
        if let Err(error) = started {
            tracing::warn!(%error, "the default output can't be watched");
            return None;
        }
        Some(source)
    }

    /// Listens to PipeWire until it ends. `false` when it is not there.
    fn pipewire(shared: &Shared, tell: &Sender<Output>) -> bool {
        // Asked first by itself: listening says nothing when nothing was ever chosen.
        let Some(now) = run("pw-metadata", &["-n", "default", "0", CHOSEN]) else {
            return false;
        };
        if !now.contains("metadata") {
            return false;
        }
        let _ = tell.send(now.lines().find_map(chosen).flatten());
        let args = ["-m", "-n", "default", "0", CHOSEN];
        shared.follow("pw-metadata", &args, |line| {
            if let Some(output) = chosen(line) {
                let _ = tell.send(output);
            }
        });
        true
    }

    /// The choice in a line of `pw-metadata`, if it is about that.
    fn chosen(line: &str) -> Option<Output> {
        let is_it = line.contains(&format!("key:'{CHOSEN}'"));
        if is_it && line.starts_with("remove:") {
            return Some(None);
        }
        let (_, value) = line.split_once(" value:'").filter(|_| is_it)?;
        let (value, _) = value.rsplit_once("' type:'")?;
        Some(Some(value.to_string()))
    }

    /// Listens to PulseAudio until it ends. `false` when it is not there. PipeWire
    /// answers in its place too, but tells its own default output and not the choice.
    fn pulseaudio(shared: &Shared, tell: &Sender<Output>) -> bool {
        let ask = || run("pactl", &["info"]).filter(|info| !info.contains("PipeWire"));
        let Some(info) = ask() else {
            return false;
        };
        let _ = tell.send(default_sink(&info));
        shared.follow("pactl", &["subscribe"], |line| {
            if line.contains(" on server") {
                if let Some(info) = ask() {
                    let _ = tell.send(default_sink(&info));
                }
            }
        });
        true
    }

    fn default_sink(info: &str) -> Output {
        let mut lines = info.lines();
        let name = lines.find_map(|line| line.trim().strip_prefix("Default Sink: "))?;
        Some(name.to_string())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_the_choice_of_the_user_is_heard() {
            let line = "update: id:0 key:'default.configured.audio.sink' \
                        value:'{\"name\":\"dac\"}' type:'Spa:String:JSON'";
            assert_eq!(chosen(line), Some(Some("{\"name\":\"dac\"}".into())));
            // This one changes when we take the card.
            assert_eq!(chosen(&line.replace("configured.", "")), None);
            let removed = "remove: id:0 key:'default.configured.audio.sink'";
            assert_eq!(chosen(removed), Some(None));
            assert_eq!(chosen("Found \"default\" metadata 31"), None);
        }

        #[test]
        fn the_default_sink_of_pulseaudio_is_found() {
            let info = "Server Name: pulseaudio\nDefault Sink: dac\nDefault Source: mic\n";
            assert_eq!(default_sink(info), Some("dac".into()));
            assert_eq!(default_sink("Server Name: pulseaudio\n"), None);
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::time::Duration;

    use super::{OpenMode, Output, Sender};

    const EVERY: Duration = Duration::from_millis(500);

    /// The thread ends by itself once nobody hears it.
    pub struct Source;

    pub fn listen(mode: OpenMode, tell: Sender<Output>) -> Option<Source> {
        if mode == OpenMode::Exclusive {
            return None;
        }
        let thread = std::thread::Builder::new().name("audio-default".into());
        let started = thread.spawn(move || {
            while tell.send(crate::shared::default_key()).is_ok() {
                std::thread::sleep(EVERY);
            }
        });
        started.ok().map(|_| Source)
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod system {
    use super::{OpenMode, Output, Sender};

    pub struct Source;

    pub fn listen(_mode: OpenMode, _tell: Sender<Output>) -> Option<Source> {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an audio device"]
    fn the_default_output_of_now_is_told_first() {
        for mode in [OpenMode::Shared, OpenMode::Exclusive] {
            let watch = DefaultWatch::start(mode).expect("watch");
            let now = watch.latest().flatten().expect("an output");
            assert_eq!(Some(now), crate::wasapi::default_id());
            assert_eq!(watch.latest(), None);
        }
    }
}
