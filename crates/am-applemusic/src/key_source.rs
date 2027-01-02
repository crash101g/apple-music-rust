//! Content-key acquisition for FairPlay Streaming.
//!
//! A key source turns `(adamId, skd://…)` into the AES content key and IV returned by
//! Apple's FPS endpoint. There is one implementation: [`FpsKeySource`], which builds
//! the SPC, signs the store request with SAP and unwraps the CKC.

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use am_auth::store::StoreSession;
use am_auth::AuthError;
use parking_lot::Mutex;
use reqwest::Client;

use crate::error::{AppleError, Result};
use crate::session::SessionStore;

pub use am_auth::fps::ContentKey;

/// Provides FairPlay content keys.
#[async_trait::async_trait]
pub trait KeySource: Send + Sync {
    async fn key(&self, adam_id: &str, uri: &str) -> Result<ContentKey>;
    /// Short description for the diagnostics panel.
    fn describe(&self) -> String;
}

/// Gives another Store session in place of one that Apple has just refused.
#[async_trait::async_trait]
pub trait SessionRenewal: Send + Sync {
    /// `None` when there is no other one: only a new sign-in helps.
    async fn replace(&self, refused: &StoreSession) -> Option<StoreSession>;
}

/// How many sessions are tried after the first: the one saved for the cloud library,
/// and a fresh one if that is too old as well.
const RENEWALS: usize = 2;

/// How long no other session is asked for when even a fresh one was refused: then the
/// reason is not its age, and every song would sign in again for nothing.
const AFTER_REFUSALS: Duration = Duration::from_secs(10 * 60);
/// The same when there was none to have: the sign-in service may only be in trouble.
const AFTER_NO_RENEWAL: Duration = Duration::from_secs(60);

/// Native FairPlay Streaming key source.
///
/// The store session lives in `session.json`; reading it on each request means a new
/// sign-in takes effect without rebuilding the services. The certificate bundle is
/// cached next to the session.
pub struct FpsKeySource {
    http: Client,
    session: SessionStore,
    cert_path: PathBuf,
    cert: tokio::sync::OnceCell<Vec<u8>>,
    renewal: Option<Arc<dyn SessionRenewal>>,
    /// The token of the saved session that Apple refused, with the session that took
    /// its place. A new sign-in saves another token and so ends this.
    replaced: Mutex<Option<(String, StoreSession)>>,
    /// The token of the saved session that could not be replaced, and until when that
    /// is not tried again.
    resting: Mutex<Option<(String, Instant)>>,
}

impl FpsKeySource {
    pub fn new(http: Client, session: SessionStore, cert_path: PathBuf) -> Self {
        Self {
            http,
            session,
            cert_path,
            cert: tokio::sync::OnceCell::new(),
            renewal: None,
            replaced: Mutex::new(None),
            resting: Mutex::new(None),
        }
    }

    pub fn with_renewal(mut self, renewal: Arc<dyn SessionRenewal>) -> Self {
        self.renewal = Some(renewal);
        self
    }

    /// Asks with the saved session and, when Apple says it has expired, with the one
    /// that replaces it.
    async fn ask<T, F>(
        &self,
        saved: &StoreSession,
        mut attempt: impl FnMut(StoreSession) -> F,
    ) -> std::result::Result<T, AuthError>
    where
        F: Future<Output = std::result::Result<T, AuthError>>,
    {
        let token = &saved.password_token;
        let mut session = match &*self.replaced.lock() {
            Some((old, fresh)) if old == token => fresh.clone(),
            _ => saved.clone(),
        };
        let resting = matches!(&*self.resting.lock(),
            Some((old, until)) if old == token && Instant::now() < *until);
        let mut left = if resting { 0 } else { RENEWALS };
        loop {
            match attempt(session.clone()).await {
                Err(AuthError::SessionExpired) => {}
                // Another kind of session may be refused in another way: what matters
                // is still that the saved one has expired.
                Err(AuthError::Unexpected(status, reason)) if session.password_token != *token => {
                    tracing::warn!(status, %reason, "no key with the session that replaced the saved one");
                    return Err(AuthError::SessionExpired);
                }
                answer => return answer,
            }
            let Some(renewal) = self.renewal.as_ref().filter(|_| !resting) else {
                return Err(AuthError::SessionExpired);
            };
            if left == 0 {
                self.rest(token, AFTER_REFUSALS);
                return Err(AuthError::SessionExpired);
            }
            left -= 1;
            tracing::info!("the Store session has expired, replacing it");
            let Some(fresh) = renewal.replace(&session).await else {
                self.rest(token, AFTER_NO_RENEWAL);
                return Err(AuthError::SessionExpired);
            };
            *self.replaced.lock() = Some((token.clone(), fresh.clone()));
            session = fresh;
        }
    }

