//! P5-07 to P5-09, P5-22: the calendar as the user interface calls it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use jiff::civil::{Date, Weekday, date};
use jiff::{Timestamp, ToSpan};
use openprax_app::caldav::{Answer, Call, Http};
use openprax_app::{
    AppError, AppointmentData, AppointmentRef, AppointmentTypeData, AppointmentView, CalendarLink,
    CalendarSettings, CleanUp, ContactData, DataDir, DayListOptions, NewAttendee, PerformedData,
    PracticeInfo, ResourceData, ResourceKind, Scope, ServiceData, ServiceProposal, Session,
    SetupRequest, Sight, TypeService, Unfinished, Who, setup_practice,
};
use openprax_crypto::KdfParams;
use openprax_domain::billing::VatKind;
use openprax_domain::calendar::{AppointmentState as State, PracticeZone, TimeRange};
use openprax_domain::holiday::State as Land;
use openprax_domain::patient::MasterData;
use openprax_domain::planning::{
    Absence, Booking, Conflict, DayPart, FreeSearch, WorkHours, WorkSlot,
};
use openprax_domain::{Cents, PatientId, Role};
use tempfile::TempDir;
use zeroize::Zeroizing;

const KDF: KdfParams = KdfParams::insecure_for_tests();
const PASSWORD: &str = "ein-langes-passwort";
/// A Tuesday, and the time at which most of these tests happen.
const DAY: Date = date(2027, 6, 15);

/// A time on the clock in Berlin.
fn at(day: Date, hour: i8, minute: i8) -> Timestamp {
    let zoned = day.at(hour, minute, 0, 0).in_tz("Europe/Berlin");
    zoned.unwrap().timestamp()
}

fn now() -> Timestamp {
    at(DAY, 8, 0)
}

struct Fx {
    tmp: TempDir,
    dir: DataDir,
    s: Session,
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
    let request = SetupRequest {
        practice: PracticeInfo {
            name: "Naturheilpraxis Test".into(),
            ..Default::default()
        },
        owner_login: "inhaber".into(),
        owner_name: "Erika".into(),
        owner_password: PASSWORD.into(),
    };
    let (mut s, _) = setup_practice(&dir, &request, KDF).unwrap();
    for (login, role) in [
        ("therapeut", Role::Therapeut),
        ("empfang", Role::Empfang),
        ("abrechnung", Role::Abrechnung),
    ] {
        s.create_user(login, login, role, PASSWORD).unwrap();
    }
    let patient = s
        .create_patient(&MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    let person = s
        .save_calendar_resource(None, &resource(ResourceKind::Person, "Erika"))
        .unwrap();
    let room = s
        .save_calendar_resource(None, &resource(ResourceKind::Room, "Raum 1"))
        .unwrap();
    Fx {
        tmp,
        dir,
        s,
        patient,
        person,
        room,
    }
}

impl Fx {
    /// Signs somebody else in; the data folder allows one session at a time.
    fn sign_in(self, login: &str) -> Self {
        let Fx {
            tmp,
            dir,
            s,
            patient,
            person,
            room,
        } = self;
        drop(s.lock());
        let s = Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
        Fx {
            tmp,
            dir,
            s,
            patient,
            person,
            room,
        }
    }

    fn data(&self, day: Date, start: u16) -> AppointmentData {
        AppointmentData {
            person: self.person.clone(),
            room: Some(self.room.clone()),
            day,
            time: TimeRange::lasting(start, 60).unwrap(),
            type_id: None,
            title: String::new(),
            note: String::new(),
        }
    }

    fn who(&self) -> NewAttendee {
        NewAttendee::Patient(self.patient)
    }

    fn try_book(&mut self, day: Date, start: u16) -> Result<String, AppError> {
        let (who, data) = (self.who(), self.data(day, start));
        let ids = self.s.book_appointments(&who, &[data], now())?;
        Ok(ids[0].clone())
    }

    fn book(&mut self, day: Date, start: u16) -> String {
        self.try_book(day, start).unwrap()
    }

    fn get(&self, id: &str) -> AppointmentView {
        let view = self.s.calendar(date(2024, 1, 1), date(2030, 1, 1), now());
        let all = view.unwrap().appointments;
        all.into_iter().find(|a| a.id == id).unwrap()
    }

    fn set(&mut self, id: &str, next: State, cancelled: Option<Timestamp>) -> Result<(), AppError> {
        let r = self.get(id).reference();
        self.s.set_appointment_state(&[r], next, cancelled, now())
    }

    fn change(&mut self, id: &str, f: impl FnOnce(&mut AppointmentData)) -> Result<(), AppError> {
        let a = self.get(id);
        let mut data = a.data.clone();
        f(&mut data);
        self.s.change_appointments(&[(a.reference(), data)], now())
    }

    fn conflicts(&self, data: AppointmentData) -> Vec<String> {
        let hints = self.s.check_appointments(&self.who(), &[data], &[]);
        let hints = hints.unwrap().remove(0);
        hints.conflicts.iter().map(ToString::to_string).collect()
    }

    fn hours(resource: Option<&str>, slots: &[(u16, u16)]) -> WorkHours {
        let days = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
        ];
        WorkHours {
            resource: resource.map(Into::into),
            valid_from: date(2027, 1, 1),
            slots: days
                .into_iter()
                .flat_map(|weekday| {
                    slots.iter().map(move |&(start, end)| WorkSlot {
                        weekday,
                        time: TimeRange::new(start, end).unwrap(),
                    })
                })
                .collect(),
        }
    }

    fn absence(resource: Option<&str>, day: Date) -> Absence {
        Absence {
            resource: resource.map(Into::into),
            from: day,
            to: day,
            time: None,
        }
    }

    fn search(&self) -> FreeSearch {
        FreeSearch {
            person: self.person.clone(),
            room: None,
            minutes: 60,
            weekdays: Vec::new(),
            part: DayPart::Any,
            from: (DAY, 0),
            until: date(2027, 12, 31),
            grid: 15,
            limit: 3,
        }
    }

    fn assert_chain(&self) {
        let (chain, problems) = self.s.verify(None).unwrap();
        assert!(
            chain.is_ok() && problems.is_empty(),
            "{chain:?} {problems:?}"
        );
    }

    /// The newest lines of the access log. Needs the Inhaber.
    fn log(&mut self, lines: usize) -> Vec<String> {
        let log = self.s.access_log(None, None, lines + 1).unwrap();
        // Looking at it is logged as well.
        log.into_iter().skip(1).map(|l| l.action).collect()
    }
}

fn contact(name: &str) -> NewAttendee {
    NewAttendee::NewContact(ContactData {
        name: name.into(),
        phone: "030 1234".into(),
    })
}

fn message<T>(r: Result<T, AppError>) -> String {
    match r {
        Ok(_) => panic!("must be refused"),
        Err(e) => e.to_string(),
    }
}

fn forbidden<T>(r: &Result<T, AppError>) -> bool {
    matches!(r, Err(AppError::Forbidden))
}

// --- Rights (REQ-CAL-9) ------------------------------------------------------

/// Which of these a role may not do. Everything that is allowed must fail
/// for another reason or succeed, but never with „Forbidden“.
fn refused(fx: &mut Fx, id: &str) -> Vec<&'static str> {
    let (who, data) = (fx.who(), fx.data(DAY, 900));
    let r = AppointmentRef {
        id: id.into(),
        version: 99,
    };
    let settings = CalendarSettings::default();
    let kind = AppointmentTypeData {
        title: String::new(),
        minutes: 60,
        colour: 0,
        active: true,
        services: vec![],
    };
    let hours = Fx::hours(None, &[]);
    let absence = Fx::absence(None, DAY);
    let name = ContactData::default();
    let (patient, search) = (fx.patient, fx.search());
    let person = fx.person.clone();
    let s = &mut fx.s;
    let states = [State::Arrived];
    let checks = [
        // Reading
        ("calendar", forbidden(&s.calendar(DAY, DAY, now()))),
        ("overview", forbidden(&s.calendar_overview(DAY, DAY))),
        ("settings", forbidden(&s.calendar_settings())),
        ("resources", forbidden(&s.calendar_resources())),
        ("types", forbidden(&s.appointment_types())),
        ("hours", forbidden(&s.work_hours())),
        ("absences", forbidden(&s.absences(DAY, DAY))),
        ("holidays", forbidden(&s.public_holidays(DAY, DAY))),
        ("history", forbidden(&s.appointment_history(id))),
        ("of patient", forbidden(&s.patient_appointments(patient))),
        ("free", forbidden(&s.free_times(&search, now()))),
        (
            "list",
            forbidden(&s.day_list(DAY, &DayListOptions::default(), now())),
        ),
        ("slip", forbidden(&s.appointment_slip(patient, now()))),
        ("file", forbidden(&s.calendar_file(&person, now()))),
        ("contacts", forbidden(&s.contacts())),
        ("of contact", forbidden(&s.contact_appointments("x"))),
        // Writing
        (
            "check",
            forbidden(&s.check_appointments(&who, std::slice::from_ref(&data), &[])),
        ),
        (
            "book",
            forbidden(&s.book_appointments(&who, std::slice::from_ref(&data), now())),
        ),
        (
            "preview series",
            forbidden(&s.preview_series(&who, &data, 1, 3, now())),
        ),
        (
            "check series",
            forbidden(&s.check_series(&who, std::slice::from_ref(&data), now())),
        ),
        ("book series", forbidden(&s.book_series(&who, &[], now()))),
        (
            "series reach",
            forbidden(&s.series_reach(&r, Scope::ThisAndFollowing)),
        ),
        (
            "series changes",
            forbidden(&s.series_changes(&r, &data, Scope::OnlyThis)),
        ),
        (
            "change",
            forbidden(&s.change_appointments(&[(r.clone(), data)], now())),
        ),
        (
            "state",
            forbidden(&s.set_appointment_state(std::slice::from_ref(&r), states[0], None, now())),
        ),
        ("hold", forbidden(&s.hold_appointment(&r, true))),
        ("save contact", forbidden(&s.save_contact("x", &name))),
        ("to patient", forbidden(&s.contact_to_patient("x", patient))),
        ("sheet", forbidden(&s.contact_sheet("x", now()))),
        // The practice
        (
            "save settings",
            forbidden(&s.set_calendar_settings(&settings)),
        ),
        (
            "save resource",
            forbidden(&s.save_calendar_resource(None, &resource(ResourceKind::Room, ""))),
        ),
        ("order", forbidden(&s.order_calendar_resources(&[]))),
        (
            "save type",
            forbidden(&s.save_appointment_type(None, &kind)),
        ),
        ("save hours", forbidden(&s.set_work_hours(&hours))),
        ("delete hours", forbidden(&s.delete_work_hours(None, DAY))),
        ("save absence", forbidden(&s.save_absence(None, &absence))),
        ("delete absence", forbidden(&s.delete_absence("x"))),
        ("due", forbidden(&s.appointments_due(3, now()))),
        ("confirm date", forbidden(&s.confirm_date(now()))),
        ("save names", forbidden(&s.set_calendar_file_names(true))),
    ];
    checks.into_iter().filter(|c| c.1).map(|c| c.0).collect()
}

const PRACTICE_ONLY: [&str; 11] = [
    "save settings",
    "save resource",
    "order",
    "save type",
    "save hours",
    "delete hours",
    "save absence",
    "delete absence",
    "due",
    "confirm date",
    "save names",
];

#[test]
fn req_cal_9_rights_of_every_role() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    assert_eq!(refused(&mut fx, &id), [""; 0]);
    let mut fx = fx.sign_in("therapeut");
    // The practitioner of this test has no account, so it is nobody's own.
    let expected = [&["file"][..], &PRACTICE_ONLY].concat();
    assert_eq!(refused(&mut fx, &id), expected);
    let mut fx = fx.sign_in("empfang");
    let expected = [&["file", "sheet"][..], &PRACTICE_ONLY].concat();
    assert_eq!(refused(&mut fx, &id), expected);
    let mut fx = fx.sign_in("abrechnung");
    assert_eq!(refused(&mut fx, &id).len(), 40, "nothing at all");
}

// --- Only their own (owner's decision E-18, A-32) ----------------------------

struct Two {
    fx: Fx,
    /// The calendar of the Therapeut.
    own: String,
    /// One appointment in it, and one in that of Erika, in the same room.
    mine: String,
    theirs: String,
}

/// The Therapeut has a calendar; the switch is off, unless `all`.
fn two_calendars(all: bool) -> Two {
    let mut fx = setup();
    let users = fx.s.users().unwrap();
    let user = users.into_iter().find(|u| u.login == "therapeut").unwrap();
    let data = ResourceData {
        user: Some(user.id),
        ..resource(ResourceKind::Person, "Tom")
    };
    let own = fx.s.save_calendar_resource(None, &data).unwrap();
    let settings = CalendarSettings {
        therapists_see_all: all,
        ..CalendarSettings::default()
    };
    fx.s.set_calendar_settings(&settings).unwrap();
    let theirs = fx.book(DAY, 600);
    let who = fx.who();
    let data = AppointmentData {
        person: own.clone(),
        ..fx.data(DAY, 720)
    };
    let mine = fx.s.book_appointments(&who, &[data], now()).unwrap();
    Two {
        mine: mine[0].clone(),
        own,
        theirs,
        fx,
    }
}

fn ids(all: &[AppointmentView]) -> Vec<&str> {
    all.iter().map(|a| a.id.as_str()).collect()
}

/// Everybody sees everything until the Inhaber says otherwise, and the switch
/// changes nothing for the others.
#[test]
fn e18_the_switch_is_for_therapists_only() {
    let Two { mut fx, own, .. } = two_calendars(true);
    fx = fx.sign_in("therapeut");
    assert_eq!(fx.s.calendar_sight().unwrap(), Sight::Everybody);
    assert_eq!(
        fx.s.calendar(DAY, DAY, now()).unwrap().appointments.len(),
        2
    );

    let Two { mut fx, .. } = {
        drop((fx, own));
        two_calendars(false)
    };
    for login in ["inhaber", "empfang"] {
        fx = fx.sign_in(login);
        assert_eq!(fx.s.calendar_sight().unwrap(), Sight::Everybody);
        assert_eq!(
            fx.s.calendar(DAY, DAY, now()).unwrap().appointments.len(),
            2
        );
    }
    fx = fx.sign_in("abrechnung");
    assert!(forbidden(&fx.s.calendar_sight()));
    // Nobody but the Inhaber switches it.
    fx = fx.sign_in("therapeut");
    let all = CalendarSettings::default();
    assert!(forbidden(&fx.s.set_calendar_settings(&all)));
}

/// What a Therapeut reads: only what is in the own calendar.
#[test]
fn e18_a_therapist_reads_only_their_own() {
    let Two {
        mut fx,
        own,
        mine,
        theirs,
    } = two_calendars(false);
    let person = fx.person.clone();
    let day = |fx: &Fx| fx.s.calendar(DAY, DAY, now()).unwrap();
    // Somebody without a record on each side, and one of each missed.
    let (guest, data) = (contact("Fremder Gast"), fx.data(DAY, 900));
    fx.s.book_appointments(&guest, &[data], now()).unwrap();
    let data = AppointmentData {
        person: own.clone(),
        ..fx.data(DAY, 1000)
    };
    fx.s.book_appointments(&contact("Eigener Gast"), &[data], now())
        .unwrap();
    let foreign = fx.s.contacts().unwrap();
    let foreign = foreign.iter().find(|c| c.data.name == "Fremder Gast");
    let foreign = foreign.unwrap().id.clone();

    fx = fx.sign_in("therapeut");
    assert_eq!(
        fx.s.calendar_sight().unwrap(),
        Sight::Own(vec![own.clone()])
    );
    let view = day(&fx);
    assert!(view.appointments.iter().all(|a| a.data.person == own));
    assert_eq!(view.appointments.len(), 2);
    // Nor behind what is drawn: at ten there is somebody with Erika.
    let at_ten = |person: &str| Booking {
        id: String::new(),
        day: DAY,
        time: TimeRange::lasting(600, 60).unwrap(),
        person: person.into(),
        room: None,
        patient: None,
    };
    let busy = view.agenda.conflicts(&at_ten(&person));
    assert!(!busy.iter().any(|c| matches!(c, Conflict::PersonBusy(_))));
    assert_eq!(fx.s.calendar_overview(DAY, DAY).unwrap()[0].appointments, 2);
    let patient = fx.patient;
    assert_eq!(ids(&fx.s.patient_appointments(patient).unwrap()), [&mine]);
    assert_eq!(
        ids(&fx.s.coming_appointments(patient, now()).unwrap()),
        [&mine]
    );
    assert_eq!(fx.s.appointment_history(&mine).unwrap().len(), 1);
    assert!(forbidden(&fx.s.appointment_history(&theirs)));
    let mut search = fx.search();
    assert!(forbidden(&fx.s.free_times(&search, now())));
    search.person.clone_from(&own);
    assert!(!forbidden(&fx.s.free_times(&search, now())));
    // Persons without a record: only those who come to them.
    let names = |c: Vec<openprax_app::Contact>| -> Vec<String> {
        c.into_iter().map(|c| c.data.name).collect()
    };
    assert_eq!(names(fx.s.contacts().unwrap()), ["Eigener Gast"]);
    assert_eq!(fx.s.contact_appointments(&foreign).unwrap(), []);
    assert!(forbidden(&fx.s.contact_sheet(&foreign, now())));
    // On paper: not even an empty list of the others.
    let only = |person: &str| DayListOptions {
        person: Some(person.into()),
        ..Default::default()
    };
    assert!(forbidden(&fx.s.day_list(DAY, &only(&person), now())));
    fx.s.day_list(DAY, &only(&own), now()).unwrap();
    fx.s.day_list(DAY, &DayListOptions::default(), now())
        .unwrap();

    // Follow-up, the day after.
    let tomorrow = at(DAY.tomorrow().unwrap(), 8, 0);
    let open = fx.s.open_ends(tomorrow).unwrap();
    assert!(!open.is_empty());
    assert!(open.iter().all(|o| o.appointment.data.person == own));
    assert_eq!(fx.s.open_end_counts(tomorrow).unwrap(), (open.len(), 0));
    fx = fx.sign_in("inhaber");
    for id in [&mine, &theirs] {
        let r = fx.get(id).reference();
        fx.s.set_appointment_state(&[r], State::Missed, None, tomorrow)
            .unwrap();
    }
    assert_eq!(fx.s.missed_appointments(tomorrow).unwrap().len(), 2);
    fx = fx.sign_in("therapeut");
    let missed = fx.s.missed_appointments(tomorrow).unwrap();
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0].appointment.id, mine);
    // Missed ones count in the month, as they do for everybody.
    assert_eq!(fx.s.calendar_overview(DAY, DAY).unwrap()[0].appointments, 2);
}

