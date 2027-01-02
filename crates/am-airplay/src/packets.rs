//! The UDP packets around the sound: timing, synchronisation and audio.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds from 1900 to 1970.
const NTP_EPOCH: u64 = 2_208_988_800;

/// The time of now as NTP writes it: seconds and fraction, 32 bits each.
pub fn ntp_now() -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let fraction = (u64::from(now.subsec_nanos()) << 32) / 1_000_000_000;
    ((now.as_secs() + NTP_EPOCH) << 32) | fraction
}

/// The answer to a question about the time.
pub fn timing_reply(request: &[u8], now: u64) -> Option<[u8; 32]> {
    if request.len() < 32 || request[1] & 0x7F != 0x52 {
        return None;
    }
    let mut reply = [0; 32];
    reply[..4].copy_from_slice(&[0x80, 0xD3, 0x00, 0x07]);
    // When the question was sent, then when it arrived and when this answer left.
    reply[8..16].copy_from_slice(&request[24..32]);
    reply[16..24].copy_from_slice(&now.to_be_bytes());
    reply[24..32].copy_from_slice(&now.to_be_bytes());
    Some(reply)
}

/// Tells that at `now` the receiver plays `timestamp - latency`.
pub fn sync(first: bool, timestamp: u32, latency: u32, now: u64) -> [u8; 20] {
    let mut packet = [0; 20];
    packet[..4].copy_from_slice(&[if first { 0x90 } else { 0x80 }, 0xD4, 0x00, 0x07]);
    packet[4..8].copy_from_slice(&timestamp.wrapping_sub(latency).to_be_bytes());
    packet[8..16].copy_from_slice(&now.to_be_bytes());
    packet[16..20].copy_from_slice(&timestamp.to_be_bytes());
    packet
}

pub fn audio_header(first: bool, sequence: u16, timestamp: u32, source: u32) -> [u8; 12] {
    let mut header = [0; 12];
    header[..2].copy_from_slice(&[0x80, if first { 0xE0 } else { 0x60 }]);
    header[2..4].copy_from_slice(&sequence.to_be_bytes());
    header[4..8].copy_from_slice(&timestamp.to_be_bytes());
    header[8..].copy_from_slice(&source.to_be_bytes());
    header
}

/// The first sequence number a receiver missed, and how many.
pub fn missing(request: &[u8]) -> Option<(u16, u16)> {
    if request.len() < 8 || request[1] & 0x7F != 0x55 {
        return None;
    }
    let number = |at: usize| u16::from_be_bytes([request[at], request[at + 1]]);
    Some((number(4), number(6)))
}

/// A packet sent again.
pub fn resent(packet: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80, 0xD6, packet[2], packet[3]];
    out.extend_from_slice(packet);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_answered_with_the_moment_of_the_question() {
        let mut request = [0; 32];
        request[..2].copy_from_slice(&[0x80, 0xD2]);
        request[24..32].copy_from_slice(&5u64.to_be_bytes());
        let reply = timing_reply(&request, 9).expect("a reply");
        assert_eq!(reply[8..16], 5u64.to_be_bytes());
        assert_eq!(reply[24..32], 9u64.to_be_bytes());
        assert!(timing_reply(&request[..8], 9).is_none());
    }

    #[test]
    fn a_request_to_send_again_names_the_packets() {
        assert_eq!(missing(&[0x80, 0xD5, 0, 1, 0, 40, 0, 3]), Some((40, 3)));
        assert_eq!(missing(&[0x80, 0xD4, 0, 1, 0, 40, 0, 3]), None);
    }
}
