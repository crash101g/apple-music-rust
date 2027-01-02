//! The cryptography of transient pairing: SRP-6a with SHA-512 on the 3072 bit group,
//! then HKDF keys and ChaCha20-Poly1305 for the session.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hmac::{Hmac, Mac};
use num_bigint::BigUint;
use sha2::{Digest, Sha512};

/// The code every receiver that pairs on its own expects.
pub const TRANSIENT_CODE: &str = "3939";
const USER: &str = "Pair-Setup";
/// RFC 5054, 3072 bits.
const GROUP: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD129024E088A67CC74",
    "020BBEA63B139B22514A08798E3404DDEF9519B3CD3A431B302B0A6DF25F1437",
    "4FE1356D6D51C245E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3DC2007CB8A163BF05",
    "98DA48361C55D39A69163FA8FD24CF5F83655D23DCA3AD961C62F356208552BB",
    "9ED529077096966D670C354E4ABC9804F1746C08CA18217C32905E462E36CE3B",
    "E39E772C180E86039B2783A2EC07A28FB5C55DF06F4C52C9DE2BCBF695581718",
    "3995497CEA956AE515D2261898FA051015728E5A8AAAC42DAD33170D04507A33",
    "A85521ABDF1CBA64ECFB850458DBEF0A8AEA71575D060C7DB3970F85A6E1E4C7",
    "ABF5AE8CDB0933D71E8C94E04A25619DCEE3D2261AD2EE6BF12FFA06D98A0864",
    "D87602733EC86A64521F2B18177B200CBBE117577A615D6C770988C0BAD946E2",
    "08E24FA074E5AB3143DB5BFCE0FD108E4B82D120A93AD2CAFFFFFFFFFFFFFFFF"
);
const LENGTH: usize = 384;

fn hash(parts: &[&[u8]]) -> Vec<u8> {
    let mut digest = Sha512::new();
    for part in parts {
        digest.update(part);
    }
    digest.finalize().to_vec()
}

fn number(bytes: &[u8]) -> BigUint {
    BigUint::from_bytes_be(bytes)
}

fn padded(value: &BigUint) -> Vec<u8> {
    let raw = value.to_bytes_be();
    let mut out = vec![0; LENGTH.saturating_sub(raw.len())];
    out.extend_from_slice(&raw);
    out
}

fn group() -> (BigUint, BigUint) {
    let n = BigUint::parse_bytes(GROUP.as_bytes(), 16).expect("the group is hexadecimal");
    (n, BigUint::from(5u32))
}

pub struct Proof {
    pub public_key: Vec<u8>,
    pub proof: Vec<u8>,
    /// What the receiver must answer to show it knows the code too.
    pub expected: Vec<u8>,
    /// The secret every key of the session comes from.
    pub key: Vec<u8>,
}

/// The second step of SRP for a receiver's `salt` and `server` public value. `secret`
/// is random.
pub fn prove(secret: &[u8], salt: &[u8], server: &[u8]) -> Option<Proof> {
    let (n, g) = group();
    let b = number(server);
    if &b % &n == BigUint::default() {
        return None;
    }
    let a = number(secret);
    let public = g.modpow(&a, &n);
    let k = number(&hash(&[&padded(&n), &padded(&g)]));
    let u = number(&hash(&[&padded(&public), &padded(&b)]));
    let identity = hash(&[format!("{USER}:{TRANSIENT_CODE}").as_bytes()]);
    let x = number(&hash(&[salt, &identity]));
    let subtrahend = (&k * g.modpow(&x, &n)) % &n;
    let base = ((&b % &n) + &n - subtrahend) % &n;
    let shared = base.modpow(&(&a + &u * &x), &n);
    let key = hash(&[&shared.to_bytes_be()]);

    let mut mixed = hash(&[&n.to_bytes_be()]);
    for (byte, other) in mixed.iter_mut().zip(hash(&[&g.to_bytes_be()])) {
        *byte ^= other;
    }
    let public = public.to_bytes_be();
    let proof = hash(&[
        &mixed,
        &hash(&[USER.as_bytes()]),
        salt,
        &public,
        &b.to_bytes_be(),
        &key,
    ]);
    let expected = hash(&[&public, &proof, &key]);
    Some(Proof {
        public_key: public,
        proof,
        expected,
        key,
    })
}

