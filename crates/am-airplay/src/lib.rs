//! Sending sound to AirPlay receivers: AirPlay 2 or the one before, one receiver at a time.
//!
//! Only what a speaker needs: transient pairing, an encrypted RTSP session, NTP
//! timing and a realtime ALAC stream. Receivers that ask for a code or a password
//! are not supported.

mod alac;
mod crypto;
mod discover;
mod packets;
mod rtsp;
mod session;
mod tlv;

pub use discover::{receivers, Access, Receiver};
pub use session::{Fill, Stream, FRAMES_PER_PACKET, LATENCY_MS, SAMPLE_RATE};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network: {0}")]
    Io(#[from] std::io::Error),
    #[error("the receiver refused {what} with status {status}")]
    Refused { what: &'static str, status: u16 },
    #[error("the receiver refused to connect: {}", .0.refusal())]
    NotAllowed(Access),
    #[error("it only takes sound protected by Apple")]
    Protected,
    #[error("the receiver did not answer as AirPlay does: {0}")]
    Protocol(&'static str),
}