/// What a Therapeut writes: nothing in the calendars of others, neither there
/// nor from there nor to there, and nothing is half done.
#[test]
fn e18_a_therapist_changes_only_their_own() {
    let Two {
        mut fx,
        own,
        mine,
        theirs,
    } = two_calendars(false);
    let theirs = fx.get(&theirs);
    let mine_before = fx.get(&mine);
    let guest = contact("Fremder Gast");
    let data = fx.data(DAY, 900);
    fx.s.book_appointments(&guest, &[data], now()).unwrap();
    let foreign = fx.s.contacts().unwrap()[0].id.clone();

    fx = fx.sign_in("therapeut");
    let (who, patient) = (fx.who(), fx.patient);
    let there = fx.data(DAY, 840);
    let here = AppointmentData {
        person: own,
        ..there.clone()
    };
    let r = theirs.reference();
    let (s, one) = (&mut fx.s, std::slice::from_ref);
    let refused = [
        (
            "check",
            forbidden(&s.check_appointments(&who, one(&there), &[])),
        ),
        (
            "book",
            forbidden(&s.book_appointments(&who, one(&there), now())),
        ),
        (
            "book both",
            forbidden(&s.book_appointments(&who, &[here.clone(), there.clone()], now())),
        ),
        (
            "preview",
            forbidden(&s.preview_series(&who, &there, 1, 3, now())),
        ),
        ("reach", forbidden(&s.series_reach(&r, Scope::OnlyThis))),
        (
            "take",
            forbidden(&s.change_appointments(&[(r.clone(), here.clone())], now())),
        ),
        (
            "give away",
            forbidden(&s.change_appointments(&[(mine_before.reference(), there)], now())),
        ),
        (
            "state",
            forbidden(&s.set_appointment_state(
                std::slice::from_ref(&r),
                State::Arrived,
                None,
                now(),
            )),
        ),
        ("hold", forbidden(&s.hold_appointment(&r, true))),
        (
            "book for a stranger",
            forbidden(&s.book_appointments(
                &NewAttendee::Contact(foreign.clone()),
                one(&here),
                now(),
            )),
        ),
        (
            "rename",
            forbidden(&s.save_contact(&foreign, &ContactData::default())),
        ),
        (
            "to patient",
            forbidden(&s.contact_to_patient(&foreign, patient)),
        ),
    ];
    for (what, was) in refused {
        assert!(was, "{what}");
    }
    // Their own works, and the end of a treatment cancels only their own.
    fx.s.book_appointments(&who, &[here], now()).unwrap();
    fx.set(&mine, State::Arrived, None).unwrap();
    assert_eq!(fx.s.cancel_coming_appointments(patient, now()).unwrap(), 2);
    fx = fx.sign_in("inhaber");
    assert_eq!(fx.get(&theirs.id), theirs, "untouched");
    assert_eq!(fx.get(&mine).state, State::CancelledByPractice);
    fx.assert_chain();
}

/// A room or a patient that is taken is said, but not for whom and with whom.
#[test]
fn e18_conflicts_with_others_say_only_when() {
    let Two { mut fx, own, .. } = two_calendars(false);
    let other = MasterData::new("Fremd", "Frieda", date(1980, 1, 1));
    let other = fx.s.create_patient(&other).unwrap().id;
    let wanted = AppointmentData {
        person: own,
        ..fx.data(DAY, 600)
    };
    let hints = |fx: &Fx, who: PatientId| -> Vec<String> {
        let who = NewAttendee::Patient(who);
        let hints =
            fx.s.check_appointments(&who, std::slice::from_ref(&wanted), &[]);
        let conflicts = hints.unwrap().remove(0).conflicts;
        conflicts.iter().map(ToString::to_string).collect()
    };
    let room = "Raum 1 ist von 10:00 bis 11:00 belegt";
    let same = "Für diese Person ist von 10:00 bis 11:00 schon ein Termin eingetragen";
    let all = hints(&fx, fx.patient);
    assert!(all.contains(&format!("{room} (Muster, Max).")), "{all:?}");
    assert!(all.contains(&format!("{same}, bei: Erika.")), "{all:?}");
    fx = fx.sign_in("therapeut");
    let own = hints(&fx, fx.patient);
    assert!(own.contains(&format!("{room}.")), "{own:?}");
    assert!(own.contains(&format!("{same}.")), "{own:?}");
    for text in own.iter().chain(&hints(&fx, other)) {
        assert!(
            !text.contains("Muster") && !text.contains("Erika"),
            "{text}"
        );
    }
}

/// A series that went to somebody else in part: the rest stays where it is.
#[test]
fn e18_a_series_reaches_only_their_own() {
    let Two { mut fx, own, .. } = two_calendars(false);
    let who = fx.who();
    let days = [date(2027, 6, 22), date(2027, 6, 29), date(2027, 7, 6)];
    let wanted = days.map(|day| AppointmentData {
        person: own.clone(),
        ..fx.data(day, 600)
    });
    let ids = fx.s.book_appointments(&who, &wanted, now()).unwrap();
    let erika = fx.person.clone();
    fx.change(&ids[1], |d| d.person = erika).unwrap();
    fx = fx.sign_in("therapeut");
    let first = fx.get(&ids[0]).reference();
    let reach = fx.s.series_reach(&first, Scope::ThisAndFollowing).unwrap();
    let reach: Vec<_> = reach.into_iter().map(|a| a.id).collect();
    assert_eq!(reach, [ids[0].clone(), ids[2].clone()]);
    // It was theirs once; now it is not, with all its versions.
    assert!(forbidden(&fx.s.appointment_history(&ids[1])));
}

/// The Inhaber has not said yet which calendar is whose: rather nothing.
#[test]
fn e18_without_a_calendar_of_their_own_there_is_nothing() {
    let mut fx = setup();
    fx.book(DAY, 600);
    let settings = CalendarSettings {
        therapists_see_all: false,
        ..CalendarSettings::default()
    };
    fx.s.set_calendar_settings(&settings).unwrap();
    fx = fx.sign_in("therapeut");
    assert_eq!(fx.s.calendar_sight().unwrap(), Sight::Own(vec![]));
    assert!(
        fx.s.calendar(DAY, DAY, now())
            .unwrap()
            .appointments
            .is_empty()
    );
    assert!(forbidden(&fx.try_book(DAY, 900)));
    assert!(fx.s.appointment_slip(fx.patient, now()).unwrap().is_none());
}

// --- Blocked records (REQ-CAL-10) --------------------------------------------

#[test]
fn req_cal_10_a_blocked_record_is_not_named() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    fx.change(&id, |d| d.note = "Rückruf am Abend".into())
        .unwrap();
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    let other =
        fx.s.create_patient(&MasterData::new("Andere", "Eva", date(1980, 1, 1)))
            .unwrap()
            .id;

    // Not even for the Inhaber, who blocked it a moment ago.
    let view = fx.s.calendar(DAY, DAY, now()).unwrap();
    let shown = format!("{view:?}");
    assert_eq!(view.appointments[0].who, Who::Hidden);
    assert_eq!(view.appointments[0].who.label(), "Gesperrte Akte");
    assert!(
        !shown.contains("Muster") && !shown.contains("Rückruf"),
        "{shown}"
    );
    let hints =
        fx.s.check_appointments(&NewAttendee::Patient(other), &[fx.data(DAY, 630)], &[])
            .unwrap();
    let texts: Vec<String> = hints[0].conflicts.iter().map(ToString::to_string).collect();
    assert_eq!(
        texts,
        [
            "Erika hat von 10:00 bis 11:00 schon einen Termin (Gesperrte Akte).",
            "Raum 1 ist von 10:00 bis 11:00 belegt (Gesperrte Akte).",
        ]
    );

    let mut fx = fx.sign_in("empfang");
    assert_eq!(fx.get(&id).who, Who::Hidden);
    let blocked = |r: Result<(), AppError>| matches!(r, Err(AppError::RecordBlocked));
    assert!(blocked(fx.s.appointment_history(&id).map(drop)));
    assert!(blocked(fx.s.patient_appointments(patient).map(drop)));
    assert!(blocked(
        fx.s.open_blocked_appointment(&id, "Neugier").map(drop)
    ));
    // No new appointment, and none of the ways to make one.
    assert!(blocked(fx.try_book(DAY, 900).map(drop)));
    let data = fx.data(DAY, 900);
    assert!(blocked(
        fx.s.check_appointments(&NewAttendee::Patient(patient), &[data], &[])
            .map(drop)
    ));
    assert!(blocked(fx.change(&id, |d| d.day = date(2027, 6, 16))));
    assert!(blocked(fx.set(&id, State::Arrived, None)));
    let new = fx.data(DAY, 660);
    let stranger = fx.s.book_appointments(&contact("Neu"), &[new], now());
    let stranger = fx.get(&stranger.unwrap()[0]).who;
    let Who::Contact(c) = stranger else {
        panic!("{stranger:?}")
    };
    assert!(blocked(fx.s.contact_to_patient(&c.id, patient).map(drop)));
    // But it can be cancelled.
    fx.set(&id, State::CancelledByPractice, None).unwrap();

    let mut fx = fx.sign_in("inhaber");
    assert!(blocked(fx.s.open_blocked_appointment(&id, " ").map(drop)));
    let record = fx.s.open_blocked_appointment(&id, "Auskunft").unwrap();
    assert_eq!(record.data.surname, "Muster");
    assert_eq!(fx.log(1), ["open_blocked: Auskunft"]);
    // Now this record is open, but the calendar still names nobody.
    let history = fx.s.appointment_history(&id).unwrap();
    assert_eq!((history.len(), history[2].who.label()), (3, "Muster, Max"));
    let own = fx.s.patient_appointments(patient).unwrap();
    assert_eq!(own[0].data.note, "Rückruf am Abend");
    assert_eq!(fx.get(&id).who, Who::Hidden);
    assert!(matches!(
        fx.s.open_blocked_appointment("gibt-es-nicht", "Auskunft"),
        Err(AppError::NotFound)
    ));
    fx.assert_chain();
}

#[test]
fn a_deleted_record_gets_no_appointment() {
    let mut fx = setup();
    let patient = fx.patient;
    fx.s.set_treatment_end(patient, Some(date(2010, 1, 1)))
        .unwrap();
    fx.s.delete_record(patient, openprax_app::today()).unwrap();
    assert!(matches!(fx.try_book(DAY, 600), Err(AppError::NotFound)));
}

// --- Practice time (REQ-CAL-2) -----------------------------------------------

#[test]
fn req_cal_2_times_that_do_not_exist_are_refused() {
    let mut fx = setup();
    let sunday = date(2027, 3, 28);
    let at_ten = at(sunday, 0, 30);
    let book = |fx: &mut Fx, day, start| {
        let data = fx.data(day, start);
        let who = fx.who();
        fx.s.book_appointments(&who, &[data], at_ten)
    };
    let text = message(book(&mut fx, sunday, 150));
    assert_eq!(
        text,
        "Diese Uhrzeit gibt es am 28.03.2027 nicht, weil die Uhr umgestellt wird."
    );
    for (day, start) in [
        (date(2027, 3, 27), 600),
        (sunday, 600),
        // Comes twice, but it exists.
        (date(2027, 10, 31), 150),
    ] {
        let id = book(&mut fx, day, start).unwrap().remove(0);
        assert_eq!(fx.get(&id).data.time.start(), start);
    }
    // Moving into the gap is no way around it.
    let id = book(&mut fx, sunday, 600).unwrap().remove(0);
    let into_the_gap = |d: &mut AppointmentData| d.time = TimeRange::lasting(150, 60).unwrap();
    assert!(fx.change(&id, into_the_gap).is_err());

    // In Chile the clock jumps at midnight, on another day.
    let mut settings = fx.s.calendar_settings().unwrap();
    settings.zone = PracticeZone::from_name("America/Santiago").unwrap();
    fx.s.set_calendar_settings(&settings).unwrap();
    assert!(book(&mut fx, sunday, 150).is_ok());
    assert!(book(&mut fx, date(2027, 9, 5), 30).is_err());
    assert!(book(&mut fx, date(2027, 9, 5), 60).is_ok());
}

#[test]
fn appointments_far_away_are_refused() {
    let mut fx = setup();
    assert!(fx.try_book(date(2029, 6, 15), 600).is_ok());
    let text = message(fx.try_book(date(2029, 6, 16), 600));
    assert!(text.contains("15.06.2029"), "{text}");
    assert!(fx.try_book(date(2027, 3, 15), 600).is_ok(), "still kept");
    let text = message(fx.try_book(date(2027, 3, 14), 600));
    assert!(text.contains("gleich wieder gelöscht"), "{text}");
    let mut short = fx.data(DAY, 600);
    short.time = TimeRange::lasting(600, 4).unwrap();
    let who = fx.who();
    assert!(fx.s.book_appointments(&who, &[short], now()).is_err());
}

/// The computer may be set to any zone: only that of the practice counts.
#[test]
fn req_cal_2_the_zone_of_the_computer_does_not_matter() {
    const CHILD: &str = "OPENPRAX_TEST_ZONE_CHILD";
    const NAME: &str = "req_cal_2_the_zone_of_the_computer_does_not_matter";
    if std::env::var_os(CHILD).is_some() {
        println!("RESULT {}", everything_that_depends_on_time());
        return;
    }
    let run = |zone: &str| {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env(CHILD, "1")
            .env("TZ", zone)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let line = text.lines().find_map(|l| l.split_once("RESULT "));
        line.unwrap_or_else(|| panic!("{zone}: {text}"))
            .1
            .to_owned()
    };
    let berlin = run("Europe/Berlin");
    assert!(
        berlin.contains("true") && berlin.contains("Done"),
        "{berlin}"
    );
    for zone in ["Pacific/Kiritimati", "America/Los_Angeles", "UTC"] {
        assert_eq!(run(zone), berlin, "{zone}");
    }
}

fn everything_that_depends_on_time() -> String {
    let mut fx = setup();
    let sunday = date(2027, 3, 28);
    // Shortly after midnight in Berlin it is still Saturday in most zones.
    let night = at(sunday, 0, 30);
    let mut out = Vec::new();
    let who = fx.who();
    for (day, start) in [(date(2027, 3, 27), 600), (sunday, 600), (sunday, 150)] {
        let data = fx.data(day, start);
        out.push(
            fx.s.book_appointments(&who, &[data], night)
                .is_ok()
                .to_string(),
        );
    }
    let view = fx.s.calendar(sunday, sunday, night).unwrap();
    let a = &view.appointments[0];
    out.push(format!("{:?} {} {}", view.now, a.data.day, a.data.time));
    let cancelled = Some(at(date(2027, 3, 27), 10, 1));
    fx.s.set_appointment_state(
        &[a.reference()],
        State::CancelledByPatient,
        cancelled,
        at(date(2027, 3, 27), 12, 0),
    )
    .unwrap();
    let view = fx.s.calendar(sunday, sunday, night).unwrap();
    out.push(format!("late {}", view.appointments[0].late));
    let hours = Fx::hours(None, &[(480, 720)]);
    fx.s.set_work_hours(&hours).unwrap();
    out.push(format!(
        "{:?}",
        fx.s.free_times(&fx.search(), night).unwrap()
    ));
    // A series over the change of the clock, with a time that does not exist.
    let first = fx.data(date(2027, 3, 21), 150);
    let early = at(date(2027, 3, 1), 8, 0);
    let lines = fx.s.preview_series(&who, &first, 1, 3, early).unwrap();
    let shown: Vec<_> = lines
        .iter()
        .map(|l| (l.data.day, l.refused.is_some()))
        .collect();
    out.push(format!("{shown:?}"));
    for night in [at(date(2027, 6, 27), 0, 30), at(date(2027, 6, 28), 0, 30)] {
        out.push(format!("{:?}", fx.s.clean_up_calendar(night).unwrap()));
    }
    out.join("; ")
}

// --- Conflicts (REQ-CAL-3) ---------------------------------------------------

