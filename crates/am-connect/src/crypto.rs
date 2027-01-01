//! The handshake of two devices, the pairing code and the encryption of what follows.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret as X25519Secret};
use zeroize::Zeroizing;

use crate::error::{ConnectError, Result};
use crate::identity::{device_id_of, DeviceIdentity};
use crate::protocol::DevicePlatform;

const SESSION_AAD: &[u8] = b"am-connect-v2-frame";

/// The key of one connection only.
pub struct EphemeralKeypair {
    secret: X25519Secret,
    pub public: [u8; 32],
    pub nonce: [u8; 16],
}

impl EphemeralKeypair {
    pub fn generate() -> Self {
        let mut raw = Zeroizing::new([0u8; 32]);
        rand::thread_rng().fill_bytes(raw.as_mut());
        let secret = X25519Secret::from(*raw);
        let public = X25519Public::from(&secret).to_bytes();
        let mut nonce = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut nonce);
        Self {
            secret,
            public,
            nonce,
        }
    }
}

/// The first frame of both sides.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub name: String,
    pub platform: DevicePlatform,
    pub ed25519_pub: [u8; 32],
    pub x25519_pub: [u8; 32],
    pub nonce: [u8; 16],
    /// Of the keys and the nonce above, with the Ed25519 key.
    pub signature: Vec<u8>,
}

impl Hello {
    pub fn build(
        identity: &DeviceIdentity,
        name: &str,
        platform: DevicePlatform,
        eph: &EphemeralKeypair,
    ) -> Self {
        let mut hello = Self {
            name: name.to_string(),
            platform,
            ed25519_pub: identity.public_key,
            x25519_pub: eph.public,
            nonce: eph.nonce,
            signature: Vec::new(),
        };
        hello.signature = identity.sign(&hello.signed()).to_vec();
        hello
    }

    fn signed(&self) -> Vec<u8> {
        let mut out = b"am-connect-v2-hello\0".to_vec();
        out.extend_from_slice(&self.ed25519_pub);
        out.extend_from_slice(&self.x25519_pub);
        out.extend_from_slice(&self.nonce);
        out
    }

    /// The identifier that goes with the key: nobody can use the one of another.
    pub fn device_id(&self) -> String {
        device_id_of(&self.ed25519_pub)
    }

    pub fn verify(&self) -> Result<()> {
        let signature: [u8; 64] = self
            .signature
            .as_slice()
            .try_into()
            .map_err(|_| ConnectError::Crypto("invalid signature length"))?;
        DeviceIdentity::verify(&self.ed25519_pub, &self.signed(), &signature)
    }
}

/// A hash of the shared secret and of both hellos. A device in the middle gets a
/// different one on each side.
#[derive(Clone)]
pub struct Binding([u8; 32]);

/// What two devices share after both hellos. `first` is the one that connected.
pub fn agree(
    eph: &EphemeralKeypair,
    ours: &Hello,
    theirs: &Hello,
    first: bool,
) -> Result<(Sealer, Opener, Binding)> {
    let shared = eph
        .secret
        .diffie_hellman(&X25519Public::from(theirs.x25519_pub));
    if !shared.was_contributory() {
        return Err(ConnectError::Crypto("weak key"));
    }
    let (one, two) = if first {
        (ours, theirs)
    } else {
        (theirs, ours)
    };
    let mut hasher = Sha256::new();
    hasher.update(b"am-connect-v2-transcript\0");
    hasher.update(shared.as_bytes());
    hasher.update(one.signed());
    hasher.update(two.signed());
    let transcript: [u8; 32] = hasher.finalize().into();
    let key = |direction: &[u8]| tag(&transcript, direction, &[]);
    let (tx, rx) = if first {
        (key(b"1to2"), key(b"2to1"))
    } else {
        (key(b"2to1"), key(b"1to2"))
    };
    let sealer = Sealer {
        key: ChaCha20Poly1305::new((&tx).into()),
        seq: 0,
    };
    let opener = Opener {
        key: ChaCha20Poly1305::new((&rx).into()),
        seq: 0,
    };
    Ok((sealer, opener, Binding(transcript)))
}

