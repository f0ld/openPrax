use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::sync::Once;

use openprax_crypto::{KdfParams, MasterKey, RecoveryKey, WrappedKey};
use openprax_domain::UserId;
use openprax_domain::retention::{PeriodStart, default_rules};
use rusqlite::backup::StepResult;
use rusqlite::{Connection, OpenFlags, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::audit::{self, Hash, Op, VerifyReport};
use crate::job::Cancel;
use crate::keyslots::{KeySlot, KeySlots, SlotKind};
use crate::{DataDir, StoreError, migrate, now};

/// Practice data entered in the setup wizard.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PracticeInfo {
    pub name: String,
    pub owner: String,
    pub address: String,
    pub tax_number: String,
    pub permit_authority: String,
}

/// An open, unlocked practice database. Holds the lock file for its lifetime,
/// so only one writer exists (spec 5.3).
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    dir: DataDir,
    key: MasterKey,
    kdf: KdfParams,
    _lock: File,
}

fn acquire_lock(dir: &DataDir) -> Result<File, StoreError> {
    let path = dir.lock_file();
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(StoreError::io(&path))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(StoreError::Locked),
        Err(TryLockError::Error(e)) => Err(StoreError::Io { path, source: e }),
    }
}

/// Lets one thread initialise SQLite and SQLCipher before any other gets a
/// connection. `libsqlite3-sys` builds SQLCipher without
/// `SQLITE_EXTRA_INIT_MUTEXED`, so SQLite calls itself ready a moment before
/// the encryption is, and `PRAGMA key` on another thread fails in between.
fn initialise() {
    static ONCE: Once = Once::new();
    // An error here comes back when the caller opens its own connection.
    ONCE.call_once(|| drop(Connection::open_in_memory()));
}

/// Opens a SQLCipher connection and applies the key. Fails with
/// [`StoreError::BadKey`] if the key does not decrypt the file.
pub(crate) fn open_keyed(
    path: &Path,
    key: &MasterKey,
    flags: OpenFlags,
) -> Result<Connection, StoreError> {
    initialise();
    let conn = Connection::open_with_flags(path, flags)?;
    // Errors reach us as return values; keep SQLCipher quiet on stderr.
    conn.pragma_update(None, "cipher_log_level", "NONE")?;
    conn.pragma_update(None, "key", key.sqlcipher_key().as_str())?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|_| StoreError::BadKey)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<(), StoreError> {
    // Durability over speed: no data loss on power failure (spec 4).
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    // SQLCipher decrypts and authenticates every page read from disk; a
    // larger page cache keeps hot pages decrypted (spec 4 search budgets).
    conn.pragma_update(None, "cache_size", -64 * 1024)?;
    // Sort and DISTINCT temp tables stay in memory, never on disk unencrypted.
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(())
}

