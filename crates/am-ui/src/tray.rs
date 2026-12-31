//! The icon next to the clock, from which a hidden window comes back. It is
//! there only while a setting asks for it.
//!
//! The dispatcher tells what to show ([`sync`]), the thread of the window does
//! it ([`take`], [`apply`]): the icon belongs to that thread, also when no
//! frame is drawn.

use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rust_glass::context::Waker;
use tokio::sync::mpsc::UnboundedSender;

use crate::lang::{self, tr};
use crate::{App, Message};

#[cfg(any(windows, target_os = "macos"))]
#[path = "tray/icon.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "tray/linux.rs"]
mod native;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod native {
    pub fn apply(_shown: super::Shown) {}
    pub fn there() -> bool {
        false
    }
}

pub(crate) use native::there;

/// The name shown with the icon.
const NAME: &str = "Apple Music Rust";

/// What the icon and its menu depend on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    /// A setting wants the icon.
    pub on: bool,
    /// The window is hidden.
    hidden: bool,
    song: bool,
    playing: bool,
    /// The texts change with it.
    language: usize,
    /// An update waits for the app to close.
    pub leaving: bool,
}

/// The entries of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    Window,
    TogglePlay,
    Previous,
    Next,
    Quit,
}

impl Entry {
    /// Whether a line separates it from the one before.
    fn starts_group(self) -> bool {
        matches!(self, Self::TogglePlay | Self::Quit)
    }
}

impl Shown {
    fn of(app: &App) -> Self {
        let ui = app.config().ui;
        Self {
            on: ui.close_to_tray || ui.minimise_to_tray,
            hidden: hidden(),
            song: app.now.is_some(),
            playing: app.transport == am_audio::Transport::Playing,
            language: lang::current(),
            leaving: app.updater.status == crate::update::Status::Ready,
        }
    }

    /// Each entry with its text, and whether it can be chosen.
    fn menu(&self) -> [(Entry, &'static str, bool); 5] {
        let window = if self.hidden {
            tr("Show Window")
        } else {
            tr("Hide Window")
        };
        let toggle = if self.playing {
            tr("Pause")
        } else {
            tr("Play")
        };
        [
            (Entry::Window, window, true),
            (Entry::TogglePlay, toggle, self.song),
            (Entry::Previous, tr("Previous"), self.song),
            (Entry::Next, tr("Next"), self.song),
            (Entry::Quit, tr("Quit"), true),
        ]
    }
}

/// What the window has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Order {
    Show,
    Hide,
    Quit,
}

#[derive(Default)]
struct State {
    waker: Option<Waker>,
    input: Option<UnboundedSender<Message>>,
    shown: Shown,
    /// `shown` changed since the window saw it.
    fresh: bool,
    orders: Vec<Order>,
}

static STATE: Mutex<State> = Mutex::new(State {
    waker: None,
    input: None,
    shown: Shown {
        on: false,
        hidden: false,
        song: false,
        playing: false,
        language: 0,
        leaving: false,
    },
    fresh: false,
    orders: Vec::new(),
});
/// The window is hidden, and only the icon is left.
static HIDDEN: AtomicBool = AtomicBool::new(false);
static LEAVING: AtomicBool = AtomicBool::new(false);
static MISSING: AtomicBool = AtomicBool::new(false);

/// Whether the window hides instead of closing or being minimised. Never
/// without an icon to bring it back, and never when the app has to close.
pub(crate) fn hides(chosen: bool, leaving: bool, there: impl FnOnce() -> bool) -> bool {
    chosen && !leaving && there()
}

/// From now on there is a window that takes orders.
pub(crate) fn install(waker: Option<Waker>, input: UnboundedSender<Message>) {
    let mut state = STATE.lock();
    state.waker = waker;
    state.input = Some(input);
}

/// Tells the icon what `app` is doing, when that changed.
pub(crate) fn sync(app: &App) {
    let shown = Shown::of(app);
    {
        let mut state = STATE.lock();
        if state.shown == shown {
            return;
        }
        state.shown = shown;
        state.fresh = true;
    }
    wake();
}

/// Has the window look at [`take`] again.
fn wake() {
    let waker = STATE.lock().waker.clone();
    if let Some(waker) = waker {
        waker.wake();
    }
}

fn order(order: Order) {
    STATE.lock().orders.push(order);
    wake();
}

