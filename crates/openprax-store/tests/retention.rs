//! P2-18: Behandlungsende, retention deadlines and the review list (spec 6.3).

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::Role;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::retention::RetentionState;
use openprax_store::audit::Problem;
use openprax_store::fee_lists::FeeList;
use openprax_store::patients::PatientList;
use openprax_store::retention::today;
use openprax_store::{DataDir, PracticeInfo, Store};
use tempfile::TempDir;

struct Fx {
    tmp: TempDir,
    store: Store,
    user: openprax_domain::UserId,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    Fx { tmp, store, user }
}

#[test]
fn new_records_are_active() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    let r = fx.store.retention(p.id).unwrap().unwrap();
    assert_eq!((r.treatment_end, r.retain_until), (None, None));
    assert_eq!(r.state(today()), RetentionState::Aktiv);
}

#[test]
fn treatment_end_sets_ten_year_deadline_and_reopen_clears_it() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    let r = fx
        .store
        .set_treatment_end(fx.user, p.id, Some(date(2012, 5, 31)))
        .unwrap();
    assert_eq!(r.retain_until, Some(date(2022, 5, 31)));
    assert_eq!(r.state(date(2022, 5, 31)), RetentionState::Abgeschlossen);
    assert_eq!(r.state(date(2022, 6, 1)), RetentionState::Loeschbar);

    let r = fx.store.set_treatment_end(fx.user, p.id, None).unwrap();
    assert_eq!((r.treatment_end, r.retain_until), (None, None));
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn treatment_end_in_the_future_is_rejected() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    let tomorrow = today().tomorrow().unwrap();
    assert!(
        fx.store
            .set_treatment_end(fx.user, p.id, Some(tomorrow))
            .is_err()
    );
}

#[test]
fn req_doc_3_later_documentation_extends_retention() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    fx.store
        .add_entry(fx.user, p.id, EntryKind::Verlauf, "Abschlussgespräch", None)
        .unwrap();
    // Entered today, so the deadline runs from today, not from 2012.
    let r = fx
        .store
        .set_treatment_end(fx.user, p.id, Some(date(2012, 5, 31)))
        .unwrap();
    let ten_years = today().checked_add(jiff::Span::new().years(10)).unwrap();
    assert_eq!(r.retain_until, Some(ten_years));

    // An entry or attachment after closing moves the deadline too.
    let q = fx
        .store
        .create_patient(
            fx.user,
            &MasterData::new("Beispiel", "Eva", date(1980, 2, 2)),
        )
        .unwrap();
    let r = fx
        .store
        .set_treatment_end(fx.user, q.id, Some(date(2012, 5, 31)))
        .unwrap();
    assert_eq!(r.retain_until, Some(date(2022, 5, 31)));
    fx.store
        .add_attachment(fx.user, q.id, None, "brief.txt", b"Nachtrag")
        .unwrap();
    let r = fx.store.retention(q.id).unwrap().unwrap();
    assert_eq!(r.retain_until, Some(ten_years));
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

