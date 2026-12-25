//! P5-07 to P5-09, P5-22: the calendar as the user interface calls it.

use std::process::Command;

use jiff::civil::{Date, Weekday, date};
use jiff::{Timestamp, ToSpan};
use openprax_app::{
    AppError, AppointmentData, AppointmentRef, AppointmentTypeData, AppointmentView,
    CalendarSettings, CleanUp, ContactData, DataDir, DayListOptions, NewAttendee, PerformedData,
    PracticeInfo, ResourceData, ResourceKind, ServiceData, ServiceProposal, Session, SetupRequest,
    TypeService, Unfinished, Who, setup_practice,
};
use openprax_crypto::KdfParams;
use openprax_domain::billing::VatKind;
use openprax_domain::calendar::{AppointmentState as State, PracticeZone, TimeRange};
use openprax_domain::holiday::State as Land;
use openprax_domain::patient::MasterData;
use openprax_domain::planning::{Absence, DayPart, FreeSearch, WorkHours, WorkSlot};
use openprax_domain::{Cents, PatientId, Role};
use tempfile::TempDir;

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
    ];
    checks.into_iter().filter(|c| c.1).map(|c| c.0).collect()
}

const PRACTICE_ONLY: [&str; 10] = [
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
    assert_eq!(refused(&mut fx, &id).len(), 34, "nothing at all");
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
    let ends = fx.s.open_ends(later()).unwrap().into_iter();
    ends.map(|e| (e.appointment.id, e.missing)).collect()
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
    let schema = read("schema/patient-export-v3.json");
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
    assert_eq!(names(&file), names(&next));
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
