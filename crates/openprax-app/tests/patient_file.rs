//! P3-21: records of single patients from the old program find their patient,
//! add what is missing and nothing twice. Everybody in the files is invented.

use jiff::civil::{Date, date};
use openprax_app::{
    AppError, DataDir, EntryState, FileCheck, PatientFile, PracticeInfo, Session, SetupRequest,
    entry_time, read_patient_file, setup_practice,
};
use openprax_crypto::KdfParams;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{PatientId, Role};
use tempfile::TempDir;

const TIMELINE: &[u8] = include_bytes!("fixtures/soliprax/akte.rps");
const REPORT: &[u8] = include_bytes!("fixtures/soliprax/auskunft.pdf");
const PASSWORD: &str = "ein-langes-passwort";

fn setup() -> (TempDir, Session) {
    let tmp = TempDir::new().unwrap();
    let request = SetupRequest {
        practice: PracticeInfo::default(),
        owner_login: "erika".into(),
        owner_name: "Erika".into(),
        owner_password: PASSWORD.into(),
    };
    let dir = DataDir::new(tmp.path().join("p"));
    let (session, _) = setup_practice(&dir, &request, KdfParams::insecure_for_tests()).unwrap();
    (tmp, session)
}

fn person(s: &mut Session, surname: &str, given: &str, born: impl Into<Option<Date>>) -> PatientId {
    s.create_patient(&MasterData::new(surname, given, born))
        .unwrap()
        .id
}

fn erika(s: &mut Session) -> PatientId {
    person(s, "Müller-Lüdenscheidt", "Erika", None)
}

fn read(bytes: &[u8]) -> PatientFile {
    read_patient_file(bytes).unwrap().unwrap()
}

fn bodies(s: &Session, id: PatientId) -> Vec<(String, EntryKind, String)> {
    let entries = s.timeline(id, 100, None).unwrap();
    entries
        .iter()
        .map(|e| (entry_time(e), e.kind, e.body.clone()))
        .collect()
}

fn import(s: &mut Session, file: &PatientFile, id: PatientId) -> FileCheck {
    s.import_patient_file(file, id).unwrap()
}

#[test]
fn the_timeline_keeps_dates_categories_and_order() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    let file = read(TIMELINE);
    assert_eq!(
        (&*file.name, file.label()),
        ("Müller-Lüdenscheidt, Erika", "Journal")
    );
    assert_eq!(file.remarks.len(), 1, "about the picture");
    assert_eq!(s.owners_of_file(&file).unwrap().patients[0].id, id);

    let check = import(&mut s, &file, id);
    assert_eq!((check.new_entries(), check.gone), (4, 0));
    let seen = bodies(&s, id);
    let short: Vec<_> = seen
        .iter()
        .map(|(at, kind, body)| (&**at, *kind, body.lines().next().unwrap()))
        .collect();
    // A day without an invented time; a category that is no kind of its own
    // stays readable.
    assert_eq!(
        short,
        [
            ("07.03.2025", EntryKind::Befund, "Zunge blass, siehe Skizze"),
            ("07.03.2025", EntryKind::Verlauf, "Rückfrage"),
            (
                "20.11.2026",
                EntryKind::Spontanbericht,
                "Schlaf besser seit dem letzten Termin."
            ),
            ("20.11.2026", EntryKind::Therapie, "Therapieplan"),
        ]
    );
    let entries = s.timeline(id, 100, None).unwrap();
    assert!(
        entries
            .iter()
            .all(|e| e.imported_from.as_deref() == Some("SoliPrax"))
    );
}

#[test]
fn the_same_file_again_adds_nothing() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    for bytes in [TIMELINE, REPORT] {
        let file = read(bytes);
        assert!(s.check_patient_file(&file, id).unwrap().is_useful());
        import(&mut s, &file, id);
        let before = bodies(&s, id);
        let check = s.check_patient_file(&file, id).unwrap();
        assert!(check.states.iter().all(|s| *s == EntryState::Known));
        assert!(!check.is_useful());
        assert_eq!(check.gone, 0, "the other file does not count");
        import(&mut s, &file, id);
        assert_eq!(bodies(&s, id), before);
    }
    assert_eq!(bodies(&s, id).len(), 9);
}

/// A later file of the same patient: a new entry on top, an old one changed.
#[test]
fn a_newer_file_supplements_the_record() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    let mut old = read(TIMELINE);
    old.entries.pop();
    old.entries[0].text = "Zunge blass".into();
    import(&mut s, &old, id);
    let check = import(&mut s, &read(TIMELINE), id);
    assert_eq!(
        check.states,
        [
            EntryState::New,
            EntryState::Known,
            EntryState::Known,
            EntryState::New
        ]
    );
    assert_eq!(check.gone, 1);
    // Nothing is overwritten: both versions are there.
    let texts = bodies(&s, id);
    assert_eq!(texts.len(), 5);
    assert!(texts.iter().any(|t| t.2 == "Zunge blass"));
}

#[test]
fn what_somebody_typed_in_already_is_not_added() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    let mut file = read(TIMELINE);
    let today = openprax_app::today();
    s.add_quick_entry(id, "Schlaf besser, seit dem letzten Termin")
        .unwrap();
    // The same words on another day are another event.
    let check = s.check_patient_file(&file, id).unwrap();
    assert_eq!(check.new_entries(), 4);
    for e in &mut file.entries {
        e.day = Some(today);
    }
    let check = import(&mut s, &file, id);
    assert_eq!(check.states[2], EntryState::Present);
    assert_eq!(check.new_entries(), 3);
    // Entries of today do not lie in the future, whatever the time is.
    assert_eq!(bodies(&s, id).len(), 4);
}

