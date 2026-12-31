//! P2-01..P2-04: patients, master-data history, duplicates, search.

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::billing::VatKind;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::{MasterData, PatientStatus};
use openprax_domain::search::PatientQuery;
use openprax_domain::{Cents, PatientId, Role};
use openprax_store::audit::Problem;
use openprax_store::patients::{ListOrder, PatientList, StatusFilter};
use openprax_store::services::PerformedData;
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
        .search_patients(
            &PatientQuery::parse(q),
            &PatientList::everybody(),
            50,
            false,
        )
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
        s.search_patients(
            &PatientQuery::parse(q),
            &PatientList::everybody(),
            10,
            false,
        )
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
        .search_patients(
            &PatientQuery::default(),
            &PatientList::everybody(),
            2,
            false,
        )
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
            fx.store
                .search_patients(&q, &PatientList::everybody(), 10, false)
                .unwrap()
                .hits
                .len(),
            0,
            "{q:?}"
        );
        assert_eq!(
            fx.store
                .search_patients(&q, &PatientList::everybody(), 10, true)
                .unwrap()
                .hits
                .len(),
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
            .search_patients(
                &PatientQuery::default(),
                &PatientList::everybody(),
                10,
                false
            )
            .unwrap()
            .total,
        2
    );
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

fn contact(fx: &Fx, id: PatientId) -> String {
    fx.store
        .conn()
        .query_row(
            "SELECT last_contact FROM patient_current WHERE patient_id = ?1",
            [id.to_string()],
            |r| r.get(0),
        )
        .unwrap()
}

/// The last contact is what the record says, not when somebody typed it: a
/// patient taken over from another program was not here on that day.
#[test]
fn the_last_contact_is_the_last_entry_or_service() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &md("Müller", "Anna", 1980, 3, 12))
        .unwrap()
        .id;
    let created = contact(&fx, p);
    assert!(created.starts_with("20"), "without either: when created");

    let old = "2024-05-03T10:00:00Z";
    let at = |t: &str| Some(t.parse().unwrap());
    fx.store
        .add_entry(fx.user, p, EntryKind::Verlauf, "besser", at(old))
        .unwrap();
    assert_eq!(contact(&fx, p), old);
    // An older one changes nothing.
    fx.store
        .add_entry(
            fx.user,
            p,
            EntryKind::Verlauf,
            "früher",
            at("2023-01-01T10:00:00Z"),
        )
        .unwrap();
    assert_eq!(contact(&fx, p), old);

    let service = |day| PerformedData {
        day,
        service_id: None,
        number: "1".into(),
        title: "Beratung".into(),
        by_analogy: false,
        quantity: 1,
        fee: Cents(2000),
        vat: VatKind::Healing,
    };
    let first = service(date(2025, 2, 1));
    let id = fx
        .store
        .record_services(fx.user, p, std::slice::from_ref(&first))
        .unwrap()
        .remove(0);
    assert_eq!(contact(&fx, p), "2025-02-01");
    fx.store
        .change_performed_service(fx.user, &id, &service(date(2024, 12, 1)), false)
        .unwrap();
    assert_eq!(contact(&fx, p), "2024-12-01", "the day was wrong");
    fx.store
        .change_performed_service(fx.user, &id, &service(date(2024, 12, 1)), true)
        .unwrap();
    assert_eq!(contact(&fx, p), old, "taken back");

    // Master data say nothing about a visit.
    fx.store
        .update_patient(fx.user, p, &md("Müller", "Anne", 1980, 3, 12), "")
        .unwrap();
    assert_eq!(contact(&fx, p), old);
}

#[test]
fn whether_a_patient_has_died_is_kept_with_its_history() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &md("Müller", "Anna", 1980, 3, 12))
        .unwrap()
        .id;
    let listed = |fx: &Fx| -> bool {
        fx.store
            .conn()
            .query_row("SELECT deceased FROM patient_current", [], |r| r.get(0))
            .unwrap()
    };
    assert!(!fx.store.is_deceased(p).unwrap() && !listed(&fx));
    fx.store.set_deceased(fx.user, p, true).unwrap();
    fx.store.set_deceased(fx.user, p, true).unwrap(); // nothing new
    assert!(fx.store.is_deceased(p).unwrap() && listed(&fx));
    // Other changes keep it.
    fx.store
        .update_patient(fx.user, p, &md("Müller", "Anne", 1980, 3, 12), "")
        .unwrap();
    assert!(listed(&fx));
    fx.store.set_deceased(fx.user, p, false).unwrap(); // by mistake
    assert!(!fx.store.is_deceased(p).unwrap() && !listed(&fx));

    let export = fx.store.patient_export(p, "Erika").unwrap().unwrap();
    let states: Vec<bool> = export.patient.deceased.iter().map(|d| d.deceased).collect();
    assert_eq!(states, [true, false]);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
    for sql in [
        "UPDATE patient_deceased SET deceased = 1",
        "DELETE FROM patient_deceased",
    ] {
        let e = fx.store.conn().execute(sql, []).unwrap_err();
        assert!(e.to_string().contains("append-only"), "{e}");
    }
    let nobody = PatientId::new();
    assert!(fx.store.set_deceased(fx.user, nobody, true).is_err());
}

