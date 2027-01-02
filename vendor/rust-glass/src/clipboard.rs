//! The system's clipboard, for text.
//!
//! On Wayland it goes through `wl_data_device`, which every compositor has.
//! `arboard` reads the X11 clipboard there, which doesn't get what Wayland
//! windows copy, or needs a protocol that GNOME lacks.

#[cfg(any(target_os = "android", target_os = "tvos"))]
use crate::no_clipboard as arboard;
use winit::window::Window;

pub(crate) enum Clipboard {
    System(arboard::Clipboard),
    #[cfg(target_os = "linux")]
    Wayland(smithay_clipboard::Clipboard),
}

impl Clipboard {
    /// The clipboard of the display `window` is on. It must be dropped before
    /// the event loop is.
    pub(crate) fn new(window: &Window) -> Option<Self> {
        #[cfg(target_os = "linux")]
        {
            use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
            if let Ok(RawDisplayHandle::Wayland(display)) =
                window.display_handle().map(|d| d.as_raw())
            {
                // SAFETY: the pointer is the connection of the event loop,
                // and the host drops the clipboard when the loop is exiting.
                let clipboard =
                    unsafe { smithay_clipboard::Clipboard::new(display.display.as_ptr()) };
                return Some(Self::Wayland(clipboard));
            }
        }
        let _ = window;
        arboard::Clipboard::new().ok().map(Self::System)
    }

    pub(crate) fn get_text(&mut self) -> Option<String> {
        match self {
            Self::System(clipboard) => clipboard.get_text().ok(),
            #[cfg(target_os = "linux")]
            Self::Wayland(clipboard) => clipboard.load().ok(),
        }
    }

    pub(crate) fn set_text(&mut self, text: String) {
        match self {
            Self::System(clipboard) => {
                let _ = clipboard.set_text(text);
            }
            #[cfg(target_os = "linux")]
            Self::Wayland(clipboard) => clipboard.store(text),
        }
    }
}
