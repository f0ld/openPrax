//! P5-04, P5-07, P5-09: the calendar in the database (ADR-012).

use std::fs;

use jiff::ToSpan;
use jiff::civil::{Date, Weekday, date};
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::billing::VatKind;
use openprax_domain::calendar::{AppointmentState as State, TimeRange};
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::{MasterData, PatientStatus};
use openprax_domain::planning::{Absence, WorkHours, WorkSlot};
use openprax_domain::search::PatientQuery;
use openprax_domain::{Cents, PatientId, Role, UserId};
use openprax_store::appointments::{
    Appointment, AppointmentData, Attendee, CleanUpReport, ContactData, DayCount, NewAttendee,
};
use openprax_store::calendar::{AppointmentTypeData, ResourceData, ResourceKind, TypeService};
use openprax_store::patients::{ListOrder, PatientList, StatusFilter};
use openprax_store::retention::today;
use openprax_store::services::ServiceData;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use rusqlite::params;
use tempfile::TempDir;

const NEEDLE: &str = "Quittenkernöl";
const DAY: Date = date(2027, 6, 15);

struct Fx {
    _tmp: TempDir,
    dir: DataDir,
    store: Store,
    user: UserId,
    patient: PatientId,
    person: String,
    room: String,
}

fn resource(kind: ResourceKind, name: &str) -> ResourceData {
    ResourceData {
        kind,
        user: None,
        name: name.into(),
        colour: 0,
        active: true,
    }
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
    let patient = store
        .create_patient(user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    let person = store
        .save_calendar_resource(user, None, &resource(ResourceKind::Person, "Erika"))
        .unwrap();
    let room = store
        .save_calendar_resource(user, None, &resource(ResourceKind::Room, "Raum 1"))
        .unwrap();
    Fx {
        _tmp: tmp,
        dir,
        store,
        user,
        patient,
        person,
        room,
    }
}

impl Fx {
    fn data(&self, day: Date, start: u16) -> AppointmentData {
        AppointmentData {
            person: self.person.clone(),
            room: Some(self.room.clone()),
            day,
            time: TimeRange::lasting(start, 60).unwrap(),
            type_id: None,
            title: "Akupunktur".into(),
            note: String::new(),
        }
    }

    fn book(&mut self, day: Date) -> String {
        let patient = NewAttendee::Patient(self.patient);
        self.book_for(&patient, day)
    }

    fn book_for(&mut self, who: &NewAttendee, day: Date) -> String {
        let data = self.data(day, 600);
        self.store
            .book_appointments(self.user, who, &[data])
            .unwrap()
            .remove(0)
    }

    fn get(&self, id: &str) -> Appointment {
        self.store.appointment(id).unwrap().unwrap()
    }

    fn change(&mut self, id: &str, f: impl FnOnce(&mut Appointment)) -> Result<(), StoreError> {
        let mut a = self.get(id);
        f(&mut a);
        self.store.change_appointments(self.user, &[a])
    }

    fn hours(&self, from: Date, start: u16) -> WorkHours {
        WorkHours {
            resource: Some(self.person.clone()),
            valid_from: from,
            slots: vec![WorkSlot {
                weekday: Weekday::Monday,
                time: TimeRange::lasting(start, 240).unwrap(),
            }],
        }
    }

    fn count(&self, table: &str) -> i64 {
        self.store
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn events(&self) -> i64 {
        self.count("audit_event")
    }

    fn assert_chain(&self) {
        let r = self.store.verify_chain(None).unwrap();
        assert!(r.is_ok(), "{:?}", r.problems);
    }

    /// Whether the text is anywhere in the decrypted database.
    fn readable(&self, text: &str) -> bool {
        let copy = self.dir.root().join("klartext.db");
        self.store
            .conn()
            .execute_batch(&format!(
                "ATTACH DATABASE '{}' AS plain KEY ''; SELECT sqlcipher_export('plain'); \
                 DETACH DATABASE plain;",
                copy.display()
            ))
            .unwrap();
        let bytes = fs::read(&copy).unwrap();
        fs::remove_file(copy).unwrap();
        bytes.windows(text.len()).any(|w| w == text.as_bytes())
    }
}

fn contact(name: &str) -> NewAttendee {
    NewAttendee::NewContact(ContactData {
        name: name.into(),
        phone: "030 1234".into(),
    })
}

// --- Booking and changing ----------------------------------------------------

#[test]
fn an_appointment_keeps_every_version() {
    let mut fx = setup();
    let id = fx.book(DAY);
    let a = fx.get(&id);
    assert_eq!((a.version, a.state, a.held), (1, State::Planned, false));
    assert_eq!((&a.series, a.author.as_str()), (&None, "Erika"));
    let Attendee::Patient(p) = &a.attendee else {
        panic!("{a:?}")
    };
    assert_eq!((p.patient_no, p.blocked), (1, false));
    assert_eq!(
        (p.display_name.as_str(), p.birth_date),
        ("Muster, Max", Some(date(1970, 1, 1)))
    );

    let next = date(2027, 6, 16);
    fx.change(&id, |a| a.data.day = next).unwrap();
    fx.change(&id, |a| {
        a.state = State::CancelledByPatient;
        a.cancelled_at = Some("2027-06-15T08:00:00Z".parse().unwrap());
        a.held = true;
    })
    .unwrap();
    let a = fx.get(&id);
    assert_eq!(
        (a.version, a.state, a.held),
        (3, State::CancelledByPatient, true)
    );
    assert_eq!(a.cancelled_at.unwrap().to_string(), "2027-06-15T08:00:00Z");
    let history = fx.store.appointment_history(&id).unwrap();
    let days: Vec<_> = history.iter().map(|v| (v.version, v.data.day)).collect();
    assert_eq!(days, [(1, DAY), (2, next), (3, next)]);
    assert_eq!(fx.store.appointment("gibt-es-nicht").unwrap(), None);
    fx.assert_chain();
}

/// Two windows with the same appointment: the second one must not undo what
/// the first one saved.
#[test]
fn a_change_from_an_old_version_is_refused() {
    let mut fx = setup();
    let id = fx.book(DAY);
    let old = fx.get(&id);
    fx.change(&id, |a| a.data.note = "neu".into()).unwrap();
    let events = fx.events();
    let e = fx.store.change_appointments(fx.user, &[old]).unwrap_err();
    assert_eq!(e.to_string(), "Der Termin wurde inzwischen geändert.");
    assert_eq!(
        (fx.get(&id).data.note.as_str(), fx.events()),
        ("neu", events)
    );
}

#[test]
fn a_range_shows_only_what_counts() {
    let mut fx = setup();
    let next = date(2027, 6, 16);
    let early = fx.book(DAY);
    let moved = fx.book(DAY);
    fx.change(&moved, |a| a.data.day = next).unwrap();
    let mistake = fx.book(DAY);
    fx.change(&mistake, |a| a.state = State::Withdrawn).unwrap();
    let blocked = fx.book_for(&NewAttendee::Nobody, DAY);
    let cancelled = fx.book(next);
    fx.change(&cancelled, |a| a.state = State::CancelledByPractice)
        .unwrap();

    let ids = |from, to| -> Vec<String> {
        let found = fx.store.appointments(from, to).unwrap();
        found.into_iter().map(|a| a.id).collect()
    };
    assert_eq!(
        ids(DAY, DAY),
        [early.clone(), blocked.clone()],
        "not where it was"
    );
    assert_eq!(
        ids(DAY, next),
        [early.clone(), blocked, moved.clone(), cancelled.clone()]
    );
    assert_eq!(ids(date(2027, 6, 17), date(2027, 6, 30)), [""; 0]);

    let taken: Vec<_> = fx.store.bookings(DAY, next).unwrap();
    let mut taken: Vec<_> = taken.into_iter().map(|b| b.id).collect();
    taken.sort();
    let mut expected = [ids(DAY, DAY), vec![moved.clone()]].concat();
    expected.sort();
    assert_eq!(taken, expected, "what was cancelled leaves room");

    let one = |day| DayCount {
        day,
        appointments: 1,
    };
    let counts = fx.store.appointment_counts(DAY, next).unwrap();
    assert_eq!(
        counts,
        [one(DAY), one(next)],
        "no blocked time, none cancelled"
    );
    let own = fx.store.patient_appointments(fx.patient).unwrap();
    let own: Vec<_> = own.into_iter().map(|a| a.id).collect();
    assert_eq!(own, [early, moved, cancelled]);
}

#[test]
fn a_series_is_booked_as_a_whole_or_not_at_all() {
    let mut fx = setup();
    let who = NewAttendee::Patient(fx.patient);
    let all: Vec<_> = (0..3i64)
        .map(|w| fx.data(DAY.checked_add(w.weeks()).unwrap(), 600))
        .collect();
    let ids = fx.store.book_appointments(fx.user, &who, &all).unwrap();
    let series = fx.get(&ids[0]).series;
    assert!(series.is_some());
    assert!(ids.iter().all(|id| fx.get(id).series == series));

    // The last one fails: nothing of it stays, not even the new person.
    let mut broken = all.clone();
    broken[2].person = "gibt-es-nicht".into();
    let before = (fx.count("appointment_version"), fx.events());
    let e = fx
        .store
        .book_appointments(fx.user, &contact("Neu"), &broken);
    assert!(matches!(e, Err(StoreError::Invalid(_))));
    assert_eq!((fx.count("appointment_version"), fx.events()), before);
    assert_eq!(fx.count("appointment_contact"), 0);

    for n in [0, 53] {
        let many = vec![fx.data(DAY, 600); n];
        assert!(fx.store.book_appointments(fx.user, &who, &many).is_err());
    }
    // The same for changes.
    let mut changed: Vec<_> = ids.iter().map(|id| fx.get(id)).collect();
    changed[0].data.note = "x".into();
    changed[2].data.note = "x".repeat(201);
    assert!(fx.store.change_appointments(fx.user, &changed).is_err());
    assert_eq!(fx.get(&ids[0]).version, 1);
}

/// REQ-CAL-5, REQ-CAL-4: every date is an appointment of its own, with a
/// version row and an event in the audit chain.
#[test]
fn every_date_of_a_series_has_its_own_version_and_event() {
    let mut fx = setup();
    let who = NewAttendee::Patient(fx.patient);
    let all: Vec<_> = (0..52i64)
        .map(|w| fx.data(DAY.checked_add(w.weeks()).unwrap(), 600))
        .collect();
    let before = (fx.count("appointment_version"), fx.events());
    let ids = fx.store.book_appointments(fx.user, &who, &all).unwrap();
    assert_eq!(ids.len(), 52);
    assert_eq!(fx.count("appointment_version") - before.0, 52);
    assert_eq!(fx.events() - before.1, 52, "one event each");
    fx.assert_chain();

    let series = fx.get(&ids[0]).series.unwrap();
    let found = fx.store.series_appointments(&series).unwrap();
    assert_eq!(
        found.iter().map(|a| &a.id).collect::<Vec<_>>(),
        ids.iter().collect::<Vec<_>>()
    );
    // Only the newest version of each, and not what was booked by mistake.
    fx.change(&ids[1], |a| a.data.note = "x".into()).unwrap();
    fx.change(&ids[2], |a| a.state = State::Withdrawn).unwrap();
    let found = fx.store.series_appointments(&series).unwrap();
    assert_eq!(found.len(), 51);
    assert_eq!((found[1].version, found[1].data.note.as_str()), (2, "x"));
    assert!(found.iter().all(|a| a.id != ids[2]));
    assert_eq!(fx.store.series_appointments("gibt-es-nicht").unwrap(), []);
    fx.assert_chain();

    // A failure in the middle takes back the dates before it.
    let mut broken = all.clone();
    broken[25].person = "gibt-es-nicht".into();
    let before = (fx.count("appointment_version"), fx.events());
    assert!(fx.store.book_appointments(fx.user, &who, &broken).is_err());
    assert_eq!((fx.count("appointment_version"), fx.events()), before);
    fx.assert_chain();
}

#[test]
fn wrong_input_is_refused() {
    let mut fx = setup();
    let who = NewAttendee::Patient(fx.patient);
    let room = fx.room.clone();
    let mut book = |who: &NewAttendee, f: &dyn Fn(&mut AppointmentData)| {
        let mut data = fx.data(DAY, 600);
        f(&mut data);
        fx.store.book_appointments(fx.user, who, &[data]).is_ok()
    };
    assert!(book(&who, &|d| d.note = "ü".repeat(200)));
    assert!(!book(&who, &|d| d.note = "ü".repeat(201)));
    assert!(!book(&who, &|d| d.title = "ü".repeat(101)));
    assert!(
        !book(&who, &|d| d.person.clone_from(&room)),
        "a room is nobody"
    );
    assert!(!book(&who, &|d| d.room = Some(d.person.clone())), "no room");
    assert!(!book(&who, &|d| d.type_id = Some("x".into())));
    assert!(!book(&NewAttendee::Patient(PatientId::new()), &|_| ()));
    assert!(!book(&NewAttendee::Contact("x".into()), &|_| ()));
    assert!(!book(&contact("  "), &|_| ()));
    assert!(!book(&contact(&"ü".repeat(101)), &|_| ()));
}

/// Who left keeps the appointments there are, but gets no new ones.
#[test]
fn someone_out_of_use_is_not_offered_any_more() {
    let mut fx = setup();
    let id = fx.book(DAY);
    let gone = ResourceData {
        active: false,
        ..resource(ResourceKind::Person, "Erika")
    };
    let person = fx.person.clone();
    fx.store
        .save_calendar_resource(fx.user, Some(&person), &gone)
        .unwrap();
    fx.change(&id, |a| a.data.note = "Rückruf".into()).unwrap();
    let data = fx.data(DAY, 600);
    let who = NewAttendee::Patient(fx.patient);
    assert!(fx.store.book_appointments(fx.user, &who, &[data]).is_err());
}

// --- Persons without a record ------------------------------------------------

#[test]
fn req_cal_8_someone_without_a_record_becomes_a_patient() {
    let mut fx = setup();
    let first = fx.book_for(&contact(" Neu "), DAY);
    let Attendee::Contact(c) = fx.get(&first).attendee else {
        panic!("no contact")
    };
    assert_eq!(
        (c.data.name.as_str(), c.data.phone.as_str()),
        ("Neu", "030 1234")
    );
    let mistake = fx.book_for(&NewAttendee::Contact(c.id.clone()), DAY);
    fx.change(&mistake, |a| a.state = State::Withdrawn).unwrap();
    assert_eq!(fx.store.contacts().unwrap(), std::slice::from_ref(&c));
    let own = fx.store.contact_appointments(&c.id).unwrap();
    assert_eq!(own.len(), 2, "also the one booked by mistake");

    let right = ContactData {
        name: "Neumann".into(),
        phone: String::new(),
    };
    fx.store.save_contact(fx.user, &c.id, &right).unwrap();
    let events = fx.events();
    fx.store.save_contact(fx.user, &c.id, &right).unwrap();
    assert_eq!(fx.events(), events, "nothing changed");
    assert_eq!(fx.store.contact(&c.id).unwrap().unwrap().data, right);

    let stranger = PatientId::new();
    assert!(
        fx.store
            .contact_to_patient(fx.user, &c.id, stranger)
            .is_err()
    );
    let moved = fx.store.contact_to_patient(fx.user, &c.id, fx.patient);
    assert_eq!(moved.unwrap(), 2, "also the one booked by mistake");
    assert!(matches!(fx.get(&first).attendee, Attendee::Patient(p) if p.id == fx.patient));
    assert_eq!(fx.store.contacts().unwrap(), []);
    let again = fx.store.contact_to_patient(fx.user, &c.id, fx.patient);
    assert!(again.is_err());
    fx.assert_chain();
}

// --- The database itself -----------------------------------------------------

/// What the program refuses, the database refuses too.
#[test]
fn the_database_enforces_the_rules_itself() {
    let mut fx = setup();
    let id = fx.book(DAY);
    let with_contact = fx.book_for(&contact("Neu"), DAY);
    let hours = fx.hours(DAY, 480);
    fx.store.set_work_hours(fx.user, &hours).unwrap();
    let other = fx
        .store
        .create_patient(fx.user, &MasterData::new("Andere", "Eva", date(1980, 1, 1)))
        .unwrap()
        .id;
    let conn = fx.store.conn();
    for sql in [
        "UPDATE appointment_version SET note = 'x'",
        "DELETE FROM appointment_version",
        "UPDATE work_schedule SET valid_from = '2000-01-01'",
        "UPDATE work_slot SET end_min = 1000",
        "DELETE FROM calendar_resource",
        "UPDATE calendar_resource SET kind = 'room', user_id = NULL WHERE kind = 'person'",
        "INSERT INTO work_slot SELECT schedule_id, weekday, 500, 510 FROM work_slot",
        "INSERT INTO work_schedule SELECT 'x', resource_id, valid_from, 'x', author_id FROM work_schedule",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }

    // A second version that differs in one column.
    let next = |id: &str, column: &str, value: &dyn rusqlite::ToSql| {
        let columns = "appointment_id, version, series_id, patient_id, contact_id, person_id, \
             room_id, day, start_min, duration_min, type_id, title, note, status, notice_at, \
             hold, valid_from, author_id";
        let values = columns
            .replace("version", "version + 1")
            .replace(column, "?2");
        conn.execute_batch("SAVEPOINT s").unwrap();
        let sql = format!(
            "INSERT INTO appointment_version ({columns}) SELECT {values} \
             FROM appointment_version WHERE appointment_id = ?1"
        );
        let ok = conn.execute(&sql, params![id, value]).is_ok();
        conn.execute_batch("ROLLBACK TO s; RELEASE s").unwrap();
        ok
    };
    let ok = [
        ("note", "x"),
        ("status", "arrived"),
        ("status", "withdrawn"),
    ];
    for (column, value) in ok {
        assert!(next(&id, column, &value), "{column} {value}");
    }
    let nothing = rusqlite::types::Null;
    assert!(!next(&id, "version + 1", &3), "a gap");
    assert!(!next(&id, "status", &"egal"));
    assert!(!next(&id, "hold", &1), "only for missed ones");
    assert!(
        !next(&id, "notice_at", &"2027-01-01T00:00:00Z"),
        "not cancelled"
    );
    assert!(!next(&id, "duration_min", &841), "past midnight");
    assert!(!next(&id, "person_id", &fx.room));
    assert!(!next(&id, "room_id", &fx.person));
    assert!(
        !next(&id, "patient_id", &other.to_string()),
        "somebody else"
    );
    assert!(!next(&id, "patient_id", &nothing), "nobody");
    assert!(!next(&with_contact, "contact_id", &nothing));
    assert!(
        !next(&with_contact, "patient_id", &other.to_string()),
        "both"
    );
}

#[test]
fn a_changed_appointment_is_noticed() {
    let mut fx = setup();
    fx.book(DAY);
    fx.assert_chain();
    let conn = fx.store.conn();
    conn.execute_batch(
        "DROP TRIGGER appointment_version_no_update; \
         UPDATE appointment_version SET status = 'missed';",
    )
    .unwrap();
    assert!(!fx.store.verify_chain(None).unwrap().is_ok());
}

/// Rows that belong to another one are part of its snapshot.
#[test]
fn changed_hours_and_services_are_noticed() {
    for tamper in [
        "DROP TRIGGER work_slot_no_update; UPDATE work_slot SET start_min = 0;",
        "UPDATE appointment_type_service SET quantity = 9;",
    ] {
        let mut fx = setup();
        let hours = fx.hours(DAY, 480);
        fx.store.set_work_hours(fx.user, &hours).unwrap();
        let service = fx
            .store
            .save_service(fx.user, None, &service_data())
            .unwrap()
            .id;
        let kind = type_data(
            "Erstgespräch",
            vec![TypeService {
                service_id: service,
                quantity: 1,
            }],
        );
        fx.store
            .save_appointment_type(fx.user, None, &kind)
            .unwrap();
        fx.assert_chain();
        fx.store.conn().execute_batch(tamper).unwrap();
        assert!(!fx.store.verify_chain(None).unwrap().is_ok(), "{tamper}");
    }
}

// --- Settings ----------------------------------------------------------------

fn type_data(title: &str, services: Vec<TypeService>) -> AppointmentTypeData {
    AppointmentTypeData {
        title: title.into(),
        minutes: 90,
        colour: 3,
        active: true,
        services,
    }
}

#[test]
fn practitioners_and_rooms() {
    let mut fx = setup();
    let save = |fx: &mut Fx, id: Option<&str>, d: &ResourceData| {
        fx.store.save_calendar_resource(fx.user, id, d)
    };
    let mut erika = resource(ResourceKind::Person, "Erika");
    assert!(save(&mut fx, None, &erika).is_err(), "twice");
    assert!(save(&mut fx, None, &resource(ResourceKind::Person, " ")).is_err());
    let mut wrong = resource(ResourceKind::Person, "Tom");
    wrong.colour = 8;
    assert!(save(&mut fx, None, &wrong).is_err());
    let mut room = resource(ResourceKind::Room, "Raum 2");
    room.user = Some(fx.user);
    assert!(save(&mut fx, None, &room).is_err());

    erika.user = Some(fx.user);
    let person = fx.person.clone();
    save(&mut fx, Some(&person), &erika).unwrap();
    let mut tom = resource(ResourceKind::Person, "Tom");
    tom.user = Some(fx.user);
    assert!(
        save(&mut fx, None, &tom).is_err(),
        "one account, one person"
    );
    tom.user = None;
    let tom = save(&mut fx, None, &tom).unwrap();
    assert!(save(&mut fx, Some(&person), &resource(ResourceKind::Room, "E")).is_err());
    let events = fx.events();
    save(&mut fx, Some(&person), &erika).unwrap();
    assert_eq!(fx.events(), events, "nothing changed");

    let names = |fx: &Fx| -> Vec<String> {
        let all = fx.store.calendar_resources().unwrap();
        all.into_iter().map(|r| r.data.name).collect()
    };
    assert_eq!(names(&fx), ["Erika", "Tom", "Raum 1"]);
    fx.store.order_calendar_resources(fx.user, &[tom]).unwrap();
    assert_eq!(names(&fx), ["Tom", "Erika", "Raum 1"]);
    fx.assert_chain();
}

fn service_data() -> ServiceData {
    ServiceData {
        number: String::new(),
        title: "Anamnese".into(),
        fee: Cents(5000),
        vat: VatKind::Healing,
        active: true,
    }
}

#[test]
fn types_with_their_services() {
    let mut fx = setup();
    let service = fx
        .store
        .save_service(fx.user, None, &service_data())
        .unwrap()
        .id;
    let with = |service_id: &str, quantity| {
        type_data(
            "Erstgespräch",
            vec![TypeService {
                service_id: service_id.into(),
                quantity,
            }],
        )
    };
    let save = |fx: &mut Fx, id: Option<&str>, d: &AppointmentTypeData| {
        fx.store.save_appointment_type(fx.user, id, d)
    };
    let first = with(&service, 1);
    let id = save(&mut fx, None, &first).unwrap();
    assert!(save(&mut fx, None, &first).is_err(), "twice");
    assert!(save(&mut fx, None, &type_data("", vec![])).is_err());
    assert!(save(&mut fx, Some(&id), &with("gibt-es-nicht", 1)).is_err());
    assert!(save(&mut fx, Some(&id), &with(&service, 0)).is_err());
    assert!(save(&mut fx, Some("x"), &type_data("X", vec![])).is_err());
    let mut short = type_data("Kurz", vec![]);
    short.minutes = 4;
    assert!(save(&mut fx, None, &short).is_err());
    assert_eq!(fx.store.appointment_types().unwrap()[0].data, first);

    // Appointments keep the name they were booked with.
    let mut data = fx.data(DAY, 600);
    data.type_id = Some(id.clone());
    data.title = "Erstgespräch".into();
    let who = NewAttendee::Patient(fx.patient);
    let booked = fx.store.book_appointments(fx.user, &who, &[data]).unwrap();
    save(&mut fx, Some(&id), &type_data("Anamnese", vec![])).unwrap();
    assert_eq!(fx.get(&booked[0]).data.title, "Erstgespräch");
    assert_eq!(fx.store.appointment_types().unwrap()[0].data.services, []);
    fx.assert_chain();
}

#[test]
fn working_hours_are_replaced_as_a_set() {
    let mut fx = setup();
    let old = fx.hours(DAY, 480);
    let later = fx.hours(date(2027, 9, 1), 600);
    fx.store.set_work_hours(fx.user, &old).unwrap();
    fx.store.set_work_hours(fx.user, &later).unwrap();
    let practice = WorkHours {
        resource: None,
        ..old.clone()
    };
    fx.store.set_work_hours(fx.user, &practice).unwrap();
    fx.store.set_work_hours(fx.user, &practice).unwrap();
    let new = fx.hours(DAY, 540);
    fx.store.set_work_hours(fx.user, &new).unwrap();
    let mut found = fx.store.work_hours().unwrap();
    found.sort_by_key(|h| (h.valid_from, h.resource.is_some()));
    assert_eq!(found, [practice, new.clone(), later.clone()]);

    let mut twice = new.clone();
    twice.slots.extend(new.slots.clone());
    assert!(fx.store.set_work_hours(fx.user, &twice).is_err());
    let mut unknown = new;
    unknown.resource = Some("x".into());
    assert!(fx.store.set_work_hours(fx.user, &unknown).is_err());

    let person = fx.person.clone();
    let delete = |fx: &mut Fx, day| fx.store.delete_work_hours(fx.user, Some(&person), day);
    delete(&mut fx, DAY).unwrap();
    assert!(delete(&mut fx, DAY).is_err(), "already gone");
    assert_eq!(fx.store.work_hours().unwrap().len(), 2);
    fx.assert_chain();
}

#[test]
fn absences() {
    let mut fx = setup();
    let mut a = Absence {
        resource: Some(fx.person.clone()),
        from: DAY,
        to: date(2027, 6, 20),
        time: None,
    };
    let id = fx.store.save_absence(fx.user, None, &a).unwrap();
    let found = |fx: &Fx, from, to| fx.store.absences(from, to).unwrap();
    assert_eq!(
        found(&fx, date(2027, 6, 20), date(2027, 7, 1))[0].absence,
        a
    );
    assert_eq!(found(&fx, date(2027, 6, 1), DAY).len(), 1);
    assert_eq!(found(&fx, date(2027, 6, 21), date(2027, 7, 1)), []);
    a.resource = None;
    a.time = TimeRange::new(600, 660);
    fx.store.save_absence(fx.user, Some(&id), &a).unwrap();
    assert_eq!(found(&fx, DAY, DAY)[0].absence, a);
    assert!(fx.store.save_absence(fx.user, Some("x"), &a).is_err());
    a.to = date(2027, 6, 14);
    assert!(fx.store.save_absence(fx.user, None, &a).is_err());
    fx.store.delete_absence(fx.user, &id).unwrap();
    assert!(fx.store.delete_absence(fx.user, &id).is_err());
    assert_eq!(fx.count("absence"), 0);
    fx.assert_chain();
}

// --- Automatic deletion (REQ-CAL-7) ------------------------------------------

const CUTOFF: Date = date(2027, 6, 1);
const CLAIMS: Date = date(2024, 1, 1);

#[test]
fn req_cal_7_old_appointments_go_with_every_version() {
    let mut fx = setup();
    let old = fx.book(date(2027, 5, 31));
    fx.change(&old, |a| a.data.note = NEEDLE.into()).unwrap();
    let first_kept = fx.book(CUTOFF);
    let moved = fx.book(date(2027, 1, 1));
    fx.change(&moved, |a| a.data.day = DAY).unwrap();
    let missed = |fx: &mut Fx, day| {
        let id = fx.book(day);
        fx.change(&id, |a| {
            a.state = State::Missed;
            a.held = true;
        })
        .unwrap();
        id
    };
    let claim = missed(&mut fx, date(2024, 1, 1));
    let old_claim = missed(&mut fx, date(2023, 12, 31));
    let person = fx.book_for(&contact(NEEDLE), date(2027, 5, 1));
    assert!(fx.readable(NEEDLE));

    assert_eq!(fx.store.count_deletable(CUTOFF, CLAIMS).unwrap(), 3);
    let report = fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).unwrap();
    assert_eq!((report.appointments, report.contacts), (3, 1));
    for (id, there) in [
        (&old, false),
        (&first_kept, true),
        (&moved, true),
        (&claim, true),
        (&old_claim, false),
        (&person, false),
    ] {
        assert_eq!(fx.store.appointment(id).unwrap().is_some(), there);
    }
    assert_eq!(fx.store.appointment_history(&moved).unwrap().len(), 2);
    assert_eq!(fx.store.contacts().unwrap(), []);
    assert!(!fx.readable(NEEDLE), "nothing of it is left");
    assert_eq!(fx.count("purge_guard"), 0);
    fx.assert_chain();

    let again = fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).unwrap();
    assert_eq!(again, CleanUpReport::default());
}