/// Every status, on each of the three ways to search, in both orders.
#[test]
fn the_status_narrows_every_search_in_either_order() {
    use ListOrder::{LastContact, Name};
    use StatusFilter::{Active, All, Deceased, Inactive};
    let mut fx = setup();
    let today = date(2026, 6, 15);
    let add = |fx: &mut Fx, surname: &str, at: &str| {
        let id = fx
            .store
            .create_patient(fx.user, &md(surname, "Toni", 1970, 1, 2))
            .unwrap()
            .id;
        let at = Some(at.parse().unwrap());
        fx.store
            .add_entry(fx.user, id, EntryKind::Verlauf, "da", at)
            .unwrap();
        id
    };
    // The same day a year ago still counts, the day before does not.
    add(&mut fx, "Probe-Zeder", "2025-06-15T12:00:00Z");
    let old = add(&mut fx, "Probe-Ahorn", "2025-06-14T12:00:00Z");
    add(&mut fx, "Probe-Linde", "2026-06-01T12:00:00Z");
    let dead = add(&mut fx, "Probe-Birke", "2026-05-01T12:00:00Z");
    fx.store.set_deceased(fx.user, dead, true).unwrap();
    let hidden = add(&mut fx, "Probe-Erle", "2020-01-01T12:00:00Z");
    let hidden_dead = add(&mut fx, "Probe-Esche", "2020-01-02T12:00:00Z");
    fx.store.set_deceased(fx.user, hidden_dead, true).unwrap();
    for id in [hidden, hidden_dead] {
        fx.store.set_blocked(fx.user, id, true, "Frist").unwrap();
    }

    let find = |fx: &Fx, q: &str, status, order, limit| {
        let list = PatientList {
            status,
            order,
            today,
        };
        let r = fx
            .store
            .search_patients(&PatientQuery::parse(q), &list, limit, false)
            .unwrap();
        let short = |h: &openprax_store::patients::PatientHit| {
            h.display_name
                .trim_start_matches("Probe-")
                .trim_end_matches(", Toni")
                .to_owned()
        };
        (r.hits.iter().map(short).collect::<Vec<_>>(), r.total)
    };
    for (status, by_name, by_contact) in [
        (
            All,
            &["Ahorn", "Birke", "Linde", "Zeder"][..],
            &["Linde", "Birke", "Zeder", "Ahorn"][..],
        ),
        (Active, &["Linde", "Zeder"], &["Linde", "Zeder"]),
        (Inactive, &["Ahorn"], &["Ahorn"]),
        (Deceased, &["Birke"], &["Birke"]),
    ] {
        let total = by_name.len();
        for order in [Name, LastContact] {
            let empty = if order == Name { by_name } else { by_contact };
            assert_eq!(find(&fx, "", status, order, 10).0, empty, "{status:?}");
            assert_eq!(
                find(&fx, "", status, order, 1),
                (vec![empty[0].into()], total)
            );
            // One name prefix, and the general search: by name.
            for q in ["probe", "probe 1970", "02.01.1970", "1970"] {
                assert_eq!(find(&fx, q, status, order, 10).0, by_name, "{status:?} {q}");
                assert_eq!(find(&fx, q, status, order, 1).1, total, "{status:?} {q}");
            }
        }
    }

    // A new entry makes somebody active at once.
    fx.store
        .add_entry(fx.user, old, EntryKind::Verlauf, "wieder da", None)
        .unwrap();
    assert_eq!(find(&fx, "", Inactive, Name, 10).1, 0);
    let status = fx.store.patient_status(old, today).unwrap().unwrap().0;
    assert_eq!(status, PatientStatus::Aktiv);
}
