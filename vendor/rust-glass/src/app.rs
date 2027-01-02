//! Window host: event loop, surface, clipboard, input method and the bridge
//! to screen readers. Draws only when something changes; an idle window uses
//! no CPU or GPU time.

use std::collections::VecDeque;
use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::Theme as WinitTheme;
use winit::window::{CursorIcon, Window, WindowId, WindowLevel};

use crate::remote_pointer::Stroke;
use crate::color::Color;
use crate::clipboard::Clipboard;
use crate::context::{Context, Cursor, HostCommand, Waker};
use crate::geometry::{Rect, Vec2, vec2};
pub use crate::gpu::{FrameStats, Quality};
use crate::gpu::{Gpu, Renderer};
use crate::input::{Event, Key, Modifiers, SideButton};

/// Timings of recent frames, passed to [`App::update`].
///
/// `ui_ms`, `encode_ms`, `interval_ms` and `gpu.gpu_ms` are smoothed over
/// many frames, which suits a readout. To find a hitch, look at [`Self::last`]
/// and [`Self::peak`], or set the environment variable `RUST_GLASS_TRACE` to a
/// file name to have every frame written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameInfo {
    /// Time spent in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time spent sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// What the renderer did.
    pub gpu: FrameStats,
    /// Time between frames while animating, in milliseconds.
    pub interval_ms: f32,
    /// The last frame, not smoothed.
    pub last: FrameTimes,
    /// The slowest values of the frames in the last two seconds.
    pub peak: FrameTimes,
}

/// Timings of one frame, or the largest of several. See [`FrameInfo`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTimes {
    /// Time in UI code and building the draw list, in milliseconds.
    pub ui_ms: f32,
    /// Time sending the frame to the GPU, in milliseconds.
    pub encode_ms: f32,
    /// GPU time in milliseconds, where the GPU can measure it. The GPU
    /// reports it a frame or two late.
    pub gpu_ms: Option<f32>,
    /// Time since the frame before, in milliseconds. 0 after an idle gap.
    pub interval_ms: f32,
}

impl FrameTimes {
    fn max(self, o: FrameTimes) -> FrameTimes {
        FrameTimes {
            ui_ms: self.ui_ms.max(o.ui_ms),
            encode_ms: self.encode_ms.max(o.encode_ms),
            gpu_ms: match (self.gpu_ms, o.gpu_ms) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            },
            interval_ms: self.interval_ms.max(o.interval_ms),
        }
    }
}

/// The largest timings of the last two seconds.
#[derive(Default)]
pub(crate) struct Peaks(VecDeque<(f64, FrameTimes)>);

impl Peaks {
    pub(crate) fn add(&mut self, time: f64, t: FrameTimes) -> FrameTimes {
        self.0.push_back((time, t));
        while self.0.front().is_some_and(|(at, _)| time - at > 2.0) {
            self.0.pop_front();
        }
        self.0.iter().fold(FrameTimes::default(), |m, (_, t)| m.max(*t))
    }
}

/// Your application. [`run`] calls it to draw each frame.
pub trait App {
    /// Called once, before the first frame. Load images here.
    fn setup(&mut self, _ctx: &mut Context) {}
    /// Called when the GPU was reset, for example by a driver update. The
    /// window goes on by itself, but images added with
    /// [`Context::add_image`] are gone: add them again and use the new ids.
    fn images_lost(&mut self, _ctx: &mut Context) {}
    /// Describes the whole interface for this frame. Runs only when something
    /// changed or an animation is running.
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo);
    /// Called when a file is dropped on the window.
    fn file_dropped(&mut self, _ctx: &mut Context, _path: &std::path::Path) {}
    /// Called when the user closes the window. Return `false` to keep the
    /// app running, for example after hiding the window with
    /// [`Context::hide_window`] to keep it in the tray.
    fn close_requested(&mut self, _ctx: &mut Context) -> bool {
        true
    }
    /// Called once with the window, after it is created and before it is
    /// shown. It gives the platform handle for calls rust-glass does not make
    /// itself, through `winit::raw_window_handle::HasWindowHandle`.
    fn window_created(&mut self, _window: &winit::window::Window) {}
    /// A non-owning handle for native window changes requested by the UI.
    fn window_attached(&mut self, _window: std::sync::Weak<Window>) {}
    /// Called after the native client size or the display scale changes.
    fn window_resized(&mut self, _window: &winit::window::Window) {}
    /// Called when the window becomes hidden, minimized, occluded, or visible
    /// again. Apps can stop decoders and other work that does not need a frame.
    fn window_visibility_changed(&mut self, _ctx: &mut Context, _visible: bool) {}
    /// Called when the window was minimized, by the app or by the system.
    /// [`Context::hide_window`] takes it out of the task bar too.
    fn window_minimized(&mut self, _ctx: &mut Context) {}
    /// Called on the thread of the window after each [`Waker::wake`], also
    /// while the window is hidden and no frame is drawn.
    fn woken(&mut self, _ctx: &mut Context) {}
}

/// An image for the window and the task bar, in RGBA order with 8 bits per
/// channel.
#[derive(Clone, Debug)]
pub struct WindowIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The pixels, row by row.
    pub rgba: Vec<u8>,
}

/// Settings of the window opened by [`run`].
#[derive(Clone, Debug)]
pub struct Options {
    /// Window title.
    pub title: String,
    /// Name of the app's `.desktop` file, without the extension. Linux only: the
    /// desktop finds the name and the icon of the window with it.
    pub app_id: Option<String>,
    /// Initial size in points. The window is made smaller if the screen is.
    pub size: (f32, f32),
    /// Whether the native title bar and border are shown.
    pub decorations: bool,
    /// The content fills the whole window and the app draws its own title bar
    /// and window buttons, while the window keeps its native frame, corners
    /// and shadow. macOS only, with `decorations`.
    pub content_under_title_bar: bool,
    /// Reduce the initial size when it does not fit the current monitor.
    /// The window is centered either way.
    pub shrink_to_fit: bool,
    /// Smallest size in points. `None`, the default, takes it from the
    /// content: the smallest window that keeps every panel and region at
    /// the size its content needs, see [`Context::min_window_size`].
    pub min_size: Option<(f32, f32)>,
    /// Wait for the display refresh before showing a frame.
    pub vsync: bool,
    /// Optional upper bound on delivered frames per second.
    pub max_fps: Option<u32>,
    /// Prefer the integrated GPU on machines with two.
    pub low_power: bool,
    /// Show the window once the first frame is ready. With `false` the app
    /// starts hidden and shows it with [`Context::show_window`].
    pub visible: bool,
    /// Icon of the window and the task bar. Windows and X11 only.
    pub icon: Option<WindowIcon>,
    /// The title bar follows [`Theme::dark`](crate::Theme::dark): a dark
    /// title bar on a dark theme.
    pub title_bar_follows_theme: bool,
    /// Title bar background for the light and the dark theme. Windows 11
    /// only; elsewhere the system draws the title bar.
    pub title_bar_colors: Option<[Color; 2]>,
    /// Lets the desktop show through pixels the frame leaves transparent.
    /// Needed to round a window that draws its own frame.
    pub transparent: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            title: "rust-glass".into(),
            app_id: None,
            size: (1180.0, 780.0),
            decorations: true,
            content_under_title_bar: false,
            shrink_to_fit: true,
            min_size: None,
            vsync: true,
            max_fps: None,
            low_power: true,
            visible: true,
            icon: None,
            title_bar_follows_theme: true,
            title_bar_colors: None,
            transparent: false,
        }
    }
}

/// Events sent to the event loop from other threads.
#[derive(Debug)]
pub(crate) enum HostEvent {
    Access(accesskit_winit::Event),
    Wake,
}

impl From<accesskit_winit::Event> for HostEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        HostEvent::Access(e)
    }
}

