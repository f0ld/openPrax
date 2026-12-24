//! Encrypted backups, verification, rotation and restore (P1-09, P1-10;
//! spec 9.2).
//!
//! A backup target (a local folder, USB drive or network share) holds one
//! `.opbak` file per backup plus a shared `blobs/` folder. Attachment blobs
//! are immutable and already sealed, so each backup copies only new ones.
//!
//! An `.opbak` file is:
//!
//! ```text
//! "OPRAXBAK" ‖ version (1 byte) ‖ len (u32 BE) ‖ keyslots.json ‖ age payload
//! ```
//!
//! The age payload is a tar archive of `manifest.json` and `praxis.opdb`,
//! encrypted to the practice's backup key: hybrid post-quantum (ML-KEM-768 with
//! X25519) in version 2, plain X25519 in version 1 (ADR-006). That key is sealed
//! under the master key and stored in `keyslots.json`. So a backup can be
//! restored on a new machine with any user's password or the recovery key,
//! and with nothing else.
//!
//! The manifest records the audit chain head. Kept outside the database, it is
//! an anchor: [`Store::check_anchors`] reports backups whose head is no longer
//! part of the chain (P3-29).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use age::secrecy::ExposeSecret;
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use openprax_crypto::{MasterKey, RecoveryKey, open, seal};
use openprax_domain::UserId;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::attachments::{ContentHash, blob_path, list_blobs, open_blob};
use crate::audit::{self, Hash};
use crate::job::{Cancel, Snapshot};
use crate::keyslots::KeySlots;
use crate::store::{backup_conn, integrity_problems, open_keyed};
use crate::{DataDir, SCHEMA_VERSION, Store, StoreError};

const MAGIC: &[u8; 8] = b"OPRAXBAK";
/// Version 2 uses a post-quantum backup key; version 1 stays readable.
const VERSION: u8 = 2;
const OLDEST_VERSION: u8 = 1;
const IDENTITY_AAD: &[u8] = b"openprax/backup-identity/v1";
const EXTENSION: &str = "opbak";
const MANIFEST: &str = "manifest.json";
const DATABASE: &str = "praxis.opdb";
/// Upper bound for the cleartext header (key slots).
const MAX_HEADER: u32 = 1 << 20;
/// Working folder inside the target, removed when the backup is done.
const TMP_PREFIX: &str = ".openprax-tmp-";
/// A working folder this old belongs to no running backup.
const LEFTOVER_AGE: std::time::Duration = std::time::Duration::from_hours(24);

/// How many backups rotation keeps (spec 9.2).
pub const KEEP_DAILY: usize = 7;
pub const KEEP_WEEKLY: usize = 4;
pub const KEEP_MONTHLY: usize = 12;

fn err(e: impl std::fmt::Display) -> StoreError {
    StoreError::Backup(e.to_string())
}

/// Describes what a backup contains. Stored encrypted inside the backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub created_at: String,
    pub schema_version: u32,
    /// Audit chain head at the time of the snapshot (hex).
    pub chain_head: Option<String>,
    pub blobs: Vec<ManifestBlob>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestBlob {
    pub sha256: String,
    pub file_name: String,
    pub size: u64,
}

/// How to obtain the master key when reading a backup.
#[derive(Debug, Clone, Copy)]
pub enum Unlock<'a> {
    Password {
        login: &'a str,
        password: &'a str,
    },
    Recovery(&'a RecoveryKey),
    /// The key of an already unlocked session (verification, restore test).
    Key(&'a MasterKey),
}

impl Unlock<'_> {
    fn master_key(&self, slots: &KeySlots) -> Result<MasterKey, StoreError> {
        match self {
            Unlock::Password { login, password } => Ok(slots.unlock_user(login, password)?.1),
            Unlock::Recovery(rk) => slots.unlock_recovery(rk),
            Unlock::Key(k) => Ok((*k).clone()),
        }
    }
}

/// Which blobs to decrypt during verification. All blobs are always checked
/// for presence.
#[derive(Debug, Clone, Copy)]
pub enum BlobCheck<'a> {
    All,
    Only(&'a BTreeSet<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupReport {
    pub path: PathBuf,
    pub chain_head: Option<Hash>,
    pub blobs_total: usize,
    pub blobs_copied: usize,
    /// Findings of the verification after writing. Empty means verified.
    pub problems: Vec<String>,
    /// Older backups removed by rotation.
    pub removed: Vec<PathBuf>,
    /// Older backups whose chain head is not in the current chain. Rotation
    /// keeps them, because they may be evidence.
    pub mismatched: Vec<PathBuf>,
    /// The manifest as written; the audit log keeps its hash.
    manifest: Vec<u8>,
}