/// Diagnoses are saved on another path than other entries and once did not
/// move the deadline: the record would have become deletable too early.
#[test]
fn req_doc_3_a_later_diagnosis_extends_retention() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    fx.store
        .set_treatment_end(fx.user, p.id, Some(date(2012, 5, 31)))
        .unwrap();
    let diagnosis = openprax_domain::diagnosis::Diagnosis {
        icd_code: None,
        icd_version: None,
        text: "Kreuzschmerz".into(),
        certainty: openprax_domain::diagnosis::Certainty::default(),
        laterality: openprax_domain::diagnosis::Laterality::default(),
    };
    fx.store
        .add_diagnoses(fx.user, p.id, &[diagnosis], None)
        .unwrap();
    let ten_years = today().checked_add(jiff::Span::new().years(10)).unwrap();
    let r = fx.store.retention(p.id).unwrap().unwrap();
    assert_eq!(r.retain_until, Some(ten_years));
    assert!(fx.store.verify_chain(None).unwrap().is_ok());

    // A record saved before the fix still holds the old, too early deadline.
    // Deleting works out the deadline again and refuses.
    fx.store
        .write(Some(fx.user), |tx| {
            tx.execute("UPDATE retention SET retain_until = '2022-05-31'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(fx.store.purge_patient(fx.user, p.id, today()).is_err());
    assert!(fx.store.patient(p.id).unwrap().is_some());
    let r = fx.store.retention(p.id).unwrap().unwrap();
    assert_eq!(r.retain_until, Some(ten_years));
}

/// So do services: they document the treatment like an entry (§ 630f BGB).
#[test]
fn req_doc_3_a_later_service_extends_retention() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    let ended = Some(date(2012, 5, 31));
    fx.store.set_treatment_end(fx.user, p.id, ended).unwrap();
    let service = openprax_store::services::PerformedData {
        day: date(2012, 5, 30),
        service_id: None,
        number: "21.1".into(),
        title: "Akupunktur".into(),
        by_analogy: false,
        quantity: 1,
        fee: openprax_domain::Cents(2600),
        vat: openprax_domain::billing::VatKind::Healing,
    };
    let ids = fx
        .store
        .record_services(fx.user, p.id, std::slice::from_ref(&service))
        .unwrap();
    let ten_years = today().checked_add(jiff::Span::new().years(10)).unwrap();
    let until = |fx: &Fx| fx.store.retention(p.id).unwrap().unwrap().retain_until;
    assert_eq!(until(&fx), Some(ten_years));
    // Taking it back is documentation, too.
    fx.store
        .change_performed_service(fx.user, &ids[0], &service, true)
        .unwrap();
    assert_eq!(until(&fx), Some(ten_years));
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn review_lists_only_records_past_their_deadline() {
    let mut fx = setup();
    let mut ids = Vec::new();
    for (name, end) in [
        ("Alt", Some(date(2010, 1, 15))),
        ("Älter", Some(date(2008, 3, 1))),
        ("Laufend", None),
        ("Frisch", Some(today())),
    ] {
        let p = fx
            .store
            .create_patient(fx.user, &MasterData::new(name, "Test", date(1960, 1, 1)))
            .unwrap();
        fx.store.set_treatment_end(fx.user, p.id, end).unwrap();
        ids.push(p.id);
    }
    fx.store
        .set_blocked(fx.user, ids[0], true, "Löschwunsch")
        .unwrap();
    let list = fx.store.retention_review(today()).unwrap();
    let names: Vec<_> = list.iter().map(|i| i.display_name.as_str()).collect();
    assert_eq!(names, ["Älter, Test", "Alt, Test"], "oldest deadline first");
    assert_eq!(list[0].retain_until, date(2018, 3, 1));
    assert!(list[1].blocked, "blocked records are listed too");
    assert!(
        fx.store
            .retention_review(date(2018, 3, 1))
            .unwrap()
            .is_empty()
    );
}

// --- P3-30: keeping a record longer (legal review L-03) ---

#[test]
fn an_extension_needs_a_reason_and_postpones_deletion() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    fx.store
        .set_treatment_end(fx.user, p, Some(date(2012, 5, 31)))
        .unwrap();
    assert_eq!(fx.store.retention_review(today()).unwrap().len(), 1);

    let until = today().checked_add(jiff::Span::new().years(3)).unwrap();
    let mut extend = |d, why: &str| fx.store.extend_retention(fx.user, p, d, why);
    assert!(extend(Some(until), "  ").is_err(), "no reason");
    assert!(extend(Some(today()), "Verfahren").is_err(), "not later");
    let too_long = today()
        .checked_add(jiff::Span::new().years(30).days(1))
        .unwrap();
    assert!(extend(Some(too_long), "Verfahren").is_err(), "§ 199 BGB");
    assert!(
        extend(None, "Verfahren beendet").is_err(),
        "nothing to lift"
    );

    let r = extend(Some(until), " laufendes Verfahren ").unwrap();
    assert_eq!(r.retain_until, Some(until));
    assert!(r.is_extended());
    let e = r.extension.as_ref().unwrap();
    assert_eq!(
        (e.reason.as_str(), e.author.as_str()),
        ("laufendes Verfahren", "Erika")
    );
    assert_eq!(r.state(today()), RetentionState::Abgeschlossen);
    assert!(fx.store.retention_review(today()).unwrap().is_empty());
    assert!(fx.store.purge_patient(fx.user, p, today()).is_err());

    // Reopening keeps the decision; it counts again after the next end.
    let r = fx.store.set_treatment_end(fx.user, p, None).unwrap();
    assert_eq!(r.retain_until, None);
    assert_eq!(r.extension.as_ref().map(|e| e.until), Some(until));
    let r = fx
        .store
        .set_treatment_end(fx.user, p, Some(date(2012, 5, 31)))
        .unwrap();
    assert_eq!(r.retain_until, Some(until));

    let r = fx
        .store
        .extend_retention(fx.user, p, None, "Verfahren beendet")
        .unwrap();
    assert_eq!(r.retain_until, Some(date(2022, 5, 31)));
    assert!(r.extension.is_none() && !r.is_extended());
    let export = fx.store.patient_export(p, "Erika").unwrap().unwrap();
    let kept: Vec<_> = export
        .retention
        .extensions
        .iter()
        .map(|e| (e.until.is_some(), e.reason.as_str()))
        .collect();
    assert_eq!(
        kept,
        [(true, "laufendes Verfahren"), (false, "Verfahren beendet")]
    );
    let report = fx.store.verify_chain(None).unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
}

#[test]
fn req_doc_3_an_extension_never_shortens_the_legal_period() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    fx.store
        .set_treatment_end(fx.user, p, Some(today()))
        .unwrap();
    let years = |n| today().checked_add(jiff::Span::new().years(n)).unwrap();
    let e = fx
        .store
        .extend_retention(fx.user, p, Some(years(5)), "Verfahren")
        .unwrap_err();
    assert!(e.to_string().contains("ohnehin bis"), "{e}");
    // The refused decision left nothing behind.
    let r = fx.store.retention(p).unwrap().unwrap();
    assert_eq!((r.retain_until, r.extension), (Some(years(10)), None));

    // Append-only like all other documentation.
    fx.store
        .extend_retention(fx.user, p, Some(years(12)), "Verfahren")
        .unwrap();
    for sql in [
        "UPDATE retention_extension SET reason = 'x'",
        "DELETE FROM retention_extension",
    ] {
        assert!(
            fx.store
                .write(Some(fx.user), |tx| Ok(tx.execute(sql, [])?))
                .is_err(),
            "{sql}"
        );
    }
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

// --- P2-19: Sperrung and deletion (REQ-DS-4) ---

use openprax_domain::consent::ConsentKind;
use openprax_domain::diagnosis::{Certainty, Diagnosis, Laterality};
use openprax_domain::search::PatientQuery;

const NEEDLE: &str = "Zzyzxbauer";

/// A record with every kind of content, closed today.
fn full_record(fx: &mut Fx, surname: &str) -> openprax_domain::PatientId {
    let mut d = MasterData::new(surname, "Quirin", date(1950, 4, 4));
    d.notes = format!("Notiz zu {surname}");
    let p = fx.store.create_patient(fx.user, &d).unwrap();
    d.city = "Musterstadt".into();
    fx.store.update_patient(fx.user, p.id, &d, "Umzug").unwrap();
    let e = fx
        .store
        .add_entry(
            fx.user,
            p.id,
            EntryKind::Anamnese,
            &format!("{surname} klagt über Kopfschmerz"),
            None,
        )
        .unwrap();
    fx.store
        .correct_entry(
            fx.user,
            e.id,
            &format!("{surname} klagt über Kopfschmerzen"),
            "Tippfehler",
        )
        .unwrap();
    fx.store
        .add_diagnoses(
            fx.user,
            p.id,
            &[Diagnosis {
                icd_code: Some("R51".into()),
                icd_version: Some("2026".into()),
                text: format!("Kopfschmerz {surname}"),
                certainty: Certainty::Gesichert,
                laterality: Laterality::Keine,
            }],
            None,
        )
        .unwrap();
    let a = fx
        .store
        .add_attachment(
            fx.user,
            p.id,
            None,
            &format!("{surname}.txt"),
            surname.as_bytes(),
        )
        .unwrap();
    fx.store
        .add_consent(fx.user, p.id, ConsentKind::ALL[0], today(), Some(&a.id))
        .unwrap();
    fx.store
        .save_draft(fx.user, p.id, &format!("Entwurf {surname}"))
        .unwrap();
    fx.store.set_deceased(fx.user, p.id, true).unwrap();
    fx.store
        .remember_fee_list(p.id, Some(&FeeList::Beihilfe))
        .unwrap();
    fx.store
        .set_treatment_end(fx.user, p.id, Some(today()))
        .unwrap();
    fx.store
        .extend_retention(
            fx.user,
            p.id,
            Some(after_retention()),
            &format!("Verfahren {surname}"),
        )
        .unwrap();
    fx.store
        .extend_retention(fx.user, p.id, None, &format!("{surname} erledigt"))
        .unwrap();
    p.id
}

fn after_retention() -> jiff::civil::Date {
    today()
        .checked_add(jiff::Span::new().years(10).days(1))
        .unwrap()
}

fn walk(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |rd| {
        rd.map(|e| {
            let p = e.unwrap().path();
            if p.is_dir() { walk(&p) } else { 1 }
        })
        .sum()
    })
}