/// Writes frames to the file named by `RUST_GLASS_TRACE`.
struct Trace {
    out: std::io::BufWriter<std::fs::File>,
    /// First input since the last frame, and what it was.
    input: Option<(Instant, &'static str)>,
}

impl Trace {
    fn open() -> Option<Self> {
        let path = std::env::var_os("RUST_GLASS_TRACE")?;
        match std::fs::File::create(&path) {
            Ok(f) => Some(Trace { out: std::io::BufWriter::new(f), input: None }),
            Err(e) => {
                log::warn!("cannot write the trace to {}: {e}", path.to_string_lossy());
                None
            }
        }
    }
}

/// Runs one frame of UI code, again when sizes were guessed.
pub(crate) fn run_ui(
    ctx: &mut Context,
    app: &mut dyn App,
    info: &FrameInfo,
    size: crate::geometry::Vec2,
    ppp: f32,
    time: f64,
    events: &[Event],
    square: bool,
) {
    ctx.begin_frame(size, ppp, time, events);
    app.update(ctx, info);
    if square {
        ctx.window_corner = 0.0;
    }
    ctx.end_frame();
    let mut tries = 0;
    while ctx.wants_relayout() && tries < 3 {
        tries += 1;
        ctx.begin_frame(size, ppp, time, &[]);
        app.update(ctx, info);
        if square {
            ctx.window_corner = 0.0;
        }
        ctx.end_frame();
    }
    if ctx.wants_relayout() {
        ctx.request_repaint();
    }
}

struct Live {
    window: Arc<Window>,
    /// `None` only while a lost device is replaced.
    graphics: Option<Graphics>,
    /// How often in a row a new device could not be made.
    failed: u32,
    cursor: Cursor,
    access: accesskit_winit::Adapter,
    /// Caret rectangle given to the input method, `None` while no field has focus.
    ime: Option<Rect>,
    #[cfg(target_os = "android")]
    ime_kind: crate::context::TypedKind,
    /// The touch that moves the pointer. Other fingers do nothing.
    finger: Option<u64>,
}

/// What is drawn with: gone as a whole when the graphics device is lost.
struct Graphics {
    gpu: Gpu,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    /// Whether the surface composites the pixels the frame leaves clear.
    transparent: bool,
}

/// Alpha mode for a transparent window. `None` when the surface only draws
/// opaque pixels, including when it offers `Auto` and nothing else.
fn transparent_alpha_mode(modes: &[wgpu::CompositeAlphaMode]) -> Option<wgpu::CompositeAlphaMode> {
    [wgpu::CompositeAlphaMode::PreMultiplied, wgpu::CompositeAlphaMode::PostMultiplied]
        .into_iter()
        .find(|mode| modes.contains(mode))
}

impl Graphics {
    fn new(window: &Arc<Window>, o: &Options) -> Result<Self, String> {
        let cards = Gpu::cards();
        let surface = cards.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let gpu = Gpu::new(cards, Some(&surface), o.low_power)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or(caps.formats.first().copied())
            .ok_or("the surface is not supported by the adapter")?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the surface is not supported by the adapter")?;
        config.format = format;
        let mut transparent = false;
        if o.transparent {
            if let Some(mode) = transparent_alpha_mode(&caps.alpha_modes) {
                config.alpha_mode = mode;
                transparent = true;
            } else {
                // Auto would leave the default in place, and the compositor
                // would then ignore the alpha the corner shader writes.
                config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
                log::warn!("this display cannot show a transparent window");
            }
        }
        config.present_mode = if o.vsync {
            // Wayland asks for each frame when the monitor is ready for it (see
            // `pre_present_notify`), so nothing has to wait. X11 doesn't: there the
            // wait is what keeps frames at the refresh rate.
            if on_wayland(window) && caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                wgpu::PresentMode::Mailbox
            } else {
                wgpu::PresentMode::AutoVsync
            }
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        config.desired_maximum_frame_latency = 1;
        surface.configure(&gpu.device, &config);
        let premultiplied = config.alpha_mode != wgpu::CompositeAlphaMode::PostMultiplied;
        let renderer = Renderer::new(&gpu, format, premultiplied);
        log::info!("rendering on {}", gpu.describe());
        Ok(Self { gpu, surface, config, renderer, transparent })
    }
}

/// The most lines drawn on a TV, which scales them up to its own. The GPU of most TVs is made to
/// show films: at 1080 lines or more it can't follow a page that scrolls.
#[cfg(target_os = "android")]
const TV_LINES: u32 = 720;

struct Host<A: App> {
    app: A,
    ctx: Context,
    options: Options,
    live: Option<Live>,
    proxy: EventLoopProxy<HostEvent>,
    events: Vec<Event>,
    // Key events can arrive before the UI consumes the next frame of events.
    modifiers: Modifiers,
    start: Instant,
    last: Instant,
    next_frame: Option<Instant>,
    info: FrameInfo,
    clipboard: Option<Clipboard>,
    redraw: bool,
    was_animating: bool,
    error: Option<String>,
    /// When the app asked for a frame with `request_repaint_after`.
    wake_at: Option<Instant>,
    peaks: Peaks,
    trace: Option<Trace>,
    window_dark: Option<bool>,
    /// Native occlusion and explicit tray hiding suspend rendering.
    occluded: bool,
    hidden: bool,
    minimized: bool,
    /// The app already knows that the window is minimized.
    minimized_told: bool,
    /// What the desktop forgets about a hidden window. Linux only.
    placed: Option<Placed>,
    suspended: bool,
    /// Android has taken the surface of the window away.
    surface_taken: bool,
    /// Native size before the asynchronous initial resize and its requested target.
    initial_window_size: Option<(PhysicalSize<u32>, PhysicalSize<u32>)>,
    /// Keep the native window hidden until that initial resize has arrived.
    show_pending: bool,
    /// Fallback deadline so a tiling WM that ignores resize requests cannot keep the window hidden forever.
    show_deadline: Option<Instant>,
    /// The minimum size last given to the window, from the content.
    min_applied: Option<Vec2>,
    /// Saved window geometry while in mini player mode.
    normal_window: Option<(LogicalSize<f32>, Placed)>,
    /// The window before it was made small.
    before_mini: Option<Spot>,
    /// Where the small window was last.
    mini_at: Option<LogicalPosition<f64>>,
}

/// A size and a place on the desktop, in points.
struct Spot {
    size: LogicalSize<f64>,
    position: Option<LogicalPosition<f64>>,
}

/// How a hidden window was on screen.
struct Placed {
    /// Not on Wayland, which doesn't tell.
    position: Option<PhysicalPosition<i32>>,
    maximized: bool,
    fullscreen: bool,
}

#[cfg(target_os = "android")]
static ANDROID_APP: std::sync::Mutex<Option<winit::platform::android::activity::AndroidApp>> =
    std::sync::Mutex::new(None);

#[cfg(target_os = "android")]
#[derive(Debug, Clone)]
enum AndroidImeInput {
    Text(String),
    Key(Key),
}

#[cfg(target_os = "android")]
static ANDROID_IME_QUEUE: std::sync::Mutex<Vec<AndroidImeInput>> = std::sync::Mutex::new(Vec::new());

#[cfg(target_os = "android")]
static ANDROID_PROXY: std::sync::Mutex<Option<EventLoopProxy<HostEvent>>> =
    std::sync::Mutex::new(None);

/// How many pixels of the bottom of the window the keyboard covers.
#[cfg(target_os = "android")]
static ANDROID_KEYBOARD_COVER: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Android showed, hid or resized its keyboard.
#[cfg(target_os = "android")]
pub fn android_keyboard_cover(pixels: i32) {
    ANDROID_KEYBOARD_COVER.store(pixels.max(0), std::sync::atomic::Ordering::Relaxed);
    if let Some(proxy) = ANDROID_PROXY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        let _ = proxy.send_event(HostEvent::Wake);
    }
}

/// Enqueues committed soft-keyboard text from Android `InputConnection`.
#[cfg(target_os = "android")]
pub fn android_commit_text(text: String) {
    if text.is_empty() {
        return;
    }
    ANDROID_IME_QUEUE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(AndroidImeInput::Text(text));
    if let Some(proxy) = ANDROID_PROXY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        let _ = proxy.send_event(HostEvent::Wake);
    }
}

