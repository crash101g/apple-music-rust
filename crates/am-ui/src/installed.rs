//! The entry of the Windows installer in "Installed apps". An update from inside
//! the app replaces only the program: the version written there follows it.

use std::io;
use std::path::Path;

use windows_sys::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

/// Made by Inno Setup from the `AppId` of `packaging/windows/installer.iss`.
const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{7C0E5B0B-3F0A-4B55-9E1C-5B8A2F6D41A7}_is1";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn read(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut value = [0u16; 1024];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    // SAFETY: the names end with a zero, and `value` has room for `bytes` bytes.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    let length = (bytes as usize / 2).saturating_sub(1);
    (code == 0).then(|| String::from_utf16_lossy(&value[..length.min(value.len())]))
}

fn write(key: &str, name: &str, value: &str) -> io::Result<()> {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    let bytes = (value.len() * 2) as u32;
    // SAFETY: the strings end with a zero and live until the call returns.
    let code = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            bytes,
        )
    };
    match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// Whether the installer put its program in `folder`. Not so for a copy of the
/// standalone program kept elsewhere.
fn is_here(location: &str, folder: &Path) -> bool {
    let plain = |path: &str| path.trim_end_matches('\\').to_lowercase();
    plain(location) == plain(&folder.to_string_lossy())
}

/// Writes `version` in the entry of the installer, when the program in `folder`
/// is the one it installed.
pub fn refresh(folder: &Path, version: &str) {
    if let Err(error) = refresh_in(ENTRY, folder, version) {
        tracing::info!(%error, "the version in Installed apps was not updated");
    }
}

fn refresh_in(key: &str, folder: &Path, version: &str) -> io::Result<()> {
    let here = read(key, "InstallLocation").is_some_and(|location| is_here(&location, folder));
    if !here || read(key, "DisplayVersion").as_deref() == Some(version) {
        return Ok(());
    }
    write(key, "DisplayVersion", version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteTreeW;

    #[test]
    fn the_installer_uses_the_same_entry() {
        let script = include_str!("../../../packaging/windows/installer.iss");
        let id = ENTRY.rsplit('\\').next().unwrap();
        let id = id.strip_suffix("_is1").unwrap();
        // In the script an opening brace is written twice.
        assert!(script.lines().any(|line| line == format!("AppId={{{id}")));
    }

    #[test]
    fn only_the_installed_program_changes_the_version_shown() {
        let key = format!(r"Software\AppleMusicRustTest{}", std::process::id());
        let folder = Path::new(r"C:\Users\me\AppData\Local\Programs\Apple Music Rust");

        // Without the installer nothing is written.
        refresh_in(&key, folder, "2.0.0").unwrap();
        assert_eq!(read(&key, "DisplayVersion"), None);

        write(&key, "InstallLocation", &format!("{}\\", folder.display())).unwrap();
        write(&key, "DisplayVersion", "1.0.0").unwrap();
        refresh_in(&key, Path::new(r"C:\Users\me\Downloads"), "2.0.0").unwrap();
        let other = read(&key, "DisplayVersion");
        refresh_in(&key, folder, "2.0.0").unwrap();
        let own = read(&key, "DisplayVersion");

        // SAFETY: the name ends with a zero. Only the key of this test goes.
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) };
        assert_eq!(other.as_deref(), Some("1.0.0"));
        assert_eq!(own.as_deref(), Some("2.0.0"));
    }
}