/// The same text twice on a day was written twice.
#[test]
fn repeated_entries_and_odd_dates_are_kept() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    let mut file = read(TIMELINE);
    let twice = file.entries[2].clone();
    file.entries.push(twice.clone());
    let mut ahead = twice.clone();
    ahead.day = Some(date(2199, 1, 1));
    let mut undated = twice;
    undated.day = None;
    undated.text = String::new();
    file.entries.extend([ahead, undated]);
    assert_eq!(import(&mut s, &file, id).new_entries(), 7);
    let seen = bodies(&s, id);
    let count = |start: &str| seen.iter().filter(|e| e.2.starts_with(start)).count();
    assert_eq!(count("Schlaf besser"), 2);
    assert_eq!(count("Spontanbericht (in SoliPrax am 01.01.2199)\n"), 1);
    assert_eq!(
        count("Spontanbericht (in SoliPrax ohne Datum, Stand 01.12.2026)\n(ohne Text)"),
        1
    );
    assert_eq!(import(&mut s, &file, id).new_entries(), 0);
}

#[test]
fn the_report_adds_its_parts_and_fills_empty_fields() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    let file = read(REPORT);
    assert_eq!(file.birth_date, Some(date(1961, 3, 7)));
    assert_eq!(file.remarks.len(), 1, "about the timeline without dates");
    let check = import(&mut s, &file, id);
    assert_eq!(check.fills, ["Geburtsdatum", "Anschrift", "Versicherung"]);
    let seen = bodies(&s, id);
    let kinds: Vec<_> = seen.iter().map(|e| e.1).collect();
    assert_eq!(
        kinds,
        [
            EntryKind::Anamnese,
            EntryKind::Spontanbericht,
            EntryKind::Befund,
            EntryKind::Medikation,
            EntryKind::Diagnose
        ]
    );
    assert_eq!(
        seen[0].2,
        "Anamnese (in SoliPrax ohne Datum, Stand 01.12.2026)\n\
         Kopfschmerzen seit 2019, meist abends\nVater: Bluthochdruck"
    );
    let d = s.open_patient(id, None).unwrap().data;
    assert_eq!(
        (d.birth_date, &*d.street, &*d.city, &*d.insurer),
        (
            Some(date(1961, 3, 7)),
            "Musterweg 1a",
            "Musterstadt",
            "Musterkasse"
        )
    );

    // What is there stays.
    let mut other = MasterData::new("Müller-Lüdenscheidt", "Erika", date(1961, 3, 7));
    other.city = "Freiburg".into();
    other.insurer = "Andere Kasse".into();
    let id = s.create_patient(&other).unwrap().id;
    assert!(import(&mut s, &file, id).fills.is_empty());
    assert_eq!(s.open_patient(id, None).unwrap().data, other);
}

#[test]
fn a_file_finds_its_patient_and_nobody_else() {
    let (_tmp, mut s) = setup();
    let (timeline, report) = (read(TIMELINE), read(REPORT));
    let found = |s: &Session, f: &PatientFile| {
        let o = s.owners_of_file(f).unwrap();
        (
            o.patients.iter().map(|p| p.id).collect::<Vec<_>>(),
            o.left_out,
        )
    };
    assert_eq!(found(&s, &timeline), (vec![], None));
    person(&mut s, "Müller", "Erika", None);
    assert_eq!(found(&s, &timeline), (vec![], None));

    // Same name, other birth date: the timeline alone cannot tell.
    let mother = person(&mut s, "Müller-Lüdenscheidt", "Erika", date(1935, 1, 2));
    assert_eq!(found(&s, &timeline), (vec![mother], None));
    let (nobody, reason) = found(&s, &report);
    assert!(nobody.is_empty() && reason.unwrap().contains("anderes Geburtsdatum"));
    let check = s.check_patient_file(&report, mother).unwrap();
    assert!(!check.is_useful());
    assert!(check.conflict.unwrap().contains("geb. 07.03.1961"));
    assert!(s.import_patient_file(&report, mother).is_err());
    assert!(bodies(&s, mother).is_empty());

    let daughter = person(&mut s, "Müller-Lüdenscheidt", "Erika", date(1961, 3, 7));
    assert_eq!(found(&s, &timeline).0, [mother, daughter]);
    assert_eq!(found(&s, &report).0, [daughter]);
}

#[test]
fn only_the_inhaber_imports() {
    let (_tmp, mut s) = setup();
    let id = erika(&mut s);
    let user = s.create_user("jonas", "Jonas", Role::Therapeut, PASSWORD);
    user.unwrap();
    let dir = s.lock();
    let mut s = Session::unlock(&dir, "jonas", PASSWORD).unwrap();
    let file = read(TIMELINE);
    assert!(matches!(s.owners_of_file(&file), Err(AppError::Forbidden)));
    assert!(matches!(
        s.check_patient_file(&file, id),
        Err(AppError::Forbidden)
    ));
    assert!(matches!(
        s.import_patient_file(&file, id),
        Err(AppError::Forbidden)
    ));
}

#[test]
fn other_files_are_left_to_the_other_imports() {
    assert!(read_patient_file(b"Name;Vorname\nMuster;Erika\n").is_none());
    assert!(read_patient_file(b"").is_none());
    assert!(read_patient_file(b"%PDF-1.7 broken").unwrap().is_err());
    let cut = &TIMELINE[..TIMELINE.len() / 2];
    assert!(read_patient_file(cut).unwrap().is_err());
}
