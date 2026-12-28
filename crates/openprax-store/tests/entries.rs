//! P2-07, P2-08, P2-10: entries, timeline, corrections.

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{PatientId, Role, UserId};
use openprax_store::entries::NewEntry;
use openprax_store::{DataDir, PracticeInfo, Store};
use rusqlite::Connection;
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
    dir: DataDir,
    key: MasterKey,
    store: Store,
    user: UserId,
    patient: PatientId,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let key = MasterKey::generate();
    let mut store = Store::create(&dir, &key, &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(
            None,
            "erika",
            "Erika Musterfrau",
            Role::Inhaber,
            "ein-langes-passwort",
        )
        .unwrap()
        .id;
    let patient = store
        .create_patient(user, &MasterData::new("Müller", "Anna", date(1980, 3, 12)))
        .unwrap()
        .id;
    Fx {
        _tmp: tmp,
        dir,
        key,
        store,
        user,
        patient,
    }
}

#[test]
fn req_doc_1_entry_has_author_and_time() {
    let mut fx = setup();
    let e = fx
        .store
        .add_entry(
            fx.user,
            fx.patient,
            EntryKind::Anamnese,
            "  seit 3 Wochen müde ",
            None,
        )
        .unwrap();
    assert_eq!(e.body, "seit 3 Wochen müde");
    assert_eq!(e.author_name, "Erika Musterfrau");
    assert_eq!(e.version, 1);
    assert!(e.created_at.parse::<jiff::Timestamp>().is_ok());
    assert!(
        fx.store
            .add_entry(fx.user, fx.patient, EntryKind::Verlauf, "   ", None)
            .is_err()
    );
    assert!(
        fx.store
            .add_entry(fx.user, PatientId::new(), EntryKind::Verlauf, "x", None)
            .is_err()
    );
}

#[test]
fn req_doc_2_original_preserved() {
    let mut fx = setup();
    let e = fx
        .store
        .add_entry(fx.user, fx.patient, EntryKind::Befund, "RR 120/80", None)
        .unwrap();
    let c = fx
        .store
        .correct_entry(fx.user, e.id, "RR 130/80", "Tippfehler")
        .unwrap();
    assert_eq!((c.version, c.body.as_str()), (2, "RR 130/80"));
    assert!(c.changed_at.is_some());
    assert_eq!(
        fx.store
            .correct_entry(fx.user, e.id, "RR 130/80", "")
            .unwrap()
            .version,
        2
    );

    let history = fx.store.entry_history(e.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].body, "RR 120/80");
    assert_eq!(history[1].reason, "Tippfehler");
    assert!(fx.store.verify_chain(None).unwrap().is_ok());

    // No way to remove or overwrite the original, even with SQL.
    drop(fx.store);
    let conn = Connection::open(fx.dir.database()).unwrap();
    conn.pragma_update(None, "key", fx.key.sqlcipher_key().as_str())
        .unwrap();
    assert!(
        conn.execute("UPDATE entry_version SET body = 'x'", [])
            .is_err()
    );
    assert!(
        conn.execute("DELETE FROM entry_version WHERE version = 1", [])
            .is_err()
    );
    assert!(conn.execute("UPDATE entry SET kind = 'Notiz'", []).is_err());
}

