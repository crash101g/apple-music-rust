//! FairPlay Streaming: SPC v2 message builder, CKC unwrapping and `cbcs` sample
//! decryption.
//!
//! Ported from the reference Python implementation ("kotone"). The
//! pieces are kept separate so each can be checked against a reference vector:
//!
//! | Module | Role |
//! |---|---|
//! | [`session_key`] | `D(R2)`, `SessionKeyR1` builder and verifier |
//! | [`fields`] | `ExtDeviceAuthBlock` body and TLLV padding layout |
//! | [`tllv`] | plaintext TLLV stream builder and parser |
//! | [`movieid`] | `KDGenMovieId` PRNG |
//! | [`container`] | RSA-OAEP-SHA256 wrapping and the 304-byte SPC v2 header |
//! | [`generator`] | one complete SPC v2 message plus its CKC materials |
//! | [`ckc`] | CKC container parsing and content-key unwrapping |
//! | [`cbcs`] | ISO 23001-7 `cbcs` sample decryption (AES-128-CBC) |
//!
//! Everything is pure Rust integer arithmetic; no platform code, no native library.

pub mod cbcs;
pub mod ckc;
pub mod container;
pub mod crypto;
pub mod fields;
pub mod generator;
pub mod movieid;
pub mod rng;
pub mod session_key;
pub mod tables;
pub mod tllv;

/// Failures worth distinguishing for diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FpsError {
    #[error("bad input: {0}")]
    Bad(&'static str),
    #[error("reference vector mismatch: {0}")]
    Mismatch(&'static str),
}

pub type Result<T> = std::result::Result<T, FpsError>;

pub(crate) fn bad(what: &'static str) -> FpsError {
    FpsError::Bad(what)
}

pub(crate) fn read_array<const N: usize>(
    data: &[u8],
    offset: usize,
    what: &'static str,
) -> Result<[u8; N]> {
    let end = offset.checked_add(N).ok_or(bad(what))?;
    let slice = data.get(offset..end).ok_or(bad(what))?;
    slice.try_into().map_err(|_| bad(what))
}

pub(crate) fn read_u32_be(data: &[u8], offset: usize, what: &'static str) -> Result<u32> {
    Ok(u32::from_be_bytes(read_array::<4>(data, offset, what)?))
}

pub(crate) fn read_u64_be(data: &[u8], offset: usize, what: &'static str) -> Result<u64> {
    Ok(u64::from_be_bytes(read_array::<8>(data, offset, what)?))
}