impl BackupReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Result of comparing the chain heads in older backups with the live chain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnchorReport {
    /// Backups whose chain head is part of the current chain.
    pub matching: usize,
    /// Backups whose chain head is not. Either history was rewritten, or the
    /// practice was restored from an older backup than this one.
    pub mismatched: Vec<PathBuf>,
    /// Backups that this practice's key cannot read (damaged or foreign).
    pub unreadable: Vec<PathBuf>,
}

impl AnchorReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.mismatched.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyBackupReport {
    pub manifest: Manifest,
    pub problems: Vec<String>,
}

// --- File naming and rotation ---

fn file_stem(at: Timestamp) -> String {
    at.to_zoned(TimeZone::UTC)
        .strftime("openprax-%Y%m%dT%H%M%SZ")
        .to_string()
}

/// Parses a backup file name into its creation time and same-second counter
/// (`openprax-<time>Z` is 1, `openprax-<time>Z-2` is 2, ...).
fn parse_stem(name: &str) -> Option<(Timestamp, u32)> {
    let rest = name.strip_prefix("openprax-")?;
    let dt = DateTime::strptime("%Y%m%dT%H%M%S", rest.get(..15)?).ok()?;
    let seq = match rest.get(15..)? {
        "Z" => 1,
        tail => tail.strip_prefix("Z-")?.parse().ok()?,
    };
    Some((dt.to_zoned(TimeZone::UTC).ok()?.timestamp(), seq))
}

/// Lists the backups in `target`, newest first.
pub fn list_backups(target: &Path) -> Result<Vec<(Timestamp, PathBuf)>, StoreError> {
    let mut out: Vec<((Timestamp, u32), PathBuf)> = Vec::new();
    if !target.exists() {
        return Ok(Vec::new());
    }
    for entry in fs::read_dir(target).map_err(StoreError::io(target))? {
        let path = entry.map_err(StoreError::io(target))?.path();
        if path.extension().and_then(|e| e.to_str()) != Some(EXTENSION) {
            continue;
        }
        if let Some(key) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(parse_stem)
        {
            out.push((key, path));
        }
    }
    // Newest first; the counter orders backups written in the same second.
    // `select_kept` sorts stably, so this order also decides ties there.
    out.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
    Ok(out.into_iter().map(|((ts, _), p)| (ts, p)).collect())
}

/// Grandfather-father-son selection: the newest backup of each of the last
/// [`KEEP_DAILY`] days, [`KEEP_WEEKLY`] ISO weeks and [`KEEP_MONTHLY`] months
/// that have backups. Returns the indices into `stamps` to keep.
#[must_use]
pub fn select_kept(stamps: &[Timestamp]) -> BTreeSet<usize> {
    let mut order: Vec<usize> = (0..stamps.len()).collect();
    order.sort_by(|&a, &b| stamps[b].cmp(&stamps[a]));
    let date = |i: usize| stamps[i].to_zoned(TimeZone::UTC).date();

    let mut keep = BTreeSet::new();
    let mut pick = |key: &dyn Fn(usize) -> (i32, i32, i32), limit: usize| {
        let mut seen = BTreeSet::new();
        for &i in &order {
            if seen.len() == limit {
                break;
            }
            if seen.insert(key(i)) {
                keep.insert(i);
            }
        }
    };
    pick(
        &|i| {
            let d = date(i);
            (d.year().into(), d.month().into(), d.day().into())
        },
        KEEP_DAILY,
    );
    pick(
        &|i| {
            let w = date(i).iso_week_date();
            (w.year().into(), w.week().into(), 0)
        },
        KEEP_WEEKLY,
    );
    pick(
        &|i| {
            let d = date(i);
            (d.year().into(), d.month().into(), 0)
        },
        KEEP_MONTHLY,
    );
    keep
}

