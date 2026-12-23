//! P3-21: records from another practice program. REQ-DOC-1 (date and author),
//! REQ-DOC-2 (nothing passes for an entry written here), REQ-DOC-3 and
//! REQ-DS-4 (retention and deletion of imported records).

use jiff::Timestamp;
use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::diagnosis::{Certainty, Diagnosis, Laterality};
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{Role, UserId};
use openprax_store::import::{
    ImportCounts, ImportEntry, ImportPatient, ImportSource, ImportTarget,
};
use openprax_store::patient_files::NewAttachment;
use openprax_store::{DataDir, PracticeInfo, Store};
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
    store: Store,
    user: UserId,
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
    Fx {
        _tmp: tmp,
        store,
        user,
    }
}

fn source() -> ImportSource {
    ImportSource {
        name: "Altprogramm".into(),
        file_sha256: "ab".repeat(32),
    }
}

fn patient(key: &str, surname: &str) -> ImportPatient {
    ImportPatient {
        key: key.into(),
        target: ImportTarget::New(Box::new(MasterData::new(surname, "Eva", date(1960, 1, 1)))),
    }
}

fn entry(key: &str, patient_key: &str, at: &str, body: &str) -> ImportEntry {
    ImportEntry {
        key: key.into(),
        patient_key: patient_key.into(),
        kind: EntryKind::Verlauf,
        documented_at: at.parse().unwrap(),
        body: body.into(),
        diagnoses: Vec::new(),
    }
}

fn diagnosis_entry(key: &str, patient_key: &str, at: &str) -> ImportEntry {
    ImportEntry {
        kind: EntryKind::Diagnose,
        diagnoses: vec![Diagnosis {
            icd_code: Some("M54.5".into()),
            icd_version: None,
            text: "Kreuzschmerz".into(),
            certainty: Certainty::Gesichert,
            laterality: Laterality::default(),
        }],
        ..entry(key, patient_key, at, "M54.5 G Kreuzschmerz")
    }
}

