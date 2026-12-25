//! Long work on another thread: the check at start (P3-31) and backups
//! (P3-32).
//!
//! A job has its own read-only connection and works on a snapshot, so the
//! practice can go on writing meanwhile. It holds a copy of the key: whoever
//! locks the practice must [`Cancel`] it, and the job then ends within a
//! fraction of a second.

use std::io::{self, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use openprax_crypto::MasterKey;
use openprax_domain::UserId;
use rusqlite::{Connection, OpenFlags};

use crate::store::{integrity_problems, open_keyed};
use crate::{DataDir, Store, StoreError, audit};

/// SQLite asks this often (in virtual machine steps) whether to stop.
const CANCEL_CHECK_STEPS: i32 = 10_000;
/// Page cache of a job in KiB. It lives next to the main connection's, and what
/// a job leaves behind may stay with the process. The check is no faster with
/// 16 MiB (P4-25).
const CACHE_KIB: i32 = 2 * 1024;

/// Stops a job from another thread.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn check(&self) -> Result<(), StoreError> {
        if self.is_cancelled() {
            Err(StoreError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Makes every statement on `conn` stop once this is cancelled.
    pub(crate) fn watch(&self, conn: &mut Connection) -> Result<(), StoreError> {
        let flag = self.clone();
        conn.progress_handler(CANCEL_CHECK_STEPS, Some(move || flag.is_cancelled()))?;
        Ok(())
    }

    pub(crate) fn reader<R: Read>(&self, inner: R) -> CancelRead<R> {
        CancelRead {
            inner,
            cancel: self.clone(),
        }
    }
}

/// A reader that fails once its job is cancelled.
pub(crate) struct CancelRead<R> {
    inner: R,
    cancel: Cancel,
}

impl<R: Read> Read for CancelRead<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("abgebrochen"));
        }
        self.inner.read(buf)
    }
}

/// The practice as it was when the job was prepared.
pub(crate) struct Snapshot {
    pub conn: Connection,
    pub dir: DataDir,
    pub key: MasterKey,
    pub cancel: Cancel,
}

impl Snapshot {
    /// The error of a cancelled job is always [`StoreError::Cancelled`],
    /// whatever it interrupted.
    pub fn finish<T>(&self, result: Result<T, StoreError>) -> Result<T, StoreError> {
        self.cancel.check()?;
        result
    }
}

impl Store {
    pub(crate) fn snapshot(&self, cancel: &Cancel) -> Result<Snapshot, StoreError> {
        let mut conn = open_keyed(
            &self.data_dir().database(),
            self.master_key(),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        conn.pragma_update(None, "cache_size", -CACHE_KIB)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // The first read fixes the snapshot; it ends with the connection.
        conn.execute_batch("BEGIN")?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
        cancel.watch(&mut conn)?;
        Ok(Snapshot {
            conn,
            dir: self.data_dir().clone(),
            key: self.master_key().clone(),
            cancel: cancel.clone(),
        })
    }

    /// Prepares the check of the database and the audit chain (spec 4).
    pub fn prepare_check(&self, cancel: &Cancel) -> Result<CheckJob, StoreError> {
        Ok(CheckJob(self.snapshot(cancel)?))
    }

    /// Logs the result of a check.
    pub fn record_check(
        &mut self,
        actor: Option<UserId>,
        report: &CheckReport,
    ) -> Result<(), StoreError> {
        let outcome = if report.is_ok() { "ok" } else { "failed" };
        if !report.is_ok() {
            tracing::error!(count = report.problems.len(), "Prüfung: Auffälligkeiten");
        }
        self.write(actor, |tx| {
            audit::record_system(
                tx,
                actor,
                audit::START_CHECK,
                outcome,
                report.problems.join("\n").as_bytes(),
            )?;
            Ok(())
        })
    }
}

/// Result of [`CheckJob::run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// Events in the audit log.
    pub events: u64,
    pub problems: Vec<String>,
}

impl CheckReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

impl std::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot").finish_non_exhaustive()
    }
}

/// Checks the database pages and the audit chain. Run it on another thread:
/// it takes seconds for a large practice.
#[derive(Debug)]
pub struct CheckJob(Snapshot);

impl CheckJob {
    pub fn run(self) -> Result<CheckReport, StoreError> {
        let s = &self.0;
        // SQLCipher authenticates each page it reads and this check reads all
        // pages with content. `cipher_integrity_check` would bypass the
        // snapshot and could meet a page that is being written.
        let mut problems = integrity_problems(&s.conn, false);
        s.cancel.check()?;
        let report = match audit::verify(&s.conn, None) {
            Ok(r) => r,
            // A page that cannot be read is a finding, too.
            Err(e) => {
                s.cancel.check()?;
                problems.push(e.to_string());
                return Ok(CheckReport {
                    events: 0,
                    problems,
                });
            }
        };
        problems.extend(report.problems.iter().map(ToString::to_string));
        s.finish(Ok(CheckReport {
            events: report.events,
            problems,
        }))
    }
}