/// Deletes backups in `target` that [`select_kept`] does not keep. Those in
/// `protected` are left alone and do not count.
pub fn rotate(target: &Path, protected: &[PathBuf]) -> Result<Vec<PathBuf>, StoreError> {
    let mut backups = list_backups(target)?;
    backups.retain(|(_, p)| !protected.contains(p));
    let stamps: Vec<Timestamp> = backups.iter().map(|(t, _)| *t).collect();
    let keep = select_kept(&stamps);
    let mut removed = Vec::new();
    for (i, (_, path)) in backups.into_iter().enumerate() {
        if !keep.contains(&i) {
            fs::remove_file(&path).map_err(StoreError::io(&path))?;
            removed.push(path);
        }
    }
    Ok(removed)
}

// --- Reading ---

fn read_header(path: &Path) -> Result<(KeySlots, BufReader<File>), StoreError> {
    let file = File::open(path).map_err(StoreError::io(path))?;
    let mut r = BufReader::new(file);
    let mut magic = [0u8; 9];
    r.read_exact(&mut magic).map_err(StoreError::io(path))?;
    if &magic[..8] != MAGIC {
        return Err(err("keine openPrax-Sicherungsdatei"));
    }
    if !(OLDEST_VERSION..=VERSION).contains(&magic[8]) {
        return Err(err(format!("unbekannte Sicherungsversion {}", magic[8])));
    }
    let mut len = [0u8; 4];
    r.read_exact(&mut len).map_err(StoreError::io(path))?;
    let len = u32::from_be_bytes(len);
    if len > MAX_HEADER {
        return Err(err("Kopfdaten zu groß"));
    }
    let mut slots = vec![0u8; len as usize];
    r.read_exact(&mut slots).map_err(StoreError::io(path))?;
    Ok((KeySlots::from_json(&slots)?, r))
}

/// The secret key that opens backups.
enum BackupKey {
    PostQuantum(age::pq::Identity),
    /// Backups written before container version 2.
    X25519(age::x25519::Identity),
}

impl BackupKey {
    fn parse(s: &str) -> Result<Self, StoreError> {
        if let Ok(id) = age::pq::Identity::from_str(s) {
            return Ok(Self::PostQuantum(id));
        }
        age::x25519::Identity::from_str(s)
            .map(Self::X25519)
            .map_err(err)
    }

    fn as_age(&self) -> &dyn age::Identity {
        match self {
            Self::PostQuantum(id) => id,
            Self::X25519(id) => id,
        }
    }
}

fn unseal_identity(slots: &KeySlots, key: &MasterKey) -> Result<BackupKey, StoreError> {
    let sealed = slots
        .backup_identity
        .as_ref()
        .ok_or_else(|| err("kein Sicherungsschlüssel hinterlegt"))?;
    let plain = open(key.as_bytes(), sealed, IDENTITY_AAD)?;
    BackupKey::parse(std::str::from_utf8(&plain).map_err(err)?)
}

/// Decrypts a backup: extracts the database into `extract_to/praxis.opdb` and
/// returns the manifest, the master key and the key slots.
fn open_backup(
    path: &Path,
    unlock: Unlock<'_>,
    extract_to: &Path,
    cancel: &Cancel,
) -> Result<(Manifest, MasterKey, KeySlots), StoreError> {
    let (slots, reader) = read_header(path)?;
    let key = unlock.master_key(&slots)?;
    let identity = unseal_identity(&slots, &key)?;
    let decryptor = age::Decryptor::new(reader).map_err(err)?;
    let plain = decryptor
        .decrypt(std::iter::once(identity.as_age()))
        .map_err(err)?;
    let mut archive = tar::Archive::new(plain);
    let mut manifest = None;
    let mut have_db = false;
    for entry in archive.entries().map_err(err)? {
        let mut entry = entry.map_err(err)?;
        let name = entry.path().map_err(err)?.to_string_lossy().into_owned();
        match name.as_str() {
            MANIFEST => {
                let mut s = String::new();
                entry.read_to_string(&mut s).map_err(err)?;
                manifest = Some(serde_json::from_str::<Manifest>(&s).map_err(err)?);
            }
            DATABASE => {
                let dest = extract_to.join(DATABASE);
                let mut out = File::create(&dest).map_err(StoreError::io(&dest))?;
                io::copy(&mut cancel.reader(&mut entry), &mut out)
                    .map_err(StoreError::io(&dest))?;
                out.sync_all().map_err(StoreError::io(&dest))?;
                have_db = true;
            }
            other => return Err(err(format!("unerwarteter Inhalt: {other}"))),
        }
    }
    let manifest = manifest.ok_or_else(|| err("Manifest fehlt"))?;
    if !have_db {
        return Err(err("Datenbank fehlt"));
    }
    Ok((manifest, key, slots))
}