/// A person stays as long as one appointment refers to them.
#[test]
fn a_person_goes_with_the_last_appointment() {
    let mut fx = setup();
    let first = fx.book_for(&contact("Neu"), date(2027, 5, 1));
    let Attendee::Contact(c) = fx.get(&first).attendee else {
        panic!("no contact")
    };
    fx.book_for(&NewAttendee::Contact(c.id.clone()), DAY);
    let report = fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).unwrap();
    assert_eq!((report.appointments, report.contacts), (1, 0));
    assert!(fx.store.contact(&c.id).unwrap().is_some());
}

#[test]
fn old_absences_and_replaced_hours_go_too() {
    let mut fx = setup();
    let absence = |to| Absence {
        resource: None,
        from: date(2027, 5, 1),
        to,
        time: None,
    };
    for to in [date(2027, 5, 31), CUTOFF] {
        fx.store.save_absence(fx.user, None, &absence(to)).unwrap();
    }
    // The set of February still holds on the first day that is kept.
    let days = [date(2027, 1, 1), date(2027, 2, 1), date(2027, 6, 2)];
    for day in days {
        let own = fx.hours(day, 480);
        fx.store.set_work_hours(fx.user, &own).unwrap();
    }
    let practice = WorkHours {
        resource: None,
        ..fx.hours(date(2020, 1, 1), 480)
    };
    fx.store.set_work_hours(fx.user, &practice).unwrap();

    let report = fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).unwrap();
    assert_eq!((report.absences, report.work_hours), (1, 1));
    let left: Vec<_> = fx.store.work_hours().unwrap();
    let left: Vec<_> = left.iter().map(|h| h.valid_from).collect();
    assert_eq!(left, [date(2020, 1, 1), days[1], days[2]]);
    fx.assert_chain();
}