/// HKDF-SHA512 with a 32 byte output.
pub fn derive(secret: &[u8], salt: &str, info: &str) -> [u8; 32] {
    let mac = |key: &[u8], parts: &[&[u8]]| {
        let mut mac = <Hmac<Sha512> as Mac>::new_from_slice(key).expect("any key length");
        for part in parts {
            mac.update(part);
        }
        mac.finalize().into_bytes()
    };
    let extracted = mac(salt.as_bytes(), &[secret]);
    let expanded = mac(&extracted, &[info.as_bytes(), &[1]]);
    let mut key = [0; 32];
    key.copy_from_slice(&expanded[..32]);
    key
}

/// A key with the counter its nonces come from.
pub struct Sealer {
    cipher: ChaCha20Poly1305,
    counter: u64,
}

impl Sealer {
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: ChaCha20Poly1305::new(Key::from_slice(key)),
            counter: 0,
        }
    }

    fn nonce(&mut self) -> ([u8; 12], u64) {
        let counter = self.counter;
        self.counter += 1;
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&counter.to_le_bytes());
        (nonce, counter)
    }

    /// The sealed text with its tag, and the number of its nonce.
    pub fn seal(&mut self, plain: &[u8], aad: &[u8]) -> (Vec<u8>, u64) {
        let (nonce, counter) = self.nonce();
        let payload = Payload { msg: plain, aad };
        let sealed = self
            .cipher
            .encrypt(Nonce::from_slice(&nonce), payload)
            .expect("a packet is far below the limit of the cipher");
        (sealed, counter)
    }

    pub fn open(&mut self, sealed: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
        let (nonce, _) = self.nonce();
        let payload = Payload { msg: sealed, aad };
        self.cipher.decrypt(Nonce::from_slice(&nonce), payload).ok()
    }
}

/// The side of the receiver, for the tests.
#[cfg(test)]
pub mod test_support {
    use super::*;

    pub struct Server {
        pub public: Vec<u8>,
        b: BigUint,
        verifier: BigUint,
    }

    pub fn server_values(salt: &[u8], secret: &[u8]) -> Server {
        let (n, g) = group();
        let identity = hash(&[format!("{USER}:{TRANSIENT_CODE}").as_bytes()]);
        let verifier = g.modpow(&number(&hash(&[salt, &identity])), &n);
        let k = number(&hash(&[&padded(&n), &padded(&g)]));
        let b = number(secret);
        let public = (&k * &verifier + g.modpow(&b, &n)) % &n;
        Server {
            public: public.to_bytes_be(),
            b,
            verifier,
        }
    }

    impl Server {
        /// The session key for the sender's public value.
        pub fn secret(&self, a: &BigUint) -> Vec<u8> {
            let (n, _) = group();
            let b = number(&self.public);
            let u = number(&hash(&[&padded(a), &padded(&b)]));
            let shared = (a * self.verifier.modpow(&u, &n)).modpow(&self.b, &n);
            hash(&[&shared.to_bytes_be()])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sides of SRP must reach the same key.
    #[test]
    fn a_receiver_that_knows_the_code_reaches_the_same_key() {
        let salt = [7u8; 16];
        let server = test_support::server_values(&salt, &[9u8; 32]);
        let proof = prove(&[5u8; 32], &salt, &server.public).expect("a proof");
        assert_eq!(proof.key, server.secret(&number(&proof.public_key)));
    }

    #[test]
    fn what_is_sealed_opens_in_the_same_order() {
        let key = derive(b"secret", "salt", "info");
        let (mut out, mut back) = (Sealer::new(&key), Sealer::new(&key));
        for text in [&b"first"[..], b"second"] {
            let (sealed, _) = out.seal(text, b"aad");
            assert_eq!(back.open(&sealed, b"aad").as_deref(), Some(text));
        }
    }
}
