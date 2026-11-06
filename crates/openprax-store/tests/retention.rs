//! P2-18: Behandlungsende, retention deadlines and the review list (spec 6.3).

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::Role;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::retention::RetentionState;
use openprax_store::retention::today;
use openprax_store::{DataDir, PracticeInfo, Store};
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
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
    Fx {
        _tmp: tmp,
        store,
        user,
    }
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