/// Fails after the first deletion: everything must still be there, and the run
/// must not count.
#[test]
fn a_failed_deletion_leaves_everything() {
    let mut fx = setup();
    fx.book(date(2027, 1, 1));
    fx.book_for(&contact("Neu"), date(2027, 1, 2));
    fx.store
        .conn()
        .execute_batch(
            "CREATE TRIGGER fail BEFORE DELETE ON appointment_contact \
             BEGIN SELECT RAISE(ABORT, 'power cut'); END;",
        )
        .unwrap();
    let before = fx.events();
    assert!(fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).is_err());
    assert_eq!(fx.count("appointment_version"), 2);
    assert_eq!((fx.events(), fx.count("purge_guard")), (before, 0));
    assert_eq!(fx.store.last_clean_up().unwrap(), None);
    fx.assert_chain();
}

#[test]
fn the_last_run_is_remembered() {
    let mut fx = setup();
    assert_eq!(fx.store.last_clean_up().unwrap(), None);
    fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).unwrap();
    assert_eq!(fx.store.last_clean_up().unwrap(), Some(DAY));
    // The newest entry counts, not the latest day: the clock was put back.
    let back = date(2027, 6, 1);
    fx.store.note_clean_up(Some(fx.user), back).unwrap();
    assert_eq!(fx.store.last_clean_up().unwrap(), Some(back));
    fx.assert_chain();
}

