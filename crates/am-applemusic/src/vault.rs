//! How the saved session is protected on disk.
//!
//! The session holds tokens that are as good as the password of the account. On Linux
//! it is encrypted with AES-256-GCM, with a random key kept in the keyring of the
//! desktop (Secret Service). The file alone, in a backup or in the hands of something
//! that copies files, is then of no use. It is no defence against a program that runs
//! as the same user and asks the unlocked keyring for the key.
//!
//! Without a keyring nothing is written: the session lasts until the app closes, unless
//! the user has allowed the unencrypted file.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::LazyLock;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use parking_lot::Mutex;
use rand::RngCore as _;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// What to do with a session that has to be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Policy {
    /// A file only its owner can read, not encrypted. For tests and for the systems
    /// whose keyring isn't supported yet.
    Plain = 0,
    /// Encrypted, or kept in memory when there is no keyring.
    Encrypted = 1,
    /// Encrypted, or not encrypted when there is no keyring.
    EncryptedIfPossible = 2,
}

static POLICY: AtomicU8 = AtomicU8::new(Policy::Plain as u8);
static KEY: Mutex<Option<Key>> = Mutex::new(None);
/// Sessions that could not be written, by the file they would have been in.
static MEMORY: LazyLock<Mutex<HashMap<PathBuf, Zeroizing<String>>>> = LazyLock::new(Mutex::default);

type Key = Zeroizing<[u8; 32]>;

/// Ties the ciphertext to its purpose and format.
const CONTEXT: &[u8] = b"apple-music-rust session v1";

/// Chosen once by the program, before any session is read.
pub fn set_policy(policy: Policy) {
    POLICY.store(policy as u8, Ordering::Relaxed);
}

fn policy() -> Policy {
    match POLICY.load(Ordering::Relaxed) {
        1 => Policy::Encrypted,
        2 => Policy::EncryptedIfPossible,
        _ => Policy::Plain,
    }
}

/// Whether a session saved now would still be there at the next start.
pub fn keeps_sessions() -> bool {
    policy() != Policy::Encrypted || key(true).is_ok()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u8,
    nonce: String,
    data: String,
}

fn seal(key: &Key, text: &str) -> Result<String, String> {
    let mut nonce = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let payload = Payload {
        msg: text.as_bytes(),
        aad: CONTEXT,
    };
    let data = Aes256Gcm::new((&**key).into())
        .encrypt(Nonce::from_slice(&nonce), payload)
        .map_err(|_| "the session can't be encrypted".to_string())?;
    serde_json::to_string(&Envelope {
        version: 1,
        nonce: STANDARD.encode(nonce),
        data: STANDARD.encode(data),
    })
    .map_err(|error| error.to_string())
}

fn open(key: &Key, envelope: &Envelope) -> Result<Zeroizing<String>, String> {
    let bad = |_| "the saved session is damaged".to_string();
    if envelope.version != 1 {
        return Err("the saved session is of a newer version".into());
    }
    let nonce = STANDARD.decode(&envelope.nonce).map_err(|_| bad(()))?;
    let data = STANDARD.decode(&envelope.data).map_err(|_| bad(()))?;
    if nonce.len() != 12 {
        return Err(bad(()));
    }
    let payload = Payload {
        msg: &data,
        aad: CONTEXT,
    };
    let text = Aes256Gcm::new((&**key).into())
        .decrypt(Nonce::from_slice(&nonce), payload)
        .map_err(|_| "the saved session doesn't match the key in the keyring".to_string())?;
    String::from_utf8(text)
        .map(Zeroizing::new)
        .map_err(|_| bad(()))
}

/// The key of the keyring, made there if `create` and it has none.
fn key(create: bool) -> Result<Key, String> {
    let mut known = KEY.lock();
    if let Some(key) = &*known {
        return Ok(key.clone());
    }
    let key = keyring::key(create)?;
    *known = Some(key.clone());
    Ok(key)
}

/// The text saved at `path`, if any.
pub(crate) fn read(path: &Path) -> Option<Zeroizing<String>> {
    if let Some(text) = MEMORY.lock().get(path) {
        return Some(text.clone());
    }
    let text = Zeroizing::new(std::fs::read_to_string(path).ok()?);
    let Ok(envelope) = serde_json::from_str::<Envelope>(&text) else {
        // Written by a version without encryption: protected now, if it can be.
        if policy() != Policy::Plain {
            match key(true).and_then(|key| seal(&key, &text)) {
                Ok(sealed) => match write_private(path, sealed.as_bytes()) {
                    Ok(()) => tracing::info!("the saved session is now encrypted"),
                    Err(error) => tracing::warn!(%error, "the session is still not encrypted"),
                },
                Err(error) => tracing::warn!(%error, "the saved session is not encrypted"),
            }
        }
        return Some(text);
    };
    match key(false).and_then(|key| open(&key, &envelope)) {
        Ok(text) => Some(text),
        Err(error) => {
            tracing::warn!(%error, "the saved session can't be opened");
            None
        }
    }
}

/// Saves `text` at `path`, as the policy wants.
pub(crate) fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let policy = policy();
    if policy == Policy::Plain {
        return write_private(path, text.as_bytes());
    }
    match key(true).and_then(|key| seal(&key, text)) {
        Ok(sealed) => {
            write_private(path, sealed.as_bytes())?;
            MEMORY.lock().remove(path);
            Ok(())
        }
        Err(error) if policy == Policy::EncryptedIfPossible => {
            tracing::warn!(%error, "no keyring: the session is saved without encryption");
            write_private(path, text.as_bytes())
        }
        Err(error) => {
            tracing::warn!(%error, "no keyring: the session is kept only until the app closes");
            // One left from before would come back at the next start.
            remove(path)?;
            let text = Zeroizing::new(text.to_string());
            MEMORY.lock().insert(path.to_path_buf(), text);
            Ok(())
        }
    }
}

fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Forgets the session of `path`, wherever it is.
pub(crate) fn clear(path: &Path) -> std::io::Result<()> {
    MEMORY.lock().remove(path);
    remove(path)
}

/// Replaces `path` with a file that only its owner could read from the first moment.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let unique = uuid::Uuid::new_v4().simple();
    let new = path.with_extension(format!("{unique}.tmp"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let written = options.open(&new).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let result = written.and_then(|()| std::fs::rename(&new, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    result
}

#[cfg(target_os = "linux")]
mod keyring {
    use std::collections::HashMap;
    use std::time::Duration;

    use rand::RngCore as _;
    use secret_service::blocking::SecretService;
    use secret_service::EncryptionType;
    use zeroize::Zeroizing;

    use super::Key;

    /// The keyring may ask the user to unlock it.
    const PATIENCE: Duration = Duration::from_secs(90);

    fn ask(create: bool) -> Result<Key, secret_service::Error> {
        let service = SecretService::connect(EncryptionType::Dh)?;
        let collection = service.get_default_collection()?;
        collection.ensure_unlocked()?;
        let which = HashMap::from([
            ("application", "apple-music-rust"),
            ("purpose", "session-key"),
        ]);
        if let Some(item) = collection.search_items(which.clone())?.first() {
            let secret = Zeroizing::new(item.get_secret()?);
            if let Ok(key) = <[u8; 32]>::try_from(secret.as_slice()) {
                return Ok(Zeroizing::new(key));
            }
        }
        if !create {
            return Err(secret_service::Error::NoResult);
        }
        let mut key = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(&mut *key);
        let label = "Apple Music Rust session key";
        collection.create_item(label, which, &*key, true, "application/octet-stream")?;
        Ok(key)
    }

    /// On a thread of its own: the calls block, and the caller may be a task.
    pub fn key(create: bool) -> Result<Key, String> {
        let (sender, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(ask(create).map_err(|error| error.to_string()));
        });
        answer
            .recv_timeout(PATIENCE)
            .unwrap_or_else(|_| Err("the keyring didn't answer".into()))
    }
}

#[cfg(not(target_os = "linux"))]
mod keyring {
    pub fn key(_create: bool) -> Result<super::Key, String> {
        Err("the keyring of this system isn't supported yet".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some_key(byte: u8) -> Key {
        Zeroizing::new([byte; 32])
    }

    #[test]
    fn a_sealed_session_opens_only_with_its_key() {
        let sealed = seal(&some_key(1), "very secret token").expect("sealed");
        assert!(!sealed.contains("secret"));
        let envelope: Envelope = serde_json::from_str(&sealed).expect("envelope");
        let text = open(&some_key(1), &envelope).expect("opened");
        assert_eq!(&*text, "very secret token");
        assert!(open(&some_key(2), &envelope).is_err());
    }

    #[test]
    fn a_changed_file_is_refused() {
        let sealed = seal(&some_key(1), "very secret token").expect("sealed");
        let mut envelope: Envelope = serde_json::from_str(&sealed).expect("envelope");
        let mut data = STANDARD.decode(&envelope.data).expect("data");
        data[0] ^= 1;
        envelope.data = STANDARD.encode(data);
        assert!(open(&some_key(1), &envelope).is_err());
    }

    #[test]
    fn the_same_session_is_never_sealed_the_same_way() {
        let seal = || seal(&some_key(1), "token").expect("sealed");
        assert_ne!(seal(), seal());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("session.json");
        write_private(&path, b"one").expect("written");
        write_private(&path, b"two").expect("replaced");
        let mode = std::fs::metadata(&path).expect("file").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read(&path).expect("content"), b"two");
        assert_eq!(std::fs::read_dir(dir.path()).expect("folder").count(), 1);
    }

    /// The real keyring: run it alone, inside `dbus-run-session` with one unlocked.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a keyring"]
    fn a_session_is_encrypted_with_the_keyring() {
        set_policy(Policy::Encrypted);
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("session.json");
        // An old file is encrypted as soon as it is read.
        std::fs::write(&path, "{\"user_token\":\"old-secret\"}").expect("old file");
        assert!(read(&path).expect("old session").contains("old-secret"));
        let saved = std::fs::read_to_string(&path).expect("file");
        assert!(!saved.contains("old-secret"), "{saved}");

        write(&path, "new-secret").expect("saved");
        assert!(MEMORY.lock().is_empty(), "the keyring was not used");
        assert!(!std::fs::read_to_string(&path)
            .expect("file")
            .contains("new-secret"));
        // As after a restart: the key comes from the keyring again.
        *KEY.lock() = None;
        assert_eq!(read(&path).expect("session").as_str(), "new-secret");
        clear(&path).expect("cleared");
        assert!(read(&path).is_none() && !path.exists());
    }

    /// Run it alone, without a D-Bus session.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires that there is no keyring"]
    fn without_a_keyring_nothing_is_written() {
        set_policy(Policy::Encrypted);
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("session.json");
        std::fs::write(&path, "old-secret").expect("old file");
        write(&path, "new-secret").expect("kept");
        assert!(!path.exists());
        assert_eq!(read(&path).expect("session").as_str(), "new-secret");
        assert!(!keeps_sessions());
        clear(&path).expect("cleared");
        assert!(read(&path).is_none());
    }
}
