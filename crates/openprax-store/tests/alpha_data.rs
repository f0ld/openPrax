//! Data written by v0.1.0-alpha.1 must stay readable, and its audit log must
//! verify, whatever libraries later builds use.

use std::path::{Path, PathBuf};

use openprax_store::backup::{BlobCheck, Unlock, list_backups, restore, verify_backup};
use openprax_store::{DataDir, Store};
use tempfile::TempDir;

const ALPHA: Unlock<'_> = Unlock::Password {
    login: "erika",
    password: "alpha-testdaten-1",
};

fn alpha_backup() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/alpha1");
    list_backups(&dir).unwrap().remove(0).1
}

fn count(store: &Store, sql: &str) -> i64 {
    store.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn req_doc_2_alpha_backup_verifies() {
    let report = verify_backup(&alpha_backup(), ALPHA, BlobCheck::All).unwrap();
    assert_eq!(report.problems, Vec::<String>::new());
}

#[test]
fn alpha_backup_restores_with_an_intact_audit_log() {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("praxis"));
    let (store, problems) = restore(&alpha_backup(), ALPHA, &dir).unwrap();
    assert_eq!(problems, Vec::<String>::new());
    // Two living patients and the tombstone of a deleted one.
    assert_eq!(count(&store, "SELECT count(*) FROM patient"), 3);
    assert_eq!(count(&store, "SELECT count(*) FROM deletion_log"), 1);
    assert_eq!(count(&store, "SELECT count(*) FROM diagnosis"), 2);
    assert_eq!(count(&store, "SELECT count(*) FROM attachment"), 1);
}