/// The daily run alone is no reason for a new backup every day, but a deletion
/// is one: otherwise the old backups would keep what is gone.
#[test]
fn a_run_that_deletes_nothing_is_no_change() {
    let mut fx = setup();
    let target = fx.dir.root().join("sicherung");
    fs::create_dir(&target).unwrap();
    fx.book(date(2027, 1, 1));
    let backup = |fx: &mut Fx| {
        let job = fx
            .store
            .prepare_backup(None, &target, &openprax_store::job::Cancel::default())
            .unwrap();
        job.run_if_changed().unwrap().is_some()
    };
    assert!(backup(&mut fx));
    fx.store.clean_up_calendar(CLAIMS, CLAIMS, DAY).unwrap();
    assert!(!backup(&mut fx));
    fx.store.clean_up_calendar(CUTOFF, CLAIMS, DAY).unwrap();
    assert!(backup(&mut fx));
}

// --- Deletion and retention of the record ------------------------------------

#[test]
fn appointments_do_not_move_the_retention() {
    let mut fx = setup();
    let end = Some(date(2012, 5, 31));
    let before = fx
        .store
        .set_treatment_end(fx.user, fx.patient, end)
        .unwrap();
    fx.book(today());
    let after = fx
        .store
        .set_treatment_end(fx.user, fx.patient, end)
        .unwrap();
    assert_eq!(before.retain_until, after.retain_until);
    assert_eq!(fx.store.retention(fx.patient).unwrap(), Some(after));
}