#[test]
fn req_cal_3_every_reason_is_named_and_none_blocks() {
    let mut fx = setup();
    let (person, room) = (fx.person.clone(), fx.room.clone());
    let mut settings = fx.s.calendar_settings().unwrap();
    settings.state = Some(Land::Bayern);
    settings.local_holidays = vec!["Augsburger Friedensfest".into(), "gibt es nicht".into()];
    fx.s.set_calendar_settings(&settings).unwrap();
    let practice = Fx::hours(None, &[(480, 720)]);
    fx.s.set_work_hours(&practice).unwrap();
    let of_room = Fx::hours(Some(&room), &[(480, 660)]);
    fx.s.set_work_hours(&of_room).unwrap();
    for (resource, day) in [
        (None, 16),
        (Some(person.as_str()), 17),
        (Some(room.as_str()), 18),
    ] {
        let a = Fx::absence(resource, date(2027, 6, day));
        fx.s.save_absence(None, &a).unwrap();
    }
    fx.book(DAY, 540);

    assert_eq!(fx.conflicts(fx.data(DAY, 480)), [""; 0]);
    let texts = [
        "Erika hat von 09:00 bis 10:00 schon einen Termin (Muster, Max).",
        "Raum 1 ist von 09:00 bis 10:00 belegt (Muster, Max).",
        "Für diese Person ist von 09:00 bis 10:00 schon ein Termin eingetragen, bei: Erika.",
    ];
    assert_eq!(fx.conflicts(fx.data(DAY, 570)), texts);
    let on = |day, start| fx.conflicts(fx.data(day, start));
    assert_eq!(on(date(2027, 6, 16), 480), ["Die Praxis ist geschlossen."]);
    assert_eq!(on(date(2027, 6, 17), 480), ["Erika ist abwesend."]);
    assert_eq!(on(date(2027, 6, 18), 480), ["Raum 1 ist nicht verfügbar."]);
    assert_eq!(
        on(DAY, 630),
        ["Außerhalb der Zeiten von Raum 1."],
        "the practitioner works until twelve"
    );
    assert_eq!(on(DAY, 690)[0], "Außerhalb der Arbeitszeit von Erika.");
    // Fronleichnam holds everywhere, the other one was chosen.
    assert_eq!(on(date(2027, 5, 27), 480), ["Feiertag: Fronleichnam."]);
    let sunday = on(date(2027, 8, 8), 480);
    assert_eq!(sunday[0], "Feiertag: Augsburger Friedensfest.");
    assert_eq!(on(date(2027, 8, 16), 480), [""; 0]);

    // All the same it can be booked.
    let id = fx.book(DAY, 570);
    // An appointment that is moved is not in its own way.
    let r = fx.get(&id).reference();
    let hints =
        fx.s.check_appointments(&fx.who(), &[fx.data(DAY, 600)], &[r])
            .unwrap();
    assert_eq!(hints[0].conflicts, []);
}

/// A cancelled or missed appointment is no longer in the way.
/// Threat T40: with „Namen verbergen“ the calendar shows no name, also not in
/// a sentence about something else.
#[test]
fn t40_names_can_be_left_out() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    assert_eq!(fx.get(&id).who.initials(), "M., M.");
    let hints =
        fx.s.check_appointments(&NewAttendee::Nobody, &[fx.data(DAY, 630)], &[]);
    for hint in hints.unwrap().remove(0).conflicts {
        assert!(!hint.text.contains("Muster"), "{}", hint.text);
        assert_eq!(hint.who.as_deref(), Some("Muster, Max"));
    }
    for (name, short) in [
        ("Müller-Lüdenscheidt, Anna Maria", "M., A. M."),
        ("Jo Berg", "J. B."),
        ("(Neffe von) Öz", "N. v. Ö."),
        ("–", ""),
    ] {
        assert_eq!(openprax_app::initials(name), short);
    }
}

#[test]
fn what_was_cancelled_leaves_room() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    assert!(!fx.conflicts(fx.data(DAY, 600)).is_empty());
    fx.set(&id, State::CancelledByPatient, None).unwrap();
    assert_eq!(fx.conflicts(fx.data(DAY, 600)), [""; 0]);
}

#[test]
fn an_ended_treatment_is_a_hint() {
    let mut fx = setup();
    let end = Some(date(2026, 1, 31));
    fx.s.set_treatment_end(fx.patient, end).unwrap();
    let wanted = [fx.data(DAY, 600), fx.data(date(2027, 6, 22), 600)];
    let hints = fx.s.check_appointments(&fx.who(), &wanted, &[]).unwrap();
    assert_eq!(hints.len(), 2);
    assert!(hints.iter().all(|h| h.treatment_ended == end));
    assert!(
        fx.s.check_appointments(&fx.who(), &[], &[])
            .unwrap()
            .is_empty()
    );
    fx.book(DAY, 600);
}

// --- Free times --------------------------------------------------------------

/// P5-16: ending the treatment or blocking the record asks about what is still
/// ahead, and cancels only that.
#[test]
fn only_what_is_still_ahead_is_cancelled_with_the_treatment() {
    let mut fx = setup();
    let over = fx.book(DAY.yesterday().unwrap(), 10 * 60);
    let running = fx.book(DAY, 7 * 60 + 30);
    let today = fx.book(DAY, 10 * 60);
    let later = fx.book(DAY.tomorrow().unwrap(), 9 * 60);
    let gone = fx.book(DAY.tomorrow().unwrap(), 11 * 60);
    fx.set(&gone, State::CancelledByPatient, Some(now()))
        .unwrap();
    let coming = fx.s.coming_appointments(fx.patient, now()).unwrap();
    let ids: Vec<&str> = coming.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, [&today, &later]);
    let kept = fx.s.appointments_keep_record(fx.patient, DAY).unwrap();
    assert!(kept.unwrap().contains("zuerst absagen"));

    fx.s.set_blocked(fx.patient, true, "Test").unwrap();
    assert_eq!(
        fx.s.cancel_coming_appointments(fx.patient, now()).unwrap(),
        2
    );
    let states: Vec<State> = [&over, &running, &today, &later, &gone]
        .map(|id| fx.get(id).state)
        .to_vec();
    let (planned, practice) = (State::Planned, State::CancelledByPractice);
    assert_eq!(
        states,
        [
            planned,
            planned,
            practice,
            practice,
            State::CancelledByPatient
        ]
    );
    assert_eq!(
        fx.s.cancel_coming_appointments(fx.patient, now()).unwrap(),
        0
    );
    // What nobody has finished today still belongs to a person.
    let kept = |fx: &Fx, day| fx.s.appointments_keep_record(fx.patient, day).unwrap();
    assert!(kept(&fx, DAY).is_some());
    assert!(kept(&fx, DAY.tomorrow().unwrap()).is_none());

    fx.assert_chain();
    let fx = fx.sign_in("empfang");
    assert!(forbidden(&fx.s.appointments_keep_record(fx.patient, DAY)));
}

#[test]
fn free_times_begin_now_and_need_hours() {
    let mut fx = setup();
    let text = message(fx.s.free_times(&fx.search(), now()));
    assert!(text.contains("Arbeitszeiten"), "{text}");
    let hours = Fx::hours(None, &[(480, 720)]);
    fx.s.set_work_hours(&hours).unwrap();
    fx.book(DAY, 600);
    let closed = Fx::absence(None, date(2027, 6, 16));
    fx.s.save_absence(None, &closed).unwrap();
    let nine = at(DAY, 9, 5);
    let free = fx.s.free_times(&fx.search(), nine).unwrap();
    let thursday = date(2027, 6, 17);
    assert_eq!(free, [(DAY, 660), (thursday, 480), (thursday, 540)]);
    let mut over = fx.search();
    over.until = date(2027, 6, 14);
    assert_eq!(fx.s.free_times(&over, nine).unwrap(), []);
    // Never further ahead than can be booked.
    let mut far = fx.search();
    far.from = (date(2029, 6, 14), 0);
    far.until = date(2040, 1, 1);
    far.limit = 100;
    let far = fx.s.free_times(&far, nine).unwrap();
    assert_eq!(far.last().unwrap().0, date(2029, 6, 15));
}

// --- Changing ----------------------------------------------------------------

#[test]
fn what_can_be_changed_depends_on_the_state() {
    let mut fx = setup();
    let next = date(2027, 6, 16);
    let id = fx.book(DAY, 600);
    fx.change(&id, |_| ()).unwrap();
    assert_eq!(fx.get(&id).version, 1, "nothing changed, nothing written");
    fx.set(&id, State::Arrived, None).unwrap();
    fx.change(&id, |d| d.time = TimeRange::lasting(615, 60).unwrap())
        .unwrap();
    assert_eq!(fx.get(&id).state, State::Arrived, "a little later");
    fx.change(&id, |d| d.day = next).unwrap();
    assert_eq!(fx.get(&id).state, State::Planned, "comes another day");

    fx.change(&id, |d| d.day = DAY).unwrap();
    fx.set(&id, State::Done, None).unwrap();
    let text = message(fx.change(&id, |d| d.day = next));
    assert!(text.contains("nur noch die Notiz"), "{text}");
    fx.change(&id, |d| d.note = "Schal vergessen".into())
        .unwrap();
    assert_eq!(fx.get(&id).state, State::Done);

    let old = AppointmentRef {
        id: id.clone(),
        version: 1,
    };
    let data = fx.data(next, 600);
    let text = message(fx.s.change_appointments(&[(old.clone(), data)], now()));
    assert!(text.contains("inzwischen geändert"), "{text}");
    let r =
        fx.s.set_appointment_state(&[old], State::Planned, None, now());
    assert!(message(r).contains("inzwischen geändert"));
    fx.assert_chain();
}

/// „Dieser und alle folgenden“: all or none.
#[test]
fn several_are_changed_together_or_not_at_all() {
    let mut fx = setup();
    let ids = [fx.book(DAY, 600), fx.book(date(2027, 6, 22), 600)];
    let views = ids.clone().map(|id| fx.get(&id));
    let mut changes = views.map(|a| (a.reference(), a.data));
    changes[0].1.note = "neu".into();
    changes[1].1.day = date(2031, 1, 1);
    assert!(fx.s.change_appointments(&changes, now()).is_err());
    assert!(ids.iter().all(|id| fx.get(id).version == 1));
    let mut refs = ids.clone().map(|id| fx.get(&id).reference());
    refs[1].version = 7;
    let cancel = |fx: &mut Fx, refs: &[AppointmentRef]| {
        fx.s.set_appointment_state(refs, State::CancelledByPractice, None, now())
    };
    assert!(cancel(&mut fx, &refs).is_err());
    assert!(ids.iter().all(|id| fx.get(id).state == State::Planned));
    refs[1].version = 1;
    cancel(&mut fx, &refs).unwrap();
    assert!(ids.iter().all(|id| fx.get(id).version == 2));
}

/// Next to a name there is no field for free text but the note (T43).
#[test]
fn the_title_is_the_name_of_the_type() {
    let mut fx = setup();
    let mut kind = AppointmentTypeData {
        title: "Erstgespräch".into(),
        minutes: 90,
        colour: 1,
        active: true,
        services: vec![],
    };
    let type_id = fx.s.save_appointment_type(None, &kind).unwrap();
    let mut data = fx.data(DAY, 600);
    data.title = "Migräne".into();
    let who = fx.who();
    let id =
        fx.s.book_appointments(&who, std::slice::from_ref(&data), now())
            .unwrap()
            .remove(0);
    assert_eq!(fx.get(&id).data.title, "");
    fx.change(&id, |d| d.title = "Migräne".into()).unwrap();
    assert_eq!(fx.get(&id).data.title, "");
    let chosen = type_id.clone();
    fx.change(&id, |d| d.type_id = Some(chosen)).unwrap();
    assert_eq!(fx.get(&id).data.title, "Erstgespräch");

    // A type that is no longer used stays where it is, but is not offered.
    kind.active = false;
    fx.s.save_appointment_type(Some(&type_id), &kind).unwrap();
    fx.change(&id, |d| d.note = "x".into()).unwrap();
    assert_eq!(fx.get(&id).data.title, "Erstgespräch");
    data.type_id = Some(type_id);
    assert!(fx.s.book_appointments(&who, &[data], now()).is_err());

    // A blocked time says what it is for.
    let mut meeting = fx.data(DAY, 720);
    meeting.title = "Teambesprechung".into();
    let id =
        fx.s.book_appointments(&NewAttendee::Nobody, &[meeting], now())
            .unwrap()
            .remove(0);
    fx.change(&id, |d| d.title = "Fortbildung".into()).unwrap();
    let a = fx.get(&id);
    assert_eq!((a.who, a.data.title.as_str()), (Who::Nobody, "Fortbildung"));
}

// --- What became of it -------------------------------------------------------

#[test]
fn cancelled_in_time_or_late() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    let late = |fx: &mut Fx, when: Option<Timestamp>| {
        fx.set(&id, State::CancelledByPatient, when).unwrap();
        fx.get(&id).late
    };
    let day_before = date(2027, 6, 14);
    assert!(!late(&mut fx, Some(at(day_before, 10, 0))), "just in time");
    assert!(late(&mut fx, Some(at(day_before, 10, 1))));
    assert!(!late(&mut fx, None), "nobody knows when");

    let mut settings = fx.s.calendar_settings().unwrap();
    settings.notice_hours = 48;
    fx.s.set_calendar_settings(&settings).unwrap();
    assert!(late(&mut fx, Some(at(day_before, 9, 0))));
    settings.notice_hours = 0;
    fx.s.set_calendar_settings(&settings).unwrap();
    assert!(!late(&mut fx, Some(at(DAY, 8, 0))), "no such rule");

    let future = fx.set(&id, State::CancelledByPatient, Some(at(DAY, 8, 1)));
    assert!(message(future).contains("Zukunft"));
    let wrong = fx.set(&id, State::CancelledByPractice, Some(at(DAY, 7, 0)));
    assert!(message(wrong).contains("Patient"));
}

#[test]
fn a_state_must_fit_the_time_and_the_one_before() {
    let mut fx = setup();
    let today = fx.book(DAY, 600);
    let tomorrow = fx.book(date(2027, 6, 16), 600);
    assert!(fx.set(&today, State::Missed, None).is_err(), "it is eight");
    assert!(fx.set(&tomorrow, State::Done, None).is_err());
    fx.set(&today, State::Done, None).unwrap();
    assert!(fx.set(&today, State::Missed, None).is_err());
    fx.set(&tomorrow, State::Withdrawn, None).unwrap();
    let r = AppointmentRef {
        id: tomorrow,
        version: 2,
    };
    let data = fx.data(DAY, 600);
    let changed = fx.s.change_appointments(&[(r, data)], now());
    assert!(message(changed).contains("Fehleingabe"));
}

#[test]
fn only_what_a_claim_can_rest_on_is_kept() {
    let mut fx = setup();
    let id = fx.book(DAY, 420);
    let hold = |fx: &mut Fx, held| {
        let r = fx.get(&id).reference();
        fx.s.hold_appointment(&r, held)
    };
    assert!(hold(&mut fx, true).is_err(), "planned");
    fx.set(&id, State::Missed, None).unwrap();
    hold(&mut fx, true).unwrap();
    assert!(fx.get(&id).held);
    hold(&mut fx, true).unwrap();
    assert_eq!(fx.get(&id).version, 3, "nothing new");
    // Something else happened after all: the claim has no ground any more.
    let when = Some(at(DAY, 6, 0));
    fx.set(&id, State::CancelledByPatient, when).unwrap();
    assert!(!fx.get(&id).held);
    hold(&mut fx, true).unwrap();
    let corrected = Some(at(DAY, 5, 0));
    fx.set(&id, State::CancelledByPatient, corrected).unwrap();
    assert!(fx.get(&id).held, "only the time was corrected");
    hold(&mut fx, false).unwrap();
    assert!(!fx.get(&id).held);
}

/// REQ-CAL-11: a click on „Erledigt“ records and bills nothing.
#[test]
fn req_cal_11_done_writes_nothing_into_the_record() {
    let mut fx = setup();
    let id = fx.book(DAY, 420);
    fx.set(&id, State::Done, None).unwrap();
    assert_eq!(fx.s.entry_count(fx.patient).unwrap(), 0);
    assert_eq!(fx.s.performed_services(fx.patient).unwrap(), []);
}

// --- What is left to do (P5-17, P5-20) ----------------------------------------

/// Weeks after [`DAY`].
fn later() -> Timestamp {
    at(date(2027, 7, 1), 8, 0)
}

fn open_ends(fx: &Fx) -> Vec<(String, Unfinished)> {
    let ends = fx.s.open_ends(later()).unwrap();
    // The start page only counts; it must say the same as the list.
    let open = ends.iter().filter(|e| e.missing == Unfinished::State);
    let counts = (open.clone().count(), ends.len() - open.count());
    assert_eq!(fx.s.open_end_counts(later()).unwrap(), counts);
    ends.into_iter()
        .map(|e| (e.appointment.id, e.missing))
        .collect()
}

fn service(fx: &mut Fx, number: &str, euros: i64, active: bool) -> openprax_app::Service {
    let data = ServiceData {
        number: number.into(),
        title: format!("Leistung {number}"),
        fee: Cents(euros * 100),
        vat: VatKind::Healing,
        active,
    };
    fx.s.save_service(None, &data).unwrap()
}