/// Reads only the manifest (the first archive entry) of a backup.
fn read_manifest(path: &Path, key: &MasterKey) -> Result<Manifest, StoreError> {
    let (slots, reader) = read_header(path)?;
    let identity = unseal_identity(&slots, key)?;
    let decryptor = age::Decryptor::new(reader).map_err(err)?;
    let plain = decryptor
        .decrypt(std::iter::once(identity.as_age()))
        .map_err(err)?;
    let mut archive = tar::Archive::new(plain);
    let mut entry = archive
        .entries()
        .map_err(err)?
        .next()
        .ok_or_else(|| err("Manifest fehlt"))?
        .map_err(err)?;
    if entry.path().map_err(err)?.to_string_lossy() != MANIFEST {
        return Err(err("Manifest fehlt"));
    }
    let mut s = String::new();
    entry.read_to_string(&mut s).map_err(err)?;
    serde_json::from_str(&s).map_err(err)
}

/// Removes files from the shared `blobs/` folder that no remaining backup
/// lists, e.g. attachments of records deleted after their retention
/// (REQ-DS-4). Does nothing if any backup's manifest cannot be read.
fn prune_blobs(target: &Path, key: &MasterKey) {
    let Ok(backups) = list_backups(target) else {
        return;
    };
    let mut used = BTreeSet::new();
    for (_, path) in &backups {
        match read_manifest(path, key) {
            Ok(m) => used.extend(m.blobs.into_iter().map(|b| b.file_name)),
            Err(e) => {
                tracing::warn!(error = %e, "Sicherung nicht lesbar, Anhänge bleiben");
                return;
            }
        }
    }
    let Ok(fanout) = fs::read_dir(target.join("blobs")) else {
        return;
    };
    for dir in fanout.flatten() {
        let Ok(files) = fs::read_dir(dir.path()) else {
            continue;
        };
        for f in files.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if !used.contains(&name) {
                let _ = fs::remove_file(f.path());
            }
        }
    }
}

fn blobs_dir(backup: &Path) -> PathBuf {
    backup.parent().unwrap_or(Path::new(".")).join("blobs")
}

/// Fully checks a backup: decrypts it, runs the database integrity check and
/// the audit chain verification, compares the chain head with the manifest
/// and checks the attachment blobs.
pub fn verify_backup(
    path: &Path,
    unlock: Unlock<'_>,
    blobs: BlobCheck<'_>,
) -> Result<VerifyBackupReport, StoreError> {
    verify_with(path, unlock, blobs, &Cancel::default())
}

