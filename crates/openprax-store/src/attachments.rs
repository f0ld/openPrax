//! Encrypted attachment store (P1-08, spec 5.3).
//!
//! Content is addressed by its SHA-256 and deduplicated. Each blob is sealed
//! with its own random data key; the data key is sealed under the master key
//! and stored in the `blob` table. On disk a blob is named by a hash keyed
//! with the master key, so file names do not reveal which content is stored.
//! The sealed blob binds its plaintext SHA-256 as associated data, so blobs
//! cannot be swapped on disk.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use openprax_crypto::{DataKey, MasterKey, open, seal};
use openprax_domain::UserId;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

use crate::audit::{self, Op};
use crate::{Store, StoreError, now};

const KEY_AAD: &[u8] = b"openprax/blob-key/v1";

/// Lowercase hex SHA-256 of a blob's plaintext.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentHash(String);

impl ContentHash {
    #[must_use]
    pub fn of(data: &[u8]) -> Self {
        Self(hex::encode(Sha256::digest(data)))
    }

    pub fn parse(hex_str: &str) -> Result<Self, StoreError> {
        let ok = hex_str.len() == 64
            && hex_str
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if ok {
            Ok(Self(hex_str.to_owned()))
        } else {
            Err(StoreError::Invalid(format!("ungültiger Hash: {hex_str}")))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

/// Metadata of a stored blob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobInfo {
    pub sha256: ContentHash,
    pub file_name: String,
    pub size: u64,
}

/// Name of the blob file: keyed hash of the content hash and the data key.
///
/// A file that is added again gets another data key, for example after an
/// older backup was restored. It must get another name, too: a backup target
/// keeps the file it has and would hold one that nobody can open.
fn file_name(key: &MasterKey, dk: &DataKey, sha: &ContentHash) -> String {
    let mut h = Sha256::new();
    h.update(b"openprax/blob-name/v2");
    h.update(key.as_bytes());
    h.update(dk.as_bytes());
    h.update(sha.as_str().as_bytes());
    hex::encode(h.finalize())
}

/// Path of a blob file below `root`, fanned out by the first two hex digits.
#[must_use]
pub fn blob_path(root: &Path, file_name: &str) -> PathBuf {
    root.join(&file_name[..2]).join(file_name)
}

/// Writes `data` to `path` atomically: temp file, fsync, rename.
pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<(), StoreError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(StoreError::io(dir))?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(StoreError::io(&tmp))?;
        f.write_all(data).map_err(StoreError::io(&tmp))?;
        f.sync_all().map_err(StoreError::io(&tmp))?;
    }
    fs::rename(&tmp, path).map_err(StoreError::io(path))
}

/// Makes sure that a new file is still in its folder after a power failure.
/// Its original may be deleted next. Not every drive can do this.
fn keep_in_folder(path: &Path) {
    #[cfg(unix)]
    for dir in path.ancestors().skip(1).take(2) {
        if let Ok(dir) = fs::File::open(dir) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Seals `data` into the blob folder `root` and registers it inside the
/// caller's transaction. If that is rolled back, an encrypted file without a
/// key is left behind, which nobody can read any more.
pub(crate) fn insert_blob(
    tx: &Transaction<'_>,
    actor: Option<UserId>,
    key: &MasterKey,
    root: &Path,
    data: &[u8],
) -> Result<ContentHash, StoreError> {
    let sha = ContentHash::of(data);
    let known: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM blob WHERE sha256 = ?1)",
        [sha.as_str()],
        |r| r.get(0),
    )?;
    if known {
        return Ok(sha);
    }
    let dk = DataKey::generate();
    let sealed = seal(dk.as_bytes(), data, sha.as_str().as_bytes());
    let mut aad = KEY_AAD.to_vec();
    aad.extend_from_slice(sha.as_str().as_bytes());
    let wrapped_key = seal(key.as_bytes(), dk.as_bytes(), &aad);
    let name = file_name(key, &dk, &sha);
    // File first: a crash leaves at most an orphaned file, never a row
    // pointing at a missing file.
    let path = blob_path(root, &name);
    write_atomic(&path, &sealed)?;
    keep_in_folder(&path);
    let size = i64::try_from(data.len()).expect("blob smaller than 8 EiB");
    tx.execute(
        "INSERT INTO blob (sha256, file_name, size, wrapped_key, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![sha.as_str(), name, size, wrapped_key, now()],
    )?;
    audit::record_row(tx, actor, "blob", sha.as_str(), Op::Insert)?;
    Ok(sha)
}