#[test]
fn deleting_a_record_deletes_its_appointments() {
    let mut fx = setup();
    let id = fx.book_for(&contact(NEEDLE), date(2020, 3, 2));
    let Attendee::Contact(c) = fx.get(&id).attendee else {
        panic!("no contact")
    };
    fx.store
        .contact_to_patient(fx.user, &c.id, fx.patient)
        .unwrap();
    fx.change(&id, |a| a.state = State::Missed).unwrap();
    let other = fx.book_for(&contact("Andere"), date(2020, 3, 2));
    let blocked = fx.book_for(&NewAttendee::Nobody, DAY);
    let coming = fx.book(today());

    let end = Some(date(2012, 5, 31));
    fx.store
        .set_treatment_end(fx.user, fx.patient, end)
        .unwrap();
    let purge = |fx: &mut Fx| fx.store.purge_patient(fx.user, fx.patient, today());
    let e = purge(&mut fx).unwrap_err().to_string();
    assert!(e.contains("Termine zuerst absagen"), "{e}");
    fx.change(&coming, |a| a.state = State::CancelledByPractice)
        .unwrap();
    fx.change(&id, |a| a.held = true).unwrap();
    let e = purge(&mut fx).unwrap_err().to_string();
    assert!(e.contains("Forderung"), "{e}");
    fx.change(&id, |a| a.held = false).unwrap();

    let purged = purge(&mut fx).unwrap();
    assert_eq!(purged.patient_no, 1);
    for (id, there) in [
        (&id, false),
        (&coming, false),
        (&other, true),
        (&blocked, true),
    ] {
        assert_eq!(fx.store.appointment(id).unwrap().is_some(), there);
    }
    assert_eq!(fx.store.contacts().unwrap().len(), 1);
    assert!(!fx.readable(NEEDLE));
    assert_eq!(fx.count("purge_guard"), 0);
    let who = NewAttendee::Patient(fx.patient);
    let data = fx.data(DAY, 600);
    assert!(fx.store.book_appointments(fx.user, &who, &[data]).is_err());
    fx.assert_chain();
}

