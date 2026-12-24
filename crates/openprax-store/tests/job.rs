//! P3-31 / P3-32: check and backup on another thread.

use std::fs;
use std::path::Path;

use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::{Role, UserId};
use openprax_store::backup::{BlobCheck, Unlock, list_backups, verify_backup};
use openprax_store::job::Cancel;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use tempfile::TempDir;

struct Fx {
    tmp: TempDir,
    key: MasterKey,
    user: UserId,
    store: Store,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let key = MasterKey::generate();
    let dir = DataDir::new(tmp.path().join("praxis"));
    let mut store = Store::create(&dir, &key, &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    store.put_blob(Some(user), b"Laborbefund").unwrap();
    Fx {
        tmp,
        key,
        user,
        store,
    }
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_check_finds_nothing_in_a_healthy_practice_and_is_logged() {
    let mut fx = setup();
    let job = fx.store.prepare_check(&Cancel::default()).unwrap();
    let report = std::thread::spawn(move || job.run())
        .join()
        .unwrap()
        .unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
    assert!(report.events > 3);
    fx.store.record_check(None, &report).unwrap();
    let logged: String = fx
        .store
        .conn()
        .query_row(
            "SELECT row_id FROM audit_event WHERE tbl = 'start_check'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(logged, "ok");
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

/// Someone with the key changes a row past openPrax.
#[test]
fn the_check_finds_a_changed_row() {
    let fx = setup();
    fx.store
        .conn()
        .execute("UPDATE practice SET name = 'Andere Praxis'", [])
        .unwrap();
    let report = fx
        .store
        .prepare_check(&Cancel::default())
        .unwrap()
        .run()
        .unwrap();
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].contains("practice/1"));
}

/// The file itself is damaged; the page fails its authentication.
#[test]
fn the_check_finds_a_damaged_page() {
    let mut fx = setup();
    for i in 0..500 {
        fx.store
            .log_access(fx.user, Some(&format!("p-{i}")), "open")
            .unwrap();
    }
    let Fx {
        tmp, key, store, ..
    } = fx;
    drop(store);
    let dir = DataDir::new(tmp.path().join("praxis"));
    let mut bytes = fs::read(dir.database()).unwrap();
    // Among the rows just written: the pages before them hold the schema,
    // without which the file does not even open.
    let late = bytes.len() * 7 / 8;
    bytes[late] ^= 1;
    fs::write(dir.database(), bytes).unwrap();
    let store = Store::open(&dir, &key).unwrap();
    let report = store
        .prepare_check(&Cancel::default())
        .unwrap()
        .run()
        .unwrap();
    assert!(!report.is_ok());
}

/// The practice goes on working while a job runs. What is written meanwhile is
/// neither a finding nor part of the backup.
#[test]
fn writing_during_a_job() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let cancel = Cancel::default();
    let check = fx.store.prepare_check(&cancel).unwrap();
    let backup = fx.store.prepare_backup(None, &target, &cancel).unwrap();
    fx.store.log_access(fx.user, Some("p-1"), "open").unwrap();
    assert!(check.run().unwrap().is_ok());
    let report = backup.run().unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
    fx.store.record_backup(None, &report).unwrap();
    assert!(fx.store.backup_status().unwrap().0.is_some());

    // So the next automatic backup has something to do, …
    let job = fx.store.prepare_backup(None, &target, &cancel).unwrap();
    let second = job.run_if_changed().unwrap().expect("a new backup");
    fx.store.record_backup(None, &second).unwrap();
    // … and the one after it does not: checks and backups are no changes.
    let check = fx.store.prepare_check(&cancel).unwrap().run().unwrap();
    fx.store.record_check(None, &check).unwrap();
    let job = fx.store.prepare_backup(None, &target, &cancel).unwrap();
    assert_eq!(job.run_if_changed().unwrap(), None);
    // Another drive has no backup yet.
    let other = fx.tmp.path().join("usb2");
    let job = fx.store.prepare_backup(None, &other, &cancel).unwrap();
    assert!(job.run_if_changed().unwrap().is_some());
}

/// A drive that is not connected is reported, not replaced by a folder.
#[test]
fn a_missing_target_is_not_created() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let job = fx
        .store
        .prepare_backup(None, &target, &Cancel::default())
        .unwrap()
        .require_target();
    assert!(matches!(
        job.run_if_changed(),
        Err(StoreError::TargetMissing(p)) if p == target
    ));
    assert!(!target.exists());
}

/// Locking cancels: the job ends and leaves no unchecked file behind.
#[test]
fn a_cancelled_job_leaves_nothing() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let cancel = Cancel::default();
    let check = fx.store.prepare_check(&cancel).unwrap();
    let backup = fx.store.prepare_backup(None, &target, &cancel).unwrap();
    cancel.cancel();
    assert!(matches!(check.run(), Err(StoreError::Cancelled)));
    assert!(matches!(backup.run(), Err(StoreError::Cancelled)));
    assert_eq!(files(&target), Vec::<String>::new());
    // The practice itself is not affected.
    assert!(fx.store.backup(None, &target).unwrap().is_ok());
    assert_eq!(files(&target).len(), 2, "{:?}", files(&target));
}

/// Cancelling at any moment gives either a complete backup or none.
#[test]
fn cancelling_at_any_moment() {
    let mut fx = setup();
    for i in 0..2000 {
        fx.store
            .log_access(fx.user, Some(&format!("p-{i}")), "open")
            .unwrap();
    }
    let mut cancelled = 0;
    for ms in (0..120).step_by(8) {
        let target = fx.tmp.path().join(format!("usb{ms}"));
        let cancel = Cancel::default();
        let job = fx.store.prepare_backup(None, &target, &cancel).unwrap();
        let worker = std::thread::spawn(move || job.run());
        std::thread::sleep(std::time::Duration::from_millis(ms));
        cancel.cancel();
        let done = match worker.join().unwrap() {
            Ok(r) => vec![r.path],
            Err(StoreError::Cancelled) => {
                cancelled += 1;
                Vec::new()
            }
            Err(e) => panic!("{e}"),
        };
        if !target.exists() {
            continue;
        }
        let left: Vec<_> = list_backups(&target)
            .unwrap()
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        assert!(
            left == done || (done.is_empty() && left.len() == 1),
            "{left:?}"
        );
        for p in left {
            let r = verify_backup(&p, Unlock::Key(&fx.key), BlobCheck::All).unwrap();
            assert!(r.problems.is_empty(), "{:?}", r.problems);
        }
        assert!(
            files(&target).iter().all(|f| !f.starts_with(".openprax")),
            "{:?}",
            files(&target)
        );
    }
    assert!(cancelled > 0);
}

/// A failed verification must not look like a backup.
#[test]
fn a_failed_backup_does_not_count_as_the_last_one() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let mut report = fx
        .store
        .prepare_backup(None, &target, &Cancel::default())
        .unwrap()
        .run()
        .unwrap();
    report.problems.push("Anhang fehlt".into());
    fx.store.record_backup(None, &report).unwrap();
    assert_eq!(fx.store.backup_status().unwrap().0, None);
}