/// Copies a database with SQLite's online backup API into a new file
/// encrypted with the same key.
pub(crate) fn backup_conn(
    src: &Connection,
    key: &MasterKey,
    dest: &Path,
    cancel: &Cancel,
) -> Result<(), StoreError> {
    if dest.exists() {
        return Err(StoreError::Invalid(format!(
            "{} existiert bereits",
            dest.display()
        )));
    }
    let mut target = Connection::open(dest)?;
    target.pragma_update(None, "key", key.sqlcipher_key().as_str())?;
    {
        let backup = rusqlite::backup::Backup::new(src, &mut target)?;
        loop {
            cancel.check()?;
            match backup.step(256)? {
                StepResult::Done => break,
                StepResult::More => {}
                // Someone else holds a lock on the source.
                _ => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        }
    }
    // Backups are single files: fold the WAL in and switch it off.
    target.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(())
}

/// Runs SQLite's and SQLCipher's integrity checks. A page that fails
/// authentication is reported as a finding, not as an error. `whole_file`
/// adds SQLCipher's own check, which reads the file past any transaction.
pub(crate) fn integrity_problems(conn: &Connection, whole_file: bool) -> Vec<String> {
    let mut problems = Vec::new();
    for (pragma, ok) in [
        ("integrity_check", Some("ok")),
        ("cipher_integrity_check", None),
    ]
    .into_iter()
    .take(if whole_file { 2 } else { 1 })
    {
        let rows: rusqlite::Result<Vec<String>> = conn
            .prepare(&format!("PRAGMA {pragma}"))
            .and_then(|mut stmt| stmt.query_map([], |r| r.get(0))?.collect());
        match rows {
            Ok(rows) => problems.extend(rows.into_iter().filter(|r| Some(r.as_str()) != ok)),
            Err(e) => problems.push(format!("{pragma}: {e}")),
        }
    }
    problems
}

impl Store {
    /// Creates a new practice in an empty directory.
    pub fn create(
        dir: &DataDir,
        key: &MasterKey,
        practice: &PracticeInfo,
    ) -> Result<Self, StoreError> {
        if dir.exists() || dir.keyslots().exists() {
            return Err(StoreError::AlreadyExists(dir.root().to_owned()));
        }
        dir.create_layout()?;
        let lock = acquire_lock(dir)?;
        let mut conn = open_keyed(
            &dir.database(),
            key,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        configure(&conn)?;
        migrate::migrate(&mut conn, |_, _| Ok(()))?;
        KeySlots::default().save(&dir.keyslots())?;

        let mut store = Self {
            conn,
            dir: dir.clone(),
            key: key.clone(),
            kdf: KdfParams::default(),
            _lock: lock,
        };
        store.write(None, |tx| {
            tx.execute(
                "INSERT INTO practice (id, name, owner, address, tax_number, permit_authority, updated_at) \
                 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)",
                params![practice.name, practice.owner, practice.address, practice.tax_number, practice.permit_authority, now()],
            )?;
            audit::record_row(tx, None, "practice", "1", Op::Insert)?;
            for rule in default_rules() {
                let id = uuid::Uuid::now_v7().to_string();
                let start = match rule.start {
                    PeriodStart::FromDate => "from_date",
                    PeriodStart::FromEndOfYear => "from_end_of_year",
                };
                tx.execute(
                    "INSERT INTO retention_rule (id, class, years, start, valid_from, legal_basis, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![id, rule.class.as_str(), rule.years, start, rule.valid_from.to_string(), rule.legal_basis, now()],
                )?;
                audit::record_row(tx, None, "retention_rule", &id, Op::Insert)?;
            }
            Ok(())
        })?;
        tracing::info!("Neue Praxis angelegt");
        Ok(store)
    }

    /// Opens an existing practice. Pending migrations run after an automatic
    /// backup into `backups/`.
    pub fn open(dir: &DataDir, key: &MasterKey) -> Result<Self, StoreError> {
        if !dir.exists() {
            return Err(StoreError::NotFound(dir.root().to_owned()));
        }
        let lock = acquire_lock(dir)?;
        let mut conn = open_keyed(&dir.database(), key, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        configure(&conn)?;
        let from = migrate::migrate(&mut conn, |conn, from| {
            let ts = jiff::Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
            let dest = dir
                .backups()
                .join(format!("vor-migration-v{from}-{ts}.opdb"));
            tracing::info!(from, "Sicherung vor Schema-Migration");
            backup_conn(conn, key, &dest, &Cancel::default())
        })?;
        // The full-text index (v6) is derived data that SQL alone cannot fold.
        if (1..6).contains(&from) {
            let n = crate::fulltext::rebuild(&conn)?;
            tracing::info!(entries = n, "Volltextindex aufgebaut");
        }
        Ok(Self {
            conn,
            dir: dir.clone(),
            key: key.clone(),
            kdf: KdfParams::default(),
            _lock: lock,
        })
    }

    /// Lists migrations that [`Store::open`] would apply, without applying them.
    pub fn pending_migrations(dir: &DataDir, key: &MasterKey) -> Result<Vec<u32>, StoreError> {
        let conn = open_keyed(&dir.database(), key, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        migrate::pending(&conn)
    }

    /// Sets the Argon2id cost for newly wrapped keys (lower only in tests).
    #[must_use]
    pub fn with_kdf(mut self, kdf: KdfParams) -> Self {
        self.kdf = kdf;
        self
    }

    pub(crate) fn kdf(&self) -> KdfParams {
        self.kdf
    }

    #[must_use]
    pub fn data_dir(&self) -> &DataDir {
        &self.dir
    }

    /// Read access for queries. All writes go through [`Store::write`].
    #[must_use]
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Runs `f` in one transaction. Callers record audit events inside `f`.
    pub fn write<T>(
        &mut self,
        _actor: Option<UserId>,
        f: impl FnOnce(&Transaction<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let tx = self.conn.transaction()?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub(crate) fn key_slots(&self) -> Result<KeySlots, StoreError> {
        KeySlots::load(&self.dir.keyslots())
    }

    pub(crate) fn save_key_slots(&self, slots: &KeySlots) -> Result<(), StoreError> {
        slots.save(&self.dir.keyslots())
    }

    /// Stores (or replaces) the recovery key slot.
    pub fn set_recovery_key(
        &mut self,
        actor: Option<UserId>,
        recovery: &RecoveryKey,
    ) -> Result<(), StoreError> {
        let wrapped = WrappedKey::wrap(&self.key, recovery.as_secret(), self.kdf)?;
        let mut slots = self.key_slots()?;
        slots.put(KeySlot {
            kind: SlotKind::Recovery,
            created_at: now(),
            wrapped,
        });
        self.save_key_slots(&slots)?;
        self.write(actor, |tx| {
            audit::record_system(tx, actor, "key_slot", "recovery", b"recovery key set")?;
            Ok(())
        })
    }

    pub fn practice(&self) -> Result<PracticeInfo, StoreError> {
        Ok(self.conn.query_row(
            "SELECT name, owner, address, tax_number, permit_authority FROM practice WHERE id = 1",
            [],
            |r| {
                Ok(PracticeInfo {
                    name: r.get(0)?,
                    owner: r.get(1)?,
                    address: r.get(2)?,
                    tax_number: r.get(3)?,
                    permit_authority: r.get(4)?,
                })
            },
        )?)
    }

    pub fn update_practice(&mut self, actor: UserId, p: &PracticeInfo) -> Result<(), StoreError> {
        self.write(Some(actor), |tx| {
            tx.execute(
                "UPDATE practice SET name = ?1, owner = ?2, address = ?3, tax_number = ?4, \
                 permit_authority = ?5, updated_at = ?6 WHERE id = 1",
                params![
                    p.name,
                    p.owner,
                    p.address,
                    p.tax_number,
                    p.permit_authority,
                    now()
                ],
            )?;
            audit::record_row(tx, Some(actor), "practice", "1", Op::Update)?;
            Ok(())
        })
    }

    /// Records who opened or exported which record (REQ-DS-2).
    pub fn log_access(
        &mut self,
        user: UserId,
        patient: Option<&str>,
        action: &str,
    ) -> Result<(), StoreError> {
        let id = uuid::Uuid::now_v7().to_string();
        self.write(Some(user), |tx| {
            tx.execute(
                "INSERT INTO access_log (id, user_id, patient_id, action, at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, user.to_string(), patient, action, now()],
            )?;
            audit::record_row(tx, Some(user), "access_log", &id, Op::Insert)?;
            Ok(())
        })
    }

    /// When `action` was last logged without a patient (e.g. the yearly
    /// retention review).
    pub fn last_logged(&self, action: &str) -> Result<Option<String>, StoreError> {
        Ok(self.conn.query_row(
            "SELECT max(at) FROM access_log WHERE patient_id IS NULL AND action = ?1",
            [action],
            |r| r.get(0),
        )?)
    }

    /// The newest audit hash (spec 6.2), printed on backup reports.
    pub fn chain_head(&self) -> Result<Option<Hash>, StoreError> {
        Ok(audit::head(&self.conn)?.map(|(_, h)| h))
    }

    /// Verifies the audit chain against the live data.
    pub fn verify_chain(&self, expected_head: Option<Hash>) -> Result<VerifyReport, StoreError> {
        audit::verify(&self.conn, expected_head)
    }

    /// SQLite and SQLCipher page integrity. Empty means healthy.
    pub fn integrity_check(&self) -> Result<Vec<String>, StoreError> {
        Ok(integrity_problems(&self.conn, true))
    }

    /// Writes a consistent, key-encrypted copy of the database to `dest`.
    pub fn backup_database(&self, dest: &Path) -> Result<(), StoreError> {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(StoreError::io(parent))?;
        }
        backup_conn(&self.conn, &self.key, dest, &Cancel::default())
    }

    /// The master key, for components that encrypt with it (attachments, backups).
    #[must_use]
    pub fn master_key(&self) -> &MasterKey {
        &self.key
    }
}