fn mac(key: &[u8], label: &[u8], data: &[u8]) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("any length is fine");
    mac.update(b"am-connect-v2\0");
    mac.update(label);
    mac.update(b"\0");
    mac.update(data);
    mac
}

fn tag(key: &[u8], label: &[u8], data: &[u8]) -> [u8; 32] {
    mac(key, label, data).finalize().into_bytes().into()
}

const ASKER: &[u8] = b"asker";
const SHOWER: &[u8] = b"shower";

/// A new code of six digits.
pub fn new_pin() -> String {
    use rand::Rng;
    format!("{:06}", rand::thread_rng().gen_range(0..1_000_000))
}

/// The side that shows the code, waiting for the proof of the other one.
pub struct PinShown(Spake2<Ed25519Group>);

/// Shows `pin` to a device: what to keep and what to send.
pub fn show_pin(pin: &str, asker: &str, shower: &str) -> (PinShown, Vec<u8>) {
    let (state, message) = Spake2::<Ed25519Group>::start_b(
        &Password::new(pin.as_bytes()),
        &Identity::new(asker.as_bytes()),
        &Identity::new(shower.as_bytes()),
    );
    (PinShown(state), message)
}

impl PinShown {
    /// Checks the only proof allowed for this code. Gives the answer that proves
    /// to the other side that this one knows the code too.
    pub fn check(self, message: &[u8], proof: &[u8], binding: &Binding) -> Option<[u8; 32]> {
        let key = Zeroizing::new(self.0.finish(message).ok()?);
        mac(&key, ASKER, &binding.0).verify_slice(proof).ok()?;
        Some(tag(&key, SHOWER, &binding.0))
    }
}

/// The side where the code was typed, waiting for the answer.
pub struct PinTyped(Zeroizing<Vec<u8>>);

/// Answers a device that shows a code with the one typed here: what to keep, and
/// the message and the proof to send.
pub fn type_pin(
    pin: &str,
    asker: &str,
    shower: &str,
    message: &[u8],
    binding: &Binding,
) -> Option<(PinTyped, Vec<u8>, [u8; 32])> {
    let (state, ours) = Spake2::<Ed25519Group>::start_a(
        &Password::new(pin.as_bytes()),
        &Identity::new(asker.as_bytes()),
        &Identity::new(shower.as_bytes()),
    );
    let key = Zeroizing::new(state.finish(message).ok()?);
    let proof = tag(&key, ASKER, &binding.0);
    Some((PinTyped(key), ours, proof))
}

impl PinTyped {
    /// Whether the other device really showed the code.
    pub fn check(&self, answer: &[u8], binding: &Binding) -> bool {
        mac(&self.0, SHOWER, &binding.0)
            .verify_slice(answer)
            .is_ok()
    }
}

/// Encrypts what goes out.
pub struct Sealer {
    key: ChaCha20Poly1305,
    seq: u64,
}

impl Sealer {
    pub fn seal(&mut self, plain: &[u8]) -> Result<Vec<u8>> {
        let nonce = seq_nonce(self.seq);
        self.seq = next(self.seq)?;
        let payload = Payload {
            msg: plain,
            aad: SESSION_AAD,
        };
        self.key
            .encrypt(Nonce::from_slice(&nonce), payload)
            .map_err(|_| ConnectError::Crypto("encryption failed"))
    }
}

/// Decrypts what comes in.
pub struct Opener {
    key: ChaCha20Poly1305,
    seq: u64,
}