/// Every text or blob value in every table that contains `needle`.
fn occurrences(store: &Store, needle: &str) -> Vec<String> {
    let conn = store.conn();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut found = Vec::new();
    for t in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for i in 0..n {
                let bytes: Vec<u8> = match r.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => {
                        b.to_vec()
                    }
                    _ => continue,
                };
                if String::from_utf8_lossy(&bytes)
                    .to_lowercase()
                    .contains(&needle.to_lowercase())
                {
                    found.push(t.clone());
                }
            }
        }
    }
    found
}

#[test]
fn req_doc_3_no_deletion_before_retention_ends() {
    let mut fx = setup();
    let p = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap();
    let far = date(2100, 1, 1);
    assert!(fx.store.purge_patient(fx.user, p.id, far).is_err(), "Aktiv");
    fx.store
        .set_treatment_end(fx.user, p.id, Some(today()))
        .unwrap();
    fx.store
        .set_blocked(fx.user, p.id, true, "Löschwunsch")
        .unwrap();
    assert!(
        fx.store.purge_patient(fx.user, p.id, today()).is_err(),
        "Gesperrt, retention still running"
    );
    assert!(fx.store.patient(p.id).unwrap().is_some());
}

#[test]
fn req_ds_4_deletion_leaves_only_a_tombstone() {
    let mut fx = setup();
    let gone = full_record(&mut fx, NEEDLE);
    let kept = full_record(&mut fx, "Bleibtreu");
    // The same file attached to the remaining patient must survive.
    fx.store
        .add_attachment(fx.user, kept, None, "kopie.txt", NEEDLE.as_bytes())
        .unwrap();
    // A file only the deleted patient has.
    fx.store
        .add_attachment(fx.user, gone, None, "befund.txt", b"nur hier")
        .unwrap();
    // Salted, so that what stays in the log confirms no guess (T39).
    let salts = |s: &Store| -> (i64, i64) {
        s.conn()
            .query_row(
                "SELECT count(salt), count(*) FROM audit_event WHERE op <> 'system' AND op <> 'purge' \
                 AND tbl IN ('patient_version', 'entry', 'entry_version', 'diagnosis') \
                 AND EXISTS (SELECT 1 FROM audit_event p WHERE p.op = 'purge' \
                             AND p.tbl = audit_event.tbl AND p.row_id = audit_event.row_id)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    };
    let unsalted: i64 = fx
        .store
        .conn()
        .query_row(
            "SELECT count(*) FROM audit_event WHERE salt IS NULL AND op <> 'system'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unsalted, 0);
    let files = |s: &Store| walk(&s.data_dir().attachments());
    let files_before = files(&fx.store);
    assert!(!occurrences(&fx.store, NEEDLE).is_empty());
    let blobs_before = fx.store.blobs().unwrap().len();

    let report = fx
        .store
        .purge_patient(fx.user, gone, after_retention())
        .unwrap();
    assert_eq!(
        (report.patient_no, report.entries, report.attachments),
        (1, 2, 2)
    );

    let (left, events) = salts(&fx.store);
    assert_eq!(left, 0);
    assert!(events >= 7, "{events}");
    assert_eq!(occurrences(&fx.store, NEEDLE), Vec::<String>::new());
    assert!(fx.store.patient(gone).unwrap().is_none());
    assert!(!fx.store.is_deceased(gone).unwrap(), "that is gone, too");
    assert!(fx.store.is_deceased(kept).unwrap());
    for (id, list) in [(gone, None), (kept, Some(FeeList::Beihilfe))] {
        assert_eq!(fx.store.proposed_fee_list(id).unwrap(), list);
    }
    assert!(fx.store.timeline(gone, 10, None).unwrap().is_empty());
    assert!(
        fx.store
            .search_patients(
                &PatientQuery::parse("quirin"),
                &PatientList::everybody(),
                10,
                true
            )
            .unwrap()
            .hits
            .iter()
            .all(|h| h.id == kept)
    );
    assert!(fx.store.fulltext_search("zzyzx", 10).unwrap().is_empty());
    assert_eq!(
        fx.store.blobs().unwrap().len(),
        blobs_before - 1,
        "only the unshared file"
    );
    assert_eq!(files(&fx.store), files_before - 1);
    assert!(fx.store.verify_blobs().unwrap().is_empty());

    // Tombstone: number, time and user, no content.
    let r = fx.store.retention(gone).unwrap().unwrap();
    assert!(r.deleted_at.is_some());
    assert_eq!(r.state(today()), RetentionState::Geloescht);
    let log = fx.store.deletion_log().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(
        (log[0].patient_no, log[0].deleted_by.as_str()),
        (1, "Erika")
    );

    // The other record is untouched, numbers are never reused.
    assert_eq!(fx.store.timeline(kept, 10, None).unwrap().len(), 2);
    let next = fx
        .store
        .create_patient(fx.user, &MasterData::new("Neu", "Nora", date(2000, 1, 1)))
        .unwrap();
    assert_eq!(next.patient_no, 3);

    let report = fx.store.verify_chain(None).unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);
    assert!(
        fx.store
            .purge_patient(fx.user, gone, after_retention())
            .is_err(),
        "already deleted"
    );
}

/// A file that left with one record and comes back with another is not
/// tampering, but a deleted row that comes back by itself is.
#[test]
fn a_deleted_file_may_come_back_with_another_patient() {
    let mut fx = setup();
    let gone = full_record(&mut fx, "Weg");
    let kept = full_record(&mut fx, "Bleibtreu");
    fx.store
        .add_attachment(fx.user, gone, None, "merkblatt.txt", b"Merkblatt")
        .unwrap();
    fx.store
        .purge_patient(fx.user, gone, after_retention())
        .unwrap();
    fx.store
        .add_attachment(fx.user, kept, None, "merkblatt.txt", b"Merkblatt")
        .unwrap();
    let report = fx.store.verify_chain(None).unwrap();
    assert!(report.is_ok(), "{:?}", report.problems);

    let conn = fx.store.conn();
    let old: String = conn
        .query_row(
            "SELECT row_id FROM audit_event WHERE tbl = 'entry' AND op = 'purge' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO entry SELECT ?1, patient_id, case_id, kind, created_at, author_id FROM entry LIMIT 1",
        [&old],
    )
    .unwrap();
    let report = fx.store.verify_chain(None).unwrap();
    assert!(
        matches!(&report.problems[..], [Problem::RowChanged { row_id, .. }] if *row_id == old),
        "{:?}",
        report.problems
    );
}

#[test]
fn clinical_rows_stay_append_only_outside_a_purge() {
    let mut fx = setup();
    let p = full_record(&mut fx, "Fest");
    let conn = fx.store.conn();
    for sql in [
        "DELETE FROM entry_version",
        "DELETE FROM entry",
        "DELETE FROM diagnosis",
        "DELETE FROM attachment",
        "DELETE FROM blob",
        "DELETE FROM patient_version",
        "DELETE FROM patient",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
    // A guard for another patient does not open this one.
    conn.execute("INSERT INTO purge_guard VALUES ('x')", [])
        .unwrap();
    assert!(conn.execute("DELETE FROM entry_version", []).is_err());
    assert!(
        conn.execute("DELETE FROM blob", []).is_err(),
        "still referenced"
    );
    conn.execute("DELETE FROM purge_guard", []).unwrap();
    assert!(fx.store.patient(p).unwrap().is_some());
}

#[test]
fn req_ds_4_deleted_attachments_leave_the_backup_folder_with_the_last_backup_holding_them() {
    let mut fx = setup();
    let gone = full_record(&mut fx, NEEDLE);
    let target = fx.tmp.path().join("usb");
    let first = fx.store.backup(Some(fx.user), &target).unwrap();
    assert!(first.is_ok(), "{:?}", first.problems);
    // An older backup that rotation keeps as a monthly one.
    let old = target.join("openprax-20250115T120000Z.opbak");
    std::fs::copy(&first.path, &old).unwrap();
    assert_eq!(walk(&target.join("blobs")), 1);

    fx.store
        .purge_patient(fx.user, gone, after_retention())
        .unwrap();
    let second = fx.store.backup(Some(fx.user), &target).unwrap();
    assert!(second.is_ok(), "{:?}", second.problems);
    assert!(old.exists());
    assert_eq!(
        walk(&target.join("blobs")),
        1,
        "the old backup still needs it"
    );

    std::fs::remove_file(&old).unwrap();
    let third = fx.store.backup(Some(fx.user), &target).unwrap();
    assert!(third.is_ok(), "{:?}", third.problems);
    assert_eq!(walk(&target.join("blobs")), 0);
}