/// Decrypts a sealed blob file and checks its content hash.
pub(crate) fn open_blob(
    key: &MasterKey,
    wrapped_key: &[u8],
    sha: &ContentHash,
    sealed: &[u8],
) -> Result<Vec<u8>, StoreError> {
    let mut aad = KEY_AAD.to_vec();
    aad.extend_from_slice(sha.as_str().as_bytes());
    let dk_bytes = open(key.as_bytes(), wrapped_key, &aad)?;
    let dk: [u8; 32] = dk_bytes
        .as_slice()
        .try_into()
        .map_err(|_| StoreError::Invalid("Blob-Schlüssel ungültig".into()))?;
    let data = open(&dk, sealed, sha.as_str().as_bytes())?;
    if ContentHash::of(&data) != *sha {
        return Err(StoreError::Invalid(format!(
            "Prüfsumme von Anhang {} stimmt nicht",
            sha.as_str()
        )));
    }
    Ok(data)
}

pub(crate) fn list_blobs(conn: &Connection) -> Result<Vec<BlobInfo>, StoreError> {
    let mut stmt = conn.prepare("SELECT sha256, file_name, size FROM blob ORDER BY sha256")?;
    let rows = stmt.query_map([], |r| {
        Ok(BlobInfo {
            sha256: ContentHash(r.get(0)?),
            file_name: r.get(1)?,
            size: r.get::<_, i64>(2)?.unsigned_abs(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl Store {
    /// Stores `data` encrypted and returns its content hash. Storing the same
    /// content twice keeps one copy.
    pub fn put_blob(
        &mut self,
        actor: Option<UserId>,
        data: &[u8],
    ) -> Result<ContentHash, StoreError> {
        let key = self.master_key().clone();
        let root = self.data_dir().attachments();
        self.write(actor, |tx| insert_blob(tx, actor, &key, &root, data))
    }

    pub fn blob_info(&self, sha: &ContentHash) -> Result<Option<BlobInfo>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                "SELECT file_name, size FROM blob WHERE sha256 = ?1",
                [sha.as_str()],
                |r| {
                    Ok(BlobInfo {
                        sha256: sha.clone(),
                        file_name: r.get(0)?,
                        size: r.get::<_, i64>(1)?.unsigned_abs(),
                    })
                },
            )
            .optional()?)
    }

    /// Reads and decrypts a blob, checking its SHA-256.
    pub fn get_blob(&self, sha: &ContentHash) -> Result<Vec<u8>, StoreError> {
        let (name, wrapped): (String, Vec<u8>) = self
            .conn()
            .query_row(
                "SELECT file_name, wrapped_key FROM blob WHERE sha256 = ?1",
                [sha.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| {
                StoreError::Invalid(format!("Anhang {} nicht gefunden", sha.as_str()))
            })?;
        let path = blob_path(&self.data_dir().attachments(), &name);
        let sealed = fs::read(&path).map_err(StoreError::io(&path))?;
        open_blob(self.master_key(), &wrapped, sha, &sealed)
    }

    /// All blobs, ordered by hash.
    pub fn blobs(&self) -> Result<Vec<BlobInfo>, StoreError> {
        list_blobs(self.conn())
    }

    /// Decrypts every blob and checks its hash. Returns the problems found.
    pub fn verify_blobs(&self) -> Result<Vec<String>, StoreError> {
        let mut problems = Vec::new();
        for b in self.blobs()? {
            if let Err(e) = self.get_blob(&b.sha256) {
                problems.push(format!("Anhang {}: {e}", b.sha256.as_str()));
            }
        }
        Ok(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_hash_parse() {
        let h = ContentHash::of(b"x");
        assert_eq!(ContentHash::parse(h.as_str()).unwrap(), h);
        assert!(ContentHash::parse("zz").is_err());
        assert!(ContentHash::parse(&"A".repeat(64)).is_err());
    }

    #[test]
    fn file_name_depends_on_both_keys() {
        let sha = ContentHash::of(b"Befund.pdf");
        let (key, dk) = (MasterKey::generate(), DataKey::generate());
        let a = file_name(&key, &dk, &sha);
        assert_eq!(a, file_name(&key, &dk, &sha));
        assert_ne!(a, file_name(&MasterKey::generate(), &dk, &sha));
        assert_ne!(a, file_name(&key, &DataKey::generate(), &sha));
        assert_ne!(a, sha.as_str());
    }
}