#[test]
fn req_doc_1_and_2_imported_entries_keep_their_date_and_are_marked() {
    let mut fx = setup();
    let counts = fx
        .store
        .import_records(
            fx.user,
            &source(),
            &[patient("7", "Alt")],
            &[
                entry("100", "7", "2015-03-02T08:15:00Z", "Erstgespräch"),
                diagnosis_entry("101", "7", "2015-03-02T08:20:00Z"),
            ],
        )
        .unwrap();
    assert_eq!((counts.patients, counts.entries, counts.known), (1, 2, 0));
    let p = fx.store.imported_patients("Altprogramm").unwrap()["7"];

    let timeline = fx.store.timeline(p, 10, None).unwrap();
    assert_eq!(timeline[0].created_at, "2015-03-02T08:15:00Z");
    assert_eq!(timeline[0].author_id, fx.user);
    assert_eq!(timeline[0].imported_from.as_deref(), Some("Altprogramm"));
    assert_eq!(fx.store.diagnoses(timeline[1].id).unwrap().len(), 1);
    // The first version carries the time of the import, not 2015.
    let written: Timestamp = fx.store.entry_history(timeline[0].id).unwrap()[0]
        .valid_from
        .parse()
        .unwrap();
    assert!(Timestamp::now().as_second() - written.as_second() < 60);

    // A correction keeps the mark, an entry written here has none.
    let e = fx
        .store
        .correct_entry(fx.user, timeline[0].id, "Erstgespräch, 40 min", "ergänzt")
        .unwrap();
    assert_eq!((e.version, e.imported_from.is_some()), (2, true));
    let own = fx
        .store
        .add_entry(fx.user, p, EntryKind::Verlauf, "heute", None)
        .unwrap();
    assert_eq!(own.imported_from, None);

    let export = fx.store.patient_export(p, "Erika").unwrap().unwrap();
    assert_eq!(export.patient.imported[0].source_key, "7");
    assert_eq!(
        export.entries[0].imported.as_ref().unwrap().source_key,
        "100"
    );
    assert!(export.entries[2].imported.is_none());
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn importing_again_adds_only_what_is_new() {
    let mut fx = setup();
    let here = fx
        .store
        .create_patient(fx.user, &MasterData::new("Hier", "Uwe", date(1970, 2, 2)))
        .unwrap()
        .id;
    let mut patients = vec![
        patient("1", "Alt"),
        ImportPatient {
            key: "2".into(),
            target: ImportTarget::Existing(here),
        },
    ];
    let mut entries = vec![
        entry("10", "1", "2018-01-01T09:00:00Z", "eins"),
        entry("11", "2", "2018-01-02T09:00:00Z", "zwei"),
    ];
    let first = fx
        .store
        .import_records(fx.user, &source(), &patients, &entries)
        .unwrap();
    assert_eq!((first.patients, first.linked, first.entries), (1, 1, 2));

    patients.push(patient("3", "Neu"));
    entries.push(entry("12", "3", "2019-01-01T09:00:00Z", "drei"));
    let second = fx
        .store
        .import_records(fx.user, &source(), &patients, &entries)
        .unwrap();
    let expected = ImportCounts {
        patients: 1,
        linked: 0,
        entries: 1,
        known: 4,
    };
    assert_eq!(second, expected);
    // A patient from an earlier run need not be in the batch again.
    let third = fx
        .store
        .import_records(
            fx.user,
            &source(),
            &[],
            &[entry("13", "2", "2019-02-01T09:00:00Z", "vier")],
        )
        .unwrap();
    assert_eq!(third.entries, 1);
    assert_eq!(fx.store.entry_count(here).unwrap(), 2);
    assert_eq!(fx.store.imported_patients("Altprogramm").unwrap().len(), 3);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn a_bad_record_stops_the_whole_import() {
    let mut fx = setup();
    let good = entry("1", "7", "2015-03-02T08:15:00Z", "gut");
    for (bad, why) in [
        (entry("2", "8", "2015-03-02T08:15:00Z", "x"), "Patient 8"),
        (entry("2", "7", "2999-01-01T00:00:00Z", "x"), "Zukunft"),
        (entry("2", "7", "2015-03-02T08:15:00Z", "  "), "leer"),
    ] {
        let e = fx
            .store
            .import_records(
                fx.user,
                &source(),
                &[patient("7", "Alt")],
                &[good.clone(), bad],
            )
            .unwrap_err()
            .to_string();
        assert!(e.contains(why) && e.contains("Eintrag 2"), "{e}");
    }
    assert!(
        fx.store
            .imported_patients("Altprogramm")
            .unwrap()
            .is_empty()
    );
    let left: i64 = fx
        .store
        .write(None, |tx| {
            Ok(tx.query_row("SELECT count(*) FROM patient", [], |r| r.get(0))?)
        })
        .unwrap();
    assert_eq!(left, 0);
}

/// The import happens today, but a record from 2012 is not kept until 2036.
#[test]
fn req_doc_3_retention_runs_from_the_original_date() {
    let mut fx = setup();
    fx.store
        .import_records(
            fx.user,
            &source(),
            &[patient("7", "Alt")],
            &[entry("1", "7", "2012-06-15T08:00:00Z", "letzter Termin")],
        )
        .unwrap();
    let p = fx.store.imported_patients("Altprogramm").unwrap()["7"];
    let file = |name| NewAttachment {
        patient: p,
        entry: None,
        filename: name,
        data: b"%PDF-1.4 alt",
    };
    let at = "2012-06-20T10:00:00Z".parse().unwrap();
    assert!(
        fx.store
            .import_attachment(fx.user, &source(), "d1", &file("befund.pdf"), Some(at))
            .unwrap()
            .is_some()
    );
    assert!(
        fx.store
            .import_attachment(fx.user, &source(), "d1", &file("befund.pdf"), Some(at))
            .unwrap()
            .is_none(),
        "taken over once"
    );
    let r = fx
        .store
        .set_treatment_end(fx.user, p, Some(date(2012, 6, 15)))
        .unwrap();
    assert_eq!(r.retain_until, Some(date(2022, 6, 20)));

    // A file without a date counts from the import: longer, never too short.
    fx.store
        .import_attachment(fx.user, &source(), "d2", &file("ohne-datum.pdf"), None)
        .unwrap();
    let r = fx.store.retention(p).unwrap().unwrap();
    assert!(r.retain_until > Some(date(2035, 1, 1)));
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

/// The patient's key in the old program goes with the record.
#[test]
fn req_ds_4_deletion_removes_the_origin() {
    let mut fx = setup();
    fx.store
        .import_records(
            fx.user,
            &source(),
            &[patient("7", "Alt"), patient("8", "Bleibt")],
            &[entry("1", "7", "2012-06-15T08:00:00Z", "letzter Termin")],
        )
        .unwrap();
    let p = fx.store.imported_patients("Altprogramm").unwrap()["7"];
    fx.store
        .set_treatment_end(fx.user, p, Some(date(2012, 6, 15)))
        .unwrap();
    let count = |s: &mut Store| {
        s.write(None, |tx| {
            Ok(tx.query_row("SELECT count(*) FROM import_origin", [], |r| {
                r.get::<_, i64>(0)
            })?)
        })
        .unwrap()
    };
    assert_eq!(count(&mut fx.store), 3);
    fx.store
        .purge_patient(fx.user, p, date(2026, 12, 23))
        .unwrap();
    assert_eq!(count(&mut fx.store), 1);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
    assert!(
        fx.store
            .write(None, |tx| Ok(tx.execute("DELETE FROM import_origin", [])?))
            .is_err(),
        "only a purge may remove origins"
    );
}

/// Backups of versions without these tables verify; a table removed from a
/// database that used it does not go unnoticed.
#[test]
fn req_doc_2_a_removed_table_is_reported() {
    let mut fx = setup();
    let drop_tables = |s: &mut Store| {
        s.write(None, |tx| {
            // Dropping a table deletes its rows first, which the triggers refuse.
            Ok(tx.execute_batch(
                "DROP TRIGGER import_origin_no_delete; DROP TRIGGER import_run_no_delete; \
                 DROP TABLE import_origin; DROP TABLE import_run;",
            )?)
        })
        .unwrap();
    };
    let mut empty = setup();
    drop_tables(&mut empty.store);
    assert!(empty.store.verify_chain(None).unwrap().is_ok());

    fx.store
        .import_records(fx.user, &source(), &[patient("7", "Alt")], &[])
        .unwrap();
    drop_tables(&mut fx.store);
    let report = fx.store.verify_chain(None).unwrap();
    assert_eq!(report.problems.len(), 2, "{:?}", report.problems);
}

/// The timeline looks up the origin of every entry: that must be an index.
#[test]
fn timeline_finds_origins_by_index() {
    let mut fx = setup();
    let plan: Vec<String> = fx
        .store
        .write(None, |tx| {
            let mut stmt = tx.prepare(
                "EXPLAIN QUERY PLAN SELECT o.source FROM entry e LEFT JOIN import_origin o \
                 ON o.target_id = e.id AND o.target = 'entry' WHERE e.patient_id = 'x'",
            )?;
            let rows = stmt.query_map([], |r| r.get(3))?;
            Ok(rows.collect::<Result<_, _>>()?)
        })
        .unwrap();
    assert!(
        plan.iter().any(|l| l.contains("import_origin_entry")),
        "{plan:?}"
    );
}