fn verify_with(
    path: &Path,
    unlock: Unlock<'_>,
    blobs: BlobCheck<'_>,
    cancel: &Cancel,
) -> Result<VerifyBackupReport, StoreError> {
    let tmp = tempfile::tempdir().map_err(StoreError::io(std::env::temp_dir()))?;
    let (manifest, key, _) = open_backup(path, unlock, tmp.path(), cancel)?;
    let mut conn = open_keyed(
        &tmp.path().join(DATABASE),
        &key,
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    cancel.watch(&mut conn)?;
    let mut problems = integrity_problems(&conn, true);
    cancel.check()?;
    let report = audit::verify(&conn, None)?;
    problems.extend(report.problems.iter().map(ToString::to_string));
    if report.head.map(hex::encode) != manifest.chain_head {
        problems.push("Kettenkopf der Sicherung stimmt nicht mit dem Manifest überein".into());
    }
    let dir = blobs_dir(path);
    for b in &manifest.blobs {
        cancel.check()?;
        let p = blob_path(&dir, &b.file_name);
        let decrypt = match blobs {
            BlobCheck::All => true,
            BlobCheck::Only(set) => set.contains(&b.file_name),
        };
        if !p.exists() {
            problems.push(format!("Anhang {} fehlt in der Sicherung", b.sha256));
        } else if decrypt {
            let wrapped: Option<Vec<u8>> = conn
                .query_row(
                    "SELECT wrapped_key FROM blob WHERE sha256 = ?1",
                    [&b.sha256],
                    |r| r.get(0),
                )
                .optional()?;
            let ok = match (wrapped, ContentHash::parse(&b.sha256), fs::read(&p)) {
                (Some(w), Ok(sha), Ok(sealed)) => open_blob(&key, &w, &sha, &sealed).is_ok(),
                _ => false,
            };
            if !ok {
                problems.push(format!(
                    "Anhang {} in der Sicherung ist beschädigt",
                    b.sha256
                ));
            }
        }
    }
    drop(conn);
    Ok(VerifyBackupReport { manifest, problems })
}

/// Restores a backup into a new, empty data directory and verifies the result.
/// Returns the opened store and the verification findings.
pub fn restore(
    path: &Path,
    unlock: Unlock<'_>,
    target: &DataDir,
) -> Result<(Store, Vec<String>), StoreError> {
    if target.exists() || target.keyslots().exists() {
        return Err(StoreError::AlreadyExists(target.root().to_owned()));
    }
    target.create_layout()?;
    let (manifest, key, slots) = open_backup(path, unlock, target.root(), &Cancel::default())?;
    slots.save(&target.keyslots())?;
    let src = blobs_dir(path);
    let mut problems = Vec::new();
    for b in &manifest.blobs {
        let from = blob_path(&src, &b.file_name);
        let to = blob_path(&target.attachments(), &b.file_name);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(StoreError::io(parent))?;
        }
        if let Err(e) = fs::copy(&from, &to) {
            problems.push(format!("Anhang {}: {e}", b.sha256));
        }
    }
    // Before opening: that updates a backup of an earlier version, and the
    // update may add events of its own (new retention rules).
    let restored = open_keyed(&target.database(), &key, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let head = audit::head(&restored)?.map(|(_, hash)| hex::encode(hash));
    drop(restored);
    if head != manifest.chain_head {
        problems.push("Kettenkopf stimmt nicht mit dem Manifest überein".into());
    }
    let mut store = Store::open(target, &key)?;
    problems.extend(store.integrity_check()?);
    let report = store.verify_chain(None)?;
    problems.extend(report.problems.iter().map(ToString::to_string));
    problems.extend(store.verify_blobs()?);
    // The numbers of invoices sent after this backup are free again here, so
    // the app has to know (`Store::numbers_doubtful_since_restore`).
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let head = manifest.chain_head.unwrap_or_default();
    let logged = store.write(None, |tx| {
        audit::record_system(tx, None, audit::RESTORED, &name, head.as_bytes())?;
        Ok(())
    });
    if let Err(e) = logged {
        problems.push(format!("Protokoll der Wiederherstellung: {e}"));
    }
    Ok((store, problems))
}

// --- Writing ---

impl Store {
    /// The practice's backup key, created on first use. An X25519 key from
    /// before container version 2 is replaced; the backups made with it carry
    /// their own sealed copy, so they stay readable.
    fn backup_identity(&mut self, actor: Option<UserId>) -> Result<age::pq::Identity, StoreError> {
        let mut slots = self.key_slots()?;
        if slots.backup_identity.is_some()
            && let BackupKey::PostQuantum(id) = unseal_identity(&slots, self.master_key())?
        {
            return Ok(id);
        }
        let identity = age::pq::Identity::generate();
        let secret = identity.to_string();
        slots.backup_identity = Some(seal(
            self.master_key().as_bytes(),
            secret.expose_secret().as_bytes(),
            IDENTITY_AAD,
        ));
        self.save_key_slots(&slots)?;
        self.write(actor, |tx| {
            audit::record_system(
                tx,
                actor,
                "key_slot",
                "backup_identity",
                identity.to_public().to_string().as_bytes(),
            )?;
            Ok(())
        })?;
        Ok(identity)
    }

    /// Compares the chain head recorded in every backup in `target` with the
    /// live audit chain (P3-29, legal review L-01). The chain alone cannot show
    /// that someone holding the key rebuilt all of it; a head written down
    /// earlier in another place can.
    pub fn check_anchors(&self, target: &Path) -> Result<AnchorReport, StoreError> {
        anchors(self.conn(), self.master_key(), target)
    }

    /// Writes an encrypted backup into `target`, verifies it, and rotates old
    /// backups (only if verification passed).
    pub fn backup(
        &mut self,
        actor: Option<UserId>,
        target: &Path,
    ) -> Result<BackupReport, StoreError> {
        let report = self
            .prepare_backup(actor, target, &Cancel::default())?
            .run()?;
        self.record_backup(actor, &report)?;
        Ok(report)
    }

    /// Prepares a backup of the practice as it is now. [`BackupJob::run`] may
    /// happen on another thread; [`Store::record_backup`] logs the result.
    pub fn prepare_backup(
        &mut self,
        actor: Option<UserId>,
        target: &Path,
        cancel: &Cancel,
    ) -> Result<BackupJob, StoreError> {
        let identity = self.backup_identity(actor)?;
        let keyslots = self.data_dir().keyslots();
        let slots_json = fs::read(&keyslots).map_err(StoreError::io(&keyslots))?;
        Ok(BackupJob {
            snapshot: self.snapshot(cancel)?,
            recipient: identity.to_public(),
            slots_json,
            target: target.to_owned(),
            create_target: true,
        })
    }

    /// Logs a finished backup. Only one that passed its verification counts
    /// as the last backup.
    pub fn record_backup(
        &mut self,
        actor: Option<UserId>,
        report: &BackupReport,
    ) -> Result<(), StoreError> {
        let name = report
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let subject = if report.is_ok() {
            audit::BACKUP
        } else {
            "backup_failed"
        };
        self.write(actor, |tx| {
            audit::record_system(tx, actor, subject, &name, &report.manifest)?;
            Ok(())
        })
    }

    /// Restores the newest backup in `target` into a temporary directory and
    /// verifies it („Wiederherstellung testen“). Records the result.
    pub fn test_restore(
        &mut self,
        actor: Option<UserId>,
        backup: &Path,
    ) -> Result<Vec<String>, StoreError> {
        let tmp = tempfile::tempdir().map_err(StoreError::io(std::env::temp_dir()))?;
        let dir = DataDir::new(tmp.path().join("restore"));
        let problems = match restore(backup, Unlock::Key(self.master_key()), &dir) {
            Ok((store, problems)) => {
                drop(store);
                problems
            }
            Err(e) => vec![e.to_string()],
        };
        let outcome = if problems.is_empty() { "ok" } else { "failed" };
        self.write(actor, |tx| {
            audit::record_system(
                tx,
                actor,
                audit::RESTORE_TEST,
                outcome,
                problems.join("\n").as_bytes(),
            )?;
            Ok(())
        })?;
        Ok(problems)
    }

    /// Time of the last successful backup and of the last successful restore test.
    pub fn backup_status(&self) -> Result<(Option<Timestamp>, Option<Timestamp>), StoreError> {
        let last = |sql: &str| -> Result<Option<Timestamp>, StoreError> {
            let at: Option<String> = self.conn().query_row(sql, [], |r| r.get(0))?;
            Ok(at.and_then(|s| s.parse().ok()))
        };
        Ok((
            last("SELECT max(at) FROM audit_event WHERE tbl = 'backup'")?,
            last("SELECT max(at) FROM audit_event WHERE tbl = 'restore_test' AND row_id = 'ok'")?,
        ))
    }
}

fn anchors(conn: &Connection, key: &MasterKey, target: &Path) -> Result<AnchorReport, StoreError> {
    let mut report = AnchorReport::default();
    let mut heads: Vec<(PathBuf, Hash)> = Vec::new();
    for (_, path) in list_backups(target)? {
        match recorded_head(&path, key) {
            Some(h) => heads.push((path, h)),
            None => report.unreadable.push(path),
        }
    }
    let wanted = heads.iter().map(|(_, h)| *h).collect();
    let found = audit::known_hashes(conn, &wanted)?;
    for (path, h) in heads {
        if found.contains(&h) {
            report.matching += 1;
        } else {
            report.mismatched.push(path);
        }
    }
    Ok(report)
}

/// The chain head a backup was made at.
fn recorded_head(backup: &Path, key: &MasterKey) -> Option<Hash> {
    let head = read_manifest(backup, key).ok()?.chain_head?;
    Hash::try_from(hex::decode(head).ok()?).ok()
}

/// A backup ready to be written, on any thread. The copy holds the practice as
/// it was when the job was prepared.
#[derive(Debug)]
pub struct BackupJob {
    snapshot: Snapshot,
    recipient: age::pq::Recipient,
    slots_json: Vec<u8>,
    target: PathBuf,
    create_target: bool,
}

impl BackupJob {
    /// Fails with [`StoreError::TargetMissing`] instead of creating the target
    /// folder. A USB drive or network share that is not connected must not be
    /// replaced by a folder on the local disk.
    #[must_use]
    pub fn require_target(mut self) -> Self {
        self.create_target = false;
        self
    }

    /// Like [`BackupJob::run`], but does nothing if the newest backup in the
    /// target already holds everything.
    pub fn run_if_changed(self) -> Result<Option<BackupReport>, StoreError> {
        self.check_target()?;
        let newest = list_backups(&self.target)?.into_iter().next();
        let changed = match newest.and_then(|(_, p)| recorded_head(&p, &self.snapshot.key)) {
            Some(head) => audit::changed_since(&self.snapshot.conn, head)?.unwrap_or(true),
            None => true,
        };
        if changed {
            self.run().map(Some)
        } else {
            Ok(None)
        }
    }

    /// Writes the backup, verifies it, and rotates old ones if it is fine.
    pub fn run(self) -> Result<BackupReport, StoreError> {
        let result = self.write_and_verify();
        self.snapshot.finish(result)
    }

    fn check_target(&self) -> Result<(), StoreError> {
        if self.target.is_dir() {
            Ok(())
        } else if self.create_target {
            fs::create_dir_all(&self.target).map_err(StoreError::io(&self.target))
        } else {
            Err(StoreError::TargetMissing(self.target.clone()))
        }
    }

    fn write_and_verify(&self) -> Result<BackupReport, StoreError> {
        let Snapshot {
            conn,
            dir,
            key,
            cancel,
        } = &self.snapshot;
        let target = self.target.as_path();
        self.check_target()?;
        remove_leftovers(target);
        let now = Timestamp::now();
        let mut path = target.join(format!("{}.{EXTENSION}", file_stem(now)));
        for n in 2.. {
            if !path.exists() {
                break;
            }
            path = target.join(format!("{}-{n}.{EXTENSION}", file_stem(now)));
        }

        let tmp = tempfile::Builder::new()
            .prefix(TMP_PREFIX)
            .tempdir_in(target)
            .map_err(StoreError::io(target))?;
        let db = tmp.path().join(DATABASE);
        backup_conn(conn, key, &db, cancel)?;
        let chain_head = audit::head(conn)?.map(|(_, h)| h);

        // Copy new blobs (immutable, already sealed).
        let blobs = list_blobs(conn)?;
        let dest_blobs = target.join("blobs");
        let mut copied = BTreeSet::new();
        for b in &blobs {
            cancel.check()?;
            let to = blob_path(&dest_blobs, &b.file_name);
            if to.exists() {
                continue;
            }
            let from = blob_path(&dir.attachments(), &b.file_name);
            let data = fs::read(&from).map_err(StoreError::io(&from))?;
            crate::attachments::write_atomic(&to, &data)?;
            copied.insert(b.file_name.clone());
        }

        let list = Manifest {
            format: 1,
            created_at: now.to_string(),
            schema_version: SCHEMA_VERSION,
            chain_head: chain_head.map(hex::encode),
            blobs: blobs
                .into_iter()
                .map(|b| ManifestBlob {
                    sha256: b.sha256.into_string(),
                    file_name: b.file_name,
                    size: b.size,
                })
                .collect(),
        };
        // Large practices have 100,000 files here: no second copy of the list,
        // and no line breaks in a file that nobody reads (P4-25).
        let blobs_total = list.blobs.len();
        let manifest = serde_json::to_vec(&list).map_err(err)?;
        drop(list);

        // Written next to the database copy, so a cancelled job leaves nothing.
        let part = tmp.path().join("backup.part");
        write_container(
            &part,
            &self.slots_json,
            &self.recipient,
            &manifest,
            &db,
            cancel,
        )?;
        fs::rename(&part, &path).map_err(StoreError::io(&path))?;
        drop(tmp);

        let verified = verify_with(&path, Unlock::Key(key), BlobCheck::Only(&copied), cancel);
        if cancel.is_cancelled() {
            // Nobody has checked this file.
            let _ = fs::remove_file(&path);
            return Err(StoreError::Cancelled);
        }
        let problems = verified?.problems;
        let mismatched = anchors(conn, key, target)?.mismatched;
        if !mismatched.is_empty() {
            tracing::warn!(
                count = mismatched.len(),
                "Kettenkopf älterer Sicherungen nicht im Protokoll"
            );
        }
        let removed = if problems.is_empty() {
            let removed = rotate(target, &mismatched)?;
            prune_blobs(target, key);
            removed
        } else {
            Vec::new()
        };
        tracing::info!(ok = problems.is_empty(), "Sicherung geschrieben");
        Ok(BackupReport {
            path,
            chain_head,
            blobs_total,
            blobs_copied: copied.len(),
            problems,
            removed,
            mismatched,
            manifest,
        })
    }
}

/// Removes working folders that a killed process or a power cut left behind.
fn remove_leftovers(target: &Path) {
    let Ok(entries) = fs::read_dir(target) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > LEFTOVER_AGE));
        if old && e.file_name().to_string_lossy().starts_with(TMP_PREFIX) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