    fn rest(&self, token: &str, time: Duration) {
        *self.resting.lock() = Some((token.to_owned(), Instant::now() + time));
    }

    async fn certificate(&self) -> Result<Vec<u8>> {
        let cached = self
            .cert
            .get_or_try_init(|| async {
                if let Ok(bytes) = tokio::fs::read(&self.cert_path).await {
                    if !bytes.is_empty() {
                        return Ok::<Vec<u8>, AppleError>(bytes);
                    }
                }
                let bytes = am_auth::fps::fetch_certificate(&self.http)
                    .await
                    .map_err(|error| AppleError::KeySource(error.to_string()))?;
                if let Some(parent) = self.cert_path.parent() {
                    let _ = tokio::fs::create_dir_all(parent).await;
                }
                let _ = tokio::fs::write(&self.cert_path, &bytes).await;
                Ok(bytes)
            })
            .await?;
        Ok(cached.clone())
    }
}

#[async_trait::async_trait]
impl KeySource for FpsKeySource {
    async fn key(&self, adam_id: &str, uri: &str) -> Result<ContentKey> {
        let session = self
            .session
            .load()
            .ok_or_else(|| AppleError::KeySource("no saved session: sign in".into()))?;
        // Refused like the store refuses a key, so that playback and downloads
        // take the web player's copy.
        if session.web_only {
            return Err(AppleError::KeyRefused("web access only".into()));
        }
        let store = session.store.as_ref().ok_or_else(|| {
            AppleError::KeySource("no Store session: sign in with email and password".into())
        })?;
        let data_dir =
            self.session.path().parent().ok_or_else(|| {
                AppleError::KeySource("unknown data folder of the session".into())
            })?;
        let store_text = tokio::fs::read_to_string(data_dir.join("store_device.json"))
            .await
            .map_err(|_| {
                AppleError::KeySource("the Store device state is missing: sign in".into())
            })?;
        let store_device = am_auth::adi::State::from_json(&store_text)
            .map_err(|error| AppleError::KeySource(format!("invalid Store state: {error}")))?;
        let windows_device = tokio::fs::read_to_string(data_dir.join("auth_device.json"))
            .await
            .ok()
            .and_then(|text| am_auth::adi::State::from_json(&text).ok());
        let cert = self.certificate().await?;
        let (store_device, windows_device, cert) = (&store_device, windows_device.as_ref(), &cert);
        self.ask(store, |store| async move {
            am_auth::fps::fetch_content_key(
                &self.http,
                store_device,
                windows_device,
                &store,
                cert,
                adam_id,
                uri,
            )
            .await
        })
        .await
        .map_err(|error| match error {
            AuthError::KeyRefused(message) => AppleError::KeyRefused(message),
            AuthError::SessionExpired => AppleError::SessionExpired,
            AuthError::Throttled {
                status,
                retry_after,
            } => AppleError::Busy {
                reason: format!("HTTP {status}"),
                retry_after,
            },
            other => AppleError::KeySource(other.to_string()),
        })
    }