/// Services cannot be recorded ahead of the real clock.
const PAST: Date = date(2026, 6, 16);

impl Fx {
    fn book_in_the_past(&mut self) -> String {
        let (who, data) = (self.who(), [self.data(PAST, 420)]);
        let ids = self.s.book_appointments(&who, &data, at(PAST, 6, 0));
        ids.unwrap().remove(0)
    }
}

fn performed(day: Date) -> PerformedData {
    PerformedData {
        day,
        service_id: None,
        number: "1".into(),
        title: "Beratung".into(),
        by_analogy: false,
        quantity: 1,
        fee: Cents(1000),
        vat: VatKind::Healing,
    }
}

/// REQ-CAL-12: each case, and what ends it.
#[test]
fn req_cal_12_what_is_not_finished() {
    let mut fx = setup();
    let open = fx.book(DAY, 420);
    let with_entry = fx.book(DAY.tomorrow().unwrap(), 420);
    let with_service = fx.book(date(2027, 6, 17), 420);
    let missed = fx.book(date(2027, 6, 18), 420);
    // Of today, and still ahead.
    fx.book(date(2027, 7, 1), 420);
    fx.book(date(2027, 7, 2), 420);
    // Nobody ever says that a break is done.
    let data = [fx.data(DAY, 720)];
    fx.s.book_appointments(&NewAttendee::Nobody, &data, now())
        .unwrap();
    let all = [&open, &with_entry, &with_service, &missed];
    let states = all.map(|id| (id.clone(), Unfinished::State));
    assert_eq!(open_ends(&fx), states, "oldest first");

    let set = |fx: &mut Fx, id: &str, next| {
        let r = fx.get(id).reference();
        fx.s.set_appointment_state(&[r], next, None, later())
            .unwrap();
    };
    set(&mut fx, &with_entry, State::Done);
    set(&mut fx, &with_service, State::Done);
    set(&mut fx, &missed, State::Missed);
    let entry = |id: &String| (id.clone(), Unfinished::Entry);
    let rest = [
        (open.clone(), Unfinished::State),
        entry(&with_entry),
        entry(&with_service),
    ];
    assert_eq!(open_ends(&fx), rest);

    // Until midnight on the clock of the practice, not in UTC. The next day is
    // not enough: the date of the treatment would be lost.
    let patient = fx.patient;
    let add = |fx: &mut Fx, day, hour, minute| {
        let when = at(day, hour, minute);
        fx.s.add_quick_entry_about(patient, "B: gut", when, later())
            .unwrap();
    };
    add(&mut fx, date(2027, 6, 15), 23, 59);
    add(&mut fx, date(2027, 6, 17), 0, 0);
    assert_eq!(open_ends(&fx), rest[..2], "the 17th has one, the 16th not");
    add(&mut fx, date(2027, 6, 16), 0, 0);
    assert_eq!(open_ends(&fx), rest[..1]);

    set(&mut fx, &open, State::Done);
    assert_eq!(open_ends(&fx), [], "there is an entry of late that evening");
    fx.assert_chain();
}

#[test]
fn a_service_of_the_day_is_enough_until_it_is_taken_back() {
    let mut fx = setup();
    let id = fx.book_in_the_past();
    fx.set(&id, State::Done, None).unwrap();
    let patient = fx.patient;
    let mut data = performed(PAST.tomorrow().unwrap());
    fx.s.record_services(patient, std::slice::from_ref(&data))
        .unwrap();
    let missing = [(id, Unfinished::Entry)];
    assert_eq!(open_ends(&fx), missing, "that of another day");
    let recorded = fx.s.performed_services(patient).unwrap().remove(0);
    data.day = PAST;
    fx.s.change_service(&recorded.id, &data, false).unwrap();
    assert_eq!(open_ends(&fx), []);
    fx.s.change_service(&recorded.id, &data, true).unwrap();
    assert_eq!(open_ends(&fx), missing);
}

/// Each role sees what it can do something about, and no more about a record
/// than it may read.
#[test]
fn req_cal_12_who_sees_what_is_missing() {
    let mut fx = setup();
    let open = fx.book(DAY, 420);
    let done = fx.book(DAY, 440);
    fx.set(&done, State::Done, None).unwrap();
    let data = [fx.data(DAY, 460)];
    let guest = fx.s.book_appointments(&contact("Neumann"), &data, now());
    let guest = guest.unwrap().remove(0);
    fx.set(&guest, State::Done, None).unwrap();
    let all = [
        (open.clone(), Unfinished::State),
        (done, Unfinished::Entry),
        (guest, Unfinished::Record),
    ];
    assert_eq!(open_ends(&fx), all);
    let mut fx = fx.sign_in("therapeut");
    assert_eq!(open_ends(&fx), all);
    fx = fx.sign_in("empfang");
    assert_eq!(open_ends(&fx), all[..1], "nothing about entries");
    fx = fx.sign_in("abrechnung");
    assert!(forbidden(&fx.s.open_ends(later())));
    assert!(forbidden(&fx.s.open_end_counts(later())));
    assert!(forbidden(&fx.s.missed_appointments(later())));

    // Nothing may be added to a blocked record, so there is nothing to do.
    fx = fx.sign_in("inhaber");
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    assert_eq!(open_ends(&fx), all[2..]);
}

/// The day that is named is the day on which it goes.
#[test]
fn req_cal_12_both_lists_name_the_day_of_deletion() {
    let mut fx = setup();
    fx.book(DAY, 420);
    let missed = fx.book(DAY, 440);
    fx.set(&missed, State::Missed, None).unwrap();
    let gone = fx.s.open_ends(later()).unwrap()[0].deleted_on;
    assert_eq!(gone, date(2027, 9, 16));
    let list = fx.s.missed_appointments(later()).unwrap();
    assert_eq!(list[0].deleted_on, gone);
    // One that should be gone already goes with the next run.
    let after = date(2027, 10, 1);
    let list = fx.s.missed_appointments(at(after, 8, 0)).unwrap();
    assert_eq!(list[0].deleted_on, after);

    let r = fx.get(&missed).reference();
    fx.s.hold_appointment(&r, true).unwrap();
    let list = fx.s.missed_appointments(later()).unwrap();
    assert_eq!(list[0].deleted_on, date(2031, 1, 1));

    run(&mut fx, gone.yesterday().unwrap().yesterday().unwrap());
    assert_eq!(deleted(run(&mut fx, gone.yesterday().unwrap())), 0);
    assert_eq!(deleted(run(&mut fx, gone)), 1, "the other one is kept");
}

#[test]
fn missed_late_or_kept_for_a_claim() {
    let mut fx = setup();
    let day = date(2027, 6, 21);
    let ids: Vec<_> = (0..5).map(|i| fx.book(day, 420 + 60 * i)).collect();
    let cancel = State::CancelledByPatient;
    let in_time = Some(at(date(2027, 6, 14), 8, 0));
    fx.set(&ids[0], cancel, in_time).unwrap();
    fx.set(&ids[1], cancel, in_time).unwrap();
    let r = fx.get(&ids[1]).reference();
    fx.s.hold_appointment(&r, true).unwrap();
    let list = |fx: &Fx| {
        let list = fx.s.missed_appointments(later()).unwrap().into_iter();
        list.map(|m| m.appointment.id).collect::<Vec<_>>()
    };
    assert_eq!(list(&fx), [ids[1].clone()], "in time, but kept");

    let evening = at(day.yesterday().unwrap(), 20, 0);
    let mut state = |i: usize, next, when| {
        let r = fx.get(&ids[i]).reference();
        fx.s.set_appointment_state(&[r], next, when, later())
            .unwrap();
    };
    state(2, cancel, Some(evening));
    state(3, State::Missed, None);
    state(4, State::CancelledByPractice, None);
    let expected: Vec<_> = [3, 2, 1].map(|i| ids[i].clone()).into();
    assert_eq!(list(&fx), expected, "the newest first");

    // The name of a blocked record stays hidden here as well.
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    let shown = format!("{:?}", fx.s.missed_appointments(later()).unwrap());
    assert!(!shown.contains("Muster"), "{shown}");
}

/// A claim depends on when the patient agreed to this time.
#[test]
fn booked_since_the_last_time_it_was_moved() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    let written = |fx: &Fx, version: usize| -> Timestamp {
        let history = fx.s.appointment_history(&id).unwrap();
        history[version - 1].changed_at.parse().unwrap()
    };
    fx.change(&id, |d| d.note = "Hintereingang".into()).unwrap();
    fx.set(&id, State::Missed, None).unwrap_err();
    let missed = |fx: &mut Fx| {
        let r = fx.get(&id).reference();
        fx.s.set_appointment_state(&[r], State::Missed, None, later())
            .unwrap();
        fx.s.missed_appointments(later()).unwrap()[0].booked_at
    };
    assert_eq!(missed(&mut fx), written(&fx, 1), "a note changes nothing");
    fx.set(&id, State::Planned, None).unwrap();
    fx.change(&id, |d| d.time = TimeRange::lasting(660, 60).unwrap())
        .unwrap();
    assert_eq!(missed(&mut fx), written(&fx, 5), "moved to eleven");
}

/// The list reads the history of all rows together. Whatever the history looks
/// like, the answer is the one that reading the history row by row gives.
#[test]
fn the_list_of_missed_ones_books_each_row_by_its_own_history() {
    let mut fx = setup();
    let day = date(2027, 6, 21);
    let ids: Vec<_> = (0..6).map(|i| fx.book(day, 420 + 70 * i)).collect();
    // 0: never touched. 1: moved twice, then a note. 2: moved away and back.
    // 3: only a note. 4: somebody without a record. 5: done, not in the list.
    let eleven = TimeRange::lasting(660, 60).unwrap();
    fx.change(&ids[1], |d| d.time = eleven).unwrap();
    fx.change(&ids[1], |d| d.time = TimeRange::lasting(720, 60).unwrap())
        .unwrap();
    fx.change(&ids[1], |d| d.note = "Hinten".into()).unwrap();
    fx.change(&ids[2], |d| d.time = eleven).unwrap();
    fx.change(&ids[2], |d| {
        d.time = TimeRange::lasting(420 + 140, 60).unwrap();
    })
    .unwrap();
    fx.change(&ids[3], |d| d.note = "Tür".into()).unwrap();
    let (who, mut data) = (contact("Ohne Akte"), fx.data(day, 900));
    data.room = None;
    let other =
        fx.s.book_appointments(&who, &[data], now())
            .unwrap()
            .remove(0);
    let missed = |fx: &mut Fx, id: &String, state| {
        let r = fx.get(id).reference();
        fx.s.set_appointment_state(&[r], state, None, later())
            .unwrap();
    };
    for id in [&ids[0], &ids[1], &ids[2], &ids[3], &other] {
        missed(&mut fx, id, State::Missed);
    }
    missed(&mut fx, &ids[5], State::Done);

    let list = fx.s.missed_appointments(later()).unwrap();
    assert_eq!(list.len(), 5, "{list:?}");
    for m in &list {
        // The slow way: every history on its own, newest run of day and start.
        let history = fx.s.appointment_history(&m.appointment.id).unwrap();
        let when = |a: &AppointmentView| (a.data.day, a.data.time.start());
        let newest = history.last().unwrap();
        let run = history.iter().rev().take_while(|a| when(a) == when(newest));
        let expected: Timestamp = run.last().unwrap().changed_at.parse().unwrap();
        assert_eq!(m.booked_at, expected, "{}", m.appointment.id);
    }
    // Moved twice (versions 1 to 3), then a note: booked with version 3.
    let first = |id: &String| list.iter().find(|m| &m.appointment.id == id).unwrap();
    let written = |id: &String, version: usize| -> Timestamp {
        let h = fx.s.appointment_history(id).unwrap();
        h[version - 1].changed_at.parse().unwrap()
    };
    assert_eq!(first(&ids[1]).booked_at, written(&ids[1], 3));
    assert_eq!(first(&ids[2]).booked_at, written(&ids[2], 3), "back again");
    assert_eq!(first(&ids[3]).booked_at, written(&ids[3], 1));
    assert_eq!(first(&other).booked_at, written(&other, 1));
}

/// P5-17: what is proposed is what the type says, at the prices of today, and
/// never twice.
#[test]
fn the_services_of_the_type_are_proposed() {
    let mut fx = setup();
    let none = |fx: &Fx, id: &str| fx.s.services_to_record(&fx.get(id)).unwrap();
    let id = fx.book_in_the_past();
    assert_eq!(none(&fx, &id), None, "without a price list");

    let first = service(&mut fx, "21.1", 25, true);
    let second = service(&mut fx, "4", 20, true);
    let proposal = none(&fx, &id).unwrap();
    assert_eq!((proposal.services.len(), proposal.gone), (0, 0), "no type");

    let wanted = |s: &openprax_app::Service, quantity| TypeService {
        service_id: s.id.clone(),
        quantity,
    };
    let kind = AppointmentTypeData {
        title: "Akupunktur".into(),
        minutes: 45,
        colour: 0,
        active: true,
        services: vec![wanted(&first, 1), wanted(&second, 2)],
    };
    let kind = fx.s.save_appointment_type(None, &kind).unwrap();
    let a = fx.get(&id);
    let mut data = a.data.clone();
    data.type_id = Some(kind);
    fx.s.change_appointments(&[(a.reference(), data)], at(PAST, 7, 0))
        .unwrap();
    let mut cheaper = first.data.clone();
    cheaper.fee = Cents(2300);
    fx.s.save_service(Some(&first.id), &cheaper).unwrap();
    let ServiceProposal { services, gone } = none(&fx, &id).unwrap();
    let shown = |p: &PerformedData| (p.day, p.number.clone(), p.quantity, p.fee);
    assert_eq!(
        services.iter().map(shown).collect::<Vec<_>>(),
        [
            (PAST, "21.1".into(), 1, Cents(2300)),
            (PAST, "4".into(), 2, Cents(2000)),
        ]
    );
    assert_eq!(gone, 0);

    // No longer offered.
    let mut old = second.data.clone();
    old.active = false;
    fx.s.save_service(Some(&second.id), &old).unwrap();
    let proposal = none(&fx, &id).unwrap();
    assert_eq!((proposal.services.len(), proposal.gone), (1, 1));

    // Looking at it has recorded nothing (REQ-CAL-11). Once there is something
    // of that day, a second click must not lead to a second bill.
    let patient = fx.patient;
    assert_eq!(fx.s.performed_services(patient).unwrap(), []);
    fx.s.record_services(patient, &[performed(PAST.yesterday().unwrap())])
        .unwrap();
    assert!(none(&fx, &id).is_some(), "of the day before");
    fx.s.record_services(patient, &proposal.services).unwrap();
    assert_eq!(none(&fx, &id), None);
}

#[test]
fn services_are_proposed_to_those_who_record_them() {
    let mut fx = setup();
    service(&mut fx, "21.1", 25, true);
    let id = fx.book(DAY, 420);
    let data = [fx.data(DAY, 460)];
    let guest = fx.s.book_appointments(&contact("Neumann"), &data, now());
    let guest = guest.unwrap().remove(0);
    let ask = |fx: &Fx, id: &str| fx.s.services_to_record(&fx.get(id)).unwrap();
    assert!(ask(&fx, &id).is_some());
    assert_eq!(ask(&fx, &guest), None, "without a record");
    let missed = fx.book(DAY, 440);
    fx.set(&missed, State::Missed, None).unwrap();
    assert_eq!(ask(&fx, &missed), None, "nobody was treated");
    fx = fx.sign_in("therapeut");
    assert!(ask(&fx, &id).is_some());
    fx = fx.sign_in("empfang");
    assert_eq!(ask(&fx, &id), None);
    fx = fx.sign_in("inhaber");
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    assert_eq!(ask(&fx, &id), None, "nothing is added to a blocked record");
}

// --- Persons without a record ------------------------------------------------

#[test]
fn req_cal_8_from_a_phone_call_to_a_record() {
    let mut fx = setup();
    let data = fx.data(DAY, 600);
    let id = fx.s.book_appointments(&contact("Neumann"), &[data], now());
    let id = id.unwrap().remove(0);
    let Who::Contact(c) = fx.get(&id).who else {
        panic!("no contact")
    };
    assert_eq!(fx.s.contacts().unwrap().len(), 1);
    assert_eq!(fx.s.contact_appointments(&c.id).unwrap().len(), 1);
    assert!(
        fx.s.contact_sheet(&c.id, now())
            .unwrap()
            .starts_with(b"%PDF")
    );
    // The log says that, but not about whom.
    assert_eq!(fx.log(1), ["contact_sheet"]);

    let patient = fx.patient;
    assert_eq!(fx.s.contact_to_patient(&c.id, patient).unwrap(), 1);
    assert!(matches!(fx.get(&id).who, Who::Patient(p) if p.id == patient));
    assert_eq!(fx.s.patient_appointments(patient).unwrap().len(), 1);
    assert!(matches!(
        fx.s.contact_sheet(&c.id, now()),
        Err(AppError::NotFound)
    ));
}

// --- Settings and overview ---------------------------------------------------

