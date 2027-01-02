//! Native window chrome: a borderless window rounded by a Win32 window region,
//! with dragging and resizing left to the system through `WM_NCHITTEST`.
//!
//! The region is the shape of the window itself, so nothing inside the window
//! has to imitate rounded corners. Those as round as Windows 11 makes them are
//! left to it, which also draws a shadow. Linux has no decorations and rounds
//! the window in the frame it draws; the Mac keeps its frame and draws the
//! content under a hidden title bar.

/// Height, in points, of the strip that drags the window.
pub const TITLE_BAR: f32 = 40.0;

/// Width, in points, of the edges that resize the window.
#[cfg(windows)]
const RESIZE_BORDER: f32 = 6.0;

#[cfg(windows)]
mod native {
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU8, Ordering};

    use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use rust_glass::winit::window::Window;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_DONOTROUND,
        DWMWCP_ROUND,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateRoundRectRgn, DeleteObject, GetMonitorInfoW, MonitorFromRect, SetWindowRgn,
        MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GetWindowRect, IsIconic, IsZoomed, SetForegroundWindow,
        SetLayeredWindowAttributes, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
        HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, LWA_ALPHA, SC_MINIMIZE,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE,
        SW_SHOWNOACTIVATE, WINDOWPOS, WM_HOTKEY, WM_NCACTIVATE, WM_NCDESTROY, WM_NCHITTEST,
        WM_NCPAINT, WM_SIZE, WM_SYSCOMMAND, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING,
        WS_EX_LAYERED, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    };

    const SUBCLASS_ID: usize = 0x414D;
    const HOTKEY_TOGGLE_MINI: i32 = 0x4D01;
    const HOTKEY_UNLOCK_CLICK: i32 = 0x4D02;
    const VK_L: u32 = 0x4C;
    const VK_M: u32 = 0x4D;
    // Undocumented Win32 messages sent by UxTheme when hovering/interacting with
    // non-client areas (`HTCAPTION`, borders); they bypass `WM_NCPAINT` and can
    // flash stray white lines or classic chrome over borderless `SetWindowRgn` windows.
    const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
    const WM_NCUAHDRAWFRAME: u32 = 0x00AF;

    /// Widths, in points, of the parts of the title strip that stay clickable:
    /// the window buttons on the left and, in narrow windows, the account button
    /// on the right.
    static CLIENT_LEFT: AtomicU32 = AtomicU32::new(84);
    static CLIENT_RIGHT: AtomicU32 = AtomicU32::new(0);
    /// The window of the app, for the links that come from other programs.
    static MAIN: AtomicIsize = AtomicIsize::new(0);
    /// Corner radius of the window, in points.
    static CORNER_RADIUS: AtomicU32 = AtomicU32::new(14);
    /// The system draws the frame: nothing of it is replaced here.
    static SYSTEM_FRAME: AtomicBool = AtomicBool::new(false);
    /// The window fills the monitor: square, and not to be moved or resized.
    static FULLSCREEN: AtomicBool = AtomicBool::new(false);
    /// Mini Player state flags used by the subclass to keep topmost Z-order
    /// and prevent Windows Show Desktop (`Win+D`) from hiding the window.
    static MINI_MODE: AtomicBool = AtomicBool::new(false);
    static MINI_TOPMOST: AtomicBool = AtomicBool::new(false);
    static STAY_ON_DESKTOP: AtomicBool = AtomicBool::new(false);
    static HOTKEYS_REGISTERED: AtomicU8 = AtomicU8::new(0);
    static HOTKEYS_ATTEMPTED: AtomicU8 = AtomicU8::new(0);
    static PENDING_TOGGLE_MINI: AtomicBool = AtomicBool::new(false);
    static PENDING_UNLOCK_CLICK: AtomicBool = AtomicBool::new(false);
    static CLICK_THROUGH: AtomicBool = AtomicBool::new(false);
    static MINI_ALPHA: AtomicU32 = AtomicU32::new(255);

    #[derive(Clone, Copy)]
    pub struct WindowHandle(isize);

    impl WindowHandle {
        pub fn of(window: &Window) -> Option<Self> {
            match window.window_handle().ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(Self(handle.hwnd.get())),
                _ => None,
            }
        }

        fn raw(self) -> HWND {
            self.0 as HWND
        }

        /// Removes the system decorations and starts keeping the region in sync.
        pub fn install(self, _window: &Window) {
            // Decorations are set when the native window is created; changing
            // them here would resize an already restored client area.
            // SAFETY: the handle comes from the live winit window and this runs
            // on the thread that owns it. The procedure is removed on destroy.
            let installed =
                unsafe { SetWindowSubclass(self.raw(), Some(procedure), SUBCLASS_ID, 0) };
            if installed == 0 {
                tracing::warn!("can't hook the window: corners not updated");
            }
            apply_region(self.raw());
            MAIN.store(self.0, Ordering::Relaxed);
        }

        /// The corners of the window, and whether the system draws its frame.
        pub fn set_frame(self, radius: u32, system: bool) {
            let old_radius = CORNER_RADIUS.swap(radius, Ordering::Relaxed);
            let old_system = SYSTEM_FRAME.swap(system, Ordering::Relaxed);
            if old_radius != radius || old_system != system {
                apply_region(self.raw());
            }
        }

        /// Call it before the window changes size, in either direction.
        pub fn set_fullscreen(self, on: bool) {
            FULLSCREEN.store(on, Ordering::Relaxed);
            apply_region(self.raw());
        }

        /// Updates Mini Player Z-order directly via `SetWindowPos` without
        /// `SWP_FRAMECHANGED`, avoiding Windows classic non-client repaints.
        pub fn set_mini_mode(self, on: bool, always_on_top: bool, stay_on_desktop: bool) {
            MINI_MODE.store(on, Ordering::Relaxed);
            MINI_TOPMOST.store(on && always_on_top, Ordering::Relaxed);
            STAY_ON_DESKTOP.store(on && stay_on_desktop, Ordering::Relaxed);
            set_topmost_raw(self.raw(), on && always_on_top);
            if on && stay_on_desktop {
                // SAFETY: if minimized by Show Desktop, bring it back without stealing focus.
                unsafe {
                    if IsIconic(self.raw()) != 0 {
                        ShowWindow(self.raw(), SW_SHOWNOACTIVATE);
                    }
                }
            }
            if !on {
                self.set_click_through(false);
                self.set_mini_opacity(1.0);
            }
            apply_region(self.raw());
        }

        /// Sets Mini Player layered window alpha (`0.60..=1.0`) without `SWP_FRAMECHANGED`.
        pub fn set_mini_opacity(self, opacity: f32) {
            let clamped = opacity.clamp(0.60, 1.0);
            let alpha = (clamped * 255.0).round().clamp(153.0, 255.0) as u8;
            let prev = MINI_ALPHA.swap(u32::from(alpha), Ordering::Relaxed) as u8;
            if prev == alpha {
                return;
            }
            let hwnd = self.raw();
            let keep_layered = alpha < 255 || CLICK_THROUGH.load(Ordering::Relaxed);
            // SAFETY: updates extended style bits and layered alpha on our live owned window.
            unsafe {
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if keep_layered {
                    if (ex & WS_EX_LAYERED) == 0 {
                        SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_LAYERED) as i32);
                    }
                    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
                } else if (ex & WS_EX_LAYERED) != 0 {
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                    SetWindowLongW(hwnd, GWL_EXSTYLE, (ex & !WS_EX_LAYERED) as i32);
                }
            }
        }

        /// Enables or disables click-through (`WS_EX_TRANSPARENT`) when Mini Player is locked.
        pub fn set_click_through(self, on: bool) {
            let prev = CLICK_THROUGH.swap(on, Ordering::Relaxed);
            if prev == on {
                return;
            }
            let hwnd = self.raw();
            let alpha = MINI_ALPHA.load(Ordering::Relaxed).clamp(153, 255) as u8;
            // SAFETY: updates WS_EX_TRANSPARENT / WS_EX_LAYERED on our live owned window.
            unsafe {
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if on {
                    let next = ex | WS_EX_LAYERED | WS_EX_TRANSPARENT;
                    SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
                    SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
                } else {
                    let mut next = ex & !WS_EX_TRANSPARENT;
                    if alpha == 255 {
                        SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                        next &= !WS_EX_LAYERED;
                    }
                    SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
                }
            }
        }

        /// Registers or drops the system-wide `Ctrl+Shift+M` (toggle Mini Player)
        /// and `Ctrl+Shift+L` (unlock click-through), each on its own.
        pub fn set_global_hotkeys(self, toggle: bool, unlock: bool) {
            let hwnd = self.raw();
            for (wanted, bit, id, key, name) in [
                (toggle, 1, HOTKEY_TOGGLE_MINI, VK_M, "Ctrl+Shift+M"),
                (unlock, 2, HOTKEY_UNLOCK_CLICK, VK_L, "Ctrl+Shift+L"),
            ] {
                // Tried once, so that a key taken by another program warns once.
                let tried = HOTKEYS_ATTEMPTED.load(Ordering::Relaxed) & bit != 0;
                if wanted == tried {
                    continue;
                }
                if wanted {
                    HOTKEYS_ATTEMPTED.fetch_or(bit, Ordering::Relaxed);
                    let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
                    // SAFETY: registers a hotkey on our live owned window thread; unregistered on disable/destroy.
                    if unsafe { RegisterHotKey(hwnd, id, mods, key) } != 0 {
                        HOTKEYS_REGISTERED.fetch_or(bit, Ordering::Relaxed);
                    } else {
                        tracing::warn!("could not register global hotkey {name}");
                    }
                } else {
                    HOTKEYS_ATTEMPTED.fetch_and(!bit, Ordering::Relaxed);
                    if HOTKEYS_REGISTERED.fetch_and(!bit, Ordering::Relaxed) & bit != 0 {
                        // SAFETY: unregisters a hotkey previously bound to this hwnd.
                        unsafe { UnregisterHotKey(hwnd, id) };
                    }
                }
            }
        }

        /// Current outer window origin `(x, y)` in physical screen pixels.
        pub fn outer_position(self) -> Option<(i32, i32)> {
            let r = window_rect(self.raw())?;
            Some((r.left, r.top))
        }

        /// Available height of the current monitor's work area (excluding taskbar) in points.
        pub fn work_area_height_pts(self) -> Option<f32> {
            let hwnd = self.raw();
            let rect = window_rect(hwnd)?;
            // SAFETY: queries the monitor work area containing `rect`.
            let work = unsafe {
                let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..std::mem::zeroed()
                };
                if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
                    Some(info.rcWork)
                } else {
                    None
                }
            }?;
            let px = (work.bottom - work.top).max(200) as f32;
            Some(px / scale(hwnd))
        }

        /// Moves the window to `(x, y)` clamped inside the nearest monitor work area.
        pub fn set_outer_position_clamped(self, x: i32, y: i32, w_pts: f32, h_pts: f32) {
            let hwnd = self.raw();
            let s = scale(hwnd);
            let w = (w_pts * s).round().max(120.0) as i32;
            let h = (h_pts * s).round().max(60.0) as i32;
            let candidate = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            // SAFETY: queries the work area of the nearest display for `candidate`.
            let (cx, cy) = unsafe {
                let monitor = MonitorFromRect(&candidate, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..std::mem::zeroed()
                };
                if !monitor.is_null() && GetMonitorInfoW(monitor, &mut info) != 0 {
                    let work = info.rcWork;
                    super::clamp_to_work_area(
                        (x, y, w, h),
                        (work.left, work.top, work.right, work.bottom),
                    )
                } else {
                    (x, y)
                }
            };
            let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            // SAFETY: repositions the owned window without triggering `SWP_FRAMECHANGED`.
            unsafe {
                SetWindowPos(hwnd, std::ptr::null_mut(), cx, cy, 0, 0, flags);
            }
        }

        /// Ensures the Mini Player remains unminimized and above normal windows
        /// when `Win+D` or borderless fullscreen apps interact with it.
        pub fn enforce_mini_topmost(self) {
            if !MINI_MODE.load(Ordering::Relaxed) {
                return;
            }
            let hwnd = self.raw();
            if STAY_ON_DESKTOP.load(Ordering::Relaxed) {
                // SAFETY: checks iconic state on the owned live window handle.
                unsafe {
                    if IsIconic(hwnd) != 0 {
                        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                }
            }
            if MINI_TOPMOST.load(Ordering::Relaxed) && !has_topmost_style(hwnd) {
                set_topmost_raw(hwnd, true);
            }
        }

        /// For what is put inside the window.
        pub fn borrowed(
            &self,
        ) -> Result<
            rust_glass::winit::raw_window_handle::WindowHandle<'_>,
            rust_glass::winit::raw_window_handle::HandleError,
        > {
            use rust_glass::winit::raw_window_handle as raw;
            let id = std::num::NonZeroIsize::new(self.0).ok_or(raw::HandleError::Unavailable)?;
            let handle = RawWindowHandle::Win32(raw::Win32WindowHandle::new(id));
            // SAFETY: it is the window of the app, open for as long as its pages.
            Ok(unsafe { raw::WindowHandle::borrow_raw(handle) })
        }
    }

    fn has_topmost_style(hwnd: HWND) -> bool {
        // SAFETY: reads the extended style bits of our live window.
        unsafe { (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST) != 0 }
    }

    fn set_topmost_raw(hwnd: HWND, on: bool) {
        let insert_after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        // SAFETY: updates only Z-order without SWP_FRAMECHANGED so DWM never
        // falls back to drawing the classic Win95 non-client frame.
        unsafe {
            SetWindowPos(hwnd, insert_after, 0, 0, 0, 0, flags);
        }
    }

    /// Brings the window of the app before the others, from any thread.
    pub fn raise() {
        let window = MAIN.load(Ordering::Relaxed) as HWND;
        if window.is_null() {
            return;
        }
        // SAFETY: a window closed in the meantime only makes the calls fail.
        unsafe {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    }

    pub fn set_title_bar_insets(left: f32, right: f32) {
        CLIENT_LEFT.store(left.max(0.0) as u32, Ordering::Relaxed);
        CLIENT_RIGHT.store(right.max(0.0) as u32, Ordering::Relaxed);
    }

    pub fn has_pending_hotkey() -> bool {
        PENDING_TOGGLE_MINI.load(Ordering::Acquire) || PENDING_UNLOCK_CLICK.load(Ordering::Acquire)
    }

    pub fn take_hotkey_toggle_mini() -> bool {
        PENDING_TOGGLE_MINI.swap(false, Ordering::AcqRel)
    }

    pub fn take_hotkey_unlock_click() -> bool {
        PENDING_UNLOCK_CLICK.swap(false, Ordering::AcqRel)
    }

    fn scale(hwnd: HWND) -> f32 {
        // SAFETY: the handle is the window that received the message.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }

    fn window_rect(hwnd: HWND) -> Option<RECT> {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `rect` is a valid out pointer for the duration of the call.
        (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then_some(rect)
    }

    /// The radius, in points, of the corners Windows 11 draws by itself.
    const SYSTEM_RADIUS: u32 = 8;

    /// What Windows 11 is asked to do with the corners of the window.
    pub(super) fn corner_preference(radius: u32, system_frame: bool) -> i32 {
        match radius {
            _ if system_frame => DWMWCP_DEFAULT,
            SYSTEM_RADIUS => DWMWCP_ROUND,
            _ => DWMWCP_DONOTROUND,
        }
    }

    /// Whether the system rounds the corners of the window: smoothly and with the
    /// shadow around it, which a window cut by a region can't have. Windows 10
    /// doesn't know how.
    fn rounded_by_system(hwnd: HWND, radius: u32, system_frame: bool) -> bool {
        let wanted = corner_preference(radius, system_frame);
        // SAFETY: the attribute is a 32-bit number, read during the call.
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const wanted).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        result >= 0 && wanted == DWMWCP_ROUND
    }

    /// Rounds the window, or clears the region while it fills the screen.
    fn apply_region(hwnd: HWND) {
        let Some(rect) = window_rect(hwnd) else {
            return;
        };
        let radius = CORNER_RADIUS.load(Ordering::Relaxed);
        let diameter = (radius as f32 * 2.0 * scale(hwnd)).round() as i32;
        let system_frame = SYSTEM_FRAME.load(Ordering::Relaxed);
        let square = rounded_by_system(hwnd, radius, system_frame) || radius == 0 || system_frame;
        // SAFETY: the region is handed to the system on success and deleted
        // otherwise; a null region restores the rectangular window.
        unsafe {
            if square || IsZoomed(hwnd) != 0 || FULLSCREEN.load(Ordering::Relaxed) {
                SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
                return;
            }
            let region = CreateRoundRectRgn(
                0,
                0,
                rect.right - rect.left + 1,
                rect.bottom - rect.top + 1,
                diameter,
                diameter,
            );
            if !region.is_null() && SetWindowRgn(hwnd, region, 1) == 0 {
                DeleteObject(region);
            }
        }
    }

    fn hit_test(hwnd: HWND, lparam: LPARAM) -> Option<u32> {
        if FULLSCREEN.load(Ordering::Relaxed) {
            return Some(HTCLIENT);
        }
        let rect = window_rect(hwnd)?;
        // Screen coordinates are signed: monitors can sit left of the primary.
        let x = i32::from((lparam & 0xFFFF) as u16 as i16);
        let y = i32::from(((lparam >> 16) & 0xFFFF) as u16 as i16);
        let scale = scale(hwnd);
        let points = |value: i32| value as f32 / scale;
        let (from_left, from_right) = (points(x - rect.left), points(rect.right - x));
        let (from_top, from_bottom) = (points(y - rect.top), points(rect.bottom - y));

        // SAFETY: the handle is the window that received the message.
        if unsafe { IsZoomed(hwnd) } == 0 {
            let border = super::RESIZE_BORDER;
            let left = from_left < border;
            let right = from_right <= border;
            let top = from_top < border;
            let bottom = from_bottom <= border;
            let edge = match (left, right, top, bottom) {
                (true, _, true, _) => Some(HTTOPLEFT),
                (_, true, true, _) => Some(HTTOPRIGHT),
                (true, _, _, true) => Some(HTBOTTOMLEFT),
                (_, true, _, true) => Some(HTBOTTOMRIGHT),
                (true, ..) => Some(HTLEFT),
                (_, true, ..) => Some(HTRIGHT),
                (_, _, true, _) => Some(HTTOP),
                (_, _, _, true) => Some(HTBOTTOM),
                _ => None,
            };
            if edge.is_some() {
                return edge;
            }
        }
        let in_title_bar = from_top < super::TITLE_BAR
            && from_left >= CLIENT_LEFT.load(Ordering::Relaxed) as f32
            && from_right > CLIENT_RIGHT.load(Ordering::Relaxed) as f32;
        Some(if in_title_bar { HTCAPTION } else { HTCLIENT })
    }

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        _data: usize,
    ) -> LRESULT {
        let frameless = !SYSTEM_FRAME.load(Ordering::Relaxed);
        match message {
            WM_NCHITTEST if frameless => {
                if let Some(hit) = hit_test(hwnd, lparam) {
                    return hit as LRESULT;
                }
            }
            // Prevent Windows / UxTheme from painting stray white lines or classic Win95
            // non-client buttons over our borderless `SetWindowRgn` window on hover/resize.
            WM_NCPAINT | WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME if frameless => return 0,
            WM_NCACTIVATE if frameless => {
                // `lparam = -1` tells DefWindowProc not to repaint the non-client area
                // while still letting winit update its active/focus tracking.
                return unsafe { DefSubclassProc(hwnd, message, wparam, -1) };
            }
            // Keep the Mini Player visible during Show Desktop (`Win+D`) when requested.
            WM_SYSCOMMAND
                if MINI_MODE.load(Ordering::Relaxed)
                    && STAY_ON_DESKTOP.load(Ordering::Relaxed)
                    && (wparam & 0xFFF0) == SC_MINIMIZE as usize =>
            {
                return 0;
            }
            WM_WINDOWPOSCHANGING
                if MINI_MODE.load(Ordering::Relaxed)
                    && MINI_TOPMOST.load(Ordering::Relaxed)
                    && lparam != 0 =>
            {
                // SAFETY: Windows passes a valid mutable `WINDOWPOS` pointer for this message.
                let pos = unsafe { &mut *(lparam as *mut WINDOWPOS) };
                if (pos.flags & SWP_NOZORDER) == 0 && pos.hwndInsertAfter != HWND_TOPMOST {
                    pos.hwndInsertAfter = HWND_TOPMOST;
                }
            }
            WM_WINDOWPOSCHANGED
                if MINI_MODE.load(Ordering::Relaxed)
                    && MINI_TOPMOST.load(Ordering::Relaxed)
                    && !has_topmost_style(hwnd) =>
            {
                set_topmost_raw(hwnd, true);
            }
            WM_SIZE => apply_region(hwnd),
            WM_HOTKEY => match wparam as i32 {
                HOTKEY_TOGGLE_MINI => {
                    PENDING_TOGGLE_MINI.store(true, Ordering::Release);
                    return 0;
                }
                HOTKEY_UNLOCK_CLICK => {
                    PENDING_UNLOCK_CLICK.store(true, Ordering::Release);
                    return 0;
                }
                _ => {}
            },
            WM_NCDESTROY => {
                HOTKEYS_ATTEMPTED.store(0, Ordering::Relaxed);
                if HOTKEYS_REGISTERED.swap(0, Ordering::Relaxed) != 0 {
                    // SAFETY: unregisters hotkeys bound to this window before destruction.
                    unsafe {
                        UnregisterHotKey(hwnd, HOTKEY_TOGGLE_MINI);
                        UnregisterHotKey(hwnd, HOTKEY_UNLOCK_CLICK);
                    }
                }
                // SAFETY: removes exactly the subclass installed above.
                unsafe { RemoveWindowSubclass(hwnd, Some(procedure), id) };
            }
            _ => {}
        }
        // SAFETY: forwards the untouched message to winit's window procedure.
        unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
    }
}