/// Enqueues a soft-keyboard key event (e.g. Backspace=67, Enter=66) from Android.
#[cfg(target_os = "android")]
pub fn android_ime_key(keycode: i32) {
    let key = match keycode {
        67 => Key::Backspace,
        66 => Key::Enter,
        61 => Key::Tab,
        112 => Key::Delete,
        _ => return,
    };
    ANDROID_IME_QUEUE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(AndroidImeInput::Key(key));
    if let Some(proxy) = ANDROID_PROXY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        let _ = proxy.send_event(HostEvent::Wake);
    }
}

/// Returns the `(JavaVM*, activity jobject)` for the current Android `MainActivity`.
#[cfg(target_os = "android")]
pub(crate) fn android_activity() -> Option<(*mut std::ffi::c_void, *mut std::ffi::c_void)> {
    let app = ANDROID_APP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()?;
    Some((app.vm_as_ptr(), app.activity_as_ptr()))
}

#[cfg(target_os = "android")]
fn android_show_keyboard(show: bool, kind: crate::context::TypedKind) {
    let Some((vm_ptr, act_ptr)) = android_activity() else {
        log::warn!("android_show_keyboard: ANDROID_APP not set");
        return;
    };
    let vm = match unsafe { jni::JavaVM::from_raw(vm_ptr.cast()) } {
        Ok(vm) => vm,
        Err(e) => {
            log::warn!("android_show_keyboard: JavaVM error: {e}");
            return;
        }
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(e) => {
            log::warn!("android_show_keyboard: attach_current_thread error: {e}");
            return;
        }
    };
    let activity = unsafe { jni::objects::JObject::from_raw(act_ptr.cast()) };
    if let Err(e) = env.call_method(
        &activity,
        "showSoftKeyboard",
        "(ZI)V",
        &[
            jni::objects::JValue::Bool(jni::sys::jboolean::from(show)),
            jni::objects::JValue::Int(kind as i32),
        ],
    ) {
        let _ = env.exception_clear();
        log::warn!("android_show_keyboard({show}) JNI error: {e}");
    } else {
        log::info!("android_show_keyboard({show}) dispatched");
    }
}

/// Hands over the activity Android started. Call it from `android_main`, before
/// [`run`]. May be called again when Android recreates the Activity in the same
/// process.
#[cfg(target_os = "android")]
pub fn set_android_app(app: winit::platform::android::activity::AndroidApp) {
    *ANDROID_APP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(app);
}