impl Opener {
    /// The frames come in order over one connection, so the number of the next one
    /// is known: a repeated, missing or altered frame does not open.
    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>> {
        let nonce = seq_nonce(self.seq);
        let payload = Payload {
            msg: sealed,
            aad: SESSION_AAD,
        };
        let plain = self
            .key
            .decrypt(Nonce::from_slice(&nonce), payload)
            .map_err(|_| ConnectError::Crypto("decryption failed"))?;
        self.seq = next(self.seq)?;
        Ok(plain)
    }
}

fn next(seq: u64) -> Result<u64> {
    seq.checked_add(1)
        .ok_or(ConnectError::Crypto("too many frames"))
}

fn seq_nonce(seq: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[4..12].copy_from_slice(&seq.to_be_bytes());
    nonce
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Side {
        id: String,
        eph: EphemeralKeypair,
        hello: Hello,
    }

    fn side() -> Side {
        let identity = DeviceIdentity::generate();
        let eph = EphemeralKeypair::generate();
        let hello = Hello::build(&identity, "Device", DevicePlatform::Linux, &eph);
        Side {
            id: identity.device_id(),
            eph,
            hello,
        }
    }

    type Ends = (Sealer, Opener, Binding);

    fn hands(one: &Side, two: &Side) -> (Ends, Ends) {
        (
            agree(&one.eph, &one.hello, &two.hello, true).unwrap(),
            agree(&two.eph, &two.hello, &one.hello, false).unwrap(),
        )
    }

    #[test]
    fn frames_open_once_in_order_and_a_forged_one_does_no_harm() {
        let ((mut a, mut a_in, _), (_, mut b, _)) = hands(&side(), &side());
        let first = a.seal(b"play").unwrap();
        let second = a.seal(b"pause").unwrap();
        assert!(b.open(&second).is_err());
        assert!(b.open(&[0xff; 40]).is_err());
        assert_eq!(b.open(&first).unwrap(), b"play");
        assert!(b.open(&first).is_err());
        assert_eq!(b.open(&second).unwrap(), b"pause");
        // Nothing sent one way opens the other way.
        assert!(a_in.open(&first).is_err());
    }

    #[test]
    fn a_hello_belongs_to_its_key() {
        let (a, b) = (side(), side());
        a.hello.verify().unwrap();
        assert_eq!(a.hello.device_id(), a.id);
        let mut forged = a.hello.clone();
        forged.x25519_pub = b.hello.x25519_pub;
        assert!(forged.verify().is_err());
        let mut forged = b.hello.clone();
        forged.ed25519_pub = a.hello.ed25519_pub;
        assert!(forged.verify().is_err());
    }

    #[test]
    fn the_right_code_convinces_both_sides_and_a_wrong_one_neither() {
        let (a, b) = (side(), side());
        let ((_, _, at_a), (_, _, at_b)) = hands(&a, &b);
        for (typed, right) in [("123456", true), ("123457", false)] {
            let (shown, challenge) = show_pin("123456", &a.id, &b.id);
            let (kept, message, proof) = type_pin(typed, &a.id, &b.id, &challenge, &at_a).unwrap();
            let answer = shown.check(&message, &proof, &at_b);
            assert_eq!(answer.is_some(), right);
            // Without the code there is no answer to give: not the proof sent
            // back, nor anything else.
            assert!(!kept.check(&proof, &at_a));
            assert!(!kept.check(&[0; 32], &at_a));
            if let Some(answer) = answer {
                assert!(kept.check(&answer, &at_a));
            }
        }
    }

    #[test]
    fn a_device_in_the_middle_cannot_pass_the_code_on() {
        let (a, b, middle) = (side(), side(), side());
        let ((_, _, at_a), _) = hands(&a, &middle);
        let (_, (_, _, at_b)) = hands(&middle, &b);
        // It forwards every message, under the names of the real devices.
        let (shown, challenge) = show_pin("123456", &a.id, &b.id);
        let (_, message, proof) = type_pin("123456", &a.id, &b.id, &challenge, &at_a).unwrap();
        assert!(shown.check(&message, &proof, &at_b).is_none());
    }
}