fn write_container(
    path: &Path,
    slots_json: &[u8],
    recipient: &age::pq::Recipient,
    manifest_json: &[u8],
    db: &Path,
    cancel: &Cancel,
) -> Result<(), StoreError> {
    let file = File::create(path).map_err(StoreError::io(path))?;
    let mut w = BufWriter::new(file);
    let len = u32::try_from(slots_json.len()).map_err(err)?;
    w.write_all(MAGIC).map_err(StoreError::io(path))?;
    w.write_all(&[VERSION]).map_err(StoreError::io(path))?;
    w.write_all(&len.to_be_bytes())
        .map_err(StoreError::io(path))?;
    w.write_all(slots_json).map_err(StoreError::io(path))?;

    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(recipient as &dyn age::Recipient))
            .map_err(err)?;
    let enc = encryptor.wrap_output(w).map_err(StoreError::io(path))?;
    let mut tar = tar::Builder::new(enc);
    let mut header = tar::Header::new_gnu();
    header.set_size(manifest_json.len() as u64);
    header.set_mode(0o600);
    header.set_cksum();
    tar.append_data(&mut header, MANIFEST, manifest_json)
        .map_err(StoreError::io(path))?;
    let db_file = File::open(db).map_err(StoreError::io(db))?;
    header.set_size(db_file.metadata().map_err(StoreError::io(db))?.len());
    header.set_cksum();
    tar.append_data(&mut header, DATABASE, cancel.reader(db_file))
        .map_err(StoreError::io(path))?;
    let enc = tar.into_inner().map_err(StoreError::io(path))?;
    let w = enc.finish().map_err(StoreError::io(path))?;
    let file = w
        .into_inner()
        .map_err(|e| StoreError::io(path)(e.into_error()))?;
    file.sync_all().map_err(StoreError::io(path))
}