/// Opens a window and runs `app` until the window closes.
///
/// # Errors
///
/// Returns an error when the window or the GPU cannot be set up.
pub fn run(options: Options, app: impl App + 'static) -> Result<(), String> {
    let start = Instant::now();
    let mut builder = EventLoop::<HostEvent>::with_user_event();
    #[cfg(target_os = "android")]
    let android_app = ANDROID_APP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .ok_or("set_android_app was not called")?;
    #[cfg(target_os = "android")]
    {
        use winit::platform::android::EventLoopBuilderExtAndroid as _;
        builder.with_android_app(android_app.clone());
    }
    // A TV is used with its remote, anything else with the fingers.
    #[cfg(target_os = "android")]
    let tv = {
        use winit::platform::android::activity::ndk::configuration::UiModeType;
        android_app.config().ui_mode_type() == UiModeType::Television
    };
    let el = builder.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "android")]
    {
        *ANDROID_PROXY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(el.create_proxy());
    }
    #[cfg_attr(not(target_os = "android"), allow(unused_mut))]
    let mut ctx = Context::new();
    #[cfg(target_os = "android")]
    {
        if tv {
            // Few TVs can time a frame, which `Quality::Auto` needs.
            ctx.quality = crate::Quality::Low;
            ctx.solid_glass = true;
        }
        ctx.remote = tv;
        ctx.screen_keyboard = !tv;
        ctx.system_keyboard = tv;
    }
    let mut host = Host {
        app,
        ctx,
        options,
        live: None,
        proxy: el.create_proxy(),
        events: Vec::new(),
        modifiers: Modifiers::default(),
        start,
        last: Instant::now(),
        next_frame: None,
        info: FrameInfo::default(),
        clipboard: None,
        redraw: true,
        was_animating: false,
        error: None,
        wake_at: None,
        peaks: Peaks::default(),
        trace: Trace::open(),
        window_dark: None,
        occluded: false,
        hidden: false,
        minimized: false,
        minimized_told: false,
        placed: None,
        suspended: false,
        surface_taken: false,
        initial_window_size: None,
        show_pending: false,
        show_deadline: None,
        min_applied: None,
        normal_window: None,
        before_mini: None,
        mini_at: None,
    };
    el.run_app(&mut host).map_err(|e| e.to_string())?;
    match host.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl<A: App> Host<A> {
    fn is_minimized(&self) -> bool {
        self.minimized
            || self.live.as_ref().is_some_and(|live| live.window.is_minimized().unwrap_or(false))
    }

    fn suspension_requested(&self) -> bool {
        self.hidden || self.surface_taken || self.occluded || self.is_minimized()
    }

    fn update_suspension(&mut self) {
        let minimized = self.is_minimized();
        if minimized && !self.minimized_told && !self.hidden {
            self.app.window_minimized(&mut self.ctx);
        }
        self.minimized_told = minimized;
        let suspended = self.suspension_requested();
        if suspended != self.suspended {
            self.suspended = suspended;
            #[cfg(target_os = "windows")]
            if suspended {
                self.events.retain(|event| !matches!(event, Event::Middle(_)));
            }
            self.app
                .window_visibility_changed(&mut self.ctx, !suspended);
        }
        if suspended {
            self.suspend_frame();
        }
    }

    fn is_suspended(&self) -> bool {
        self.suspended
    }

    fn initial_size_ready(&self) -> bool {
        let Some(live) = &self.live else { return false };
        let Some((original, target)) = self.initial_window_size else { return true };
        if self.show_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return true;
        }
        let current = live.window.inner_size();
        let usable_fallback = current.width >= target.width.min(390)
            && current.height >= target.height.min(480);
        current == target || (current != original && usable_fallback)
    }

    fn maybe_finish_initial_show(&mut self) {
        if !self.show_pending || self.is_suspended() || !self.initial_size_ready() {
            return;
        }
        self.show_pending = false;
        self.show_deadline = None;
        self.initial_window_size = None;
        self.frame();
        if self.options.visible {
            if let Some(live) = &self.live {
                live.window.set_visible(true);
            }
        }
        self.redraw = true;
    }

    fn hide(&mut self) {
        self.hidden = true;
        self.suspend_frame();
        let Some(live) = &self.live else { return };
        if cfg!(target_os = "linux") {
            let fullscreen = live.window.fullscreen().is_some();
            let maximized = live.window.is_maximized();
            let normal = !fullscreen && !maximized;
            self.placed = Some(Placed {
                position: live.window.outer_position().ok().filter(|_| normal),
                maximized,
                fullscreen,
            });
            if normal {
                let size = live.window.inner_size().to_logical::<f32>(live.window.scale_factor());
                self.options.size = (size.width, size.height);
            }
        }
        if on_wayland(&live.window) {
            // There a window can't be hidden, only closed: showing it makes
            // another.
            self.live = None;
            return;
        }
        if live.window.is_minimized() == Some(true) {
            // Windows: winit has to know it, or it loses the way to restore.
            live.window.set_minimized(true);
        }
        live.window.set_visible(false);
    }

    fn show(&mut self, el: &ActiveEventLoop) {
        self.hidden = false;
        self.minimized = false;
        self.occluded = false;
        self.next_frame = None;
        self.redraw = true;
        let placed = self.placed.take();
        if self.live.is_none() && placed.is_some() {
            self.options.visible = true;
            self.min_applied = None;
            self.window_dark = None;
            match self.create(el) {
                Ok(live) => {
                    self.live = Some(live);
                    self.ctx.graphics_lost();
                    self.app.images_lost(&mut self.ctx);
                }
                Err(e) => {
                    self.error = Some(e);
                    return;
                }
            }
        }
        let Some(live) = &self.live else { return };
        if !on_wayland(&live.window) {
            live.window.set_visible(true);
            live.window.set_minimized(false);
        }
        if let Some(placed) = placed {
            if let Some(position) = placed.position {
                live.window.set_outer_position(position);
            }
            if placed.maximized {
                live.window.set_maximized(true);
            }
            if placed.fullscreen {
                let whole = winit::window::Fullscreen::Borderless(None);
                live.window.set_fullscreen(Some(whole));
            }
        }
        live.window.focus_window();
    }

    fn suspend_frame(&mut self) {
        #[cfg(target_os = "windows")]
        {
            self.ctx.input.middle = None;
        }
        self.redraw = false;
        self.wake_at = None;
        self.next_frame = None;
        self.was_animating = false;
    }

    fn create(&mut self, el: &ActiveEventLoop) -> Result<Live, String> {
        let o = &self.options;
        let attrs = Window::default_attributes()
            .with_title(&o.title)
            .with_decorations(o.decorations)
            .with_transparent(o.transparent)
            // Shown after the first frame, so there is no flash.
            // The TV's window is the whole screen: nothing to size or wait for.
            .with_visible(cfg!(target_os = "tvos"));
        #[cfg(not(target_os = "tvos"))]
        let attrs = attrs.with_inner_size(LogicalSize::new(o.size.0, o.size.1));
        // The app id of Wayland and the class of X11: winit keeps one for both.
        #[cfg(target_os = "linux")]
        let attrs = match &o.app_id {
            Some(id) => {
                use winit::platform::wayland::WindowAttributesExtWayland;
                attrs.with_name(id, id)
            }
            None => attrs,
        };
        #[cfg(target_os = "macos")]
        let attrs = if o.content_under_title_bar {
            use winit::platform::macos::WindowAttributesExtMacOS;
            attrs
                .with_titlebar_transparent(true)
                .with_title_hidden(true)
                .with_titlebar_buttons_hidden(true)
                .with_fullsize_content_view(true)
        } else {
            attrs
        };
        let attrs = match o.min_size {
            Some((w, h)) => attrs.with_min_inner_size(LogicalSize::new(w, h)),
            None => attrs,
        };
        let attrs = match &o.icon {
            Some(i) => match winit::window::Icon::from_rgba(i.rgba.clone(), i.width, i.height) {
                Ok(icon) => attrs.with_window_icon(Some(icon)),
                Err(e) => {
                    log::warn!("window icon: {e}");
                    attrs
                }
            },
            None => attrs,
        };
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        // On Wayland it has to watch the keyboard from before the window gets
        // it: without the last key press it can neither read nor copy.
        if on_wayland(&window) && self.clipboard.is_none() {
            self.clipboard = Clipboard::new(&window);
        }
        let proxy = self.proxy.clone();
        self.ctx.set_waker(Waker(Arc::new(move || {
            let _ = proxy.send_event(HostEvent::Wake);
        })));
        // Must exist before the window is shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        let original_size = window.inner_size();
        // A TV gives the window the whole screen and no other size, so there is
        // none to wait for.
        self.initial_window_size = if cfg!(any(target_os = "android", target_os = "tvos")) {
            None
        } else {
            let target_size = fit_on_screen(&window, o.shrink_to_fit, o.size);
            Some((original_size, target_size))
        };
        self.show_pending = o.visible && cfg!(not(target_os = "tvos"));
        self.show_deadline = self.show_pending.then(|| Instant::now() + Duration::from_millis(250));
        let graphics = Some(Graphics::new(&window, o)?);
        let cursor = Cursor::Default;
        Ok(Live {
            window,
            graphics,
            failed: 0,
            cursor,
            access,
            ime: None,
            #[cfg(target_os = "android")]
            ime_kind: Default::default(),
            finger: None,
        })
    }

    /// Replaces a lost graphics device and everything made with it. A driver
    /// that restarts may take a while, so it tries again for some seconds
    /// before it gives up. Returns `false` while there is nothing to draw
    /// with.
    fn restore_graphics(&mut self) -> bool {
        let Some(live) = &mut self.live else { return false };
        if live.graphics.as_ref().is_some_and(|g| !g.gpu.lost()) {
            return true;
        }
        // The old surface has to go before the window can have a new one.
        live.graphics = None;
        match Graphics::new(&live.window, &self.options) {
            Ok(g) => {
                live.graphics = Some(g);
                live.failed = 0;
                self.ctx.graphics_lost();
                self.app.images_lost(&mut self.ctx);
                true
            }
            Err(e) if live.failed < 20 => {
                log::warn!("no new graphics device yet: {e}");
                live.failed += 1;
                self.wake_at = Some(Instant::now() + Duration::from_millis(500));
                false
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }

    fn frame(&mut self) {
        self.update_suspension();
        if self.is_suspended() {
            self.suspend_frame();
            return;
        }
        if self.show_pending && !self.initial_size_ready() {
            return;
        }
        let Some(live) = &self.live else { return };
        let PhysicalSize { width, height } = live.window.inner_size();
        if width == 0 || height == 0 || !self.restore_graphics() {
            return;
        }
        #[cfg(target_os = "android")]
        let (width, height, shrink) = if self.ctx.remote && height > TV_LINES {
            let shrink = TV_LINES as f32 / height as f32;
            ((width as f32 * shrink).round() as u32, TV_LINES, shrink)
        } else {
            (width, height, 1.0)
        };
        #[cfg(not(target_os = "android"))]
        let shrink = 1.0;
        let Some(live) = &mut self.live else { return };
        let Some(g) = &mut live.graphics else { return };
        if (width, height) != (g.config.width, g.config.height) {
            g.config.width = width;
            g.config.height = height;
            g.surface.configure(&g.gpu.device, &g.config);
        }
        let now = Instant::now();
        let mut interval = 0.0;
        if self.was_animating {
            interval = (now - self.last).as_secs_f32() * 1000.0;
            self.info.interval_ms = if self.info.interval_ms == 0.0 {
                interval
            } else {
                self.info.interval_ms * 0.9 + interval * 0.1
            };
        }
        self.last = now;
        self.wake_at = None;

        let stats = g.renderer.poll_stats();
        self.ctx.apply_stats(stats);
        if g.gpu.lost() {
            self.redraw = true;
            return;
        }
        let ppp = live.window.scale_factor() as f32 * self.ctx.zoom * shrink;
        let size = vec2(width as f32, height as f32) / ppp;
        #[cfg(target_os = "android")]
        if self.ctx.system_keyboard {
            let pixels = ANDROID_KEYBOARD_COVER.load(std::sync::atomic::Ordering::Relaxed);
            self.ctx.set_system_cover(pixels as f32 / ppp);
        }
        let time = (now - self.start).as_secs_f64();
        let pointing = self.ctx.remote && self.ctx.remote_pointer_step(time, size, &mut self.events);
        let events = std::mem::take(&mut self.events);
        // A surface that cannot show alpha would draw the rounded corners black.
        let square = self.options.transparent && !g.transparent;
        run_ui(&mut self.ctx, &mut self.app, &self.info, size, ppp, time, &events, square);
        // What a key of a remote changed may have been drawn before it changed, and no pointer
        // moves afterwards to draw it again.
        if self.ctx.remote && events.iter().any(|event| matches!(event, Event::Key(_))) {
            self.ctx.request_repaint();
        }
        self.next_frame =
            frame_interval(self.options.max_fps, self.ctx.frame_cap()).map(|wait| now + wait);
        if self.normal_window.is_none()
            && self.options.min_size.is_none()
            && let Some(min) = self.ctx.min_window_size()
            && self.min_applied.is_none_or(|old| (old - min).length() > 0.5)
        {
            // Never larger than the screen, so the window still fits.
            let screen = live.window.current_monitor().map(|m| m.size().to_logical::<f32>(m.scale_factor()));
            let min = match screen {
                Some(s) => vec2(min.x.min(s.width * 0.9), min.y.min(s.height * 0.9)),
                None => min,
            };
            live.window.set_min_inner_size(Some(LogicalSize::new(min.x, min.y)));
            if size.x < min.x - 0.5 || size.y < min.y - 0.5 {
                let _ =
                    live.window.request_inner_size(LogicalSize::new(size.x.max(min.x), size.y.max(min.y)));
            }
            self.min_applied = Some(min);
        }
        if self.ctx.accessibility() {
            let (ctx, title) = (&self.ctx, &self.options.title);
            live.access.update_if_active(|| ctx.access_update(title));
        }
        // OK on the field again, after the keyboard was closed, or another kind of field.
        #[cfg(target_os = "android")]
        if (self.ctx.system.ask || live.ime_kind != self.ctx.typed_kind)
            && live.ime.is_some()
            && self.ctx.ime_area.is_some()
        {
            android_show_keyboard(true, self.ctx.typed_kind);
        }
        if live.ime != self.ctx.ime_area {
            match self.ctx.ime_area {
                Some(r) => {
                    if live.ime.is_none() {
                        #[cfg(not(target_os = "android"))]
                        live.window.set_ime_allowed(true);
                        #[cfg(target_os = "android")]
                        android_show_keyboard(true, self.ctx.typed_kind);
                    }
                    live.window.set_ime_cursor_area(
                        LogicalPosition::new(r.min.x, r.min.y),
                        LogicalSize::new(r.width().max(1.0), r.height().max(1.0)),
                    );
                }
                None => {
                    #[cfg(not(target_os = "android"))]
                    live.window.set_ime_allowed(false);
                    #[cfg(target_os = "android")]
                    android_show_keyboard(false, self.ctx.typed_kind);
                }
            }
            live.ime = self.ctx.ime_area;
        }
        #[cfg(target_os = "android")]
        {
            live.ime_kind = self.ctx.typed_kind;
        }
        let ui_done = Instant::now();
        let smooth = |old: f32, new: f32| if old == 0.0 { new } else { old * 0.9 + new * 0.1 };
        let ui_ms = (ui_done - now).as_secs_f32() * 1000.0;
        self.info.ui_ms = smooth(self.info.ui_ms, ui_ms);

        for u in self.ctx.uploads.drain(..) {
            g.renderer.add_image(u.id, u.w, u.h, &u.rgba);
        }
        for id in self.ctx.removed_images.drain(..) {
            g.renderer.remove_image(id);
        }
        g.renderer.upload_atlas(&mut self.ctx.text);

        use wgpu::CurrentSurfaceTexture as C;
        let frame = match g.surface.get_current_texture() {
            C::Success(t) => t,
            C::Suboptimal(t) => {
                // Use it now, reconfigure on the next frame.
                g.config.width = 0;
                t
            }
            lost @ (C::Outdated | C::Lost) => {
                if matches!(lost, C::Lost) && !g.gpu.lost() {
                    match g.gpu.instance.create_surface(live.window.clone()) {
                        Ok(surface) => g.surface = surface,
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
                g.surface.configure(&g.gpu.device, &g.config);
                g.renderer.flush();
                self.redraw = true;
                return;
            }
            // The window is covered, or the display takes no frames right
            // now. Look again soon instead of spinning.
            _ => {
                g.renderer.flush();
                self.wake_at = Some(now + Duration::from_millis(100));
                return;
            }
        };
        let enc = Instant::now();
        let view = frame.texture.create_view(&Default::default());
        g.renderer.render(&self.ctx.paint.data, &view, width, height);
        live.window.pre_present_notify();
        g.gpu.queue.present(frame);
        let encode_ms = enc.elapsed().as_secs_f32() * 1000.0;
        self.info.encode_ms = smooth(self.info.encode_ms, encode_ms);
        self.info.gpu = g.renderer.frame_stats;
        let last = FrameTimes { ui_ms, encode_ms, gpu_ms: self.info.gpu.gpu_ms_last, interval_ms: interval };
        self.info.last = last;
        self.info.peak = self.peaks.add(time, last);
        if let Some(t) = &mut self.trace {
            let g = &self.info.gpu;
            let gpu = g.gpu_ms_last.map_or("-".into(), |ms| format!("{ms:.2}"));
            let _ = write!(
                t.out,
                "t={time:.3} frame ui {ui_ms:.2} encode {encode_ms:.2} gpu {gpu} interval {interval:.1} ms, \
                 {} passes, {} kpx redrawn, {} kpx captured, quality {:?}",
                g.passes,
                g.redrawn_px / 1000,
                g.captured_px / 1000,
                g.quality,
            );
            if let Some((at, what)) = t.input.take() {
                let _ = write!(t.out, ", {what} to present {:.1} ms", at.elapsed().as_secs_f32() * 1000.0);
            }
            let _ = writeln!(t.out);
            let _ = t.out.flush();
        }

        if live.cursor != self.ctx.cursor {
            live.cursor = self.ctx.cursor;
            live.window.set_cursor(match live.cursor {
                Cursor::Default => CursorIcon::Default,
                Cursor::Pointer => CursorIcon::Pointer,
                Cursor::Text => CursorIcon::Text,
                Cursor::Grab => CursorIcon::Default,
                Cursor::ResizeHorizontal => CursorIcon::EwResize,
                Cursor::NotAllowed => CursorIcon::NotAllowed,
            });
        }
        self.was_animating = self.ctx.wants_repaint();
        // A device that gave out during this frame is replaced on the next.
        self.redraw |= pointing || self.was_animating || g.gpu.lost() || g.renderer.glass_behind();
        self.wake_at =
            self.ctx.repaint_deadline().into_iter().chain(self.ctx.remote_pointer_rests())
                .reduce(f64::min).map(|at| self.start + Duration::from_secs_f64(at.max(0.0)));
        self.sync_window_theme();
    }

    /// A dark title bar on a dark theme, and the title bar colors of the
    /// options.
    fn sync_window_theme(&mut self) {
        let Some(live) = &self.live else { return };
        let dark = self.ctx.theme.dark;
        if !self.options.title_bar_follows_theme || self.window_dark == Some(dark) {
            return;
        }
        self.window_dark = Some(dark);
        live.window.set_theme(Some(if dark { WinitTheme::Dark } else { WinitTheme::Light }));
        #[cfg(target_os = "windows")]
        if let Some(colors) = self.options.title_bar_colors {
            use winit::platform::windows::{Color as WinColor, WindowExtWindows};
            let c = colors[dark as usize].to_array();
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let background = WinColor::from_rgb(byte(c[0]), byte(c[1]), byte(c[2]));
            live.window.set_title_background_color(Some(background));
            let text = if dark { WinColor::from_rgb(255, 255, 255) } else { WinColor::from_rgb(0, 0, 0) };
            live.window.set_title_text_color(text);
        }
    }

    /// Except on Wayland, made the first time it is needed. Then kept: what
    /// was copied stays available only as long as it lives.
    fn clipboard(&mut self) -> Option<&mut Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = Clipboard::new(&self.live.as_ref()?.window);
        }
        self.clipboard.as_mut()
    }

    fn run_commands(&mut self, el: &ActiveEventLoop) {
        // One command can lead to another: closing the window may hide it.
        while !self.ctx.host_commands.is_empty() {
            self.run_waiting_commands(el);
        }
    }

    fn run_waiting_commands(&mut self, el: &ActiveEventLoop) {
        for c in std::mem::take(&mut self.ctx.host_commands) {
            match c {
                HostCommand::Copy(s) => {
                    if let Some(cb) = self.clipboard() {
                        cb.set_text(s);
                    }
                }
                HostCommand::OpenUrl(u) => open_url(&u),
                HostCommand::Close => {
                    if self.app.close_requested(&mut self.ctx) {
                        el.exit();
                    }
                }
                HostCommand::Minimize => {
                    self.minimized = true;
                    self.suspend_frame();
                    if let Some(l) = &self.live {
                        l.window.set_minimized(true);
                    }
                }
                HostCommand::ToggleMaximize => {
                    if let Some(l) = &self.live {
                        let maximized = l.window.is_maximized();
                        l.window.set_maximized(!maximized);
                    }
                    self.redraw = true;
                }
                HostCommand::Fullscreen(on) => {
                    if let Some(l) = &self.live {
                        let whole = winit::window::Fullscreen::Borderless(None);
                        l.window.set_fullscreen(on.then_some(whole));
                    }
                    self.redraw = true;
                }
                HostCommand::Decorations(on) => {
                    if let Some(l) = &self.live {
                        l.window.set_decorations(on);
                    }
                    self.redraw = true;
                }
                HostCommand::Drag => {
                    if let Some(l) = &self.live {
                        let _ = l.window.drag_window();
                    }
                }
                HostCommand::Resize(direction) => {
                    if let Some(l) = &self.live {
                        let _ = l.window.drag_resize_window(direction);
                    }
                }
                HostCommand::Mini(size) => self.mini(size),
                HostCommand::Hide => self.hide(),
                HostCommand::Show => self.show(el),
                HostCommand::AlwaysOnTop(on) => {
                    if let Some(l) = &self.live {
                        let level = if on {
                            winit::window::WindowLevel::AlwaysOnTop
                        } else {
                            winit::window::WindowLevel::Normal
                        };
                        l.window.set_window_level(level);
                    }
                }
                HostCommand::EnterMini { size, min } => {
                    if let Some(l) = &self.live {
                        if self.normal_window.is_none() {
                            let fullscreen = l.window.fullscreen().is_some();
                            let maximized = l.window.is_maximized();
                            let normal = !fullscreen && !maximized;
                            let saved_size = l
                                .window
                                .inner_size()
                                .to_logical::<f32>(l.window.scale_factor());
                            let placed = Placed {
                                position: l.window.outer_position().ok().filter(|_| normal),
                                maximized,
                                fullscreen,
                            };
                            self.normal_window = Some((saved_size, placed));
                            if fullscreen {
                                l.window.set_fullscreen(None);
                            }
                            if maximized {
                                l.window.set_maximized(false);
                            }
                        }
                        l.window.set_min_inner_size(Some(LogicalSize::new(min.x, min.y)));
                        let _ = l.window.request_inner_size(LogicalSize::new(size.x, size.y));
                    }
                    self.redraw = true;
                }
                HostCommand::ResizeMini { size, min } => {
                    if let Some(l) = &self.live {
                        l.window.set_min_inner_size(Some(LogicalSize::new(min.x, min.y)));
                        let _ = l.window.request_inner_size(LogicalSize::new(size.x, size.y));
                    }
                    self.redraw = true;
                }
                HostCommand::ExitMini => {
                    if let Some(l) = &self.live {
                        // On Windows, `chrome::WindowHandle::set_mini_mode(false, ..)`
                        // clears `WS_EX_TOPMOST` without `SWP_FRAMECHANGED`, avoiding
                        // classic non-client chrome flashes from winit's `set_window_level`.
                        #[cfg(not(windows))]
                        l.window.set_window_level(winit::window::WindowLevel::Normal);
                        let min_size = self
                            .options
                            .min_size
                            .map(|(w, h)| LogicalSize::new(w, h));
                        l.window.set_min_inner_size(min_size);
                        self.min_applied = None;
                        if let Some((saved_size, placed)) = self.normal_window.take() {
                            let _ = l.window.request_inner_size(saved_size);
                            if let Some(position) = placed.position {
                                l.window.set_outer_position(position);
                            }
                            if placed.maximized {
                                l.window.set_maximized(true);
                            }
                            if placed.fullscreen {
                                let whole = winit::window::Fullscreen::Borderless(None);
                                l.window.set_fullscreen(Some(whole));
                            }
                        }
                    }
                    self.redraw = true;
                }
            }
        }
    }

    fn mini(&mut self, size: Option<Vec2>) {
        let Some(live) = &self.live else { return };
        let window = &live.window;
        let place = || {
            let at = window.outer_position().ok()?;
            Some(at.to_logical::<f64>(window.scale_factor()))
        };
        if let Some(size) = size {
            let at = if self.before_mini.is_none() {
                self.before_mini = Some(Spot {
                    size: window.inner_size().to_logical(window.scale_factor()),
                    position: place(),
                });
                window.set_min_inner_size(None::<LogicalSize<f64>>);
                window.set_resizable(false);
                window.set_window_level(WindowLevel::AlwaysOnTop);
                let old = self.mini_at.filter(|at| on_a_monitor(window, *at));
                old.or_else(|| top_right(window, size))
            } else {
                place()
            };
            let _ = window.request_inner_size(LogicalSize::new(size.x, size.y));
            if let Some(at) = at {
                window.set_outer_position(at);
            }
        } else if let Some(before) = self.before_mini.take() {
            self.mini_at = place();
            window.set_window_level(WindowLevel::Normal);
            window.set_resizable(true);
            let _ = window.request_inner_size(before.size);
            if let Some((w, h)) = self.options.min_size {
                window.set_min_inner_size(Some(LogicalSize::new(w, h)));
            }
            if let Some(at) = before.position {
                window.set_outer_position(at);
            }
        }
        self.redraw = true;
    }

    /// A key for the pointer of the remote, and not for the widgets.
    fn remote_key(&mut self, event: &winit::event::KeyEvent) -> bool {
        let down = event.state == ElementState::Pressed;
        // The Menu button, which the remote of a Fire TV has.
        #[cfg(target_os = "android")]
        if matches!(event.logical_key, WKey::Unidentified(winit::keyboard::NativeKey::Android(82))) {
            if down && !event.repeat {
                self.ctx.rest_remote_pointer(&mut self.events);
                self.ctx.set_remote_pointer(!self.ctx.remote_pointer());
            }
            return true;
        }
        let Some(key) = self.key(&event.logical_key) else { return false };
        let stroke = match (down, event.repeat) {
            (true, false) => Stroke::Down,
            (true, true) => Stroke::Repeat,
            (false, _) => Stroke::Up,
        };
        let now = self.start.elapsed().as_secs_f64();
        self.ctx.remote_key(key, stroke, now, &mut self.events)
    }

    fn key(&mut self, k: &WKey) -> Option<Key> {
        Some(match k {
            WKey::Named(n) => match n {
                NamedKey::Enter => Key::Enter,
                NamedKey::Escape => Key::Escape,
                // The Back button of a remote.
                #[cfg(any(target_os = "android", target_os = "tvos"))]
                NamedKey::BrowserBack | NamedKey::GoBack => Key::Escape,
                NamedKey::Tab => Key::Tab,
                NamedKey::Space => Key::Space,
                NamedKey::Backspace => Key::Backspace,
                NamedKey::Delete => Key::Delete,
                NamedKey::ArrowLeft => Key::Left,
                NamedKey::ArrowRight => Key::Right,
                NamedKey::ArrowUp => Key::Up,
                NamedKey::ArrowDown => Key::Down,
                NamedKey::Home => Key::Home,
                NamedKey::End => Key::End,
                NamedKey::PageUp => Key::PageUp,
                NamedKey::PageDown => Key::PageDown,
                _ => return None,
            },
            WKey::Character(s) => Key::Char(s.chars().next()?.to_ascii_lowercase()),
            _ => return None,
        })
    }
}

impl<A: App> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, el: &ActiveEventLoop, ev: HostEvent) {
        self.update_suspension();
        use accesskit_winit::WindowEvent as W;
        let ev = match ev {
            HostEvent::Access(ev) => ev,
            HostEvent::Wake => {
                #[cfg(target_os = "android")]
                {
                    let mut q = ANDROID_IME_QUEUE
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    for item in q.drain(..) {
                        match item {
                            AndroidImeInput::Text(t) => self.events.push(Event::Text(t)),
                            AndroidImeInput::Key(key) => {
                                self.ctx.system.done |= self.ctx.system_keyboard && key == Key::Enter;
                                self.events.push(Event::Key(key));
                            }
                        }
                    }
                }
                self.app.woken(&mut self.ctx);
                self.run_commands(el);
                self.update_suspension();
                if !self.is_suspended() {
                    self.redraw = true;
                }
                return;
            }
        };
        match ev.window_event {
            W::InitialTreeRequested => self.ctx.set_accessibility(true),
            W::ActionRequested(req) => {
                if let Some((id, a)) = crate::accessibility::from_accesskit(&req) {
                    self.events.push(Event::Access(id, a));
                }
            }
            W::AccessibilityDeactivated => self.ctx.set_accessibility(false),
        }
        self.update_suspension();
        if !self.is_suspended() {
            self.redraw = true;
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if let Some(_live) = &mut self.live {
            // Android gave the window a new surface.
            #[cfg(target_os = "android")]
            {
                _live.ime = None;
                self.surface_taken = false;
                self.last = Instant::now();
                self.was_animating = false;
                self.next_frame = None;
                self.update_suspension();
            }
            #[cfg(target_os = "android")]
            if self.restore_graphics() {
                self.redraw = true;
            }
            return;
        }
        match self.create(el) {
            Ok(l) => {
                self.app.window_created(&l.window);
                self.app.window_attached(Arc::downgrade(&l.window));
                self.live = Some(l);
                self.app.setup(&mut self.ctx);
                if self.options.visible {
                    self.redraw = false;
                    self.maybe_finish_initial_show();
                } else {
                    self.frame();
                    self.redraw = true;
                }
                self.run_commands(el);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    // Android takes the surface away while another app is in front.
    #[cfg(target_os = "android")]
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.surface_taken = true;
        if let Some(live) = &mut self.live {
            live.graphics = None;
        }
        self.update_suspension();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Its thread uses the connection to the display, which closes next.
        self.clipboard = None;
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        self.update_suspension();
        if let Some(l) = &mut self.live {
            l.access.process_event(&l.window, &ev);
        }
        let ppp = self.live.as_ref().map_or(1.0, |l| l.window.scale_factor()) * self.ctx.zoom as f64;
        let mut dirty = true;
        let label = match &ev {
            WindowEvent::MouseInput { state: ElementState::Pressed, .. } => "press",
            WindowEvent::MouseInput { .. } => "release",
            WindowEvent::KeyboardInput { .. } => "key",
            WindowEvent::MouseWheel { .. } => "scroll",
            WindowEvent::CursorMoved { .. } => "move",
            _ => "input",
        };
        match ev {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(&mut self.ctx) {
                    el.exit();
                    return;
                }
            }
            WindowEvent::RedrawRequested => {
                self.redraw = false;
                if self.next_frame.is_some_and(|at| Instant::now() < at) {
                    self.redraw = true;
                } else {
                    self.frame();
                }
                dirty = false;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.ctx.remote {
                    self.ctx.rest_remote_pointer(&mut self.events);
                }
                let p = position.to_logical::<f32>(ppp);
                self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
            }
            WindowEvent::CursorLeft { .. } => self.events.push(Event::PointerLeft),
            WindowEvent::MouseInput { state, button, .. } => match (state, button) {
                (ElementState::Pressed, MouseButton::Left) => self.events.push(Event::PointerDown),
                (ElementState::Released, MouseButton::Left) => self.events.push(Event::PointerUp),
                (ElementState::Pressed, MouseButton::Right) => self.events.push(Event::SecondaryDown),
                #[cfg(target_os = "windows")]
                (state, MouseButton::Middle) if !self.suspended => {
                    self.events.push(Event::Middle(state == ElementState::Pressed));
                }
                (ElementState::Pressed, MouseButton::Back) => {
                    self.events.push(Event::SideDown(SideButton::Back));
                }
                (ElementState::Pressed, MouseButton::Forward) => {
                    self.events.push(Event::SideDown(SideButton::Forward));
                }
                _ => dirty = false,
            },
            WindowEvent::Touch(t) => {
                use winit::event::TouchPhase as P;
                let Some(live) = &mut self.live else { return };
                if t.phase == P::Started && live.finger.is_none() {
                    live.finger = Some(t.id);
                }
                if live.finger == Some(t.id) {
                    let p = t.location.to_logical::<f32>(ppp);
                    self.events.push(Event::PointerMoved(vec2(p.x, p.y)));
                    match t.phase {
                        P::Started => self.events.push(Event::TouchDown),
                        P::Moved => {}
                        P::Ended => self.events.push(Event::PointerUp),
                        P::Cancelled => self.events.push(Event::PointerCancel),
                    }
                    // The keyboard of the system may have been closed with the
                    // field still focused: a tap asks for it again.
                    if cfg!(target_os = "android") && t.phase == P::Ended {
                        live.ime = None;
                        self.redraw = true;
                    }
                    if matches!(t.phase, P::Ended | P::Cancelled) {
                        live.finger = None;
                        self.events.push(Event::PointerLeft);
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(x, y) => vec2(x, y) * (56.0 * self.ctx.wheel_multiplier),
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(ppp);
                        vec2(p.x, p.y)
                    }
                };
                self.events.push(Event::Scroll(d));
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                self.modifiers = Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    command: if cfg!(target_os = "macos") { s.super_key() } else { s.control_key() },
                };
                self.events.push(Event::Modifiers(self.modifiers));
            }
            WindowEvent::KeyboardInput { event, .. } if self.ctx.remote && self.remote_key(&event) => {}
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let m = self.modifiers;
                if let Some(k) = self.key(&event.logical_key) {
                    if k == Key::Char('v') && m.command {
                        if let Some(t) = self.clipboard().and_then(Clipboard::get_text) {
                            self.events.push(Event::Paste(t));
                        }
                        // The app may take a picture that was copied.
                        if !event.repeat {
                            self.events.push(Event::Key(k));
                        }
                    } else if event.repeat {
                        self.events.push(Event::KeyRepeat(k));
                    } else {
                        self.events.push(Event::Key(k));
                    }
                }
                if !m.command
                    && let Some(t) = &event.text
                    && !t.chars().all(char::is_control)
                {
                    self.events.push(Event::Text(t.to_string()));
                }
            }
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.events.push(Event::Preedit(String::new(), None));
                self.events.push(Event::Text(t));
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.events.push(Event::Preedit(t, c)),
            WindowEvent::Ime(Ime::Disabled) => self.events.push(Event::Preedit(String::new(), None)),
            WindowEvent::Focused(f) => {
                if f {
                    self.occluded = false;
                    self.minimized = false;
                } else {
                    if self.ctx.remote {
                        self.ctx.rest_remote_pointer(&mut self.events);
                    }
                    // Key releases delivered to another window must not stick.
                    self.modifiers = Modifiers::default();
                    self.events.push(Event::Modifiers(self.modifiers));
                }
                self.events.push(Event::Focus(f));
            }
            WindowEvent::DroppedFile(p) => self.app.file_dropped(&mut self.ctx, &p),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(l) = &self.live {
                    self.app.window_resized(&l.window);
                }
                self.maybe_finish_initial_show();
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = occluded;
                dirty = !occluded;
            }
            WindowEvent::ThemeChanged(_) => {}
            _ => dirty = false,
        }
        self.update_suspension();
        if !self.is_suspended() {
            self.redraw |= dirty;
        } else {
            self.suspend_frame();
        }
        if dirty
            && let Some(t) = &mut self.trace
            && t.input.is_none()
        {
            t.input = Some((Instant::now(), label));
        }
        self.run_commands(el);
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.run_commands(el);
        if let Some(e) = &self.error {
            // iOS and tvOS ignore the exit below: say what went wrong.
            if cfg!(target_os = "tvos") {
                eprintln!("cannot show the app: {e}");
            }
            el.exit();
            return;
        }
        self.update_suspension();
        // The app may have answered to a minimized window.
        self.run_commands(el);
        if self.is_suspended() {
            self.suspend_frame();
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        if self.show_pending {
            self.maybe_finish_initial_show();
            if self.show_pending {
                el.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(16),
                ));
                return;
            }
        }
        let Some(live) = &mut self.live else { return };
        let now = Instant::now();
        if self.wake_at.is_some_and(|at| at <= now) {
            self.wake_at = None;
            self.redraw = true;
        }
        let mut until = self.wake_at;
        if let Some(g) = &mut live.graphics
            && g.renderer.stats_pending()
        {
            let stats = g.renderer.poll_stats();
            if self.ctx.apply_stats(stats) {
                self.redraw = true;
            }
            let soon = now + Duration::from_millis(8);
            until = Some(until.map_or(soon, |at| at.min(soon)));
        }
        if self.redraw {
            if let Some(at) = self.next_frame {
                if now < at {
                    el.set_control_flow(ControlFlow::WaitUntil(at));
                    return;
                }
            }
            // On tvOS a redraw asked from here waits for the next thing to
            // happen, so the frame is drawn at once.
            if cfg!(target_os = "tvos") {
                self.redraw = false;
                self.frame();
                let soon = Instant::now() + Duration::from_millis(16);
                let next = if self.redraw {
                    Some(self.next_frame.unwrap_or(soon).min(soon))
                } else {
                    self.wake_at
                };
                el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
                return;
            }
            live.window.request_redraw();
            el.set_control_flow(ControlFlow::Wait);
            return;
        }
        el.set_control_flow(match until {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

/// The shortest time from one frame to the next, from the limit of the window
/// and that of the page it shows.
fn frame_interval(window: Option<u32>, page: Option<u32>) -> Option<Duration> {
    let fps = window.into_iter().chain(page).min()?;
    Some(Duration::from_secs_f64(1.0 / f64::from(fps.max(1))))
}

#[test]
fn the_lower_frame_limit_wins() {
    let at = |fps: u32| Some(Duration::from_secs_f64(1.0 / f64::from(fps)));
    assert_eq!(frame_interval(None, None), None);
    assert_eq!(frame_interval(None, Some(60)), at(60));
    assert_eq!(frame_interval(Some(30), Some(60)), at(30));
}

/// Whether `window` belongs to Wayland, where some things can't be done.
fn on_wayland(window: &Window) -> bool {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    window.window_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
}

/// Whether a window at `at` would show on one of the monitors.
fn on_a_monitor(window: &Window, at: LogicalPosition<f64>) -> bool {
    window.available_monitors().any(|m| {
        let from = m.position().to_logical::<f64>(m.scale_factor());
        let size = m.size().to_logical::<f64>(m.scale_factor());
        (from.x..from.x + size.width - 40.0).contains(&at.x)
            && (from.y..from.y + size.height - 40.0).contains(&at.y)
    })
}

/// The corner of the monitor under the menu bar, for a window of `size`.
fn top_right(window: &Window, size: Vec2) -> Option<LogicalPosition<f64>> {
    let m = window.current_monitor()?;
    let from = m.position().to_logical::<f64>(m.scale_factor());
    let wide = m.size().to_logical::<f64>(m.scale_factor()).width;
    let x = from.x + wide - f64::from(size.x) - 20.0;
    Some(LogicalPosition::new(x, from.y + 56.0))
}

/// Center the window on its monitor, optionally reducing it to fit.
/// Returns the requested physical size so the first frame does not use the
/// temporary size assigned by the platform while creation is asynchronous.
fn fit_on_screen(
    window: &Window,
    shrink_to_fit: bool,
    requested: (f32, f32),
) -> PhysicalSize<u32> {
    let requested = LogicalSize::new(requested.0, requested.1)
        .to_physical::<u32>(window.scale_factor());
    let Some(m) = window.current_monitor().or_else(|| window.primary_monitor()) else {
        return window.request_inner_size(requested).unwrap_or(requested);
    };
    let (area, at) = (m.size(), m.position());
    // Room for a taskbar or dock and the title bar.
    let reserve = (96.0 * m.scale_factor()) as u32;
    let max_width = area.width.saturating_sub(reserve / 4).max(1);
    let max_height = area.height.saturating_sub(reserve).max(1);
    let (w, h) = if shrink_to_fit {
        (requested.width.min(max_width), requested.height.min(max_height))
    } else {
        (requested.width, requested.height)
    };
    let target = PhysicalSize::new(w.max(1), h.max(1));
    let target = if target != window.inner_size() {
        window.request_inner_size(target).unwrap_or(target)
    } else {
        target
    };
    let x = at.x + (area.width.saturating_sub(target.width) / 2) as i32;
    let y = at.y
        + (area.height.saturating_sub(target.height + reserve / 2) / 3) as i32;
    window.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
    target
}

/// The web address `url` as it is handed to the system: `None` for anything
/// that is not `http` or `https`, such as a path or a program, and with every
/// character that an address cannot hold percent encoded.
fn web_address(url: &str) -> Option<String> {
    let scheme = ["https://", "http://"].into_iter().find(|s| {
        url.get(..s.len()).is_some_and(|start| start.eq_ignore_ascii_case(s)) && url.len() > s.len()
    })?;
    let mut out = String::from(scheme);
    for b in url[scheme.len()..].bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=%".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

fn open_url(url: &str) {
    let Some(u) = web_address(url) else {
        log::warn!("not a web address: {url}");
        return;
    };
    // Explorer would read a comma as the end of the address.
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &u]).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(&u).spawn();
    #[cfg(target_os = "android")]
    {
        if let Some((vm_ptr, act_ptr)) = android_activity() {
            if let Ok(vm) = unsafe { jni::JavaVM::from_raw(vm_ptr.cast()) } {
                if let Ok(mut env) = vm.attach_current_thread() {
                    let activity = unsafe { jni::objects::JObject::from_raw(act_ptr.cast()) };
                    if let Ok(jurl) = env.new_string(&u) {
                        if let Err(e) = env.call_method(
                            &activity,
                            "openUrl",
                            "(Ljava/lang/String;)Z",
                            &[jni::objects::JValue::Object(&jurl)],
                        ) {
                            let _ = env.exception_clear();
                            log::warn!("could not open {u}: {e}");
                        }
                    }
                }
            }
        }
        return;
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "android")))]
    let r = std::process::Command::new("xdg-open").arg(&u).spawn();
    #[cfg(not(target_os = "android"))]
    match r {
        // Waiting for it keeps no finished process around on Linux.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => log::warn!("could not open {u}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::web_address;

    #[test]
    fn a_surface_without_alpha_is_not_treated_as_transparent() {
        use wgpu::CompositeAlphaMode::*;
        assert_eq!(super::transparent_alpha_mode(&[Opaque, Auto]), None);
        assert_eq!(super::transparent_alpha_mode(&[Auto]), None);
        assert_eq!(super::transparent_alpha_mode(&[Opaque, PostMultiplied]), Some(PostMultiplied));
        assert_eq!(
            super::transparent_alpha_mode(&[PostMultiplied, PreMultiplied]),
            Some(PreMultiplied)
        );
    }

    #[test]
    fn only_web_addresses_are_opened() {
        for bad in
            ["", "https://", "file:///c:/x.exe", "calc.exe", "javascript:alert(1)", " https://a.b", "é"]
        {
            assert_eq!(web_address(bad), None, "{bad}");
        }
        for (url, opened) in [
            ("https://a.b/c?d=e,f&g=%20#h", "https://a.b/c?d=e,f&g=%20#h"),
            ("HTTPS://a.b", "https://a.b"),
            ("http://a.b/\" & calc |^<x>", "http://a.b/%22%20&%20calc%20%7C%5E%3Cx%3E"),
            ("https://a.b/é\n", "https://a.b/%C3%A9%0A"),
        ] {
            assert_eq!(web_address(url).as_deref(), Some(opened));
        }
    }
}
