//! Whether the system asks its programs for a light or a dark appearance.

/// A color setting of Windows. `None` when it has never been set.
#[cfg(windows)]
pub fn personalize(setting: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = wide(setting);
    let mut value = 0u32;
    let mut size = 4u32;
    // SAFETY: `value` holds the `size` bytes that the call may write.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(value)
}

/// `None` where the system does not say.
#[cfg(windows)]
pub fn prefers_dark() -> Option<bool> {
    personalize("AppsUseLightTheme").map(|light| light == 0)
}

/// The Mac writes a style only while it is dark, also when it changes by itself
/// during the day.
#[cfg(target_os = "macos")]
pub fn prefers_dark() -> Option<bool> {
    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSString, NSUserDefaults};

    // Asked over and over from a thread that has no pool of its own.
    autoreleasepool(|_| {
        let style = NSUserDefaults::standardUserDefaults()
            .stringForKey(&NSString::from_str("AppleInterfaceStyle"));
        Some(style.is_some_and(|style| is_dark(&style.to_string())))
    })
}

#[cfg(target_os = "macos")]
fn is_dark(style: &str) -> bool {
    style.eq_ignore_ascii_case("dark")
}

/// Whether [`prefers_dark`] has an answer here.
pub const KNOWN: bool = cfg!(any(windows, target_os = "macos"));

#[cfg(not(any(windows, target_os = "macos")))]
pub fn prefers_dark() -> Option<bool> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_mac_always_answers() {
        assert!(prefers_dark().is_some());
        assert!(is_dark("Dark"));
        assert!(!is_dark("Light"));
    }
}