    fn describe(&self) -> String {
        "native FairPlay (SPC/CKC)".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn web_access_sends_playback_to_the_web_player() {
        let dir = tempfile::tempdir().expect("folder");
        let store = SessionStore::new(dir.path().join("session.json"));
        let mut session = crate::session::Session::new("user", "developer");
        session.web_only = true;
        store.save(&session).expect("saved");
        let source = FpsKeySource::new(Client::new(), store, dir.path().join("cert.der"));
        let answer = source.key("1", "skd://song").await;
        assert!(matches!(answer, Err(AppleError::KeyRefused(_))));
    }

    fn store(token: &str) -> StoreSession {
        StoreSession::new("guid", "1", token, "143450-2,31")
    }

    /// Gives its sessions one after the other, noting which ones were refused.
    struct Renewals {
        left: Mutex<Vec<&'static str>>,
        refused: Mutex<Vec<String>>,
    }

    #[async_trait::async_trait]
    impl SessionRenewal for Renewals {
        async fn replace(&self, refused: &StoreSession) -> Option<StoreSession> {
            self.refused.lock().push(refused.password_token.clone());
            self.left.lock().pop().map(store)
        }
    }

    fn source_with(left: &[&'static str]) -> (FpsKeySource, Arc<Renewals>) {
        let renewals = Arc::new(Renewals {
            left: Mutex::new(left.iter().rev().copied().collect()),
            refused: Mutex::default(),
        });
        let source = FpsKeySource::new(
            Client::new(),
            SessionStore::new(PathBuf::from("missing.json")),
            PathBuf::from("cert.der"),
        )
        .with_renewal(renewals.clone());
        (source, renewals)
    }

    /// The tokens a request was made with, when Apple accepts only `good`.
    async fn asked(source: &FpsKeySource, saved: &str, good: &str) -> (Vec<String>, bool) {
        let tokens = Mutex::new(Vec::new());
        let answer = source
            .ask(&store(saved), |session| {
                tokens.lock().push(session.password_token.clone());
                let accepted = session.password_token == good;
                async move { accepted.then_some(()).ok_or(AuthError::SessionExpired) }
            })
            .await;
        assert!(matches!(answer, Ok(()) | Err(AuthError::SessionExpired)));
        (tokens.into_inner(), answer.is_ok())
    }

    #[tokio::test]
    async fn an_expired_session_is_renewed_and_the_new_one_is_kept() {
        let (source, renewals) = source_with(&["stale", "fresh"]);
        let (tokens, accepted) = asked(&source, "old", "fresh").await;
        assert_eq!(tokens, ["old", "stale", "fresh"]);
        assert!(accepted);
        assert_eq!(*renewals.refused.lock(), ["old", "stale"]);
        // The next song does not ask with the old one again.
        assert_eq!(asked(&source, "old", "fresh").await.0, ["fresh"]);
        // A new sign-in comes before the session that replaced the last one.
        assert_eq!(asked(&source, "signed", "signed").await.0, ["signed"]);
    }

    #[tokio::test]
    async fn without_another_session_the_refusal_is_final() {
        let (source, _) = source_with(&[]);
        assert_eq!(
            asked(&source, "old", "fresh").await,
            (vec!["old".into()], false)
        );
        let (source, _) = source_with(&["a", "b", "c"]);
        let (tokens, accepted) = asked(&source, "old", "fresh").await;
        assert_eq!(tokens, ["old", "a", "b"]);
        assert!(!accepted);
    }

    #[tokio::test]
    async fn a_refused_fresh_session_does_not_make_every_song_sign_in_again() {
        let (source, renewals) = source_with(&["a", "b", "c", "d"]);
        asked(&source, "old", "none").await;
        assert_eq!(renewals.refused.lock().len(), 2);
        for _ in 0..5 {
            assert_eq!(asked(&source, "old", "none").await.0, ["b"]);
        }
        assert_eq!(renewals.refused.lock().len(), 2);
        // Apple takes it after all, and a new sign-in is not held back.
        assert!(asked(&source, "old", "b").await.1);
        assert_eq!(asked(&source, "signed", "c").await.0, ["signed", "c"]);

        // The same when there is nothing to replace it with.
        let (source, renewals) = source_with(&[]);
        for _ in 0..3 {
            assert_eq!(asked(&source, "old", "none").await.0, ["old"]);
        }
        assert_eq!(renewals.refused.lock().len(), 1);
    }

    #[tokio::test]
    async fn another_refusal_of_the_replacement_is_still_an_expired_session() {
        let (source, _) = source_with(&["other"]);
        let answer: std::result::Result<(), _> = source
            .ask(&store("old"), |session| async move {
                Err(match session.password_token.as_str() {
                    "old" => AuthError::SessionExpired,
                    _ => AuthError::Unexpected(403, String::new()),
                })
            })
            .await;
        assert!(matches!(answer, Err(AuthError::SessionExpired)));
        // Of the saved session it stays what it is.
        let answer: std::result::Result<(), _> = source
            .ask(&store("good"), |_| async {
                Err(AuthError::Unexpected(403, String::new()))
            })
            .await;
        assert!(matches!(answer, Err(AuthError::Unexpected(403, _))));
    }

    #[tokio::test]
    async fn a_cached_certificate_is_read_back() {
        let dir = tempfile::tempdir().expect("folder");
        let cert_path = dir.path().join("cert.der");
        tokio::fs::write(&cert_path, b"certificate")
            .await
            .expect("written");
        let source = FpsKeySource::new(
            Client::new(),
            SessionStore::new(dir.path().join("session.json")),
            cert_path,
        );
        assert_eq!(source.certificate().await.expect("cert"), b"certificate");
    }

    #[test]
    fn key_source_describes_itself() {
        let source = FpsKeySource::new(
            Client::new(),
            SessionStore::new(PathBuf::from("missing.json")),
            PathBuf::from("cert.der"),
        );
        assert!(source.describe().contains("FairPlay"));
    }
}
