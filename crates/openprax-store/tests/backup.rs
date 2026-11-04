//! P1-09 / P1-10: encrypted backups, verification, restore.

use std::fs;

use openprax_crypto::{KdfParams, MasterKey, RecoveryKey};
use openprax_domain::Role;
use openprax_store::backup::{self, BlobCheck, Unlock, list_backups, restore, verify_backup};
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use tempfile::TempDir;

const PW: &str = "korrekt-pferd-batterie";

struct Fx {
    tmp: TempDir,
    key: MasterKey,
    rk: RecoveryKey,
    store: Store,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("praxis"));
    let key = MasterKey::generate();
    let practice = PracticeInfo {
        name: "Naturheilpraxis Sonnenblume".into(),
        ..Default::default()
    };
    let mut store = Store::create(&dir, &key, &practice)
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let owner = store
        .create_user(None, "erika", "Erika", Role::Inhaber, PW)
        .unwrap();
    let rk = RecoveryKey::generate();
    store.set_recovery_key(Some(owner.id), &rk).unwrap();
    store
        .put_blob(Some(owner.id), b"Laborbefund Erika Mustermann")
        .unwrap();
    store.log_access(owner.id, Some("p-1"), "open").unwrap();
    Fx {
        tmp,
        key,
        rk,
        store,
    }
}

#[test]
fn backup_is_written_verified_and_encrypted() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let report = fx.store.backup(None, &target).unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
    assert_eq!(report.blobs_total, 1);
    assert_eq!(report.blobs_copied, 1);

    let bytes = fs::read(&report.path).unwrap();
    assert!(bytes.starts_with(b"OPRAXBAK"));
    for needle in [&b"Sonnenblume"[..], b"Mustermann", b"SQLite format 3"] {
        assert!(!bytes.windows(needle.len()).any(|w| w == needle));
    }

    // Second backup copies no blobs again.
    let second = fx.store.backup(None, &target).unwrap();
    assert!(second.is_ok());
    assert_eq!(second.blobs_copied, 0);
    // Rotation keeps only the newest backup of a day.
    assert_eq!(second.removed, vec![report.path.clone()]);
    let left = list_backups(&target).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].1, second.path);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
    assert!(fx.store.backup_status().unwrap().0.is_some());
}

#[test]
fn restore_with_password_on_new_machine() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let path = fx.store.backup(None, &target).unwrap().path;
    let head_at_backup = verify_backup(&path, Unlock::Key(&fx.key), BlobCheck::All)
        .unwrap()
        .manifest
        .chain_head;
    drop(fx.store);

    let new_dir = DataDir::new(fx.tmp.path().join("neuer-rechner"));
    let (store, problems) = restore(
        &path,
        Unlock::Password {
            login: "erika",
            password: PW,
        },
        &new_dir,
    )
    .unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        store.practice().unwrap().name,
        "Naturheilpraxis Sonnenblume"
    );
    let sha = store.blobs().unwrap()[0].sha256.clone();
    assert_eq!(
        store.get_blob(&sha).unwrap(),
        b"Laborbefund Erika Mustermann"
    );
    assert_eq!(store.chain_head().unwrap().map(hex::encode), head_at_backup);
    drop(store);
    // The user can sign in to the restored practice.
    assert!(openprax_store::users::unlock(&new_dir, "erika", PW).is_ok());
}

#[test]
fn restore_with_recovery_key() {
    let mut fx = setup();
    let path = fx
        .store
        .backup(None, &fx.tmp.path().join("usb"))
        .unwrap()
        .path;
    let dir = DataDir::new(fx.tmp.path().join("r"));
    let (_store, problems) = restore(&path, Unlock::Recovery(&fx.rk), &dir).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn restore_rejects_wrong_password_and_existing_target() {
    let mut fx = setup();
    let path = fx
        .store
        .backup(None, &fx.tmp.path().join("usb"))
        .unwrap()
        .path;
    let dir = DataDir::new(fx.tmp.path().join("r"));
    assert!(
        restore(
            &path,
            Unlock::Password {
                login: "erika",
                password: "falsch-falsch"
            },
            &dir
        )
        .is_err()
    );
    let existing = fx.store.data_dir().clone();
    assert!(matches!(
        restore(&path, Unlock::Key(&fx.key), &existing),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn tampered_backup_is_detected() {
    let mut fx = setup();
    let path = fx
        .store
        .backup(None, &fx.tmp.path().join("usb"))
        .unwrap()
        .path;
    let mut bytes = fs::read(&path).unwrap();
    let pos = bytes.len() - 100;
    bytes[pos] ^= 1;
    fs::write(&path, &bytes).unwrap();
    assert!(verify_backup(&path, Unlock::Key(&fx.key), BlobCheck::All).is_err());
}

#[test]
fn damaged_backup_blob_is_reported() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let path = fx.store.backup(None, &target).unwrap().path;
    let blob_dir = target.join("blobs");
    let sub = fs::read_dir(&blob_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let file = fs::read_dir(&sub).unwrap().next().unwrap().unwrap().path();
    let mut b = fs::read(&file).unwrap();
    b[30] ^= 1;
    fs::write(&file, &b).unwrap();
    let report = verify_backup(&path, Unlock::Key(&fx.key), BlobCheck::All).unwrap();
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    fs::remove_file(&file).unwrap();
    let report = verify_backup(&path, Unlock::Key(&fx.key), BlobCheck::All).unwrap();
    assert!(report.problems[0].contains("fehlt"));
}

#[test]
fn test_restore_is_recorded() {
    let mut fx = setup();
    let path = fx
        .store
        .backup(None, &fx.tmp.path().join("usb"))
        .unwrap()
        .path;
    assert_eq!(
        fx.store.test_restore(None, &path).unwrap(),
        Vec::<String>::new()
    );
    let (last_backup, last_test) = fx.store.backup_status().unwrap();
    assert!(last_backup.is_some() && last_test.is_some());
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn rotation_removes_old_backups() {
    let mut fx = setup();
    let target = fx.tmp.path().join("usb");
    let path = fx.store.backup(None, &target).unwrap().path;
    // Fake 30 daily backups from last year by copying the real file.
    for day in 1..=30 {
        fs::copy(
            &path,
            target.join(format!("openprax-202501{day:02}T120000Z.opbak")),
        )
        .unwrap();
    }
    let removed = backup::rotate(&target).unwrap();
    let left = list_backups(&target).unwrap();
    assert_eq!(removed.len() + left.len(), 31);
    // Newest real backup, plus the last January 2025 backup (monthly) and up to
    // 6 more daily and 3 more weekly ones.
    assert!(left.iter().any(|(_, p)| p == &path));
    assert!(left.len() <= 1 + 6 + 3 + 1, "{}", left.len());
}