#[cfg(all(test, windows))]
mod tests_windows {
    use super::native::corner_preference;
    use windows_sys::Win32::Graphics::Dwm::{DWMWCP_DEFAULT, DWMWCP_DONOTROUND, DWMWCP_ROUND};

    #[test]
    fn only_the_radius_of_windows_is_left_to_it() {
        assert_eq!(corner_preference(8, false), DWMWCP_ROUND);
        // A larger radius is cut by the app, and square is really square.
        assert_eq!(corner_preference(14, false), DWMWCP_DONOTROUND);
        assert_eq!(corner_preference(0, false), DWMWCP_DONOTROUND);
        assert_eq!(corner_preference(8, true), DWMWCP_DEFAULT);
    }
}

#[cfg(not(windows))]
mod native {
    use rust_glass::winit::window::Window;

    #[derive(Clone, Copy)]
    pub struct WindowHandle;

    #[allow(dead_code)]
    impl WindowHandle {
        pub fn of(_window: &Window) -> Option<Self> {
            None
        }
        pub fn install(self, _window: &Window) {}
        pub fn set_fullscreen(self, _on: bool) {}
        pub fn set_frame(self, _radius: u32, _system: bool) {}
        pub fn set_mini_mode(self, _on: bool, _always_on_top: bool, _stay_on_desktop: bool) {}
        pub fn enforce_mini_topmost(self) {}
        pub fn set_mini_opacity(self, _opacity: f32) {}
        pub fn set_click_through(self, _on: bool) {}
        pub fn set_global_hotkeys(self, _toggle: bool, _unlock: bool) {}
        pub fn outer_position(self) -> Option<(i32, i32)> {
            None
        }
        pub fn work_area_height_pts(self) -> Option<f32> {
            None
        }
        pub fn set_outer_position_clamped(self, _x: i32, _y: i32, _w_pts: f32, _h_pts: f32) {}
    }