// --- Art. 15 export ----------------------------------------------------------

#[test]
fn req_cal_9_the_export_has_every_version() {
    let mut fx = setup();
    let id = fx.book_for(&contact("Neu"), DAY);
    let Attendee::Contact(c) = fx.get(&id).attendee else {
        panic!("no contact")
    };
    fx.store
        .contact_to_patient(fx.user, &c.id, fx.patient)
        .unwrap();
    fx.change(&id, |a| {
        a.state = State::CancelledByPatient;
        a.cancelled_at = Some("2027-06-15T08:00:00Z".parse().unwrap());
        a.held = true;
    })
    .unwrap();
    fx.book_for(&contact("Andere"), DAY);
    let earlier = fx.book(date(2027, 6, 1));
    fx.change(&earlier, |a| a.state = State::Withdrawn).unwrap();

    let export = fx.store.patient_export(fx.patient, "Erika").unwrap();
    let all = export.unwrap().appointments;
    let ids: Vec<_> = all.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, [earlier.as_str(), &id]);
    let v = &all[1].versions;
    assert_eq!(v.len(), 3);
    assert_eq!(v[0].contact.as_ref().unwrap().name, "Neu");
    assert!(v[1].contact.is_none() && !v[1].kept_for_claim);
    assert_eq!(
        (v[2].day.as_str(), v[2].start.as_str()),
        ("2027-06-15", "10:00")
    );
    assert_eq!((v[2].minutes, v[2].kept_for_claim), (60, true));
    assert_eq!(v[2].practitioner, "Erika");
    assert_eq!(v[2].room.as_deref(), Some("Raum 1"));
    assert_eq!(v[2].state, "cancelled_patient");
    assert_eq!(v[2].cancelled_at.as_deref(), Some("2027-06-15T08:00:00Z"));
}

