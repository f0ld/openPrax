//! The printed recovery key (Notfallschlüssel), spec 9.1 step 3.
//!
//! 32 characters of Crockford Base32 (160 bits of entropy), printed as eight
//! groups of four: `7K2M-9QXA-...`. Parsing is forgiving: case, spaces and
//! dashes are ignored and the look-alikes O/I/L are read as 0/1/1.

use std::fmt;

use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{CryptoError, random_bytes};

const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LEN: usize = 32;

#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct RecoveryKey([u8; LEN]);

impl RecoveryKey {
    #[must_use]
    pub fn generate() -> Self {
        let mut raw = [0u8; LEN];
        random_bytes(&mut raw);
        // 256 is divisible by 32, so masking keeps the distribution uniform.
        for b in &mut raw {
            *b = ALPHABET[usize::from(*b & 0x1f)];
        }
        Self(raw)
    }

    pub fn parse(input: &str) -> Result<Self, CryptoError> {
        let mut out = [0u8; LEN];
        let mut n = 0;
        for ch in input.chars() {
            let c = match ch.to_ascii_uppercase() {
                '-' | ' ' | '\t' | '\n' => continue,
                'O' => '0',
                'I' | 'L' => '1',
                c => c,
            };
            if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) {
                return Err(CryptoError::InvalidRecoveryKey("ungültiges Zeichen"));
            }
            if n == LEN {
                return Err(CryptoError::InvalidRecoveryKey("zu lang"));
            }
            out[n] = c as u8;
            n += 1;
        }
        if n != LEN {
            return Err(CryptoError::InvalidRecoveryKey("zu kurz"));
        }
        Ok(Self(out))
    }

    /// The secret fed into the KDF: the canonical 32 characters.
    #[must_use]
    pub fn as_secret(&self) -> &[u8] {
        &self.0
    }

    /// Grouped form for printing, e.g. `ABCD-EFGH-...`.
    #[must_use]
    pub fn display_grouped(&self) -> String {
        self.0
            .chunks(4)
            .map(|c| std::str::from_utf8(c).expect("ascii"))
            .collect::<Vec<_>>()
            .join("-")
    }
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn grouped_form_parses_back() {
        let k = RecoveryKey::generate();
        let s = k.display_grouped();
        assert_eq!(s.len(), 32 + 7);
        assert_eq!(RecoveryKey::parse(&s).unwrap(), k);
    }

    #[test]
    fn parsing_is_forgiving() {
        let k = RecoveryKey::parse("0000-1111-AAAA-BBBB-CCCC-DDDD-EEEE-FFFF").unwrap();
        let sloppy = RecoveryKey::parse("oooo iiii aaaa bbbb cccc dddd eeee ffff").unwrap();
        assert_eq!(k, sloppy);
        let l = RecoveryKey::parse("LLLL 0000 AAAA BBBB CCCC DDDD EEEE FFFF").unwrap();
        assert_eq!(l.as_secret()[..4], *b"1111");
    }

    #[test]
    fn rejects_wrong_length_and_chars() {
        assert!(RecoveryKey::parse("ABCD").is_err());
        assert!(RecoveryKey::parse(&"A".repeat(33)).is_err());
        assert!(RecoveryKey::parse(&"U".repeat(32)).is_err());
    }

    proptest! {
        #[test]
        fn parse_never_panics(s in ".*") {
            let _ = RecoveryKey::parse(&s);
        }
    }
}
