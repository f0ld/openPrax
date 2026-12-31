//! Integration tests on real SQLCipher files. Compliance tests are named after
//! their requirement ID (spec 9.4).

use std::fs;

use openprax_crypto::{KdfParams, MasterKey, RecoveryKey};
use openprax_domain::Role;
use openprax_store::audit::Problem;
use openprax_store::users::unlock;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use rusqlite::Connection;
use tempfile::TempDir;

const PW: &str = "korrekt-pferd-batterie";

fn practice() -> PracticeInfo {
    PracticeInfo {
        name: "Naturheilpraxis Sonnenblume".into(),
        owner: "Erika Mustermann".into(),
        address: "Lindenstraße 1, 12345 Musterstadt".into(),
        ..PracticeInfo::default()
    }
}

struct Fixture {
    _tmp: TempDir,
    dir: DataDir,
    key: MasterKey,
}

fn setup() -> (Fixture, Store, openprax_store::users::User) {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("praxis"));
    let key = MasterKey::generate();
    let mut store = Store::create(&dir, &key, &practice())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let owner = store
        .create_user(None, "erika", "Erika Mustermann", Role::Inhaber, PW)
        .unwrap();
    (
        Fixture {
            _tmp: tmp,
            dir,
            key,
        },
        store,
        owner,
    )
}

/// Opens a raw connection that bypasses the application, as an attacker
/// holding the key would.
fn raw(f: &Fixture) -> Connection {
    let conn = Connection::open(f.dir.database()).unwrap();
    conn.pragma_update(None, "key", f.key.sqlcipher_key().as_str())
        .unwrap();
    conn
}

#[test]
fn create_and_reopen() {
    let (f, store, _) = setup();
    assert_eq!(store.practice().unwrap(), practice());
    drop(store);
    let store = Store::open(&f.dir, &f.key).unwrap();
    assert_eq!(
        store.practice().unwrap().name,
        "Naturheilpraxis Sonnenblume"
    );
    assert!(store.verify_chain(None).unwrap().is_ok());
    assert_eq!(store.integrity_check().unwrap(), Vec::<String>::new());
}

#[test]
fn wrong_key_is_rejected() {
    let (f, store, _) = setup();
    drop(store);
    let err = Store::open(&f.dir, &MasterKey::generate()).unwrap_err();
    assert!(matches!(err, StoreError::BadKey), "{err}");
}

#[test]
fn create_refuses_existing_practice() {
    let (f, store, _) = setup();
    drop(store);
    assert!(matches!(
        Store::create(&f.dir, &f.key, &practice()),
        Err(StoreError::AlreadyExists(_))
    ));
}

#[test]
fn second_writer_is_blocked() {
    let (f, _store, _) = setup();
    assert!(matches!(
        Store::open(&f.dir, &f.key),
        Err(StoreError::Locked)
    ));
}

#[test]
fn no_pending_migrations_after_create() {
    let (f, store, _) = setup();
    drop(store);
    assert_eq!(
        Store::pending_migrations(&f.dir, &f.key).unwrap(),
        Vec::<u32>::new()
    );
}

#[test]
fn req_ds_1_database_is_encrypted_at_rest() {
    let (f, store, _) = setup();
    drop(store);
    let bytes = fs::read(f.dir.database()).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
    let needle = b"Sonnenblume";
    assert!(!bytes.windows(needle.len()).any(|w| w == needle));
    let slots = fs::read_to_string(f.dir.keyslots()).unwrap();
    assert!(!slots.contains(PW));
}

#[cfg(unix)]
#[test]
fn data_directory_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let (f, _store, _) = setup();
    for d in [
        f.dir.root().to_owned(),
        f.dir.backups(),
        f.dir.attachments(),
    ] {
        assert_eq!(
            fs::metadata(&d).unwrap().permissions().mode() & 0o777,
            0o700,
            "{}",
            d.display()
        );
    }
}

