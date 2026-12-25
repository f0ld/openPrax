//! P2-01..P2-04: patients, master-data history, duplicates, search.

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::Role;
use openprax_domain::patient::MasterData;
use openprax_domain::search::PatientQuery;
use openprax_store::audit::Problem;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use rusqlite::Connection;
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
    dir: DataDir,
    key: MasterKey,
    store: Store,
    user: openprax_domain::UserId,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let key = MasterKey::generate();
    let mut store = Store::create(&dir, &key, &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    Fx {
        _tmp: tmp,
        dir,
        key,
        store,
        user,
    }
}

fn md(surname: &str, given: &str, y: i16, m: i8, d: i8) -> MasterData {
    MasterData::new(surname, given, date(y, m, d))
}

fn names(fx: &Fx, q: &str) -> Vec<String> {
    fx.store
        .search_patients(&PatientQuery::parse(q), 50, false)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.display_name)
        .collect()
}

#[test]
fn create_assigns_numbers_and_is_searchable_immediately() {
    let mut fx = setup();
    let a = fx
        .store
        .create_patient(fx.user, &md("Müller", "Anna", 1980, 3, 12))
        .unwrap();
    let b = fx
        .store
        .create_patient(fx.user, &md("Schmidt", "Peter", 1975, 1, 2))
        .unwrap();
    assert_eq!((a.patient_no, b.patient_no), (1, 2));
    assert_eq!(a.version, 1);
    assert_eq!(names(&fx, "mull"), vec!["Müller, Anna"]);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn invalid_master_data_is_rejected() {
    let mut fx = setup();
    let err = fx
        .store
        .create_patient(fx.user, &md("", "Anna", 1980, 1, 1))
        .unwrap_err();
    assert!(
        matches!(err, StoreError::Validation(ref e) if e[0].field == "surname"),
        "{err}"
    );
}

#[test]
fn req_doc_2_master_data_changes_keep_every_version() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &md("Müller", "Anna", 1980, 3, 12))
        .unwrap();
    let mut changed = p.data.clone();
    changed.surname = "Schulz".into();
    changed.city = "Freiburg".into();
    let p2 = fx
        .store
        .update_patient(fx.user, p.id, &changed, "Heirat")
        .unwrap();
    assert_eq!(p2.version, 2);
    assert_eq!(p2.reason, "Heirat");

    // Unchanged data writes no new version.
    let same = fx
        .store
        .update_patient(fx.user, p.id, &changed, "")
        .unwrap();
    assert_eq!(same.version, 2);

    let history = fx.store.patient_history(p.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].data.surname, "Müller");
    assert_eq!(history[1].data.surname, "Schulz");

    // The search index follows the current version only.
    assert_eq!(names(&fx, "schulz"), vec!["Schulz, Anna"]);
    assert!(names(&fx, "muller").is_empty());
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn req_doc_2_versions_cannot_be_overwritten() {
    let mut fx = setup();
    fx.store
        .create_patient(fx.user, &md("Müller", "Anna", 1980, 3, 12))
        .unwrap();
    drop(fx.store);
    let conn = Connection::open(fx.dir.database()).unwrap();
    conn.pragma_update(None, "key", fx.key.sqlcipher_key().as_str())
        .unwrap();
    assert!(
        conn.execute("UPDATE patient_version SET surname = 'X'", [])
            .is_err()
    );
    assert!(conn.execute("DELETE FROM patient_version", []).is_err());

    // Bypassing the trigger is detected by the audit chain.
    conn.execute_batch(
        "DROP TRIGGER patient_version_no_update; UPDATE patient_version SET surname = 'X';",
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&fx.dir, &fx.key).unwrap();
    let report = store.verify_chain(None).unwrap();
    assert!(
        report
            .problems
            .iter()
            .any(|p| matches!(p, Problem::RowChanged { table, .. } if table == "patient_version"))
    );
}

