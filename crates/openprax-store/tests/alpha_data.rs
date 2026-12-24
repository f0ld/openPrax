//! Data written by v0.1.0-alpha.1 must stay readable, and its audit log must
//! verify, whatever libraries later builds use.

use std::fs;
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
    // The retention rule corrected later has arrived too (P4-04).
    let rules = store.retention_rules().unwrap();
    let expected = openprax_domain::retention::default_rules();
    assert!(expected.iter().all(|r| rules.contains(r)), "{rules:#?}");
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn alpha_backup_stays_readable_after_the_key_upgrade() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("usb");
    // Dated long before today, so that rotation keeps it.
    let old = target.join("openprax-20250106T120000Z.opbak");
    fs::create_dir_all(&target).unwrap();
    fs::copy(alpha_backup(), &old).unwrap();
    assert_eq!(fs::read(&old).unwrap()[8], 1, "container version of 0.1");

    let dir = DataDir::new(tmp.path().join("praxis"));
    let (mut store, _) = restore(&alpha_backup(), ALPHA, &dir).unwrap();

    // The next backup switches to the post-quantum key ...
    let report = store.backup(None, &target).unwrap();
    assert_eq!(report.problems, Vec::<String>::new());
    assert_eq!(report.mismatched, Vec::<PathBuf>::new());
    assert_eq!(fs::read(&report.path).unwrap()[8], 2);
    // ... and the one after keeps it.
    let slots = fs::read(dir.keyslots()).unwrap();
    store.backup(None, &target).unwrap();
    assert_eq!(fs::read(dir.keyslots()).unwrap(), slots);

    // The old backup still opens with nothing but the password, and its chain
    // head is part of the continued history.
    verify_backup(&old, ALPHA, BlobCheck::All).unwrap();
    let anchors = store.check_anchors(&target).unwrap();
    assert_eq!((anchors.matching, anchors.is_ok()), (2, true));
}