#[test]
fn req_ds_2_user_unlock_and_password_change() {
    let (f, mut store, owner) = setup();
    let (id, key) = unlock(&f.dir, "ERIKA", PW).unwrap();
    assert_eq!(id, owner.id);
    assert_eq!(key, f.key);
    assert!(unlock(&f.dir, "erika", "falsches-passwort").is_err());

    store
        .change_password(owner.id, owner.id, "neues-langes-passwort")
        .unwrap();
    assert!(unlock(&f.dir, "erika", PW).is_err());
    assert_eq!(
        unlock(&f.dir, "erika", "neues-langes-passwort").unwrap().1,
        f.key
    );
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn req_ds_2_deactivated_user_cannot_unlock() {
    let (f, mut store, owner) = setup();
    let t = store
        .create_user(Some(owner.id), "tom", "Tom Therapeut", Role::Therapeut, PW)
        .unwrap();
    assert!(unlock(&f.dir, "tom", PW).is_ok());
    store.set_active(owner.id, t.id, false, None).unwrap();
    assert!(matches!(
        unlock(&f.dir, "tom", PW),
        Err(StoreError::UnknownUser(_))
    ));
    assert!(!store.user(t.id).unwrap().unwrap().active);

    store
        .set_active(owner.id, t.id, true, Some("ganz-neues-passwort"))
        .unwrap();
    assert!(unlock(&f.dir, "tom", "ganz-neues-passwort").is_ok());
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn last_inhaber_cannot_be_deactivated() {
    let (_f, mut store, owner) = setup();
    assert!(store.set_active(owner.id, owner.id, false, None).is_err());
}

#[test]
fn role_change_keeps_one_inhaber() {
    let (_f, mut store, owner) = setup();
    assert!(store.set_role(owner.id, owner.id, Role::Therapeut).is_err());
    let t = store
        .create_user(Some(owner.id), "tom", "Tom Therapeut", Role::Therapeut, PW)
        .unwrap();
    store.set_role(owner.id, t.id, Role::Inhaber).unwrap();
    // With a second Inhaber the first may step down.
    store.set_role(owner.id, owner.id, Role::Therapeut).unwrap();
    assert_eq!(store.user(owner.id).unwrap().unwrap().role, Role::Therapeut);
    assert!(store.set_role(t.id, t.id, Role::Empfang).is_err());
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn duplicate_login_and_short_password_rejected() {
    let (_f, mut store, owner) = setup();
    assert!(
        store
            .create_user(Some(owner.id), "Erika", "Zweite", Role::Empfang, PW)
            .is_err()
    );
    assert!(
        store
            .create_user(Some(owner.id), "kurt", "Kurt", Role::Empfang, "kurz")
            .is_err()
    );
}

#[test]
fn recovery_key_unlocks() {
    let (f, mut store, owner) = setup();
    let rk = RecoveryKey::generate();
    store.set_recovery_key(Some(owner.id), &rk).unwrap();
    let slots = openprax_store::keyslots::KeySlots::load(&f.dir.keyslots()).unwrap();
    let parsed = RecoveryKey::parse(&rk.display_grouped().to_lowercase()).unwrap();
    assert_eq!(slots.unlock_recovery(&parsed).unwrap(), f.key);
    assert!(slots.unlock_recovery(&RecoveryKey::generate()).is_err());
}

#[test]
fn backup_copy_opens_with_same_key() {
    let (f, mut store, owner) = setup();
    store.log_access(owner.id, None, "test").unwrap();
    let dest = f.dir.backups().join("copy.opdb");
    store.backup_database(&dest).unwrap();
    let conn = Connection::open(&dest).unwrap();
    conn.pragma_update(None, "key", f.key.sqlcipher_key().as_str())
        .unwrap();
    let n: i64 = conn
        .query_row("SELECT count(*) FROM access_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
}

// --- Audit chain (spec 6.2, REQ-DOC-2, P1-05) ---

#[test]
fn req_doc_2_audit_log_rejects_update_and_delete() {
    let (f, store, _) = setup();
    drop(store);
    let conn = raw(&f);
    assert!(
        conn.execute("UPDATE audit_event SET op = 'insert'", [])
            .is_err()
    );
    assert!(conn.execute("DELETE FROM audit_event", []).is_err());
    // The salt goes only with the row it belongs to.
    assert!(
        conn.execute("UPDATE audit_event SET salt = NULL", [])
            .is_err()
    );
    assert!(conn.execute("DELETE FROM retention_rule", []).is_err());
}

#[test]
fn chain_head_advances_and_external_head_is_checked() {
    let (_f, mut store, owner) = setup();
    let h1 = store.chain_head().unwrap().unwrap();
    store.log_access(owner.id, Some("p-1"), "open").unwrap();
    let h2 = store.chain_head().unwrap().unwrap();
    assert_ne!(h1, h2);
    assert!(store.verify_chain(Some(h1)).unwrap().is_ok());
    let report = store.verify_chain(Some([7; 32])).unwrap();
    assert_eq!(
        report.problems,
        vec![Problem::HeadNotFound { expected: [7; 32] }]
    );
}

#[test]
fn tamper_edit_of_append_only_row_is_detected() {
    let (f, mut store, owner) = setup();
    store.log_access(owner.id, Some("p-1"), "open").unwrap();
    drop(store);
    let conn = raw(&f);
    conn.execute_batch(
        "DROP TRIGGER access_log_no_update; UPDATE access_log SET patient_id = 'p-2';",
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&f.dir, &f.key).unwrap();
    let report = store.verify_chain(None).unwrap();
    assert!(
        report
            .problems
            .iter()
            .any(|p| matches!(p, Problem::RowChanged { table, .. } if table == "access_log")),
        "{:?}",
        report.problems
    );
}

#[test]
fn tamper_role_escalation_is_detected() {
    let (f, mut store, owner) = setup();
    store
        .create_user(Some(owner.id), "eva", "Eva Empfang", Role::Empfang, PW)
        .unwrap();
    drop(store);
    raw(&f)
        .execute("UPDATE user SET role = 'Inhaber' WHERE login = 'eva'", [])
        .unwrap();
    let store = Store::open(&f.dir, &f.key).unwrap();
    let report = store.verify_chain(None).unwrap();
    assert!(
        report
            .problems
            .iter()
            .any(|p| matches!(p, Problem::RowChanged { table, .. } if table == "user"))
    );
}

#[test]
fn tamper_unaudited_insert_is_detected() {
    let (f, store, _) = setup();
    drop(store);
    raw(&f)
        .execute(
            "INSERT INTO user (id, login, display_name, role, active, created_at) \
             VALUES ('x', 'mallory', 'M', 'Inhaber', 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    let store = Store::open(&f.dir, &f.key).unwrap();
    let report = store.verify_chain(None).unwrap();
    assert!(report.problems.contains(&Problem::RowNotAudited {
        table: "user".into(),
        row_id: "x".into()
    }));
}

#[test]
fn tamper_rewritten_audit_event_is_detected() {
    let (f, mut store, owner) = setup();
    store.log_access(owner.id, None, "a").unwrap();
    store.log_access(owner.id, None, "b").unwrap();
    drop(store);
    let conn = raw(&f);
    let seq: i64 = conn
        .query_row("SELECT max(seq) FROM audit_event", [], |r| r.get(0))
        .unwrap();
    conn.execute_batch(&format!(
        "DROP TRIGGER audit_event_no_update; \
         UPDATE audit_event SET user_id = 'someone-else' WHERE seq = {seq};"
    ))
    .unwrap();
    drop(conn);
    let report = Store::open(&f.dir, &f.key)
        .unwrap()
        .verify_chain(None)
        .unwrap();
    assert!(
        report.problems.contains(&Problem::BadHash { seq }),
        "{:?}",
        report.problems
    );
}

#[test]
fn tamper_deleted_audit_event_is_detected() {
    let (f, mut store, owner) = setup();
    store.log_access(owner.id, None, "a").unwrap();
    store.log_access(owner.id, None, "b").unwrap();
    let n = store.verify_chain(None).unwrap().events;
    drop(store);
    let conn = raw(&f);
    conn.execute_batch(&format!(
        "DROP TRIGGER audit_event_no_delete; DELETE FROM audit_event WHERE seq = {};",
        n - 1
    ))
    .unwrap();
    drop(conn);
    let report = Store::open(&f.dir, &f.key)
        .unwrap()
        .verify_chain(None)
        .unwrap();
    assert!(
        report
            .problems
            .iter()
            .any(|p| matches!(p, Problem::SeqGap { .. }))
    );
    assert!(
        report
            .problems
            .iter()
            .any(|p| matches!(p, Problem::BrokenLink { .. }))
    );
}

#[test]
fn tamper_flipped_byte_in_file_is_detected() {
    let (f, mut store, owner) = setup();
    for i in 0..50 {
        store
            .log_access(owner.id, Some(&format!("p-{i}")), "open")
            .unwrap();
    }
    drop(store);
    // Fold the WAL into the main file so the flip hits real data.
    raw(&f)
        .pragma_update(None, "wal_checkpoint", "TRUNCATE")
        .unwrap();

    let path = f.dir.database();
    let mut bytes = fs::read(&path).unwrap();
    assert!(bytes.len() > 8192);
    let pos = bytes.len() - 4096 + 100; // inside the last page
    bytes[pos] ^= 0x01;
    fs::write(&path, &bytes).unwrap();

    // SQLCipher authenticates every page (HMAC): either opening fails, or the
    // integrity check reports the page.
    match Store::open(&f.dir, &f.key) {
        Err(_) => {}
        Ok(store) => {
            let problems = store.integrity_check().unwrap();
            assert!(!problems.is_empty(), "flip not detected");
        }
    }
}

#[test]
fn migration_from_v1_takes_backup_first() {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("alt"));
    let key = MasterKey::generate();
    fs::create_dir_all(dir.backups()).unwrap();
    {
        let conn = Connection::open(dir.database()).unwrap();
        conn.pragma_update(None, "key", key.sqlcipher_key().as_str())
            .unwrap();
        conn.execute_batch(include_str!("../src/migrations/v001_core.sql"))
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
    }
    assert_eq!(
        Store::pending_migrations(&dir, &key).unwrap(),
        (2..=openprax_store::SCHEMA_VERSION).collect::<Vec<_>>()
    );
    let store = Store::open(&dir, &key).unwrap();
    assert!(Store::pending_migrations(&dir, &key).is_ok());
    assert!(store.verify_chain(None).unwrap().is_ok());
    let backups: Vec<_> = fs::read_dir(dir.backups())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(backups.len(), 1);
    assert!(
        backups[0]
            .to_string_lossy()
            .starts_with("vor-migration-v1-")
    );
}

/// Schema v17 on a practice of the version before: the imported list gets a
/// name, the last contact is what the record says, and the new kinds of entries
/// are allowed while every other check stays.
#[test]
fn migration_to_v17_keeps_everything_and_allows_the_new_kinds() {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("alt"));
    let key = MasterKey::generate();
    practice_of_v16(&dir, &key);
    let store = Store::open(&dir, &key).unwrap();
    let conn = store.conn();
    let texts = |sql: &str| -> Vec<String> {
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    assert_eq!(
        texts("SELECT last_contact FROM patient_current ORDER BY patient_id"),
        ["2024-03-01T10:00:00Z", "2025-07-01", "2026-12-28T10:00:00Z"]
    );
    assert_eq!(
        texts(
            "SELECT l.name || '|' || i.position || i.number || i.heading || i.text || i.note \
             || coalesce(i.min_fee, '-') || coalesce(i.max_fee, '-') \
             FROM fee_list_item i JOIN fee_list l ON l.id = i.list_id ORDER BY i.position"
        ),
        [
            "Eigenes Verzeichnis|01HBeratungn100200",
            "Eigenes Verzeichnis|12Kurz--"
        ]
    );
    let add = |kind: &str| {
        conn.execute(
            "INSERT INTO entry VALUES (?1, 'a', NULL, ?1, '2026-12-31T10:00:00Z', 'u')",
            [kind],
        )
    };
    for kind in ["Spontanbericht", "Ueberlegungen", "Anamnese", "Brief"] {
        add(kind).unwrap();
    }
    let refused = add("Sonstiges").unwrap_err().to_string();
    assert!(refused.contains("CHECK"), "{refused}");
    assert_eq!(store.integrity_check().unwrap(), Vec::<String>::new());
    let of_entry = "SELECT name FROM sqlite_schema WHERE tbl_name = 'entry' AND type <> 'table' \
                    AND sql IS NOT NULL ORDER BY name";
    assert_eq!(
        texts(of_entry),
        ["entry_no_delete", "entry_no_update", "entry_patient"]
    );
    // Another connection reads the same.
    drop(store);
    let again = Store::open(&dir, &key).unwrap();
    let sql: String = again
        .conn()
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name = 'entry'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        sql.contains("'Brief', 'Spontanbericht', 'Ueberlegungen'"),
        "{sql}"
    );
}

/// A practice as version 16 of the schema had it, with a little in it.
fn practice_of_v16(dir: &DataDir, key: &MasterKey) {
    const BEFORE: [&str; 16] = [
        include_str!("../src/migrations/v001_core.sql"),
        include_str!("../src/migrations/v002_blob.sql"),
        include_str!("../src/migrations/v003_patient.sql"),
        include_str!("../src/migrations/v004_draft.sql"),
        include_str!("../src/migrations/v005_icd.sql"),
        include_str!("../src/migrations/v006_fulltext.sql"),
        include_str!("../src/migrations/v007_purge.sql"),
        include_str!("../src/migrations/v008_access_index.sql"),
        include_str!("../src/migrations/v009_import.sql"),
        include_str!("../src/migrations/v010_retention_extension.sql"),
        include_str!("../src/migrations/v011_practice_detail.sql"),
        include_str!("../src/migrations/v012_billing.sql"),
        include_str!("../src/migrations/v013_billing_indexes.sql"),
        include_str!("../src/migrations/v014_audit_salt.sql"),
        include_str!("../src/migrations/v015_calendar.sql"),
        include_str!("../src/migrations/v016_prescriptions.sql"),
    ];
    fs::create_dir_all(dir.backups()).unwrap();
    {
        let conn = Connection::open(dir.database()).unwrap();
        conn.pragma_update(None, "key", key.sqlcipher_key().as_str())
            .unwrap();
        for sql in BEFORE {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 16).unwrap();
        conn.execute_batch(
            "INSERT INTO user (id, login, display_name, role, active, created_at) \
             VALUES ('u', 'erika', 'Erika', 'Inhaber', 1, '2026-12-01T10:00:00Z'); \
             INSERT INTO patient VALUES ('a', 1, '2026-12-28T10:00:00Z'), ('b', 2, '2026-12-28T10:00:00Z'), \
               ('c', 3, '2026-12-28T10:00:00Z'); \
             INSERT INTO patient_current SELECT id, patient_no, 'x', 'y', '', '', 'X, Y', '', \
               '2026-12-28T10:00:00Z', 'x', 0 FROM patient; \
             INSERT INTO entry VALUES ('e1', 'a', NULL, 'Notiz', '2024-03-01T10:00:00Z', 'u'), \
               ('e2', 'a', NULL, 'Brief', '2023-03-01T10:00:00Z', 'u'); \
             INSERT INTO performed_service VALUES ('s1', 'b', '2026-12-28T10:00:00Z', 'u'), \
               ('s2', 'b', '2026-12-28T10:00:00Z', 'u'); \
             INSERT INTO performed_service_version VALUES \
               ('s1', 1, '2025-08-01', NULL, '1', 'T', 0, 1, 100, 'healing', 0, '2026-12-28T10:00:00Z', 'u'), \
               ('s1', 2, '2025-07-01', NULL, '1', 'T', 0, 1, 100, 'healing', 0, '2026-12-28T10:00:00Z', 'u'), \
               ('s2', 1, '2025-09-01', NULL, '1', 'T', 0, 1, 100, 'healing', 1, '2026-12-28T10:00:00Z', 'u'); \
             INSERT INTO fee_item VALUES (0, '1', 'H', 'Beratung', 'n', 100, 200), (1, '2', '', 'Kurz', '', NULL, NULL);",
        )
        .unwrap();
    }
}