#[test]
fn duplicate_warning_on_name_and_birth_date() {
    let mut fx = setup();
    fx.store
        .create_patient(fx.user, &md("Müller", "Anna Maria", 1980, 3, 12))
        .unwrap();
    fx.store
        .create_patient(fx.user, &md("Müller-Lüdenscheidt", "Anna", 1980, 3, 12))
        .unwrap();
    let dups = fx
        .store
        .find_duplicates(&md("MUELLER", "anna", 1980, 3, 12))
        .unwrap();
    assert!(dups.is_empty(), "ue spelling is a different key: {dups:?}");
    let dups = fx
        .store
        .find_duplicates(&md("müller", "Anna", 1980, 3, 12))
        .unwrap();
    assert_eq!(dups.len(), 1);
    assert_eq!(dups[0].display_name, "Müller, Anna Maria");
    assert!(
        fx.store
            .find_duplicates(&md("Müller", "Anna", 1980, 3, 13))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_missing_birth_date_stays_missing_and_can_be_added() {
    let mut fx = setup();
    let mut anna = md("Müller", "Anna", 1980, 3, 12);
    anna.birth_date = None;
    let id = fx.store.create_patient(fx.user, &anna).unwrap().id;
    assert_eq!(fx.store.patient(id).unwrap().unwrap().data.birth_date, None);
    // Found by name, listed without a date, and not under any date.
    let find = |s: &Store, q: &str| {
        s.search_patients(&PatientQuery::parse(q), 10, false)
            .unwrap()
            .hits
    };
    assert_eq!(find(&fx.store, "müller")[0].birth_date, None);
    assert_eq!(find(&fx.store, "")[0].birth_date, None);
    assert!(find(&fx.store, "1980").is_empty());
    assert!(find(&fx.store, "12.03.").is_empty());

    // It may be the same person as anybody with this name, both ways round.
    for other in [md("Müller", "Anna", 1980, 3, 12), anna.clone()] {
        assert_eq!(fx.store.find_duplicates(&other).unwrap().len(), 1);
    }
    let with_date = md("Müller", "Anna", 1980, 3, 12);
    fx.store
        .update_patient(fx.user, id, &with_date, "ergänzt")
        .unwrap();
    assert_eq!(fx.store.find_duplicates(&anna).unwrap().len(), 1);
    let other_date = md("Müller", "Anna", 1981, 3, 12);
    assert!(fx.store.find_duplicates(&other_date).unwrap().is_empty());
    assert_eq!(find(&fx.store, "1980").len(), 1);
    assert_eq!(
        fx.store.patient_history(id).unwrap()[0].data.birth_date,
        None
    );
    assert!(fx.store.verify_chain(None).unwrap().problems.is_empty());
}

#[test]
fn search_by_all_criteria() {
    let mut fx = setup();
    let mut a = md("von Weizsäcker", "Anna Maria", 1980, 3, 12);
    a.phone = "+49 761 123456".into();
    a.city = "Freiburg".into();
    fx.store.create_patient(fx.user, &a).unwrap();
    fx.store
        .create_patient(fx.user, &md("Öztürk", "Mehmet", 1975, 3, 12))
        .unwrap();
    fx.store
        .create_patient(fx.user, &md("Weiß", "Hannah", 1980, 7, 1))
        .unwrap();

    assert_eq!(names(&fx, "weiz"), vec!["von Weizsäcker, Anna Maria"]);
    assert_eq!(names(&fx, "maria"), vec!["von Weizsäcker, Anna Maria"]);
    assert_eq!(names(&fx, "ozt"), vec!["Öztürk, Mehmet"]);
    assert_eq!(names(&fx, "weiss"), vec!["Weiß, Hannah"]);
    assert_eq!(
        names(&fx, "wei"),
        vec!["Weiß, Hannah", "von Weizsäcker, Anna Maria"]
    );
    assert_eq!(names(&fx, "12.03.1980"), vec!["von Weizsäcker, Anna Maria"]);
    assert_eq!(names(&fx, "1980").len(), 2);
    assert_eq!(names(&fx, "12.03.").len(), 2);
    assert_eq!(names(&fx, "#2"), vec!["Öztürk, Mehmet"]);
    assert_eq!(names(&fx, "2"), vec!["Öztürk, Mehmet"]);
    assert_eq!(names(&fx, "0761123456"), vec!["von Weizsäcker, Anna Maria"]);
    assert_eq!(
        names(&fx, "wei 1980 an"),
        vec!["von Weizsäcker, Anna Maria"]
    );
    assert!(names(&fx, "xyz").is_empty());
    // Empty query: most recent first.
    let all = fx
        .store
        .search_patients(&PatientQuery::default(), 2, false)
        .unwrap();
    assert_eq!((all.hits.len(), all.total), (2, 3));
}

#[test]
fn req_ds_4_blocked_patients_are_hidden_from_normal_lists() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &md("Müller", "Anna", 1980, 3, 12))
        .unwrap();
    assert!(
        fx.store.set_blocked(fx.user, p.id, true, " ").is_err(),
        "reason required"
    );
    fx.store
        .set_blocked(fx.user, p.id, true, "Löschwunsch, Aufbewahrungsfrist läuft")
        .unwrap();
    for q in ["müller", "müller anna", "12.03.1980", ""] {
        let q = PatientQuery::parse(q);
        assert_eq!(
            fx.store.search_patients(&q, 10, false).unwrap().hits.len(),
            0,
            "{q:?}"
        );
        assert_eq!(
            fx.store.search_patients(&q, 10, true).unwrap().hits.len(),
            1,
            "{q:?}"
        );
    }
    fx.store.set_blocked(fx.user, p.id, false, "").unwrap();
    assert_eq!(names(&fx, "müller"), vec!["Müller, Anna"]);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn bulk_import_is_all_or_nothing() {
    let mut fx = setup();
    let ok = vec![md("A", "B", 1980, 1, 1), md("C", "D", 1981, 1, 1)];
    assert_eq!(fx.store.import_patients(fx.user, &ok).unwrap().len(), 2);
    let bad = vec![md("E", "F", 1980, 1, 1), md("", "G", 1980, 1, 1)];
    assert!(fx.store.import_patients(fx.user, &bad).is_err());
    assert_eq!(
        fx.store
            .search_patients(&PatientQuery::default(), 10, false)
            .unwrap()
            .total,
        2
    );
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}
