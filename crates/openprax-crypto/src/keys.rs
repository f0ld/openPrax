use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{CryptoError, cipher, random_bytes, xnonce};

const KEY_LEN: usize = 32;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const WRAP_AAD: &[u8] = b"openprax/keyslot/v1";

/// The 256-bit key that encrypts all practice data.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct MasterKey([u8; KEY_LEN]);

impl MasterKey {
    #[must_use]
    pub fn generate() -> Self {
        let mut key = [0u8; KEY_LEN];
        random_bytes(&mut key);
        Self(key)
    }

    #[must_use]
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// The raw-key form `SQLCipher` expects for `PRAGMA key`: `x'<64 hex>'`.
    #[must_use]
    pub fn sqlcipher_key(&self) -> Zeroizing<String> {
        let mut hex = Zeroizing::new(hex::encode(self.0));
        let key = Zeroizing::new(format!("x'{}'", hex.as_str()));
        hex.zeroize();
        key
    }
}

impl fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MasterKey(<redacted>)")
    }
}

/// Argon2id cost parameters. Stored next to each wrapped key so they can be
/// raised later without breaking existing key slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl Default for KdfParams {
    /// 64 MiB, 3 passes (spec 5.2, OWASP).
    fn default() -> Self {
        Self {
            memory_kib: 64 * 1024,
            iterations: 3,
            parallelism: 1,
        }
    }
}

impl KdfParams {
    /// Cheap parameters for tests only.
    #[doc(hidden)]
    #[must_use]
    pub const fn insecure_for_tests() -> Self {
        Self {
            memory_kib: 64,
            iterations: 1,
            parallelism: 1,
        }
    }

    fn derive(&self, secret: &[u8], salt: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
        let params = Params::new(
            self.memory_kib,
            self.iterations,
            self.parallelism,
            Some(KEY_LEN),
        )
        .map_err(|e| CryptoError::Params(e.to_string()))?;
        let mut out = Zeroizing::new([0u8; KEY_LEN]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(secret, salt, out.as_mut())
            .map_err(|e| CryptoError::Params(e.to_string()))?;
        Ok(out)
    }
}

/// A master key encrypted under a key derived from a password or recovery key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedKey {
    pub kdf: KdfParams,
    #[serde(with = "hex::serde")]
    pub salt: [u8; SALT_LEN],
    #[serde(with = "hex::serde")]
    pub nonce: [u8; NONCE_LEN],
    #[serde(with = "hex::serde")]
    pub ciphertext: Vec<u8>,
}

impl WrappedKey {
    /// Wraps `key` under `secret` (a password or recovery key).
    pub fn wrap(key: &MasterKey, secret: &[u8], kdf: KdfParams) -> Result<Self, CryptoError> {
        let mut salt = [0u8; SALT_LEN];
        let mut nonce = [0u8; NONCE_LEN];
        random_bytes(&mut salt);
        random_bytes(&mut nonce);
        let kek = kdf.derive(secret, &salt)?;
        let ciphertext = cipher(&kek)
            .encrypt(
                &xnonce(&nonce),
                Payload {
                    msg: key.as_bytes(),
                    aad: WRAP_AAD,
                },
            )
            .map_err(|_| CryptoError::Decrypt)?;
        Ok(Self {
            kdf,
            salt,
            nonce,
            ciphertext,
        })
    }

    /// Recovers the master key. Fails with [`CryptoError::Decrypt`] on a wrong
    /// secret or any modification of the wrapped key.
    pub fn unwrap(&self, secret: &[u8]) -> Result<MasterKey, CryptoError> {
        let kek = self.kdf.derive(secret, &self.salt)?;
        let plain = Zeroizing::new(
            cipher(&kek)
                .decrypt(
                    &xnonce(&self.nonce),
                    Payload {
                        msg: &self.ciphertext,
                        aad: WRAP_AAD,
                    },
                )
                .map_err(|_| CryptoError::Decrypt)?,
        );
        let bytes: [u8; KEY_LEN] = plain
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Decrypt)?;
        Ok(MasterKey(bytes))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const KDF: KdfParams = KdfParams::insecure_for_tests();

    #[test]
    fn wrong_password_fails() {
        let mk = MasterKey::generate();
        let w = WrappedKey::wrap(&mk, b"richtig", KDF).unwrap();
        assert!(matches!(w.unwrap(b"falsch"), Err(CryptoError::Decrypt)));
    }

    #[test]
    fn tampered_ciphertext_fails() {
        let mk = MasterKey::generate();
        let mut w = WrappedKey::wrap(&mk, b"pw", KDF).unwrap();
        w.ciphertext[0] ^= 1;
        assert!(w.unwrap(b"pw").is_err());
    }

    #[test]
    fn rewrap_keeps_master_key() {
        let mk = MasterKey::generate();
        let old = WrappedKey::wrap(&mk, b"alt", KDF).unwrap();
        let recovered = old.unwrap(b"alt").unwrap();
        let new = WrappedKey::wrap(&recovered, b"neu", KDF).unwrap();
        assert_eq!(new.unwrap(b"neu").unwrap(), mk);
    }

    #[test]
    fn serde_round_trip() {
        let mk = MasterKey::generate();
        let w = WrappedKey::wrap(&mk, b"pw", KDF).unwrap();
        let json = serde_json::to_string(&w).unwrap();
        let back: WrappedKey = serde_json::from_str(&json).unwrap();
        assert_eq!(back.unwrap(b"pw").unwrap(), mk);
    }

    #[test]
    fn debug_does_not_leak_key() {
        let mk = MasterKey::from_bytes([0xab; 32]);
        assert!(!format!("{mk:?}").contains("ab"));
    }

    #[test]
    fn sqlcipher_key_format() {
        let mk = MasterKey::from_bytes([0x01; 32]);
        let k = mk.sqlcipher_key();
        assert_eq!(k.len(), 3 + 64);
        assert!(k.starts_with("x'01") && k.ends_with('\''));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]
        #[test]
        fn wrap_unwrap_round_trip(key: [u8; 32], pw in proptest::collection::vec(any::<u8>(), 0..64)) {
            let mk = MasterKey::from_bytes(key);
            let w = WrappedKey::wrap(&mk, &pw, KDF).unwrap();
            prop_assert_eq!(w.unwrap(&pw).unwrap(), mk);
        }
    }
}