#[test]
fn settings_are_checked() {
    let mut fx = setup();
    let good = fx.s.calendar_settings().unwrap();
    assert_eq!(good, CalendarSettings::default());
    for change in [
        |s: &mut CalendarSettings| s.grid_minutes = 7,
        |s: &mut CalendarSettings| s.delete_after_months = 0,
        |s: &mut CalendarSettings| s.delete_after_months = 13,
        |s: &mut CalendarSettings| s.notice_hours = 169,
    ] {
        let mut bad = good.clone();
        change(&mut bad);
        assert!(fx.s.set_calendar_settings(&bad).is_err());
    }
    assert_eq!(fx.s.calendar_settings().unwrap(), good);

    // What holds in Bavaria is forgotten with Bavaria.
    let mut s = good;
    s.state = Some(Land::Bayern);
    s.local_holidays = vec!["Mariä Himmelfahrt".into(), "Fronleichnam".into()];
    fx.s.set_calendar_settings(&s).unwrap();
    let saved = fx.s.calendar_settings().unwrap();
    assert_eq!(saved.local_holidays, ["Mariä Himmelfahrt"]);
    s.state = Some(Land::Berlin);
    fx.s.set_calendar_settings(&s).unwrap();
    let saved = fx.s.calendar_settings().unwrap();
    assert_eq!(
        (saved.state, saved.local_holidays.len()),
        (Some(Land::Berlin), 0)
    );
}

#[test]
fn req_cal_1_the_month_has_numbers_and_no_names() {
    let mut fx = setup();
    let mut settings = fx.s.calendar_settings().unwrap();
    settings.state = Some(Land::Berlin);
    fx.s.set_calendar_settings(&settings).unwrap();
    fx.book(DAY, 600);
    fx.book(DAY, 660);
    let cancelled = fx.book(DAY, 720);
    fx.set(&cancelled, State::CancelledByPractice, None)
        .unwrap();
    let mut closed = Fx::absence(None, date(2027, 5, 18));
    closed.to = date(2027, 5, 19);
    fx.s.save_absence(None, &closed).unwrap();
    let of_one = Fx::absence(Some(&fx.person.clone()), date(2027, 5, 20));
    fx.s.save_absence(None, &of_one).unwrap();

    let days = fx.s.calendar_overview(date(2027, 5, 1), date(2027, 6, 30));
    let days = days.unwrap();
    assert_eq!(days.len(), 61);
    let on = |day| days.iter().find(|d| d.day == day).unwrap();
    assert_eq!(on(DAY).appointments, 2);
    let whit_monday = on(date(2027, 5, 17));
    assert_eq!(whit_monday.holiday.as_deref(), Some("Pfingstmontag"));
    let closed: Vec<_> = days.iter().filter(|d| d.closed).map(|d| d.day).collect();
    assert_eq!(closed, [date(2027, 5, 18), date(2027, 5, 19)]);
    assert!(!format!("{days:?}").contains("Muster"));
}

// --- Automatic deletion (REQ-CAL-7, T48) -------------------------------------

/// Runs the deletion as if it were eight in the morning of that day.
fn run(fx: &mut Fx, day: Date) -> CleanUp {
    fx.s.clean_up_calendar(at(day, 8, 0)).unwrap()
}

fn deleted(result: CleanUp) -> usize {
    match result {
        CleanUp::Done(report) => report.appointments,
        other => panic!("{other:?}"),
    }
}

fn exists(fx: &Fx, id: &str) -> bool {
    !fx.s.appointment_history(id).unwrap().is_empty()
}

#[test]
fn req_cal_7_deleted_the_day_after_the_period() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    let held = fx.book(DAY, 420);
    fx.set(&held, State::Missed, None).unwrap();
    let r = fx.get(&held).reference();
    fx.s.hold_appointment(&r, true).unwrap();

    // The first run only takes note of the day.
    assert_eq!(run(&mut fx, date(2027, 9, 14)), CleanUp::Tomorrow);
    assert_eq!(run(&mut fx, date(2027, 9, 14)), CleanUp::NotDue);
    assert_eq!(deleted(run(&mut fx, date(2027, 9, 15))), 0);
    assert!(exists(&fx, &id));
    assert_eq!(deleted(run(&mut fx, date(2027, 9, 16))), 1);
    assert!(!exists(&fx, &id) && exists(&fx, &held));
    fx.assert_chain();
}

/// Whoever signs in: the program deletes, nobody chooses.
#[test]
fn the_deletion_runs_for_every_role() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    run(&mut fx, date(2027, 10, 1));
    let mut fx = fx.sign_in("abrechnung");
    assert_eq!(deleted(run(&mut fx, date(2027, 10, 2))), 1);
    let fx = fx.sign_in("inhaber");
    assert!(!exists(&fx, &id));
}

/// The battery of the computer is empty, or somebody typed the wrong year.
/// Nothing may be lost, for any deletion period.
#[test]
fn t48_a_wrong_clock_deletes_nothing() {
    for months in [1, 3, 12] {
        let mut fx = setup();
        let mut settings = fx.s.calendar_settings().unwrap();
        settings.delete_after_months = months;
        fx.s.set_calendar_settings(&settings).unwrap();
        let ids = [fx.book(DAY, 600), fx.book(date(2028, 1, 10), 600)];
        run(&mut fx, DAY);
        for wrong in [
            date(2028, 6, 15),
            date(2037, 6, 15),
            date(2027, 7, 26),
            date(1970, 1, 1),
            date(2027, 6, 14),
        ] {
            // As often as it is started, also on the days after.
            for later in 0..3i64 {
                let day = wrong.checked_add(later.days()).unwrap();
                if day < DAY || day > date(2027, 7, 25) {
                    let result = run(&mut fx, day);
                    assert!(
                        matches!(result, CleanUp::CheckClock { last, .. } if last == DAY),
                        "{months} {day}: {result:?}"
                    );
                }
            }
        }
        assert!(ids.iter().all(|id| exists(&fx, id)));
        // Put right again, it goes on as if nothing had been.
        let next = DAY.checked_add(1.day()).unwrap();
        assert_eq!(deleted(run(&mut fx, next)), 0);
        assert!(ids.iter().all(|id| exists(&fx, id)));
    }
}

/// Wrong by less than what is asked about: noted, and the day after the
/// question comes up, because the clock went back.
#[test]
fn t48_a_clock_that_is_wrong_for_a_day() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    run(&mut fx, DAY);
    assert_eq!(run(&mut fx, date(2027, 7, 20)), CleanUp::Tomorrow);
    let next = date(2027, 6, 16);
    assert!(matches!(run(&mut fx, next), CleanUp::CheckClock { .. }));
    fx.s.confirm_date(at(next, 8, 0)).unwrap();
    assert_eq!(run(&mut fx, next), CleanUp::NotDue);
    assert_eq!(deleted(run(&mut fx, date(2027, 6, 17))), 0);
    assert!(exists(&fx, &id));
}

/// After a long break the date is right, but the program cannot know.
#[test]
fn after_a_long_break_the_inhaber_confirms_the_date() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    run(&mut fx, DAY);
    let back = date(2027, 11, 2);
    assert_eq!(
        run(&mut fx, back),
        CleanUp::CheckClock {
            today: back,
            last: DAY,
            due: 1
        }
    );
    let mut fx = fx.sign_in("empfang");
    assert!(forbidden(&fx.s.confirm_date(at(back, 8, 0))));
    let mut fx = fx.sign_in("inhaber");
    fx.s.confirm_date(at(back, 8, 0)).unwrap();
    assert!(exists(&fx, &id), "a day to notice a mistake");
    assert_eq!(run(&mut fx, back), CleanUp::NotDue);
    assert_eq!(deleted(run(&mut fx, date(2027, 11, 3))), 1);
    fx.assert_chain();
}

/// „Today“ is that of the practice: just after midnight the day has begun.
#[test]
fn the_deletion_follows_the_clock_of_the_practice() {
    let mut fx = setup();
    let id = fx.book(DAY, 600);
    run(&mut fx, date(2027, 9, 14));
    let night = date(2027, 9, 15);
    assert_eq!(
        deleted(fx.s.clean_up_calendar(at(night, 23, 59)).unwrap()),
        0
    );
    assert!(exists(&fx, &id));
    let next = date(2027, 9, 16);
    assert_eq!(deleted(fx.s.clean_up_calendar(at(next, 0, 1)).unwrap()), 1);
}

#[test]
fn a_shorter_period_shows_what_it_would_delete() {
    let mut fx = setup();
    fx.book(date(2027, 4, 1), 600);
    fx.book(DAY, 600);
    assert_eq!(fx.s.appointments_due(3, now()).unwrap(), 0);
    assert_eq!(fx.s.appointments_due(1, now()).unwrap(), 1);
    assert_eq!(
        fx.s.appointments_due(0, now()).unwrap(),
        0,
        "no such period"
    );
}

// --- Art. 15 export (REQ-CAL-15) ---------------------------------------------