// --- Query plans -------------------------------------------------------------

/// With years of appointments nothing may read the whole table.
#[test]
fn reading_uses_the_indexes() {
    let fx = setup();
    let newest = "NOT EXISTS (SELECT 1 FROM appointment_version n \
         WHERE n.appointment_id = v.appointment_id AND n.version > v.version)";
    let from = "SELECT 1 FROM appointment_version v WHERE";
    for (sql, index) in [
        (
            format!("{from} v.day BETWEEN 'a' AND 'b' AND {newest}"),
            "appointment_day",
        ),
        (
            format!("{from} v.series_id = 'x' AND v.status <> 'withdrawn' AND {newest}"),
            "appointment_series",
        ),
        (
            format!("{from} v.patient_id = 'x' AND {newest}"),
            "appointment_patient",
        ),
        (
            format!("{from} v.contact_id = 'x' AND {newest}"),
            "appointment_contact_ref",
        ),
        (
            format!("{from} v.day < 'a' AND (v.hold = 0 OR v.day < 'b') AND {newest}"),
            "appointment_day",
        ),
        (
            "SELECT row_id FROM audit_event WHERE tbl = 'x' ORDER BY +seq DESC LIMIT 1".into(),
            "audit_event",
        ),
    ] {
        let mut stmt = fx
            .store
            .conn()
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map([], |r| r.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(plan.iter().any(|l| l.contains(index)), "{sql}: {plan:?}");
        assert!(
            plan.iter().all(|l| !l.starts_with("SCAN")),
            "{sql}: {plan:?}"
        );
    }
}

/// Whoever has not been here for years but is expected counts as active, in
/// every way to look at it. Nothing of the appointment stays in the status.
#[test]
fn a_coming_appointment_makes_active_and_leaves_no_trace() {
    use PatientStatus::{Aktiv, Inaktiv, Verstorben};
    let mut fx = setup();
    let long_ago = Some("2024-05-03T10:00:00Z".parse().unwrap());
    fx.store
        .add_entry(fx.user, fx.patient, EntryKind::Verlauf, "da", long_ago)
        .unwrap();
    let on = |fx: &Fx, today: Date| {
        let (status, last) = fx.store.patient_status(fx.patient, today).unwrap().unwrap();
        assert_eq!(last, date(2024, 5, 3), "no visit yet");
        for (filter, of) in [
            (StatusFilter::Active, Aktiv),
            (StatusFilter::Inactive, Inaktiv),
            (StatusFilter::Deceased, Verstorben),
        ] {
            for order in [ListOrder::LastContact, ListOrder::Name] {
                let chosen = PatientList {
                    status: filter,
                    order,
                    today,
                };
                // The list, one name prefix, and the general search.
                for q in ["", "must", "muster 1970"] {
                    let query = PatientQuery::parse(q);
                    let found = fx
                        .store
                        .search_patients(&query, &chosen, 10, false)
                        .unwrap();
                    assert_eq!(found.total == 1, status == of, "{filter:?} „{q}“");
                    for hit in found.hits {
                        assert_eq!(hit.status(today), status, "„{q}“");
                    }
                }
            }
        }
        status
    };
    let before = date(2027, 6, 1);
    assert_eq!(on(&fx, before), Inaktiv);
    let id = fx.book(DAY);
    assert_eq!(on(&fx, before), Aktiv);
    assert_eq!(on(&fx, DAY), Aktiv, "the whole day");
    assert_eq!(on(&fx, DAY.tomorrow().unwrap()), Inaktiv, "it is over");

    // Called off, missed or booked by mistake: nobody is coming.
    for state in [
        State::CancelledByPatient,
        State::CancelledByPractice,
        State::Missed,
        State::Withdrawn,
    ] {
        fx.change(&id, |a| a.state = state).unwrap();
        assert_eq!(on(&fx, before), Inaktiv, "{state:?}");
        fx.change(&id, |a| a.state = State::Planned).unwrap();
        assert_eq!(on(&fx, before), Aktiv);
    }
    // Here today, but nothing written yet.
    fx.change(&id, |a| a.state = State::Done).unwrap();
    assert_eq!(on(&fx, DAY), Aktiv);
    fx.change(&id, |a| a.state = State::Planned).unwrap();
    // Only the newest version counts.
    fx.change(&id, |a| a.data.day = date(2027, 5, 31)).unwrap();
    assert_eq!(on(&fx, before), Inaktiv, "moved to the day before");
    fx.change(&id, |a| a.data.day = DAY).unwrap();

    fx.store.set_deceased(fx.user, fx.patient, true).unwrap();
    assert_eq!(on(&fx, before), Verstorben);
    fx.store.set_deceased(fx.user, fx.patient, false).unwrap();

    // An appointment of somebody without a record is nobody's here.
    let other = NewAttendee::NewContact(ContactData {
        name: "Beispiel, Eva".into(),
        phone: String::new(),
    });
    fx.book_for(&other, date(2027, 6, 16));
    assert_eq!(on(&fx, before), Aktiv);

    let after = date(2027, 12, 1);
    fx.store.clean_up_calendar(after, after, after).unwrap();
    assert_eq!(fx.count("appointment_version"), 0);
    assert_eq!(on(&fx, before), Inaktiv, "deleted without a trace");
}