#[test]
fn timeline_pages_newest_at_bottom() {
    let mut fx = setup();
    let start: jiff::Timestamp = "2026-01-01T09:00:00Z".parse().unwrap();
    let entries: Vec<NewEntry> = (0..120)
        .map(|i| NewEntry {
            patient: fx.patient,
            kind: EntryKind::Verlauf,
            created_at: start + jiff::SignedDuration::from_hours(i * 24),
            body: format!("Eintrag {i}"),
        })
        .collect();
    assert_eq!(fx.store.import_entries(fx.user, &entries).unwrap(), 120);
    assert_eq!(fx.store.entry_count(fx.patient).unwrap(), 120);

    let page1 = fx.store.timeline(fx.patient, 50, None).unwrap();
    assert_eq!(page1.len(), 50);
    assert_eq!(page1.first().unwrap().body, "Eintrag 70");
    assert_eq!(page1.last().unwrap().body, "Eintrag 119");
    let page2 = fx.store.timeline(fx.patient, 50, page1.first()).unwrap();
    assert_eq!(page2.last().unwrap().body, "Eintrag 69");
    let page3 = fx.store.timeline(fx.patient, 50, page2.first()).unwrap();
    assert_eq!((page3.len(), page3[0].body.as_str()), (20, "Eintrag 0"));
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn backdated_entries_sort_by_event_time() {
    let mut fx = setup();
    fx.store
        .add_entry(fx.user, fx.patient, EntryKind::Verlauf, "heute", None)
        .unwrap();
    let past: jiff::Timestamp = "2025-06-01T10:00:00Z".parse().unwrap();
    fx.store
        .add_entry(
            fx.user,
            fx.patient,
            EntryKind::Anamnese,
            "nachgetragen",
            Some(past),
        )
        .unwrap();
    let t = fx.store.timeline(fx.patient, 10, None).unwrap();
    assert_eq!(
        t.iter().map(|e| e.body.as_str()).collect::<Vec<_>>(),
        vec!["nachgetragen", "heute"]
    );
}

#[test]
fn drafts_survive_reopen_and_are_per_user() {
    let mut fx = setup();
    fx.store
        .save_draft(fx.user, fx.patient, "halb fertiger Eint")
        .unwrap();
    fx.store
        .save_draft(fx.user, fx.patient, "halb fertiger Eintrag")
        .unwrap();
    let other = fx
        .store
        .create_user(
            Some(fx.user),
            "tom",
            "Tom",
            Role::Therapeut,
            "tom-passwort-1",
        )
        .unwrap()
        .id;
    assert_eq!(fx.store.draft(other, fx.patient).unwrap(), None);
    drop(fx.store);
    let mut store = Store::open(&fx.dir, &fx.key).unwrap();
    assert_eq!(
        store.draft(fx.user, fx.patient).unwrap().as_deref(),
        Some("halb fertiger Eintrag")
    );
    store.save_draft(fx.user, fx.patient, "  ").unwrap();
    assert_eq!(store.draft(fx.user, fx.patient).unwrap(), None);
    assert!(store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn snippets_save_replace_delete_and_audit() {
    let mut fx = setup();
    fx.store
        .save_snippet(fx.user, "#AKU", "Akupunktur, 20 Minuten")
        .unwrap();
    fx.store
        .save_snippet(fx.user, "aku", "Akupunktur, 25 Minuten")
        .unwrap();
    fx.store.save_snippet(fx.user, "rr", "Blutdruck").unwrap();
    assert!(fx.store.save_snippet(fx.user, "zwei worte", "x").is_err());
    let all = fx.store.snippets().unwrap();
    assert_eq!(
        all.iter().map(|s| s.shortcut.as_str()).collect::<Vec<_>>(),
        vec!["aku", "rr"]
    );
    assert_eq!(
        fx.store.snippet_text("aku").unwrap().as_deref(),
        Some("Akupunktur, 25 Minuten")
    );
    fx.store.delete_snippet(fx.user, "rr").unwrap();
    assert_eq!(fx.store.snippet_text("rr").unwrap(), None);
    assert!(
        fx.store.verify_chain(None).unwrap().is_ok(),
        "{:?}",
        fx.store.verify_chain(None).unwrap().problems
    );
}

#[test]
fn structured_diagnoses_are_stored_and_audited() {
    use openprax_domain::diagnosis::{Certainty, Diagnosis, Laterality};
    let mut fx = setup();
    let items = vec![
        Diagnosis {
            icd_code: Some("M54.5".into()),
            icd_version: Some("ICD-10-GM 2026".into()),
            text: "Kreuzschmerz".into(),
            certainty: Certainty::Gesichert,
            laterality: Laterality::Keine,
        },
        Diagnosis {
            icd_code: None,
            icd_version: None,
            text: "Erschöpfungssyndrom".into(),
            certainty: Certainty::Verdacht,
            laterality: Laterality::Keine,
        },
    ];
    let e = fx
        .store
        .add_diagnoses(fx.user, fx.patient, &items, None)
        .unwrap();
    assert_eq!(e.kind, EntryKind::Diagnose);
    assert_eq!(e.body, "M54.5 G Kreuzschmerz\nV Erschöpfungssyndrom");
    assert_eq!(fx.store.diagnoses(e.id).unwrap(), items);
    assert!(fx.store.verify_chain(None).unwrap().is_ok());

    // Tampering with a diagnosis row is detected via the entry version snapshot.
    drop(fx.store);
    let conn = Connection::open(fx.dir.database()).unwrap();
    conn.pragma_update(None, "key", fx.key.sqlcipher_key().as_str())
        .unwrap();
    conn.execute_batch(
        "DROP TRIGGER diagnosis_no_update; UPDATE diagnosis SET icd_code = 'F32.9';",
    )
    .unwrap();
    drop(conn);
    let store = Store::open(&fx.dir, &fx.key).unwrap();
    assert!(!store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn consents_record_revoke_and_keep_history() {
    use jiff::civil::date;
    use openprax_domain::consent::ConsentKind;
    let mut fx = setup();
    let today = jiff::Zoned::now().date();
    let c = fx
        .store
        .add_consent(
            fx.user,
            fx.patient,
            ConsentKind::EmailKontakt,
            date(2026, 1, 10),
            None,
        )
        .unwrap();
    assert!(
        fx.store
            .has_consent(fx.patient, ConsentKind::EmailKontakt)
            .unwrap()
    );
    assert!(
        !fx.store
            .has_consent(fx.patient, ConsentKind::Terminerinnerung)
            .unwrap()
    );
    assert!(
        fx.store
            .add_consent(
                fx.user,
                fx.patient,
                ConsentKind::Fotodokumentation,
                today.tomorrow().unwrap(),
                None
            )
            .is_err()
    );

    assert!(
        fx.store
            .revoke_consent(fx.user, &c.id, date(2025, 12, 1))
            .is_err(),
        "before granted"
    );
    let r = fx.store.revoke_consent(fx.user, &c.id, today).unwrap();
    assert_eq!(r.revoked_at, Some(today));
    assert!(
        fx.store.revoke_consent(fx.user, &c.id, today).is_err(),
        "only once"
    );
    assert!(
        !fx.store
            .has_consent(fx.patient, ConsentKind::EmailKontakt)
            .unwrap()
    );

    // Given again: a new consent; the revoked one stays in the record.
    fx.store
        .add_consent(fx.user, fx.patient, ConsentKind::EmailKontakt, today, None)
        .unwrap();
    let all = fx.store.consents(fx.patient).unwrap();
    assert_eq!(all.len(), 2);
    assert!(all[0].is_active() && !all[1].is_active());

    // A document must belong to the same patient.
    let other = fx
        .store
        .create_patient(
            fx.user,
            &MasterData::new("Weiß", "Hannah", date(1990, 1, 1)),
        )
        .unwrap()
        .id;
    let doc = fx
        .store
        .add_attachment(fx.user, other, None, "scan.pdf", b"%PDF-1.4 x")
        .unwrap();
    assert!(
        fx.store
            .add_consent(
                fx.user,
                fx.patient,
                ConsentKind::Datenweitergabe,
                today,
                Some(&doc.id)
            )
            .is_err()
    );
    assert!(
        fx.store
            .add_consent(
                fx.user,
                other,
                ConsentKind::Datenweitergabe,
                today,
                Some(&doc.id)
            )
            .is_ok()
    );
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

fn hits(store: &Store, q: &str) -> Vec<openprax_store::fulltext::FulltextHit> {
    store.fulltext_search(q, 10).unwrap()
}

#[test]
fn fulltext_finds_compounds_umlauts_and_current_versions_only() {
    let mut fx = setup();
    let a = fx
        .store
        .add_entry(
            fx.user,
            fx.patient,
            EntryKind::Anamnese,
            "Seit Wochen Kopfschmerzen und Müdigkeit.",
            None,
        )
        .unwrap();
    fx.store
        .add_entry(
            fx.user,
            fx.patient,
            EntryKind::Therapie,
            "Fußreflexzonenbehandlung, 30 Minuten.",
            None,
        )
        .unwrap();
    assert_eq!(hits(&fx.store, "schmerz").len(), 1, "compound word");
    assert_eq!(
        hits(&fx.store, "MUDIGKEIT")[0].entry_id,
        a.id,
        "umlaut and case folded"
    );
    assert_eq!(hits(&fx.store, "fussreflex").len(), 1, "ß folded to ss");
    assert_eq!(
        hits(&fx.store, "kopf müdig").len(),
        1,
        "all words must match"
    );
    assert!(hits(&fx.store, "kopf fuss").is_empty());
    assert!(fx.store.fulltext_search("ab", 10).is_err(), "too short");
    assert!(
        hits(&fx.store, "schmerz")[0]
            .snippet
            .contains("Kopfschmerzen")
    );

    // Corrections replace the indexed text.
    fx.store
        .correct_entry(fx.user, a.id, "Seit Wochen Rückenschmerzen.", "")
        .unwrap();
    assert!(hits(&fx.store, "kopf").is_empty());
    assert_eq!(hits(&fx.store, "rucken").len(), 1);

    // Blocked records are not searchable.
    fx.store
        .set_blocked(fx.user, fx.patient, true, "Test")
        .unwrap();
    assert!(hits(&fx.store, "rucken").is_empty());
    assert!(fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn fulltext_index_can_be_rebuilt() {
    let mut fx = setup();
    fx.store
        .add_entry(
            fx.user,
            fx.patient,
            EntryKind::Verlauf,
            "Besserung nach Akupunktur.",
            None,
        )
        .unwrap();
    drop(fx.store);
    let conn = Connection::open(fx.dir.database()).unwrap();
    conn.pragma_update(None, "key", fx.key.sqlcipher_key().as_str())
        .unwrap();
    conn.execute("DELETE FROM entry_fts", []).unwrap();
    drop(conn);
    let mut store = Store::open(&fx.dir, &fx.key).unwrap();
    assert!(hits(&store, "akupunktur").is_empty());
    assert_eq!(store.rebuild_fulltext_index().unwrap(), 1);
    assert_eq!(hits(&store, "akupunktur").len(), 1);
}
