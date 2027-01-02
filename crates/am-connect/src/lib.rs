//! Control and handoff of the playback between devices on the same network.
//!
//! Devices find each other over mDNS (`_applemusicrust._tcp.local.`) and talk over
//! a WebSocket. Each one has an Ed25519 key, and its identifier is a hash of that
//! key. A new device is accepted only while the person allows it, with a code of six
//! digits that goes through SPAKE2: whoever is on the network can try one code for
//! each one shown, and learns nothing to try the others with. Between paired devices
//! everything is encrypted (X25519 and ChaCha20-Poly1305).
//!
//! Nothing about the Apple account is sent or announced.

pub mod crypto;
pub mod error;
pub mod identity;
mod lan;
mod link;
pub mod manager;
pub mod protocol;

pub use error::{ConnectError, Result};
pub use identity::{default_device_name, now_unix_ms, TrustedPeer};
pub use manager::{ConnectConfig, ConnectEvent, ConnectHandle, ConnectManager, Failure};
pub use protocol::{
    DevicePlatform, DeviceSummary, PlaybackProgress, PlaybackSnapshot, RemoteCommand, RepeatMode,
    TrackSummary, TransportState,
};
