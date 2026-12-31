//! The notification area of Windows and the menu bar of the Mac.

use std::cell::RefCell;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::{chosen, order, picture, Entry, Order, Shown, NAME};

type Failure = Box<dyn std::error::Error>;

struct Tray {
    icon: TrayIcon,
    items: Vec<MenuItem>,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// The size the system draws it at, so that it isn't scaled again.
#[cfg(windows)]
fn size() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    // SAFETY: reads a system metric.
    unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32
}

/// Twice the height of the menu bar, for the screens with that many pixels.
#[cfg(target_os = "macos")]
fn size() -> u32 {
    44
}

fn build(shown: Shown) -> Result<Tray, Failure> {
    let menu = Menu::new();
    let mut items = Vec::new();
    let mut entries = Vec::new();
    for (entry, text, enabled) in shown.menu() {
        if entry.starts_group() {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        let item = MenuItem::new(text, enabled, None);
        menu.append(&item)?;
        entries.push((item.id().clone(), entry));
        items.push(item);
    }
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let entry: Option<&(_, Entry)> = entries.iter().find(|(id, _)| *id == event.id);
        if let Some((_, entry)) = entry {
            chosen(*entry);
        }
    }));
    TrayIconEvent::set_event_handler(Some(|event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            // On the Mac every icon opens its menu.
            if cfg!(windows) {
                order(Order::Show);
            }
        }
    }));
    let size = size();
    let picture = picture(size).ok_or("no picture")?;
    let icon = TrayIconBuilder::new()
        .with_tooltip(NAME)
        .with_icon(Icon::from_rgba(picture, size, size)?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .build()?;
    Ok(Tray { icon, items })
}

pub fn apply(shown: Shown) {
    // Nothing stays borrowed while the system answers.
    let before = TRAY.take();
    let tray = match before {
        _ if !shown.on => None,
        Some(tray) => {
            for (item, (_, text, enabled)) in tray.items.iter().zip(shown.menu()) {
                item.set_text(text);
                item.set_enabled(enabled);
            }
            Some(tray)
        }
        None => match build(shown) {
            Ok(tray) => Some(tray),
            Err(error) => {
                tracing::warn!(%error, "no icon next to the clock");
                None
            }
        },
    };
    TRAY.set(tray);
}

/// Whether the icon is on screen, or in the overflow of the bar.
pub fn there() -> bool {
    // Windows may not have taken it, without telling: only then it has no place.
    TRAY.with_borrow(|tray| {
        tray.as_ref()
            .is_some_and(|tray| cfg!(not(windows)) || tray.icon.rect().is_some())
    })
}

/// Hides the whole app with its window, so that a click in the Dock, or opening
/// it again, makes it active: then the window comes back.
#[cfg(target_os = "macos")]
pub fn app_hidden(on: bool) {
    use objc2_app_kit::{NSApplication, NSApplicationDidBecomeActiveNotification};
    use objc2_foundation::{MainThreadMarker, NSNotificationCenter};

    static WATCHING: std::sync::Once = std::sync::Once::new();

    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    if !on {
        app.unhideWithoutActivation();
        return;
    }
    WATCHING.call_once(|| {
        let active = block2::RcBlock::new(|_| {
            super::show();
        });
        // SAFETY: the name is a constant of AppKit, and the block can be called
        // from any thread. It is there as long as the app.
        let observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidBecomeActiveNotification),
                None,
                None,
                &active,
            )
        };
        std::mem::forget(observer);
    });
    app.hide(None);
}
