//! The StatusNotifierItem that the bars of Linux desktops show. Some, like
//! GNOME, have no place for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{CheckmarkItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem, OfflineReason};
use parking_lot::Mutex;

use super::{chosen, order, picture, wake, Entry, Line, Order, Shown, NAME};

/// The icon is on the bus.
static SERVED: AtomicBool = AtomicBool::new(false);
/// There is no bar to show it.
static OFFLINE: AtomicBool = AtomicBool::new(false);
static NEWS: Mutex<Option<Sender<Shown>>> = Mutex::new(None);

struct Tray {
    shown: Shown,
    picture: Vec<Icon>,
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "apple-music-rust".into()
    }

    fn title(&self) -> String {
        NAME.into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.picture.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        order(Order::Show);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        items(self.shown.menu(), &self.shown)
    }

    fn watcher_online(&self) {
        OFFLINE.store(false, Ordering::Release);
        wake();
    }

    /// The bar can come later than the app, and can go away while the window is
    /// hidden: then the window comes back.
    fn watcher_offline(&self, _reason: OfflineReason) -> bool {
        OFFLINE.store(true, Ordering::Release);
        wake();
        true
    }
}

fn items(lines: Vec<Line>, shown: &Shown) -> Vec<MenuItem<Tray>> {
    let mut items = Vec::new();
    for line in lines {
        let entry = line.entry;
        if entry.starts_group() {
            items.push(MenuItem::Separator);
        }
        // A single `_` would underline the letter after it.
        let label = line.text.replace('_', "__");
        let enabled = line.enabled;
        items.push(match line.checked {
            _ if entry == Entry::Timer => SubMenu {
                label,
                enabled,
                submenu: self::items(shown.timer(), shown),
                ..Default::default()
            }
            .into(),
            Some(checked) => CheckmarkItem {
                label,
                enabled,
                checked,
                activate: Box::new(move |_: &mut Tray| chosen(entry)),
                ..Default::default()
            }
            .into(),
            None => StandardItem {
                label,
                enabled,
                activate: Box::new(move |_: &mut Tray| chosen(entry)),
                ..Default::default()
            }
            .into(),
        });
    }
    items
}

/// RGBA pixels in the ARGB order of the standard.
fn argb(mut rgba: Vec<u8>) -> Vec<u8> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    rgba
}

fn serve(shown: Shown) -> Option<Handle<Tray>> {
    OFFLINE.store(false, Ordering::Release);
    let icon = |size: u32| {
        Some(Icon {
            width: size as i32,
            height: size as i32,
            data: argb(picture(size)?),
        })
    };
    let picture = [22, 32, 48, 64].into_iter().filter_map(icon).collect();
    let tray = Tray { shown, picture };
    match tray.assume_sni_available(true).spawn() {
        Ok(handle) => Some(handle),
        Err(error) => {
            tracing::info!(%error, "no icon next to the clock");
            None
        }
    }
}

fn run(news: Receiver<Shown>) {
    let mut tray: Option<Handle<Tray>> = None;
    for shown in news {
        match &tray {
            Some(handle) if !shown.on => {
                SERVED.store(false, Ordering::Release);
                handle.shutdown().wait();
                tray = None;
            }
            Some(handle) => {
                handle.update(|tray| tray.shown = shown);
            }
            None if shown.on => {
                tray = serve(shown);
                SERVED.store(tray.is_some(), Ordering::Release);
                wake();
            }
            None => {}
        }
    }
}

pub fn apply(shown: Shown) {
    let mut news = NEWS.lock();
    if news.is_none() && !shown.on {
        return;
    }
    let sender = news.get_or_insert_with(|| {
        let (sender, received) = std::sync::mpsc::channel();
        // The bus can take its time to answer.
        std::thread::spawn(move || run(received));
        sender
    });
    let _ = sender.send(shown);
}

pub fn there() -> bool {
    SERVED.load(Ordering::Acquire) && !OFFLINE.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transparency_comes_first() {
        assert_eq!(argb(vec![1, 2, 3, 4, 5, 6, 7, 8]), [4, 1, 2, 3, 8, 5, 6, 7]);
    }

    struct Bar;

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Bar {
        fn register_status_notifier_item(&self, _service: &str) {}

        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }

    /// The CI runs the ignored tests with `mpris` in their name on a bus of
    /// their own.
    #[test]
    #[ignore = "needs a session bus without a desktop"]
    fn the_icon_follows_the_bar_on_the_bus_of_mpris() {
        const BAR: &str = "org.kde.StatusNotifierWatcher";
        let becomes = |wanted: bool| {
            (0..100).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                SERVED.load(Ordering::Acquire) && there() == wanted
            })
        };
        let shown = Shown {
            on: true,
            ..Shown::default()
        };
        apply(shown);
        assert!(becomes(false), "no bar to show it");
        let bar = zbus::blocking::connection::Builder::session()
            .and_then(|bus| bus.serve_at("/StatusNotifierWatcher", Bar))
            .and_then(|bus| bus.name(BAR))
            .and_then(|bus| bus.build())
            .expect("a session bus");
        assert!(becomes(true), "the bar came later");
        bar.release_name(BAR).expect("the bar goes away");
        assert!(becomes(false), "the bar is gone");
        apply(Shown::default());
    }
}
