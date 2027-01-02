//! Apple Music integration errors.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppleError {
    #[error("http: {}", am_core::error_chain(.0))]
    Http(#[from] reqwest::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("url: {0}")]
    Url(#[from] url::ParseError),
    #[error("disallowed url: {0}")]
    DisallowedUrl(String),
    #[error("no developer token could be found in the web bundle")]
    TokenNotFound,
    #[error("developer token is malformed")]
    BadToken,
    #[error("the account has no Music-User-Token; sign in first")]
    NoUserToken,
    #[error("request rejected by Apple: {status} {body}")]
    Rejected { status: u16, body: String },
    #[error("storefront `{0}` is invalid")]
    Storefront(String),
    #[error("no playable rendition for this track ({0})")]
    NoRendition(String),
    /// Apple's answer does not say which item of the library it is.
    #[error("the library item of {0} is not certain")]
    LibraryItemUnclear(String),
    #[error("cannot move a playlist track from {from} to {to}: the playlist has {count}")]
    BadMove {
        from: usize,
        to: usize,
        count: usize,
    },
    /// The folder stays: something in it could be lost.
    #[error("the folder still has something in it")]
    FolderNotEmpty,
    /// A page is missing: what was read is not the whole list.
    #[error("the list Apple sent is not complete")]
    IncompleteList,
    #[error("manifest: {0}")]
    Manifest(String),
    #[error("station: {0}")]
    Station(String),
    #[error("byte range {start}+{len} is invalid for a {total} byte file")]
    BadRange { start: u64, len: u64, total: u64 },
    #[error("FairPlay: {0}")]
    FairPlay(String),
    #[error("key source: {0}")]
    KeySource(String),
    /// The store will not give this account the key; the web player may.
    #[error("key source: FPS refused the SPC: {0}")]
    KeyRefused(String),
    /// The Store session was refused and could not be renewed; the web player may
    /// still have the song.
    #[error("the Apple sign-in has expired: sign in again")]
    SessionExpired,
    /// Too much was asked in a short time, or the service is overloaded: the same
    /// request works again later.
    #[error("key source: Apple Music is busy: {reason}")]
    Busy {
        reason: String,
        /// When to ask again, if Apple says it.
        retry_after: Option<std::time::Duration>,
    },
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("audio: {0}")]
    Audio(#[from] am_audio::EngineError),
}

pub type Result<T> = std::result::Result<T, AppleError>;
