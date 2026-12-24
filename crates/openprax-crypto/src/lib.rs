//! Key management for openPrax (spec 9.1).
//!
//! A random 256-bit [`MasterKey`] encrypts the database and wraps per-file
//! attachment keys. Each user password and the printed [`RecoveryKey`] are
//! stretched with Argon2id into a key-encryption key that wraps a copy of the
//! master key ([`WrappedKey`]). Changing a password only rewraps.

mod error;
mod keys;
mod recovery;
mod seal;

pub use error::CryptoError;
pub use keys::{KdfParams, MasterKey, WrappedKey};
pub use recovery::RecoveryKey;
pub use seal::{DataKey, open, seal};

/// Builds an XChaCha20-Poly1305 cipher from a 256-bit key.
pub(crate) fn cipher(key: &[u8; 32]) -> chacha20poly1305::XChaCha20Poly1305 {
    use chacha20poly1305::KeyInit;
    chacha20poly1305::XChaCha20Poly1305::new(&(*key).into())
}

/// Converts a 24-byte nonce into the cipher's nonce type.
pub(crate) fn xnonce(nonce: &[u8; 24]) -> chacha20poly1305::XNonce {
    (*nonce).into()
}

/// Fills `buf` from the operating system's CSPRNG.
pub(crate) fn random_bytes(buf: &mut [u8]) {
    getrandom::fill(buf).expect("OS random number generator unavailable");
}

/// Random bytes from the operating system, e.g. for a salt.
#[must_use]
pub fn random<const N: usize>() -> [u8; N] {
    let mut buf = [0; N];
    random_bytes(&mut buf);
    buf
}
