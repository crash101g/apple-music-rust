//! Favourite, previous, play/pause and next buttons under the window preview
//! that the Windows taskbar shows on hover. Elsewhere this does nothing.

/// A button of the taskbar preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Button {
    Favourite,
    Previous,
    TogglePlay,
    Next,
}

#[cfg(any(windows, test))]
const HAS_TRACK: u32 = 1;
#[cfg(any(windows, test))]
const PLAYING: u32 = 2;
#[cfg(any(windows, test))]
const CAN_FAVOURITE: u32 = 4;
#[cfg(any(windows, test))]
const FAVOURITE: u32 = 8;

#[cfg(any(windows, test))]
fn playback_bits(has_track: bool, playing: bool, can_favourite: bool, favourite: bool) -> u32 {
    u32::from(has_track) * HAS_TRACK
        + u32::from(playing) * PLAYING
        + u32::from(can_favourite) * CAN_FAVOURITE
        + u32::from(can_favourite && favourite) * FAVOURITE
}

#[cfg(windows)]
mod native {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::sync::OnceLock;

    use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use rust_glass::winit::window::Window;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{
        ITaskbarList3, TaskbarList, THBF_DISABLED, THBF_ENABLED, THBF_NOBACKGROUND,
        THBF_NONINTERACTIVE, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
    };
    use windows::Win32::UI::WindowsAndMessaging::HICON;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateIcon, DestroyIcon, PostMessageW, RegisterWindowMessageW, SM_CXSMICON, WM_COMMAND,
        WM_NCDESTROY,
    };
    use zeno::{Cap, Join, Mask, Stroke, Transform};

    use super::{playback_bits, Button, CAN_FAVOURITE, FAVOURITE, HAS_TRACK, PLAYING};
    use crate::lang::tr;

    const SUBCLASS_ID: usize = 0x414E;
    /// Notification code of `WM_COMMAND` for a click on a thumbnail button.
    const THBN_CLICKED: usize = 0x1800;

    // Shapes in a 24x24 box.
    const STAR: &str = "M11.1 3.2 C11.5 2.4 12.5 2.4 12.9 3.2 L15.1 7.8 L20.2 8.5 C21.1 8.6 21.4 9.7 20.8 10.3 L17.1 13.8 L18 18.9 C18.2 19.8 17.3 20.4 16.5 20 L12 17.6 L7.5 20 C6.7 20.4 5.8 19.8 6 18.9 L6.9 13.8 L3.2 10.3 C2.6 9.7 2.9 8.6 3.8 8.5 L8.9 7.8 Z";
    const PREVIOUS: &str = "M21.5 5.5L12 12l9.5 6.5z M12 5.5L2.5 12L12 18.5z";
    const PLAY: &str = "M6.5 3.5L20.5 12L6.5 20.5z";
    const PAUSE: &str = "M6 4h4.5v16H6z M13.5 4H18v16h-4.5z";
    const NEXT: &str = "M2.5 5.5L12 12l-9.5 6.5z M12 5.5L21.5 12L12 18.5z";
    /// Apple Music pink (`#FA2D48`) for a favourited track.
    const FAVOURITE_RGB: [u8; 3] = [0xFA, 0x2D, 0x48];

    /// The window the buttons belong to, readable from any thread.
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    /// What the buttons have to show, as `playback_bits` flags.
    static PLAYBACK: AtomicU32 = AtomicU32::new(0);

    struct Buttons {
        press: Box<dyn Fn(Button)>,
        /// Star outline, star filled, previous, play, pause, next.
        icons: [HICON; 6],
        /// `None` until the taskbar has a button for the window.
        taskbar: Option<ITaskbarList3>,
    }

    thread_local! {
        static BUTTONS: RefCell<Option<Buttons>> = const { RefCell::new(None) };
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    fn registered(message: &'static OnceLock<u32>, name: &str) -> u32 {
        // SAFETY: the name is a nul-terminated string for the whole call.
        *message.get_or_init(|| unsafe { RegisterWindowMessageW(wide(name).as_ptr()) })
    }

    /// Sent by Explorer when the taskbar button appears, also after a restart.
    fn created_message() -> u32 {
        static MESSAGE: OnceLock<u32> = OnceLock::new();
        registered(&MESSAGE, "TaskbarButtonCreated")
    }

    fn refresh_message() -> u32 {
        static MESSAGE: OnceLock<u32> = OnceLock::new();
        registered(&MESSAGE, "AppleMusicRust.RefreshThumbBar")
    }

    pub fn install(window: &Window, press: impl Fn(Button) + 'static) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as HWND;
        // SAFETY: the handle is the live window of this thread.
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        // SAFETY: reads a system metric.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
        // The preview follows the system theme, not the app's.
        let shade = if light_taskbar() { 0x20 } else { 0xFF };
        let mono = [shade, shade, shade];
        let icons = [
            icon(STAR, size as u32, mono, true),
            icon(STAR, size as u32, FAVOURITE_RGB, false),
            icon(PREVIOUS, size as u32, mono, false),
            icon(PLAY, size as u32, mono, false),
            icon(PAUSE, size as u32, mono, false),
            icon(NEXT, size as u32, mono, false),
        ];
        BUTTONS.set(Some(Buttons {
            press: Box::new(press),
            icons,
            taskbar: None,
        }));
        // Registered before the taskbar can send it.
        created_message();
        // SAFETY: the window belongs to this thread and the procedure is
        // removed when it is destroyed.
        if unsafe { SetWindowSubclass(hwnd, Some(procedure), SUBCLASS_ID, 0) } == 0 {
            tracing::warn!("taskbar preview buttons not hooked");
            if let Some(buttons) = BUTTONS.take() {
                for icon in buttons.icons {
                    // SAFETY: created by `icon` above and never handed to the taskbar.
                    unsafe { DestroyIcon(icon.0) };
                }
            }
            return;
        }
        WINDOW.store(hwnd as isize, Ordering::Release);
    }

    pub fn sync(has_track: bool, playing: bool, can_favourite: bool, favourite: bool) {
        let state = playback_bits(has_track, playing, can_favourite, favourite);
        if PLAYBACK.swap(state, Ordering::AcqRel) == state {
            return;
        }
        let window = WINDOW.load(Ordering::Acquire);
        if window != 0 {
            // SAFETY: posting is allowed from any thread and fails harmlessly
            // once the window is gone.
            unsafe { PostMessageW(window as HWND, refresh_message(), 0, 0) };
        }
    }

    fn light_taskbar() -> bool {
        crate::system_theme::personalize("SystemUsesLightTheme").is_some_and(|light| light != 0)
    }

    /// Draws one shape as a `size` pixel icon with an alpha channel.
    fn icon(path: &str, size: u32, rgb: [u8; 3], outline: bool) -> HICON {
        let mut coverage = vec![0u8; (size * size) as usize];
        let scale = size as f32 / 24.0;
        let mut stroke = Stroke::new(1.8);
        stroke.cap(Cap::Round).join(Join::Round);
        let mut mask = Mask::new(path);
        mask.size(size, size)
            .transform(Some(Transform::scale(scale, scale)));
        if outline {
            mask.style(stroke);
        }
        mask.render_into(&mut coverage, None);
        // 32-bit icons use BGRA byte order.
        let [r, g, b] = rgb;
        let color: Vec<u8> = coverage
            .iter()
            .flat_map(|&alpha| [b, g, r, alpha])
            .collect();
        // One bit per pixel in rows padded to 16 bits; alpha does the masking.
        let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
        // SAFETY: both buffers match the given dimensions and are copied.
        let handle = unsafe {
            CreateIcon(
                std::ptr::null_mut(),
                size as i32,
                size as i32,
                1,
                32,
                mask.as_ptr(),
                color.as_ptr(),
            )
        };
        HICON(handle)
    }

    /// Windows allows up to 7 thumbnail buttons and always centers the whole row.
    /// Placing invisible non-interactive spacers at slots 1, 5 and 6 puts Favourite
    /// on the left and keeps `[⏮] [▶/⏸] [⏭]` dead-center (matching Apple Music).
    const SPACER_IDS: [u32; 3] = [100, 101, 102];

    fn describe(buttons: &Buttons) -> [THUMBBUTTON; 7] {
        let state = PLAYBACK.load(Ordering::Acquire);
        let flags = if state & HAS_TRACK != 0 {
            THBF_ENABLED
        } else {
            THBF_DISABLED
        };
        let fav_flags = if state & CAN_FAVOURITE != 0 {
            THBF_ENABLED
        } else {
            THBF_DISABLED
        };
        let [star_outline, star_filled, previous, play, pause, next] = buttons.icons;
        let (fav_icon, fav_label) = if state & FAVOURITE != 0 {
            (star_filled, tr("Remove from Favourites"))
        } else {
            (star_outline, tr("Add to Favourites"))
        };
        let (toggle, label) = if state & PLAYING != 0 {
            (pause, tr("Pause"))
        } else {
            (play, tr("Play"))
        };
        let button = |id: Button, icon: HICON, tip: &str, dw_flags| {
            let mut button = THUMBBUTTON {
                dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                iId: id as u32,
                hIcon: icon,
                dwFlags: dw_flags,
                ..Default::default()
            };
            let room = button.szTip.len().saturating_sub(1);
            for (slot, unit) in button.szTip.iter_mut().take(room).zip(tip.encode_utf16()) {
                *slot = unit;
            }
            button
        };
        let spacer = |id: u32| THUMBBUTTON {
            dwMask: THB_FLAGS,
            iId: id,
            dwFlags: THBF_NOBACKGROUND | THBF_NONINTERACTIVE,
            ..Default::default()
        };
        [
            button(Button::Favourite, fav_icon, fav_label, fav_flags),
            spacer(SPACER_IDS[0]),
            button(Button::Previous, previous, tr("Previous"), flags),
            button(Button::TogglePlay, toggle, label, flags),
            button(Button::Next, next, tr("Next"), flags),
            spacer(SPACER_IDS[1]),
            spacer(SPACER_IDS[2]),
        ]
    }

    fn add(hwnd: HWND) {
        // The call may pump messages, so nothing stays borrowed across it.
        let Some(described) = BUTTONS.with_borrow(|buttons| buttons.as_ref().map(describe)) else {
            return;
        };
        let window = windows::Win32::Foundation::HWND(hwnd);
        // SAFETY: winit initialises COM on the thread that owns its windows,
        // and `window` is the one receiving this message.
        let added = unsafe {
            CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER).and_then(
                |taskbar| {
                    taskbar.HrInit()?;
                    taskbar.ThumbBarAddButtons(window, &described)?;
                    Ok(taskbar)
                },
            )
        };
        match added {
            Ok(taskbar) => {
                BUTTONS.with_borrow_mut(|buttons| {
                    if let Some(buttons) = buttons {
                        buttons.taskbar = Some(taskbar);
                    }
                });
                // Playback may have changed while the buttons were being added.
                refresh(hwnd);
            }
            Err(error) => tracing::warn!(%error, "taskbar buttons"),
        }
    }

    fn refresh(hwnd: HWND) {
        let Some((taskbar, described)) = BUTTONS.with_borrow(|buttons| {
            let buttons = buttons.as_ref()?;
            Some((buttons.taskbar.clone()?, describe(buttons)))
        }) else {
            return;
        };
        let window = windows::Win32::Foundation::HWND(hwnd);
        // SAFETY: the interface was created on this thread for this window.
        if let Err(error) = unsafe { taskbar.ThumbBarUpdateButtons(window, &described) } {
            tracing::debug!(%error, "updating the taskbar buttons");
        }
    }

    fn clicked(id: usize) {
        let button = [
            Button::Favourite,
            Button::Previous,
            Button::TogglePlay,
            Button::Next,
        ]
        .into_iter()
        .find(|button| *button as usize == id);
        BUTTONS.with_borrow(|buttons| {
            if let (Some(buttons), Some(button)) = (buttons, button) {
                (buttons.press)(button);
            }
        });
    }

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _data: usize,
    ) -> LRESULT {
        if message == created_message() {
            add(hwnd);
        } else if message == refresh_message() {
            refresh(hwnd);
        } else if message == WM_COMMAND && (wparam >> 16) & 0xFFFF == THBN_CLICKED {
            clicked(wparam & 0xFFFF);
            return 0;
        } else if message == WM_NCDESTROY {
            WINDOW.store(0, Ordering::Release);
            // SAFETY: removes exactly the subclass installed above.
            unsafe { RemoveWindowSubclass(hwnd, Some(procedure), id) };
            if let Some(buttons) = BUTTONS.take() {
                for icon in buttons.icons {
                    // SAFETY: created by `icon` and no longer referenced.
                    unsafe { DestroyIcon(icon.0) };
                }
            }
        }
        // SAFETY: forwards the untouched message to the next procedure.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn star_icons_create_and_destroy_cleanly() {
            let outline = icon(STAR, 16, [0xFF, 0xFF, 0xFF], true);
            let filled = icon(STAR, 16, FAVOURITE_RGB, false);
            assert!(!outline.0.is_null());
            assert!(!filled.0.is_null());
            unsafe {
                assert_ne!(DestroyIcon(outline.0), 0);
                assert_ne!(DestroyIcon(filled.0), 0);
            }
        }

        #[test]
        fn thumbbar_places_favourite_left_and_transport_centered() {
            let zero = HICON(std::ptr::null_mut());
            let buttons = Buttons {
                press: Box::new(|_| {}),
                icons: [zero; 6],
                taskbar: None,
            };
            let described = describe(&buttons);
            assert_eq!(described.len(), 7);
            assert_eq!(described[0].iId, Button::Favourite as u32);
            assert_eq!(
                described[1].dwFlags,
                THBF_NOBACKGROUND | THBF_NONINTERACTIVE
            );
            assert_eq!(described[2].iId, Button::Previous as u32);
            assert_eq!(described[3].iId, Button::TogglePlay as u32);
            assert_eq!(described[4].iId, Button::Next as u32);
            assert_eq!(
                described[5].dwFlags,
                THBF_NOBACKGROUND | THBF_NONINTERACTIVE
            );
            assert_eq!(
                described[6].dwFlags,
                THBF_NOBACKGROUND | THBF_NONINTERACTIVE
            );
        }
    }
}

#[cfg(not(windows))]
mod native {
    use rust_glass::winit::window::Window;

    pub fn install(_window: &Window, _press: impl Fn(super::Button) + 'static) {}
    pub fn sync(_has_track: bool, _playing: bool, _can_favourite: bool, _favourite: bool) {}
}

pub use native::{install, sync};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_bits_clear_favourite_when_unavailable() {
        assert_eq!(playback_bits(false, false, false, false), 0);
        assert_eq!(playback_bits(true, true, false, true), HAS_TRACK | PLAYING);
        assert_eq!(
            playback_bits(true, false, true, false),
            HAS_TRACK | CAN_FAVOURITE
        );
        assert_eq!(
            playback_bits(true, true, true, true),
            HAS_TRACK | PLAYING | CAN_FAVOURITE | FAVOURITE
        );
    }
}
