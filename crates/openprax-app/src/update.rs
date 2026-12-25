//! Notices about new versions (P3-19, REQ-DS-3, ADR-010).
//!
//! The project publishes one small file, `update.json`, with a signature made
//! by a key that never touches the download server. This module checks the
//! signature, compares versions and compares a downloaded installer with the
//! signed hash; [`crate::install`] puts it in place. It does not go online;
//! fetching the files is up to the desktop app, and only if the user has
//! switched it on.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use jiff::civil::Date;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Public keys whose signature counts, also in `SECURITY.md`. Without any the
/// app does not offer the update check. The second one is a reserve that is
/// kept offline: it still reaches every practice if the first one is lost.
pub const RELEASE_KEYS: &[&str] = &[
    "U0zO6Q2VHSiV0MgsenjoFQmpeI8Qg97eCES8dCyQpqrHky0IiN1E+7J0",
    "U0xDQku5DE5Z0k+0RJiZQEj227AejWfIXAxElWOIyyX/ewwedK89EER2",
];

/// Comment inside the signature, so that a signature made for another file
/// cannot be reused for this one.
const TRUSTED_COMMENT: &str = "openPrax update.json";
/// Layout of `update.json` this version understands.
const FORMAT: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("Die Angaben zur neuen Version sind nicht gültig unterschrieben.")]
    Signature,
    #[error("Die Angaben zur neuen Version sind unvollständig oder in einem unbekannten Format.")]
    Format,
}

/// A published version, taken from a file with a valid signature.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Release {
    format: u32,
    pub version: Version,
    pub date: Date,
    /// Fixes a security problem.
    #[serde(default)]
    pub security: bool,
    /// One German sentence for the user.
    #[serde(default)]
    pub summary: String,
    pub(crate) files: Vec<ReleaseFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct ReleaseFile {
    pub(crate) name: String,
    pub(crate) sha256: String,
}

impl Release {
    /// Reads `update.json` after checking its signature against `keys`.
    pub fn verify(json: &[u8], signature: &str, keys: &[&str]) -> Result<Self, UpdateError> {
        let signature = Signature::decode(signature).map_err(|_| UpdateError::Signature)?;
        let signed = keys
            .iter()
            .filter_map(|k| PublicKey::from_base64(k).ok())
            .any(|k| k.verify(json, &signature, false).is_ok());
        if !signed || signature.trusted_comment() != TRUSTED_COMMENT {
            return Err(UpdateError::Signature);
        }
        let release: Self = serde_json::from_slice(json).map_err(|_| UpdateError::Format)?;
        if release.format != FORMAT {
            return Err(UpdateError::Format);
        }
        Ok(release)
    }

    /// Whether this is newer than the version running now. An older notice
    /// played back by an attacker therefore never offers a step back.
    #[must_use]
    pub fn is_newer_than(&self, running: &Version) -> bool {
        self.version > *running
    }

    /// Compares a downloaded installer with the signed hashes. Its name does
    /// not matter, because browsers change names („… (1).msi“). Returns the
    /// published name, or `None` if the file is not part of this release.
    pub fn identify(&self, file: &Path) -> std::io::Result<Option<&str>> {
        let mut file = File::open(file)?;
        let mut hash = Sha256::new();
        let mut block = vec![0; 1 << 16];
        loop {
            let n = file.read(&mut block)?;
            if n == 0 {
                break;
            }
            hash.update(&block[..n]);
        }
        let hash = hex::encode(hash.finalize());
        Ok(self
            .files
            .iter()
            .find(|f| f.sha256.eq_ignore_ascii_case(&hash))
            .map(|f| f.name.as_str()))
    }
}

/// The version of this program.
#[must_use]
pub fn running_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo checks the version")
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &[u8] = include_bytes!("../tests/data/update/update.json");
    const SIGNATURE: &str = include_str!("../tests/data/update/update.json.minisig");

    fn test_key() -> &'static str {
        include_str!("../tests/data/update/test.pub")
            .lines()
            .nth(1)
            .unwrap()
    }

    fn release() -> Release {
        Release::verify(JSON, SIGNATURE, &[test_key()]).unwrap()
    }

    #[test]
    fn a_signed_notice_is_read() {
        let r = release();
        assert_eq!(r.version, Version::new(0, 2, 0));
        assert!(r.security);
        assert!(r.summary.starts_with("Behebt"));
    }

    #[test]
    fn a_changed_notice_is_refused() {
        let changed = String::from_utf8(JSON.to_vec())
            .unwrap()
            .replace("0.2.0", "9.9.9");
        assert!(matches!(
            Release::verify(changed.as_bytes(), SIGNATURE, &[test_key()]),
            Err(UpdateError::Signature)
        ));
    }

    #[test]
    fn a_signature_for_something_else_is_refused() {
        let other = SIGNATURE.replace(TRUSTED_COMMENT, "openPrax other.json");
        assert_ne!(other, SIGNATURE);
        assert!(Release::verify(JSON, &other, &[test_key()]).is_err());
        assert!(Release::verify(JSON, "", &[test_key()]).is_err());
    }

    /// The key of these tests is public: a notice signed with it is no notice.
    #[test]
    fn the_test_key_is_not_a_release_key() {
        assert!(!RELEASE_KEYS.contains(&test_key()));
        assert!(Release::verify(JSON, SIGNATURE, RELEASE_KEYS).is_err());
        for key in RELEASE_KEYS {
            assert!(PublicKey::from_base64(key).is_ok(), "{key}");
        }
    }

    #[test]
    fn only_later_versions_are_new() {
        let r = release();
        let newer = |v: &str| r.is_newer_than(&Version::parse(v).unwrap());
        assert!(newer("0.1.0-alpha.1"));
        assert!(newer("0.2.0-beta.2"));
        assert!(!newer("0.2.0"));
        assert!(!newer("0.2.1"));
    }

    #[test]
    fn a_download_is_compared_with_the_signed_hash() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("download (1).msi");
        std::fs::write(&file, "openPrax Testdatei\n").unwrap();
        assert_eq!(
            release().identify(&file).unwrap(),
            Some("openprax-v0.2.0-windows-x86_64.msi")
        );
        std::fs::write(&file, "openPrax Testdatei!\n").unwrap();
        assert_eq!(release().identify(&file).unwrap(), None);
    }
}