    pub fn raise() {}

    pub fn set_title_bar_insets(_left: f32, _right: f32) {}

    pub fn has_pending_hotkey() -> bool {
        false
    }

    pub fn take_hotkey_toggle_mini() -> bool {
        false
    }

    pub fn take_hotkey_unlock_click() -> bool {
        false
    }
}

/// Clamps `(x, y, w, h)` so the window remains reachable inside `(left, top, right, bottom)`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn clamp_to_work_area(
    (x, y, w, h): (i32, i32, i32, i32),
    (left, top, right, bottom): (i32, i32, i32, i32),
) -> (i32, i32) {
    let max_x = (right - w).max(left);
    let max_y = (bottom - h).max(top);
    (x.clamp(left, max_x), y.clamp(top, max_y))
}

pub use native::{
    has_pending_hotkey, raise, set_title_bar_insets, take_hotkey_toggle_mini,
    take_hotkey_unlock_click, WindowHandle,
};

#[cfg(test)]
mod tests {
    use super::clamp_to_work_area;

    #[test]
    fn clamp_to_work_area_keeps_window_on_screen() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(clamp_to_work_area((100, 120, 332, 446), work), (100, 120));
        // Off-screen right/bottom (e.g. disconnected secondary display).
        assert_eq!(
            clamp_to_work_area((2500, 1400, 332, 446), work),
            (1588, 594)
        );
        // Off-screen left/top.
        assert_eq!(clamp_to_work_area((-800, -400, 332, 446), work), (0, 0));
    }
}