#[test]
fn req_cal_15_the_export_matches_the_published_schema() {
    let mut fx = setup();
    let (first, second) = (fx.data(DAY, 420), fx.data(date(2027, 6, 22), 420));
    let booked =
        fx.s.book_appointments(&contact("Neumann"), &[first, second], now())
            .unwrap();
    let Who::Contact(c) = fx.get(&booked[0]).who else {
        panic!("no contact")
    };
    let patient = fx.patient;
    fx.s.contact_to_patient(&c.id, patient).unwrap();
    let when = Some(at(DAY, 6, 0));
    fx.set(&booked[0], State::CancelledByPatient, when).unwrap();
    let mut bare = fx.data(DAY, 900);
    bare.room = None;
    let who = fx.who();
    fx.s.book_appointments(&who, &[bare], now()).unwrap();

    let dest = fx.tmp.path().join("auskunft.zip");
    fx.s.export_patient(patient, &dest).unwrap();
    let file = std::fs::File::open(&dest).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut read = |name: &str| -> serde_json::Value {
        serde_json::from_reader(archive.by_name(name).unwrap()).unwrap()
    };
    let schema = read("schema/patient-export-v4.json");
    let export = read("patient.json");
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<_> = validator
        .iter_errors(&export)
        .map(|e| e.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let all = export["appointments"].as_array().unwrap();
    assert_eq!(all.len(), 3);
    let versions = all[0]["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 3);
    assert_eq!(versions[0]["contact"]["name"], "Neumann");
    assert_eq!(versions[2]["cancelled_at"], "2027-06-15T04:00:00Z");
}

// --- The file for other programs (REQ-CAL-14) --------------------------------

/// Appointments full of texts that may not get out, read with a parser that
/// is not ours.
#[test]
fn req_cal_14_the_file_says_when_and_nothing_else() {
    use icalendar::{Calendar, CalendarDateTime, Component, DatePerhapsTime, EventLike};

    let mut fx = setup();
    let mut practice = fx.s.practice().unwrap();
    practice.name = "Geheimpraxis".into();
    practice.address = "Geheimweg 1".into();
    fx.s.update_practice(&practice).unwrap();
    let person = resource(ResourceKind::Person, "Geheimbehandler");
    fx.person = fx.s.save_calendar_resource(None, &person).unwrap();
    let room = resource(ResourceKind::Room, "Geheimraum");
    fx.room = fx.s.save_calendar_resource(None, &room).unwrap();
    let kind = AppointmentTypeData {
        title: "Geheimart".into(),
        minutes: 60,
        colour: 0,
        active: true,
        services: vec![],
    };
    let kind = fx.s.save_appointment_type(None, &kind).unwrap();
    let secret = |d: &AppointmentData| AppointmentData {
        type_id: Some(kind.clone()),
        note: "Geheimnotiz".into(),
        ..d.clone()
    };
    let name = MasterData::new("Geheimname", "Gabi", date(1970, 1, 1));
    fx.patient = fx.s.create_patient(&name).unwrap().id;

    // In winter, on the day summer time begins, someone without a record,
    // blocked time.
    let days = [date(2027, 12, 1), date(2028, 3, 26), date(2027, 7, 1)];
    let own = days.map(|day| secret(&fx.data(day, 600)));
    let mut ids = fx.s.book_appointments(&fx.who(), &own, now()).unwrap();
    let data = secret(&fx.data(date(2027, 7, 2), 600));
    ids.extend(
        fx.s.book_appointments(&contact("Geheimkontakt"), &[data], now())
            .unwrap(),
    );
    let mut data = fx.data(date(2027, 7, 3), 600);
    data.title = "Geheimtitel".into();
    ids.extend(
        fx.s.book_appointments(&NewAttendee::Nobody, &[data], now())
            .unwrap(),
    );
    // Not in it: cancelled, booked by mistake, yesterday, somebody else's.
    let gone = fx.book(date(2027, 7, 5), 600);
    fx.set(&gone, State::CancelledByPractice, None).unwrap();
    let gone = fx.book(date(2027, 7, 6), 600);
    fx.set(&gone, State::Withdrawn, None).unwrap();
    let mut other = fx.data(date(2027, 7, 7), 600);
    other.person =
        fx.s.save_calendar_resource(None, &resource(ResourceKind::Person, "Tom"))
            .unwrap();
    fx.s.book_appointments(&fx.who(), &[other], now()).unwrap();
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Geheimgrund").unwrap();

    let file = fx.s.calendar_file(&fx.person, now()).unwrap();
    assert!(!file.names);
    let file = file.text;
    let mut private = vec!["geheim".to_owned(), "gabi".into(), "030 1234".into()];
    private.extend(ids.iter().cloned());
    private.extend([patient.to_string(), fx.person.clone(), fx.room.clone()]);
    let lower = file.to_lowercase();
    for text in &private {
        assert!(!lower.contains(&text.to_lowercase()), "{text} in {file}");
    }
    assert!(file.split("\r\n").all(|line| line.len() <= 75));

    let calendar: Calendar = file.parse().unwrap();
    let time = |t: Option<DatePerhapsTime>| match t {
        Some(DatePerhapsTime::DateTime(CalendarDateTime::Utc(t))) => t.to_rfc3339(),
        other => panic!("{other:?}"),
    };
    let mut found: Vec<_> = calendar
        .iter()
        .filter_map(|c| c.as_event())
        .map(|e| {
            assert_eq!(e.get_summary(), Some("Belegt"));
            assert_eq!((e.get_description(), e.get_location()), (None, None));
            (time(e.get_start()), time(e.get_end()))
        })
        .collect();
    found.sort();
    let expected = [
        ("2027-07-01T08", "2027-07-01T09"),
        ("2027-07-02T08", "2027-07-02T09"),
        ("2027-07-03T08", "2027-07-03T09"),
        ("2027-12-01T09", "2027-12-01T10"),
        ("2028-03-26T08", "2028-03-26T09"),
    ];
    let full = |t: &str| format!("{t}:00:00+00:00");
    assert_eq!(found, expected.map(|(a, b)| (full(a), full(b))));

    // The same appointment has the same name in the next file.
    let names = |file: &str| -> Vec<String> {
        let lines = file.split("\r\n").filter(|l| l.starts_with("UID:"));
        lines.map(Into::into).collect()
    };
    let next = fx.s.calendar_file(&fx.person, at(DAY, 9, 0)).unwrap();
    assert_eq!(names(&file), names(&next.text));
    assert_eq!(fx.log(1), ["calendar_file"]);
    assert!(forbidden(&fx.s.calendar_file(&fx.room, now())));
}

/// Section 6 of the specification: the Inhaber may have every file, a
/// Therapeut their own, the Empfang none.
#[test]
fn req_cal_9_a_therapist_gets_only_their_own_file() {
    let mut fx = setup();
    let user = |login: &str| {
        let all = fx.s.users().unwrap();
        all.into_iter().find(|u| u.login == login).unwrap().id
    };
    let (therapist, reception) = (user("therapeut"), user("empfang"));
    let mut add = |name: &str, user| {
        let data = ResourceData {
            user: Some(user),
            ..resource(ResourceKind::Person, name)
        };
        fx.s.save_calendar_resource(None, &data).unwrap()
    };
    let own = add("Tom", therapist);
    let desk = add("Emma", reception);
    let other = fx.person.clone();
    let people = |fx: &Fx| -> Vec<String> {
        let all = fx.s.calendar_file_people().unwrap();
        all.into_iter().map(|r| r.id).collect()
    };
    assert_eq!(people(&fx).len(), 3);
    let mut fx = fx.sign_in("therapeut");
    assert_eq!(people(&fx), std::slice::from_ref(&own));
    assert!(fx.s.calendar_file(&own, now()).is_ok());
    assert!(forbidden(&fx.s.calendar_file(&other, now())));
    let mut fx = fx.sign_in("empfang");
    assert_eq!(people(&fx), [""; 0]);
    assert!(forbidden(&fx.s.calendar_file(&desk, now())));
}

// --- The file with names (owner's decision E-19, A-31) -----------------------

/// The summaries of a file, as a program that reads it understands them.
fn summaries(file: &str) -> Vec<String> {
    use icalendar::{Calendar, Component};
    let calendar: Calendar = file.parse().unwrap();
    let mut all: Vec<String> = calendar
        .iter()
        .filter_map(|c| c.as_event())
        .map(|e| e.get_summary().unwrap().to_owned())
        .collect();
    all.sort();
    all
}

/// The name of every line of a file, after unfolding: what a file with a name
/// may differ in is the text of one line, never the lines.
fn properties(file: &str) -> Vec<String> {
    let lines = file.replace("\r\n ", "");
    let lines = lines.split("\r\n");
    lines
        .map(|l| l.split([':', ';']).next().unwrap().to_owned())
        .collect()
}

#[test]
fn req_cal_14_names_are_off_until_the_inhaber_switches_them_on() {
    let mut fx = setup();
    assert!(!fx.s.calendar_file_names().unwrap());
    fx.book(DAY, 600);
    // Saving the other settings does not switch it on.
    fx.s.set_calendar_settings(&CalendarSettings::default())
        .unwrap();
    assert!(!fx.s.calendar_file_names().unwrap());
    let file = fx.s.calendar_file(&fx.person, now()).unwrap();
    assert!(!file.names);
    assert_eq!(summaries(&file.text), ["Belegt"]);

    // Only the Inhaber; the check is in openprax-app.
    for login in ["therapeut", "empfang", "abrechnung"] {
        fx = fx.sign_in(login);
        assert!(forbidden(&fx.s.set_calendar_file_names(true)), "{login}");
    }
    fx = fx.sign_in("inhaber");
    assert!(!fx.s.calendar_file_names().unwrap());
    fx.s.set_calendar_file_names(true).unwrap();
    assert!(fx.s.calendar_file_names().unwrap());
    fx.assert_chain();
    // Saving the other settings does not switch it off either.
    fx.s.set_calendar_settings(&CalendarSettings::default())
        .unwrap();
    assert!(fx.s.calendar_file_names().unwrap());
    // Everybody who works with the calendar reads it, nobody else.
    fx = fx.sign_in("empfang");
    assert!(fx.s.calendar_file_names().unwrap());
    fx = fx.sign_in("abrechnung");
    assert!(forbidden(&fx.s.calendar_file_names()));
    fx = fx.sign_in("inhaber");
    fx.s.set_calendar_file_names(false).unwrap();
    assert!(!fx.s.calendar_file_names().unwrap());
    fx.assert_chain();
}

#[test]
fn req_cal_14_with_names_the_file_has_the_name_and_nothing_else() {
    let mut fx = setup();
    let kind = AppointmentTypeData {
        title: "Geheimart".into(),
        minutes: 60,
        colour: 0,
        active: true,
        services: vec![],
    };
    let kind = fx.s.save_appointment_type(None, &kind).unwrap();
    let room = resource(ResourceKind::Room, "Geheimraum");
    fx.room = fx.s.save_calendar_resource(None, &room).unwrap();
    let secret = |d: AppointmentData| AppointmentData {
        type_id: Some(kind.clone()),
        title: "Geheimtitel".into(),
        note: "Geheimnotiz".into(),
        ..d
    };
    let mut master = MasterData::new("Muster", "Max", date(1971, 2, 3));
    master.phone = "0761 5551234".into();
    fx.patient = fx.s.create_patient(&master).unwrap().id;
    let mut ids = vec![fx.book(date(2027, 7, 1), 600)];
    let book = |fx: &mut Fx, who: &NewAttendee, day: Date| {
        let data = secret(fx.data(day, 600));
        fx.s.book_appointments(who, &[data], now()).unwrap()
    };
    // A name that is full of what a calendar file treats as its own.
    let tricky = MasterData::new("Berg; von, \\n", "Anna", date(1980, 1, 1));
    let tricky = fx.s.create_patient(&tricky).unwrap().id;
    ids.extend(book(
        &mut fx,
        &NewAttendee::Patient(tricky),
        date(2027, 7, 2),
    ));
    // Without a record, with a name that tries to add a property.
    let hostile = "Gast\r\nATTENDEE:mailto:x@example.org\r\nSUMMARY:Mehr";
    ids.extend(book(&mut fx, &contact(hostile), date(2027, 7, 3)));
    // A blocked time.
    let mut data = fx.data(date(2027, 7, 4), 600);
    data.title = "Urlaub bei Familie Geheim".into();
    let nobody = NewAttendee::Nobody;
    ids.extend(fx.s.book_appointments(&nobody, &[data], now()).unwrap());
    // A record that is blocked later, when the names are on already.
    let blocked = MasterData::new("Gesperrt", "Gerda", date(1960, 5, 5));
    let blocked = fx.s.create_patient(&blocked).unwrap().id;
    ids.extend(book(
        &mut fx,
        &NewAttendee::Patient(blocked),
        date(2027, 7, 5),
    ));
    // Cancelled ones leave the time free and are not in the file at all.
    let gone = fx.book(date(2027, 7, 6), 600);
    fx.set(&gone, State::CancelledByPractice, None).unwrap();

    let off = fx.s.calendar_file(&fx.person, now()).unwrap();
    assert_eq!(summaries(&off.text), ["Belegt"; 5]);
    fx.s.set_calendar_file_names(true).unwrap();
    fx.s.set_blocked(blocked, true, "Widerspruch").unwrap();
    let on = fx.s.calendar_file(&fx.person, now()).unwrap();
    assert!(on.names);
    // The reader undoes the escaping: the name comes back as it is.
    let expected = [
        "Belegt",
        "Belegt",
        "Berg; von, \\n, Anna",
        "Gast  ATTENDEE:mailto:x@example.org  SUMMARY:Mehr",
        "Muster, Max",
    ];
    assert_eq!(summaries(&on.text), expected, "{}", on.text);

    // Nothing else changed: the same lines, and not one of the other data.
    assert_eq!(properties(&on.text), properties(&off.text));
    let lower = on.text.to_lowercase();
    let mut private = [
        "geheim", "gesperrt", "gerda", "5551234", "19710203", "1971-02",
    ];
    let mut private: Vec<String> = private.iter_mut().map(|s| s.to_string()).collect();
    private.extend(ids.iter().cloned());
    private.extend([fx.patient.to_string(), fx.person.clone(), fx.room.clone()]);
    for text in &private {
        assert!(
            !lower.contains(&text.to_lowercase()),
            "{text} in {}",
            on.text
        );
    }
    assert!(on.text.split("\r\n").all(|line| line.len() <= 75));
    // The access log says which of the two it was.
    assert_eq!(fx.log(2), ["calendar_file_names", "calendar_file"]);
    fx.assert_chain();

    // Switched off again, the next file is the old one, byte for byte.
    fx.s.set_calendar_file_names(false).unwrap();
    let again = fx.s.calendar_file(&fx.person, now()).unwrap();
    assert!(!again.names);
    assert_eq!(again.text, off.text);
}

/// The same for the roles that may have a file.
#[test]
fn req_cal_9_with_names_a_therapist_names_only_their_own() {
    let mut fx = setup();
    let user = |fx: &Fx, login: &str| {
        let all = fx.s.users().unwrap();
        all.into_iter().find(|u| u.login == login).unwrap().id
    };
    let data = ResourceData {
        user: Some(user(&fx, "therapeut")),
        ..resource(ResourceKind::Person, "Tom")
    };
    let own = fx.s.save_calendar_resource(None, &data).unwrap();
    let mut mine = fx.data(DAY, 600);
    mine.person.clone_from(&own);
    fx.s.book_appointments(&fx.who(), &[mine], now()).unwrap();
    let ghost = MasterData::new("Fremd", "Frieda", date(1970, 1, 1));
    let ghost = fx.s.create_patient(&ghost).unwrap().id;
    let other = NewAttendee::Patient(ghost);
    fx.s.book_appointments(&other, &[fx.data(DAY, 660)], now())
        .unwrap();
    fx.s.set_calendar_file_names(true).unwrap();

    let mut fx = fx.sign_in("therapeut");
    let file = fx.s.calendar_file(&own, now()).unwrap();
    assert_eq!(summaries(&file.text), ["Muster, Max"]);
    assert!(file.names);
    assert!(!file.text.contains("Fremd"));
    assert!(forbidden(&fx.s.calendar_file(&fx.person, now())));
    // Whoever books writes the kept file again, with the names as well.
    let mut fx = fx.sign_in("empfang");
    assert!(forbidden(&fx.s.calendar_file(&own, now())));
    let (kept, done) = kept_file(&mut fx.s, &own, false);
    assert_eq!(summaries(&kept), ["Muster, Max"]);
    assert!(done.names);
    let mut fx = fx.sign_in("inhaber");
    assert_eq!(
        fx.log(3),
        ["calendar_file_kept_names", "calendar_file_names"]
    );
    // And the other way round: nothing is left after switching them off.
    fx.s.set_calendar_file_names(false).unwrap();
    let mut fx = fx.sign_in("empfang");
    let (kept, done) = kept_file(&mut fx.s, &own, true);
    assert!(!done.names);
    assert_eq!(summaries(&kept), ["Belegt"]);
}

/// The kept file as the program writes it: its text, and what was done. The
/// content reaches only the closure, whoever is signed in.
fn kept_file(s: &mut Session, person: &str, before: bool) -> (String, openprax_app::KeptWritten) {
    let mut text = String::new();
    let done = s
        .write_kept_file(person, now(), before, &mut |_| Ok(()), &mut |t| {
            t.clone_into(&mut text);
            Ok(())
        })
        .unwrap();
    (text, done)
}

/// Abrechnung may not see the calendar, but changes master data and runs the
/// daily clean-up: the kept file is written for it as well, and it is told
/// nothing but whether the write worked. Without the permission being left out
/// of this path the file would go stale and keep the name of a blocked person.
#[test]
fn req_cal_10_the_kept_file_is_written_for_a_role_without_the_calendar() {
    let mut fx = setup();
    fx.book(DAY, 600);
    fx.s.set_calendar_file_names(true).unwrap();
    let person = fx.person.clone();
    let mut fx = fx.sign_in("abrechnung");
    assert!(forbidden(&fx.s.calendar_file_names()));
    assert!(forbidden(&fx.s.calendar_file(&person, now())));
    let remembered = std::cell::RefCell::new(Vec::new());
    let mut written = String::new();
    let done =
        fx.s.write_kept_file(
            &person,
            now(),
            false,
            &mut |on| {
                remembered.borrow_mut().push(on);
                Ok(())
            },
            &mut |t| {
                // Noted and remembered before the file with names is written.
                assert_eq!(*remembered.borrow(), [true]);
                t.clone_into(&mut written);
                Ok(())
            },
        )
        .unwrap();
    assert!(done.names && !done.before);
    assert_eq!(summaries(&written), ["Muster, Max"]);
    let mut fx = fx.sign_in("inhaber");
    assert_eq!(fx.log(1), ["calendar_file_kept_names"]);
    // A failing write is told as it is and leaves nothing behind.
    let failed =
        fx.s.write_kept_file(&person, now(), true, &mut |_| Ok(()), &mut |_| {
            Err("x".into())
        });
    assert_eq!(failed, Err("x".to_owned()));
}

// --- On paper (REQ-CAL-13) ---------------------------------------------------

#[test]
fn req_cal_13_the_day_list_is_logged_with_its_day() {
    let mut fx = setup();
    fx.book(DAY, 600);
    let options = DayListOptions {
        person: Some(fx.person.clone()),
        contact_data: true,
    };
    let pdf = fx.s.day_list(DAY, &options, now()).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    assert_eq!(fx.log(1), ["day_list: 15.06.2027"]);
    let options = DayListOptions {
        person: Some(fx.room.clone()),
        contact_data: false,
    };
    assert!(matches!(
        fx.s.day_list(DAY, &options, now()),
        Err(AppError::NotFound)
    ));
    let patient = fx.patient;
    let slip = fx.s.appointment_slip(patient, now()).unwrap().unwrap();
    assert!(slip.starts_with(b"%PDF"));
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    let fx = fx.sign_in("empfang");
    assert!(matches!(
        fx.s.appointment_slip(patient, now()),
        Err(AppError::RecordBlocked)
    ));
}

// --- Series (P5-14, REQ-CAL-5) -----------------------------------------------

/// A Monday; a series over it passes All Saints' Day (Bayern) on the 1st of
/// November.
const MONDAY_BEFORE_SAINTS: Date = date(2027, 10, 25);

impl Fx {
    fn series(
        &self,
        first: Date,
        start: u16,
        every: u16,
        times: usize,
    ) -> Vec<openprax_app::SeriesLine> {
        let data = self.data(first, start);
        let lines = self
            .s
            .preview_series(&self.who(), &data, every, times, now());
        lines.unwrap()
    }

    fn book_all(&mut self, lines: &[openprax_app::SeriesLine]) -> Vec<String> {
        let who = self.who();
        self.s.book_series(&who, lines, now()).unwrap()
    }

    fn second_person(&mut self) -> String {
        let data = resource(ResourceKind::Person, "Tom");
        self.s.save_calendar_resource(None, &data).unwrap()
    }

    fn versions(&self, id: &str) -> usize {
        self.s.appointment_history(id).unwrap().len()
    }
}

fn days(lines: &[openprax_app::SeriesLine]) -> Vec<Date> {
    lines.iter().map(|l| l.data.day).collect()
}

fn marks(line: &openprax_app::SeriesLine) -> Vec<String> {
    line.hints
        .conflicts
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// REQ-MDR-2: nothing is filled in, and the limits hold.
#[test]
fn req_cal_5_the_user_enters_the_interval_and_the_count() {
    let fx = setup();
    let first = fx.data(DAY, 600);
    let who = fx.who();
    let preview = |every, times| fx.s.preview_series(&who, &first, every, times, now());
    assert!(message(preview(0, 5)).contains("alle wie viele Wochen"));
    assert!(message(preview(1, 0)).contains("wie viele Termine"));
    assert!(message(preview(1, 1)).contains("mindestens 2"));
    assert!(message(preview(1, 53)).contains("höchstens 52"));
    assert!(message(preview(105, 2)).contains("höchstens 104 Wochen"));
    let two = preview(2, 3).unwrap();
    assert_eq!(
        days(&two),
        [DAY, date(2027, 6, 29), date(2027, 7, 13)],
        "the first one is the one typed"
    );
    assert_eq!(preview(1, 52).unwrap().len(), 52);
    // Nothing was written by looking.
    assert_eq!(
        fx.s.calendar(DAY, date(2029, 1, 1), now())
            .unwrap()
            .appointments
            .len(),
        0
    );
}

/// REQ-CAL-5: further than 24 months ahead is shown and refused, per date.
#[test]
fn req_cal_5_not_more_than_24_months_ahead() {
    let mut fx = setup();
    // Every four weeks: the 27th is on 12 June 2029, the 28th beyond the 15th.
    let lines = fx.series(DAY, 600, 4, 30);
    let refused: Vec<_> = lines
        .iter()
        .position(|l| l.refused.is_some())
        .into_iter()
        .collect();
    assert_eq!(refused, [27]);
    assert!(lines[27].refused.as_ref().unwrap().contains("möglich"));
    assert!(lines[26].refused.is_none());
    assert!(lines[27..].iter().all(|l| l.refused.is_some()));
    let who = fx.who();
    let text = message(fx.s.book_series(&who, &lines, now()));
    assert!(text.contains("überspringen"), "{text}");
    assert_eq!(
        fx.s.calendar(DAY, date(2029, 12, 31), now())
            .unwrap()
            .appointments
            .len(),
        0
    );
    // Without them it works.
    let fine = lines[..27].to_vec();
    assert_eq!(fx.book_all(&fine).len(), 27);
}

/// REQ-CAL-5, REQ-CAL-3: every reason is marked at its date, and the series
/// can still be booked with them.
#[test]
fn req_cal_5_the_preview_marks_every_date() {
    let mut fx = setup();
    let tom = fx.second_person();
    let mut settings = fx.s.calendar_settings().unwrap();
    settings.state = Some(Land::Bayern);
    fx.s.set_calendar_settings(&settings).unwrap();
    // Monday 8 November: closed. 15th: the practitioner is busy. 22nd: the room.
    // 29th: the patient has an appointment with somebody else.
    let closed = Fx::absence(None, date(2027, 11, 8));
    fx.s.save_absence(None, &closed).unwrap();
    let other = contact("Fremd");
    let busy = |day: Date, person: &str, room: Option<String>| {
        let mut data = fx.data(day, 600);
        data.person = person.into();
        data.room = room;
        data
    };
    let (person, room) = (fx.person.clone(), fx.room.clone());
    let cases = [
        busy(date(2027, 11, 15), &person, None),
        busy(date(2027, 11, 22), &tom, Some(room.clone())),
    ];
    let mine = busy(date(2027, 11, 29), &tom, None);
    fx.s.book_appointments(&other, &cases, now()).unwrap();
    fx.s.book_appointments(&fx.who(), &[mine], now()).unwrap();

    let lines = fx.series(MONDAY_BEFORE_SAINTS, 600, 1, 6);
    let found: Vec<_> = lines.iter().map(marks).collect();
    assert_eq!(found[0], [""; 0]);
    assert_eq!(found[1], ["Feiertag: Allerheiligen."]);
    assert_eq!(found[2], ["Die Praxis ist geschlossen."]);
    assert_eq!(
        found[3],
        ["Erika hat von 10:00 bis 11:00 schon einen Termin (Fremd)."]
    );
    assert_eq!(found[4], ["Raum 1 ist von 10:00 bis 11:00 belegt (Fremd)."]);
    assert_eq!(
        found[5],
        ["Für diese Person ist von 10:00 bis 11:00 schon ein Termin eingetragen, bei: Tom."]
    );
    assert!(lines.iter().all(|l| l.refused.is_none()));
    // Outside the hours of the practitioner: every date says so.
    fx.s.set_work_hours(&Fx::hours(None, &[(480, 720)]))
        .unwrap();
    let late = fx.series(MONDAY_BEFORE_SAINTS, 900, 1, 3);
    for line in &late {
        assert!(marks(line).contains(&"Außerhalb der Arbeitszeit von Erika.".to_string()));
    }
    // All the same it is booked, one appointment per date, as one series.
    let ids = fx.book_all(&lines);
    assert_eq!(ids.len(), 6);
    let series: Vec<_> = ids.iter().map(|id| fx.get(id).series).collect();
    assert!(series[0].is_some() && series.iter().all(|s| *s == series[0]));
    assert!(ids.iter().all(|id| fx.versions(id) == 1));
    fx.assert_chain();
}

/// A date can be skipped or moved before saving.
#[test]
fn req_cal_5_single_dates_are_skipped_or_moved() {
    let mut fx = setup();
    let who = fx.who();
    let mut lines = fx.series(DAY, 600, 1, 4);
    lines.remove(1);
    // The last one goes to the Wednesday and half an hour later.
    let mut moved = lines[2].data.clone();
    moved.day = moved.day.checked_add(1.day()).unwrap();
    moved.time = TimeRange::lasting(630, 60).unwrap();
    lines[2].data = moved.clone();
    let wanted: Vec<_> = lines.iter().map(|l| l.data.clone()).collect();
    let again = fx.s.check_series(&who, &wanted, now()).unwrap();
    assert_eq!(again[2].data, moved);
    let ids = fx.s.book_series(&who, &again, now()).unwrap();
    assert_eq!(ids.len(), 3);
    let got: Vec<_> = ids
        .iter()
        .map(|id| {
            let a = fx.get(id);
            (a.data.day, a.data.time.start())
        })
        .collect();
    assert_eq!(
        got,
        [
            (DAY, 600),
            (date(2027, 6, 29), 600),
            (date(2027, 7, 7), 630)
        ]
    );

    // Two dates on top of each other are noticed among themselves.
    let mut clash = fx.series(date(2027, 9, 7), 600, 1, 3);
    clash[1].data.day = clash[0].data.day;
    let wanted: Vec<_> = clash.iter().map(|l| l.data.clone()).collect();
    let clash = fx.s.check_series(&who, &wanted, now()).unwrap();
    assert_eq!(
        marks(&clash[0]),
        ["Dieser Termin überschneidet sich mit einem anderen der Serie."]
    );
    assert_eq!(marks(&clash[1]), marks(&clash[0]));
    assert_eq!(marks(&clash[2]), [""; 0]);
}

/// REQ-CAL-2: the time on the wall stays, and a time that does not exist is
/// shown and refused, not moved.
#[test]
fn req_cal_2_a_series_over_the_change_of_the_clock() {
    let mut fx = setup();
    let early = at(date(2027, 3, 1), 8, 0);
    let who = fx.who();
    let data = fx.data(date(2027, 3, 21), 150);
    let lines = fx.s.preview_series(&who, &data, 1, 3, early).unwrap();
    // 21 March, 28 March 02:30 (does not exist), 4 April.
    assert_eq!(
        days(&lines),
        [date(2027, 3, 21), date(2027, 3, 28), date(2027, 4, 4)]
    );
    assert!(lines[0].refused.is_none() && lines[2].refused.is_none());
    let why = lines[1].refused.clone().unwrap();
    assert!(why.contains("28.03.2027") && why.contains("nicht"), "{why}");
    assert_eq!(lines[1].data.time.start(), 150, "not shifted");
    let text = message(fx.s.book_series(&who, &lines, early));
    assert!(text.contains("28.03.2027"), "{text}");
    assert_eq!(
        fx.s.calendar(date(2027, 3, 1), date(2027, 5, 1), early)
            .unwrap()
            .appointments
            .len(),
        0
    );
    // Skipped, the rest is booked at the same time on the wall.
    let rest = [lines[0].clone(), lines[2].clone()];
    let ids = fx.s.book_series(&who, &rest, early).unwrap();
    assert!(ids.iter().all(|id| fx.get(id).data.time.start() == 150));

    // 10:00 every Sunday: the same on the wall, an hour apart in UTC.
    let data = fx.data(date(2027, 3, 14), 600);
    let lines = fx.s.preview_series(&who, &data, 2, 3, early).unwrap();
    let zone = PracticeZone::from_name(PracticeZone::DEFAULT).unwrap();
    let moments: Vec<_> = lines
        .iter()
        .map(|l| zone.instant(l.data.day, 600))
        .collect();
    let expected: Vec<Timestamp> = [
        "2027-03-14T09:00Z",
        "2027-03-28T08:00Z",
        "2027-04-11T08:00Z",
    ]
    .iter()
    .map(|s| s.parse().unwrap())
    .collect();
    assert_eq!(moments, expected);
    fx.s.book_series(&who, &lines, early).unwrap();
    // The autumn: half past two exists twice and is allowed.
    let data = fx.data(date(2027, 10, 24), 150);
    let lines = fx.s.preview_series(&who, &data, 1, 2, early).unwrap();
    assert!(lines.iter().all(|l| l.refused.is_none()));
}

/// All or none: a failure in the middle leaves nothing behind, not even the
/// audit chain is touched.
#[test]
fn req_cal_5_a_series_is_saved_whole_or_not_at_all() {
    let mut fx = setup();
    let who = fx.who();
    let mut lines = fx.series(DAY, 600, 1, 5);
    // The third one names a room that does not exist: the store refuses it.
    lines[2].data.room = Some("gibt-es-nicht".into());
    let wanted: Vec<_> = lines.iter().map(|l| l.data.clone()).collect();
    let lines = fx.s.check_series(&who, &wanted, now()).unwrap();
    assert!(fx.s.book_series(&who, &lines, now()).is_err());
    assert_eq!(
        fx.s.calendar(DAY, date(2027, 12, 31), now())
            .unwrap()
            .appointments
            .len(),
        0
    );
    let (ok, _) = fx.s.verify(None).unwrap();
    assert!(ok.is_ok());
    // A new person is not left behind either.
    let data = fx.data(DAY, 600);
    let new =
        fx.s.preview_series(&contact("Neu"), &data, 1, 3, now())
            .unwrap();
    let mut broken = new.clone();
    broken[1].data.person = "gibt-es-nicht".into();
    let wanted: Vec<_> = broken.iter().map(|l| l.data.clone()).collect();
    let broken = fx.s.check_series(&contact("Neu"), &wanted, now()).unwrap();
    assert!(fx.s.book_series(&contact("Neu"), &broken, now()).is_err());
    assert_eq!(fx.s.contacts().unwrap().len(), 0);
    fx.assert_chain();
}

/// What changed between the preview and saving is noticed.
#[test]
fn req_cal_5_a_change_after_the_preview_is_noticed() {
    let mut fx = setup();
    let who = fx.who();
    let lines = fx.series(DAY, 600, 1, 4);
    assert!(lines.iter().all(|l| marks(l).is_empty()));
    // Meanwhile somebody takes the practitioner at the third date.
    fx.book(date(2027, 6, 29), 600);
    let text = message(fx.s.book_series(&who, &lines, now()));
    assert!(text.contains("Seit der Vorschau"), "{text}");
    assert_eq!(
        fx.s.patient_appointments(fx.patient).unwrap().len(),
        1,
        "only the other one"
    );
    // Looking again shows it, and then it can be booked in spite of it.
    let again = fx.series(DAY, 600, 1, 4);
    assert_eq!(marks(&again[2]).len(), 3);
    fx.book_all(&again);
    assert_eq!(fx.s.patient_appointments(fx.patient).unwrap().len(), 5);
}

/// Booked, then something is found: closing an hour is a change as well.
#[test]
fn a_new_absence_after_the_preview_is_noticed() {
    let mut fx = setup();
    let who = fx.who();
    let lines = fx.series(DAY, 600, 1, 3);
    let closed = Fx::absence(None, date(2027, 6, 22));
    fx.s.save_absence(None, &closed).unwrap();
    assert!(fx.s.book_series(&who, &lines, now()).is_err());
}

/// REQ-CAL-5, REQ-CAL-10: no series for a record that is blocked, deleted or
/// whose treatment has ended.
#[test]
fn req_cal_5_no_series_for_a_blocked_or_ended_record() {
    let mut fx = setup();
    let first = fx.data(DAY, 600);
    let two = [fx.data(DAY, 600), fx.data(date(2027, 6, 22), 600)];
    let who = fx.who();
    // Ended: the single appointment is a question, the series is refused.
    fx.s.set_treatment_end(fx.patient, Some(date(2020, 5, 1)))
        .unwrap();
    let text = message(fx.s.preview_series(&who, &first, 1, 3, now()));
    assert!(
        text.contains("beendet") && text.contains("01.05.2020"),
        "{text}"
    );
    assert!(message(fx.s.book_appointments(&who, &two, now())).contains("beendet"));
    assert!(fx.s.book_appointments(&who, &two[..1], now()).is_ok());
    fx.s.set_treatment_end(fx.patient, None).unwrap();
    assert!(fx.s.preview_series(&who, &first, 1, 3, now()).is_ok());
    // Blocked.
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    let blocked = |r: Result<Vec<openprax_app::SeriesLine>, AppError>| {
        matches!(r, Err(AppError::RecordBlocked))
    };
    assert!(blocked(fx.s.preview_series(&who, &first, 1, 3, now())));
    let wanted = [first.clone()];
    assert!(blocked(fx.s.check_series(&who, &wanted, now())));
    // Nobody is named in what is said about the others.
    let other = NewAttendee::Patient(
        fx.s.create_patient(&MasterData::new("Andere", "Eva", date(1980, 1, 1)))
            .unwrap()
            .id,
    );
    let lines = fx.s.preview_series(&other, &first, 1, 2, now()).unwrap();
    let shown = format!("{lines:?}");
    assert!(
        shown.contains("Gesperrte Akte") && !shown.contains("Muster"),
        "{shown}"
    );
    // Deleted.
    let gone =
        fx.s.create_patient(&MasterData::new("Weg", "Karl", date(1960, 1, 1)))
            .unwrap()
            .id;
    fx.s.set_treatment_end(gone, Some(date(2010, 1, 1)))
        .unwrap();
    fx.s.delete_record(gone, openprax_app::today()).unwrap();
    let r =
        fx.s.preview_series(&NewAttendee::Patient(gone), &first, 1, 3, now());
    assert!(matches!(r, Err(AppError::NotFound)));
}

/// A series for nobody (a blocked time every week) or for somebody without a
/// record is possible.
#[test]
fn a_blocked_time_and_a_contact_can_have_a_series() {
    let mut fx = setup();
    for who in [NewAttendee::Nobody, contact("Weber")] {
        let data = fx.data(DAY, 780);
        let lines = fx.s.preview_series(&who, &data, 1, 3, now()).unwrap();
        assert_eq!(fx.s.book_series(&who, &lines, now()).unwrap().len(), 3);
    }
}

/// A blocked time has a title that the user typed. A new one reaches the
/// following dates like any other change; next to a name no free title is ever
/// stored (T43).
#[test]
fn a_new_title_of_a_blocked_time_reaches_the_following_ones() {
    let mut fx = setup();
    let mut first = fx.data(date(2027, 6, 1), 780);
    first.title = "Fortbildung".into();
    let lines =
        fx.s.preview_series(&NewAttendee::Nobody, &first, 1, 3, now())
            .unwrap();
    let ids =
        fx.s.book_series(&NewAttendee::Nobody, &lines, now())
            .unwrap();
    let chosen = fx.get(&ids[0]);
    let mut new = chosen.data.clone();
    new.title = "Urlaub".into();
    let plan =
        fx.s.series_changes(&chosen.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    fx.s.change_appointments(&plan, now()).unwrap();
    let titles: Vec<_> = ids.iter().map(|id| fx.get(id).data.title).collect();
    assert_eq!(titles, ["Urlaub", "Urlaub", "Urlaub"]);

    // With a name next to it the title stays what the type or nothing says.
    let ids = five_weeks(&mut fx);
    let chosen = fx.get(&ids[1]);
    let mut new = chosen.data.clone();
    new.title = "Krebs".into();
    let plan =
        fx.s.series_changes(&chosen.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    fx.s.change_appointments(&plan, now()).unwrap();
    assert!(ids.iter().all(|id| fx.get(id).data.title.is_empty()));
}

/// Builds five weekly appointments from 1 June and sets up the states that
/// REQ-CAL-5 talks about: the first is done, the fourth was cancelled.
fn five_weeks(fx: &mut Fx) -> Vec<String> {
    let lines = fx.series(date(2027, 6, 1), 600, 1, 5);
    let ids = fx.book_all(&lines);
    fx.set(&ids[0], State::Done, None).unwrap();
    fx.set(&ids[3], State::CancelledByPatient, None).unwrap();
    ids
}

#[test]
fn req_cal_5_moving_this_and_all_following() {
    let mut fx = setup();
    let ids = five_weeks(&mut fx);
    let before: Vec<_> = ids.iter().map(|id| fx.versions(id)).collect();
    assert_eq!(before, [2, 1, 1, 2, 1]);
    let chosen = fx.get(&ids[2]);
    let mut new = chosen.data.clone();
    new.day = date(2027, 6, 16);
    new.time = TimeRange::lasting(660, 60).unwrap();

    // Only this one.
    let only =
        fx.s.series_changes(&chosen.reference(), &new, Scope::OnlyThis)
            .unwrap();
    assert_eq!(only.len(), 1);

    // This and all following: the 5th (planned) follows, the 4th (cancelled)
    // and the earlier ones do not.
    let reach =
        fx.s.series_reach(&chosen.reference(), Scope::ThisAndFollowing)
            .unwrap();
    let reached: Vec<_> = reach.iter().map(|a| a.id.clone()).collect();
    assert_eq!(reached, [ids[2].clone(), ids[4].clone()]);
    let plan =
        fx.s.series_changes(&chosen.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    let refs: Vec<_> = plan.iter().map(|(r, _)| r.clone()).collect();
    // The conflicts of all of them are looked at together.
    fx.s.check_appointments(
        &fx.who(),
        &plan.iter().map(|p| p.1.clone()).collect::<Vec<_>>(),
        &refs,
    )
    .unwrap();
    fx.s.change_appointments(&plan, now()).unwrap();

    let place = |id: &str| {
        let a = fx.get(id);
        (a.data.day, a.data.time.start(), a.state)
    };
    assert_eq!(place(&ids[2]), (date(2027, 6, 16), 660, State::Planned));
    assert_eq!(
        place(&ids[4]),
        (date(2027, 6, 30), 660, State::Planned),
        "a day later, as the first"
    );
    assert_eq!(
        place(&ids[3]),
        (date(2027, 6, 22), 600, State::CancelledByPatient)
    );
    assert_eq!(place(&ids[0]), (date(2027, 6, 1), 600, State::Done));
    assert_eq!(place(&ids[1]), (date(2027, 6, 8), 600, State::Planned));
    let after: Vec<_> = ids.iter().map(|id| fx.versions(id)).collect();
    assert_eq!(
        after,
        [2, 1, 2, 2, 2],
        "earlier ones and changed states have no new version"
    );
    fx.assert_chain();
}

#[test]
fn req_cal_5_only_what_was_changed_is_carried_over() {
    let mut fx = setup();
    let tom = fx.second_person();
    let ids = five_weeks(&mut fx);
    let chosen = fx.get(&ids[1]);
    let mut new = chosen.data.clone();
    new.person = tom.clone();
    new.note = "Hintereingang".into();
    let plan =
        fx.s.series_changes(&chosen.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    fx.s.change_appointments(&plan, now()).unwrap();
    for id in [&ids[1], &ids[2], &ids[4]] {
        let a = fx.get(id).data;
        assert_eq!(
            (a.person.as_str(), a.note.as_str(), a.time.start()),
            (tom.as_str(), "Hintereingang", 600)
        );
    }
    assert_eq!(
        fx.get(&ids[3]).data.person,
        fx.person,
        "cancelled: left alone"
    );
    // Another length only: the day and the person of each stay.
    let chosen = fx.get(&ids[2]);
    let mut new = chosen.data.clone();
    new.time = TimeRange::lasting(600, 30).unwrap();
    let plan =
        fx.s.series_changes(&chosen.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    fx.s.change_appointments(&plan, now()).unwrap();
    let a = fx.get(&ids[4]).data;
    assert_eq!(
        (a.day, a.time.minutes(), a.person.as_str()),
        (date(2027, 6, 29), 30, tom.as_str())
    );
}

#[test]
fn req_cal_5_cancelling_this_and_all_following() {
    let mut fx = setup();
    let ids = five_weeks(&mut fx);
    let chosen = fx.get(&ids[1]).reference();
    let reach = fx.s.series_reach(&chosen, Scope::ThisAndFollowing).unwrap();
    let refs: Vec<_> = reach
        .iter()
        .map(openprax_app::AppointmentView::reference)
        .collect();
    assert_eq!(refs.len(), 3, "the 2nd, 3rd and 5th");
    fx.s.set_appointment_state(&refs, State::CancelledByPractice, None, now())
        .unwrap();
    let states: Vec<_> = ids.iter().map(|id| fx.get(id).state).collect();
    assert_eq!(
        states,
        [
            State::Done,
            State::CancelledByPractice,
            State::CancelledByPractice,
            State::CancelledByPatient,
            State::CancelledByPractice
        ]
    );
    assert_eq!(
        fx.get(&ids[3]).version,
        2,
        "the one the patient cancelled keeps its state"
    );
    // Nur dieser Termin.
    let only =
        fx.s.series_reach(&fx.get(&ids[0]).reference(), Scope::OnlyThis)
            .unwrap();
    assert_eq!(only.len(), 1);
    // A single appointment has no following ones.
    let single = fx.book(date(2027, 8, 3), 600);
    let r =
        fx.s.series_reach(&fx.get(&single).reference(), Scope::ThisAndFollowing)
            .unwrap();
    assert_eq!(r.len(), 1);
    fx.assert_chain();
}

/// All or none, and a date that does not exist says which one.
#[test]
fn req_cal_5_a_change_that_reaches_a_missing_time_changes_nothing() {
    let mut fx = setup();
    let early = at(date(2027, 3, 1), 8, 0);
    let who = fx.who();
    let data = fx.data(date(2027, 3, 21), 600);
    let lines = fx.s.preview_series(&who, &data, 1, 3, early).unwrap();
    let ids = fx.s.book_series(&who, &lines, early).unwrap();
    let view =
        fx.s.calendar(date(2027, 3, 1), date(2027, 5, 1), early)
            .unwrap();
    let first = view.appointments.iter().find(|a| a.id == ids[0]).unwrap();
    let mut new = first.data.clone();
    new.time = TimeRange::lasting(150, 60).unwrap();
    // 02:30 exists on the 21st and the 4th, but not on the 28th.
    let plan =
        fx.s.series_changes(&first.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    let text = message(fx.s.change_appointments(&plan, early));
    assert!(text.contains("28.03.2027"), "{text}");
    assert!(ids.iter().all(|id| fx.versions(id) == 1));
}

/// Somebody else changed one of them since it was shown.
#[test]
fn a_changed_appointment_is_not_overwritten_by_a_series_change() {
    let mut fx = setup();
    let ids = five_weeks(&mut fx);
    let chosen = fx.get(&ids[1]);
    let mut new = chosen.data.clone();
    new.time = TimeRange::lasting(660, 60).unwrap();
    let plan =
        fx.s.series_changes(&chosen.reference(), &new, Scope::ThisAndFollowing)
            .unwrap();
    fx.change(&ids[4], |d| d.note = "Zwischendurch".into())
        .unwrap();
    assert!(message(fx.s.change_appointments(&plan, now())).contains("inzwischen geändert"));
    assert!(ids.iter().all(|id| fx.get(id).data.time.start() == 600));
}

#[test]
fn req_cal_9_series_rights() {
    let mut fx = setup();
    let ids = five_weeks(&mut fx);
    let (who, first) = (fx.who(), fx.data(date(2027, 9, 7), 600));
    let wanted = [first.clone()];
    let r = fx.get(&ids[1]).reference();
    for login in ["inhaber", "therapeut", "empfang", "abrechnung"] {
        if login != "inhaber" {
            fx = fx.sign_in(login);
        }
        let denied = [
            forbidden(&fx.s.preview_series(&who, &first, 1, 3, now())),
            forbidden(&fx.s.check_series(&who, &wanted, now())),
            forbidden(&fx.s.book_series(&who, &[], now())),
            forbidden(&fx.s.series_reach(&r, Scope::ThisAndFollowing)),
            forbidden(&fx.s.series_changes(&r, &first, Scope::OnlyThis)),
        ];
        assert_eq!(denied, [login == "abrechnung"; 5], "{login}");
    }
}

// --- The next free time (P5-15) ----------------------------------------------

fn free(fx: &Fx, search: &FreeSearch, now: Timestamp) -> Vec<(Date, u16)> {
    fx.s.free_times(search, now).unwrap()
}

/// Section 5.3: length, practitioner, room, weekdays, morning or afternoon; the
/// next ten. Hours, absences, closures, holidays and appointments count.
#[test]
fn the_next_ten_free_times_respect_everything() {
    let mut fx = setup();
    let (person, room) = (fx.person.clone(), fx.room.clone());
    let tom = fx.second_person();
    // Monday to Friday 8 to 12, and Sundays, so that a local holiday can matter.
    let mut practice = Fx::hours(None, &[(480, 720)]);
    practice.slots.push(WorkSlot {
        weekday: Weekday::Sunday,
        time: TimeRange::new(480, 600).unwrap(),
    });
    fx.s.set_work_hours(&practice).unwrap();
    let mut settings = fx.s.calendar_settings().unwrap();
    settings.state = Some(Land::Bayern);
    fx.s.set_calendar_settings(&settings).unwrap();
    let monday = date(2027, 5, 24);
    let early = at(monday, 8, 0);
    let mut search = fx.search();
    search.from = (monday, 0);
    search.until = date(2027, 6, 30);
    search.limit = 10;

    // The practice is closed on Tuesday, Erika is away on Wednesday, the room
    // is away on Friday, Thursday is Fronleichnam (Bayern).
    for (resource, day) in [
        (None, date(2027, 5, 25)),
        (Some(person.as_str()), date(2027, 5, 26)),
        (Some(room.as_str()), date(2027, 5, 28)),
    ] {
        fx.s.save_absence(None, &Fx::absence(resource, day))
            .unwrap();
    }
    // Monday: an appointment of Erika from 9 to 10, one of Tom in the room
    // from 10 to 11; and a blocked time (nobody) from 8 to 8:30.
    let data = AppointmentData {
        time: TimeRange::new(540, 600).unwrap(),
        room: None,
        ..fx.data(monday, 540)
    };
    fx.s.book_appointments(&fx.who(), &[data], early).unwrap();
    let data = AppointmentData {
        person: tom.clone(),
        time: TimeRange::new(600, 660).unwrap(),
        ..fx.data(monday, 600)
    };
    fx.s.book_appointments(&contact("Fremd"), &[data], early)
        .unwrap();
    let data = AppointmentData {
        time: TimeRange::new(480, 510).unwrap(),
        room: None,
        title: "Pause".into(),
        ..fx.data(monday, 480)
    };
    fx.s.book_appointments(&NewAttendee::Nobody, &[data], early)
        .unwrap();

    // Without a room only Erika's time counts: 8:30 is taken by the blocked
    // time, 9 to 10 by the appointment.
    let found = free(&fx, &search, early);
    let tuesday = date(2027, 5, 25);
    assert_eq!(found.len(), 10);
    // What is offered does not overlap itself: 10 to 11, 11 to 12, then Friday.
    assert_eq!(
        &found[..3],
        [(monday, 600), (monday, 660), (date(2027, 5, 28), 480)]
    );
    assert!(found.iter().all(|(d, _)| *d != tuesday), "closed");
    assert!(found.iter().all(|(d, _)| *d != date(2027, 5, 26)), "away");
    assert!(
        found.iter().all(|(d, _)| *d != date(2027, 5, 27)),
        "Fronleichnam"
    );
    assert!(found.is_sorted());
    // The next day with time: Friday.
    assert!(
        found
            .iter()
            .any(|(d, m)| (*d, *m) == (date(2027, 5, 28), 480))
    );

    // With the room: Tom's appointment takes 10 to 11 from it, and on Friday
    // the room is away.
    search.room = Some(room.clone());
    let found = free(&fx, &search, early);
    assert_eq!(found[0], (monday, 660), "after the blocked time and Tom");
    assert!(found.iter().all(|(d, _)| *d != date(2027, 5, 28)));
    search.room = None;

    // Never in the past: at 9:05 the next quarter hour that fits, 9 to 10 is
    // taken, so it is 10:00.
    let nine = at(monday, 9, 5);
    assert_eq!(free(&fx, &search, nine)[0], (monday, 600));
    let after = at(monday, 11, 50);
    assert_eq!(
        free(&fx, &search, after)[0].0,
        date(2027, 5, 28),
        "nothing fits any more"
    );

    // Weekday and part of the day.
    search.weekdays = vec![Weekday::Friday];
    search.part = DayPart::Morning;
    let fridays = free(&fx, &search, early);
    assert!(
        fridays
            .iter()
            .all(|(d, m)| d.weekday() == Weekday::Friday && *m < 720)
    );
    search.weekdays.clear();
    search.part = DayPart::Afternoon;
    assert_eq!(
        free(&fx, &search, early),
        [],
        "the practice works in the morning"
    );
    search.part = DayPart::Any;
}

/// A local holiday only counts where the practice switched it on.
#[test]
fn a_local_holiday_is_skipped_only_when_switched_on() {
    let mut fx = setup();
    let mut practice = Fx::hours(None, &[(480, 720)]);
    practice.slots.push(WorkSlot {
        weekday: Weekday::Sunday,
        time: TimeRange::new(480, 600).unwrap(),
    });
    fx.s.set_work_hours(&practice).unwrap();
    let mut settings = fx.s.calendar_settings().unwrap();
    settings.state = Some(Land::Bayern);
    fx.s.set_calendar_settings(&settings).unwrap();
    let early = at(date(2027, 5, 24), 8, 0);
    let sunday = date(2027, 8, 8);
    let mut august = fx.search();
    august.person = fx.person.clone();
    august.from = (sunday, 0);
    august.until = sunday;
    august.minutes = 30;
    august.limit = 10;
    assert_eq!(free(&fx, &august, early).len(), 4, "an ordinary Sunday");
    settings.local_holidays = vec!["Augsburger Friedensfest".into()];
    fx.s.set_calendar_settings(&settings).unwrap();
    assert_eq!(free(&fx, &august, early), []);
}

/// REQ-CAL-10: a blocked record takes its time like any other, and is named
/// nowhere in what the search says.
#[test]
fn req_cal_10_the_search_for_free_times_names_nobody() {
    let mut fx = setup();
    fx.s.set_work_hours(&Fx::hours(None, &[(540, 660)]))
        .unwrap();
    let id = fx.book(DAY, 540);
    fx.change(&id, |d| d.note = "Rückruf".into()).unwrap();
    let patient = fx.patient;
    fx.s.set_blocked(patient, true, "Widerspruch").unwrap();
    let mut search = fx.search();
    search.limit = 10;
    search.until = DAY;
    let found = free(&fx, &search, now());
    assert_eq!(
        found,
        [(DAY, 600)],
        "the hour of the blocked record is taken"
    );
    assert!(!format!("{found:?}").contains("Muster"));
    // The same for the reception.
    let fx = fx.sign_in("empfang");
    assert_eq!(free(&fx, &search, now()), [(DAY, 600)]);
}

// --- A calendar at a provider (REQ-CAL-19) ------------------------------------

/// The simplest provider there can be.
#[derive(Default)]
struct Cloud(RefCell<BTreeMap<String, String>>);

impl Http for Cloud {
    fn send(&self, call: &Call) -> Result<Answer, String> {
        let path = call.url.path().to_owned();
        let mut files = self.0.borrow_mut();
        let (status, body) = match call.method {
            "PUT" => {
                files.insert(path, call.body.clone());
                (201, String::new())
            }
            "DELETE" => (files.remove(&path).map_or(404, |_| 204), String::new()),
            _ => {
                let one = |p: &String| format!("<response><href>{p}</href></response>");
                let all: String = files.keys().map(one).collect();
                (207, format!("<multistatus>{all}</multistatus>"))
            }
        };
        Ok(Answer {
            status,
            location: None,
            body: body.into_bytes(),
        })
    }
}

impl Cloud {
    /// Brings it up to date, whoever is signed in.
    fn update(&self, s: &Session, now: Timestamp) -> Vec<String> {
        for run in s.calendar_syncs(now).unwrap() {
            run.run(self, &AtomicBool::new(false)).unwrap();
        }
        let files = self.0.borrow();
        let mut all: Vec<_> = files.values().flat_map(|f| summaries(f)).collect();
        all.sort();
        all
    }
}

const APP_PASSWORD: &str = "geheimes-app-passwort";

fn link(person: &str, with_names: bool) -> CalendarLink {
    CalendarLink {
        resource: person.into(),
        url: "https://cloud.example.org/dav/praxis/".into(),
        title: "Praxis".into(),
        username: "erika@example.org".into(),
        password: Zeroizing::new(APP_PASSWORD.into()),
        with_names,
    }
}

#[test]
fn req_cal_19_the_provider_gets_what_the_file_has() {
    let mut fx = setup();
    let cloud = Cloud::default();
    fx.book(date(2027, 6, 14), 600);
    let id = fx.book(DAY, 600);
    fx.book(date(2027, 7, 1), 600);
    let gone = fx.book(date(2027, 7, 2), 600);
    fx.set(&gone, State::CancelledByPractice, None).unwrap();
    let ghost = MasterData::new("Gesperrt", "Gerda", date(1960, 5, 5));
    let ghost = fx.s.create_patient(&ghost).unwrap().id;
    let who = NewAttendee::Patient(ghost);
    let data = AppointmentData {
        note: "Geheimnotiz".into(),
        ..fx.data(date(2027, 7, 3), 600)
    };
    fx.s.book_appointments(&who, &[data], now()).unwrap();

    assert!(fx.s.calendar_links().unwrap().is_empty());
    assert!(cloud.update(&fx.s, now()).is_empty());
    fx.s.connect_calendar(&link(&fx.person, false)).unwrap();
    assert_eq!(fx.log(1), ["calendar_link"]);
    // Today and later, and not what is cancelled.
    assert_eq!(cloud.update(&fx.s, now()), ["Belegt"; 3]);
    let before: Vec<String> = cloud.0.borrow().keys().cloned().collect();

    // The switch of the file has nothing to do with it.
    fx.s.set_calendar_file_names(true).unwrap();
    assert_eq!(cloud.update(&fx.s, now()), ["Belegt"; 3]);
    let after: Vec<String> = cloud.0.borrow().keys().cloned().collect();
    assert_eq!(before, after, "nothing is sent twice");

    // With names: theirs, but never that of a blocked record.
    fx.s.connect_calendar(&link(&fx.person, true)).unwrap();
    assert_eq!(fx.log(1), ["calendar_link_names"]);
    let named = ["Gesperrt, Gerda", "Muster, Max", "Muster, Max"];
    assert_eq!(cloud.update(&fx.s, now()), named);
    fx.s.set_blocked(ghost, true, "Widerspruch").unwrap();
    let named = ["Belegt", "Muster, Max", "Muster, Max"];
    assert_eq!(cloud.update(&fx.s, now()), named);
    for (name, text) in cloud.0.borrow().iter() {
        for private in ["Geheim", &id, &fx.person, &ghost.to_string()] {
            assert!(!text.contains(private) && !name.contains(private));
        }
    }
    // Tomorrow, today is over.
    let next = cloud.update(&fx.s, at(date(2027, 6, 16), 9, 0));
    assert_eq!(next, ["Belegt", "Muster, Max"]);

    let end = fx.s.disconnect_calendar(&fx.person).unwrap().unwrap();
    end.run(&cloud, &AtomicBool::new(false)).unwrap();
    assert!(cloud.0.borrow().is_empty() && fx.s.calendar_links().unwrap().is_empty());
    assert!(fx.s.disconnect_calendar(&fx.person).unwrap().is_none());
    assert_eq!(fx.log(1), ["calendar_link_end"]);
    fx.assert_chain();
}

/// Only the Inhaber connects; what changes afterwards goes there whoever
/// changes it.
#[test]
fn req_cal_19_only_the_inhaber_connects_a_calendar() {
    let mut fx = setup();
    let cloud = Cloud::default();
    let id = fx.book(DAY, 600);
    assert!(forbidden(&fx.s.connect_calendar(&link(&fx.room, false))));
    fx.s.connect_calendar(&link(&fx.person, true)).unwrap();
    assert_eq!(cloud.update(&fx.s, now()), ["Muster, Max"]);
    let shown = fx.s.calendar_links().unwrap().remove(0);
    assert_eq!(
        (shown.person.as_str(), shown.host.as_str(), shown.with_names),
        ("Erika", "cloud.example.org", true)
    );
    for login in ["therapeut", "empfang", "abrechnung"] {
        fx = fx.sign_in(login);
        assert!(forbidden(&fx.s.calendar_links()), "{login}");
        let mine = link(&fx.person, true);
        assert!(forbidden(&fx.s.connect_calendar(&mine)), "{login}");
        let end = fx.s.disconnect_calendar(&fx.person);
        assert!(forbidden(&end), "{login}");
        assert_eq!(cloud.update(&fx.s, now()), ["Muster, Max"], "{login}");
    }
    let mut fx = fx.sign_in("empfang");
    fx.set(&id, State::CancelledByPatient, Some(now())).unwrap();
    assert!(cloud.update(&fx.s, now()).is_empty());
}

/// The password is in the encrypted database and nowhere else.
#[test]
fn t78_the_password_of_a_provider_stays_in_the_database() {
    let mut fx = setup();
    let mine = link(&fx.person, false);
    fx.s.connect_calendar(&mine).unwrap();
    assert!(!format!("{mine:?}").contains(APP_PASSWORD));
    let run = fx.s.calendar_syncs(now()).unwrap().remove(0);
    assert_eq!(run.password().as_str(), APP_PASSWORD);
    assert!(!format!("{run:?}").contains(APP_PASSWORD));
    let shown = fx.s.calendar_links().unwrap();
    assert!(!format!("{shown:?}").contains(APP_PASSWORD));
    fx.assert_chain();
    drop(fx.s.lock());
    // Not in any file of the practice that can be read.
    let mut folders = vec![fx.tmp.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let found = bytes
                .windows(APP_PASSWORD.len())
                .any(|w| w == APP_PASSWORD.as_bytes());
            assert!(!found, "{}", path.display());
        }
    }
}