/// Groups backups by day for display, newest first.
#[must_use]
pub fn by_day(backups: &[(Timestamp, PathBuf)]) -> BTreeMap<jiff::civil::Date, usize> {
    let mut m = BTreeMap::new();
    for (t, _) in backups {
        *m.entry(t.to_zoned(TimeZone::UTC).date()).or_insert(0) += 1;
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn stem_round_trip() {
        let t = ts("2026-11-04T15:30:12Z");
        assert_eq!(file_stem(t), "openprax-20261104T153012Z");
        assert_eq!(parse_stem("openprax-20261104T153012Z"), Some((t, 1)));
        assert_eq!(parse_stem("openprax-20261104T153012Z-2"), Some((t, 2)));
        assert_eq!(parse_stem("openprax-20261104T153012Z-10"), Some((t, 10)));
        assert_eq!(parse_stem("openprax-20261104T153012Zx"), None);
        assert_eq!(parse_stem("other-20261104T153012Z"), None);
    }

    #[test]
    fn rotation_keeps_7_daily_4_weekly_12_monthly() {
        // Two backups a day for 400 days.
        let start = ts("2025-10-01T08:00:00Z");
        let mut stamps = Vec::new();
        for day in 0..400i64 {
            for hour in [0i64, 9] {
                stamps.push(start + jiff::SignedDuration::from_hours(day * 24 + hour));
            }
        }
        let keep = select_kept(&stamps);
        let newest = stamps.len() - 1;
        assert!(keep.contains(&newest));
        assert!(
            !keep.contains(&(newest - 1)),
            "older backup of the same day is dropped"
        );
        // 7 daily + 4 weekly + 12 monthly, minus overlaps: at most 23, at least 12.
        assert!((12..=23).contains(&keep.len()), "{}", keep.len());
        let kept: Vec<_> = keep.iter().map(|&i| stamps[i]).collect();
        let oldest = kept.iter().min().unwrap();
        assert!(*oldest < stamps[newest] - jiff::SignedDuration::from_hours(24 * 300));
    }

    #[test]
    fn rotation_keeps_everything_when_few() {
        let stamps = vec![
            ts("2026-11-01T10:00:00Z"),
            ts("2026-11-02T10:00:00Z"),
            ts("2026-11-03T10:00:00Z"),
        ];
        assert_eq!(select_kept(&stamps).len(), 3);
    }
}
