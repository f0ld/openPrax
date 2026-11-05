//! P1-08: encrypted attachment store.

use std::fs;

use openprax_crypto::MasterKey;
use openprax_store::attachments::{ContentHash, blob_path};
use openprax_store::{DataDir, PracticeInfo, Store};
use tempfile::TempDir;

fn setup() -> (TempDir, DataDir, MasterKey, Store) {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let key = MasterKey::generate();
    let store = Store::create(&dir, &key, &PracticeInfo::default()).unwrap();
    (tmp, dir, key, store)
}

fn all_files(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(root).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(all_files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn round_trip_and_sha256_matches() {
    let (_t, _d, _k, mut store) = setup();
    let data = b"%PDF-1.7 Laborbefund Erika Mustermann".repeat(100);
    let sha = store.put_blob(None, &data).unwrap();
    assert_eq!(sha, ContentHash::of(&data));
    assert_eq!(store.get_blob(&sha).unwrap(), data);
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn req_ds_1_attachment_encrypted_on_disk() {
    let (_t, dir, _k, mut store) = setup();
    let data = b"Laborbefund Erika Mustermann";
    let sha = store.put_blob(None, data).unwrap();
    let files = all_files(&dir.attachments());
    assert_eq!(files.len(), 1);
    let on_disk = fs::read(&files[0]).unwrap();
    assert!(!on_disk.windows(11).any(|w| w == b"Mustermann"));
    assert!(!files[0].to_string_lossy().contains(sha.as_str()));
}

#[test]
fn identical_content_is_stored_once() {
    let (_t, dir, _k, mut store) = setup();
    let a = store.put_blob(None, b"gleich").unwrap();
    let b = store.put_blob(None, b"gleich").unwrap();
    store.put_blob(None, b"anders").unwrap();
    assert_eq!(a, b);
    assert_eq!(all_files(&dir.attachments()).len(), 2);
    assert_eq!(store.blobs().unwrap().len(), 2);
}

#[test]
fn tampered_or_swapped_blob_is_rejected() {
    let (_t, dir, _k, mut store) = setup();
    let a = store.put_blob(None, b"Datei A").unwrap();
    let b = store.put_blob(None, b"Datei B").unwrap();
    let pa = blob_path(
        &dir.attachments(),
        &store.blob_info(&a).unwrap().unwrap().file_name,
    );
    let pb = blob_path(
        &dir.attachments(),
        &store.blob_info(&b).unwrap().unwrap().file_name,
    );

    // Swap the two files: AAD binding must catch it.
    let (da, db) = (fs::read(&pa).unwrap(), fs::read(&pb).unwrap());
    fs::write(&pa, &db).unwrap();
    fs::write(&pb, &da).unwrap();
    assert!(store.get_blob(&a).is_err());
    assert_eq!(store.verify_blobs().unwrap().len(), 2);

    // Flip a byte.
    fs::write(&pa, &da).unwrap();
    let mut bad = db.clone();
    bad[30] ^= 1;
    fs::write(&pb, &bad).unwrap();
    assert!(store.get_blob(&a).is_ok());
    assert!(store.get_blob(&b).is_err());
}

#[test]
fn missing_blob_file_is_reported() {
    let (_t, dir, _k, mut store) = setup();
    let a = store.put_blob(None, b"weg").unwrap();
    fs::remove_file(blob_path(
        &dir.attachments(),
        &store.blob_info(&a).unwrap().unwrap().file_name,
    ))
    .unwrap();
    assert_eq!(store.verify_blobs().unwrap().len(), 1);
}

#[test]
fn patient_attachment_round_trip_and_sha_matches() {
    use openprax_domain::Role;
    use openprax_domain::patient::MasterData;
    let (_t, _d, _k, store) = setup();
    let mut store = store.with_kdf(openprax_crypto::KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    let p = store
        .create_patient(
            user,
            &MasterData::new("Müller", "Anna", jiff::civil::date(1980, 3, 12)),
        )
        .unwrap();
    let pdf = b"%PDF-1.7\nLaborbefund".repeat(50);
    let a = store
        .add_attachment(user, p.id, None, "/scans/Labor 2026.pdf", &pdf)
        .unwrap();
    assert_eq!(
        (a.filename.as_str(), a.mime.as_str(), a.size),
        ("Labor 2026.pdf", "application/pdf", pdf.len() as u64)
    );
    assert_eq!(a.sha256, ContentHash::of(&pdf));
    let (_, back) = store.attachment_data(&a.id).unwrap();
    assert_eq!(
        ContentHash::of(&back),
        a.sha256,
        "SHA-256 matches after export (spec 7.2)"
    );
    assert_eq!(store.attachments(p.id).unwrap().len(), 1);
    assert!(
        store
            .add_attachment(user, p.id, None, "leer.txt", b"")
            .is_err()
    );
    assert!(store.verify_chain(None).unwrap().is_ok());
}
