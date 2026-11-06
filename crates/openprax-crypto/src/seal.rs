//! Authenticated encryption of blobs with per-file data keys (spec 5.3).

use std::fmt;

use chacha20poly1305::aead::{Aead, Payload};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{CryptoError, cipher, random_bytes, xnonce};

const NONCE_LEN: usize = 24;

/// A 256-bit key for one blob, e.g. one attachment.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct DataKey([u8; 32]);

impl DataKey {
    #[must_use]
    pub fn generate() -> Self {
        let mut k = [0u8; 32];
        random_bytes(&mut k);
        Self(k)
    }

    #[must_use]
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataKey(<redacted>)")
    }
}

/// Encrypts `plaintext`; the output is `nonce ‖ ciphertext+tag`. `aad` binds
/// the blob to its context (e.g. its content hash) so blobs cannot be swapped.
#[must_use]
pub fn seal(key: &[u8; 32], plaintext: &[u8], aad: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; NONCE_LEN];
    random_bytes(&mut nonce);
    let ct = cipher(key)
        .encrypt(
            &xnonce(&nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .expect("encryption cannot fail for in-memory buffers");
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// Reverses [`seal`].
pub fn open(key: &[u8; 32], sealed: &[u8], aad: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if sealed.len() < NONCE_LEN {
        return Err(CryptoError::Decrypt);
    }
    let (nonce, ct) = sealed.split_at(NONCE_LEN);
    let nonce: &[u8; NONCE_LEN] = nonce.try_into().expect("split at NONCE_LEN");
    cipher(key)
        .decrypt(&xnonce(nonce), Payload { msg: ct, aad })
        .map_err(|_| CryptoError::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_aad_binding() {
        let k = DataKey::generate();
        let s = seal(k.as_bytes(), b"Befund", b"ctx-a");
        assert_eq!(open(k.as_bytes(), &s, b"ctx-a").unwrap(), b"Befund");
        assert!(open(k.as_bytes(), &s, b"ctx-b").is_err());
        assert!(open(k.as_bytes(), &s[..10], b"ctx-a").is_err());
    }
}