/// What changed for the icon, and what the window has to do.
pub(crate) fn take() -> (Option<Shown>, Vec<Order>) {
    let mut state = STATE.lock();
    let fresh = std::mem::take(&mut state.fresh);
    (
        fresh.then_some(state.shown),
        std::mem::take(&mut state.orders),
    )
}

/// Adds, changes or removes the icon. Only from the thread of the window.
pub(crate) fn apply(shown: Shown) {
    native::apply(shown);
}

/// An entry of the menu was chosen.
fn chosen(entry: Entry) {
    let message = match entry {
        Entry::Window if hidden() => return order(Order::Show),
        Entry::Window => return order(Order::Hide),
        Entry::Quit => return order(Order::Quit),
        Entry::TogglePlay => Message::TogglePlay,
        Entry::Previous => Message::Previous,
        Entry::Next => Message::Next,
    };
    if let Some(input) = &STATE.lock().input {
        let _ = input.send(message);
    }
}

/// Brings a hidden window back, from any thread. False when it isn't hidden.
pub(crate) fn show() -> bool {
    let hidden = hidden();
    if hidden {
        order(Order::Show);
    }
    hidden
}

pub(crate) fn hidden() -> bool {
    HIDDEN.load(Ordering::Acquire)
}

/// Called right before the window is hidden or shown.
pub(crate) fn set_hidden(on: bool) {
    HIDDEN.store(on, Ordering::Release);
    #[cfg(target_os = "macos")]
    native::app_hidden(on);
}

/// The user chose to quit: from now on closing really closes.
pub(crate) fn leave() {
    LEAVING.store(true, Ordering::Release);
}

pub(crate) fn leaving() -> bool {
    LEAVING.load(Ordering::Acquire)
}

/// A setting wants the icon, but this desktop has no place for it.
pub(crate) fn missing() -> bool {
    MISSING.load(Ordering::Acquire)
}

pub(crate) fn check_missing() {
    let on = STATE.lock().shown.on;
    MISSING.store(on && !there(), Ordering::Release);
}

/// The icon of the app as `size` × `size` pixels in RGBA order.
fn picture(size: u32) -> Option<Vec<u8>> {
    let icon = crate::app_icon::load()?;
    let icon = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba)?;
    let filter = image::imageops::FilterType::Lanczos3;
    Some(image::imageops::resize(&icon, size, size, filter).into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_hides_only_when_it_can_come_back() {
        assert!(hides(true, false, || true));
        assert!(!hides(true, false, || false), "no icon to bring it back");
        assert!(!hides(true, true, || true), "quit from the menu");
        assert!(!hides(false, false, || panic!("not asked when off")));
    }

    #[test]
    fn the_menu_follows_the_window_and_the_song() {
        lang::tests::only_here("en-GB");
        let shown = Shown::default();
        let texts = |shown: Shown| shown.menu().map(|(_, text, _)| text);
        assert_eq!(
            texts(shown),
            ["Hide Window", "Play", "Previous", "Next", "Quit"]
        );
        // Without a song only the window and the way out are left.
        assert_eq!(
            shown.menu().map(|(.., on)| on),
            [true, false, false, false, true]
        );
        let playing = Shown {
            hidden: true,
            song: true,
            playing: true,
            ..shown
        };
        assert_eq!(texts(playing)[..2], ["Show Window", "Pause"]);
        assert!(playing.menu().iter().all(|(.., on)| *on));
        lang::tests::only_here("it");
        assert_eq!(texts(playing)[4], "Esci");
    }

    #[tokio::test]
    async fn the_icon_is_wanted_only_with_a_setting() {
        let (mut app, _) = App::new(crate::glass::preview_tests::services().await);
        assert!(!Shown::of(&app).on);
        for (closed, minimised) in [(true, false), (false, true), (true, true)] {
            let _ = app.dispatch(Message::SetTray { closed, minimised });
            let ui = app.config().ui;
            assert_eq!((ui.close_to_tray, ui.minimise_to_tray), (closed, minimised));
            assert!(Shown::of(&app).on);
        }
        let _ = app.reset_settings(crate::preferences::Page::General);
        assert!(!Shown::of(&app).on);
        app.services.engine.shutdown();
    }

    #[test]
    fn the_picture_has_the_size_asked_for() {
        assert_eq!(picture(16).expect("icon").len(), 16 * 16 * 4);
    }
}
