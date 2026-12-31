//! Budgets of the calendar (section 7 of `docs/spec/phase-5-calendar.md`),
//! through the session. Exits non-zero when one is exceeded.
//!
//! `cargo bench -p openprax-app --bench calendar`
//!
//! The dataset is the worst case that is allowed: 3 practitioners, 2 rooms and
//! 60 appointments a day, kept for 12 months, 5,000 of them upcoming; in the
//! audit log also ten years of deleted ones. It is not only plain
//! appointments: one in 40 is a blocked time, one in 12 is for somebody
//! without a record, three in ten of the unfinished ones were missed or
//! cancelled, and 40 series of 26 weeks come on top (`Practice::fill`,
//! `add_series`). `cargo xtask fake-data` writes the same mix as JSON lines.

use std::time::{Duration, Instant};

use jiff::civil::{Date, Weekday, date};
use jiff::{Timestamp, ToSpan};
use openprax_app::{
    AppointmentData, CleanUp, DataDir, DayListOptions, ListOrder, NewAttendee, PatientList,
    PracticeInfo, ResourceData, ResourceKind, Session, SetupRequest, StatusFilter, setup_practice,
};
use openprax_crypto::KdfParams;
use openprax_domain::calendar::{AppointmentState, MAX_SERIES, TimeRange};
use openprax_domain::patient::MasterData;
use openprax_domain::planning::{Booking, DayPart, FreeSearch, WorkHours, WorkSlot, blocks};
use openprax_domain::{PatientId, UserId};
use openprax_store::Store;
use openprax_store::appointments::{Appointment, ContactData};

/// A Tuesday, eight in the morning in Berlin.
const NOW: &str = "2027-06-15T06:00:00Z";
const TODAY: Date = date(2027, 6, 15);
const PASSWORD: &str = "referenz-passwort-123";

fn measure(runs: usize, mut f: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times[runs / 2]
}

/// `count` working days from `first` on.
fn working_days(first: Date, count: usize) -> Vec<Date> {
    first
        .series(1.day())
        .filter(|d| !matches!(d.weekday(), Weekday::Saturday | Weekday::Sunday))
        .take(count)
        .collect()
}

struct Practice {
    user: UserId,
    patients: Vec<PatientId>,
    people: Vec<String>,
    rooms: Vec<String>,
}

/// Invented surnames for the people without a record.
const CONTACTS: [&str; 8] = [
    "Brandt", "Lenz", "Vogel", "Sander", "Krämer", "Roth", "Engel", "Ludwig",
];

impl Practice {
    /// 60 appointments on each day, half of them done, and among the others
    /// some missed or cancelled, some blocked times, some for somebody without
    /// a record.
    fn fill(&self, store: &mut Store, days: &[Date]) {
        for (n, day) in days.iter().enumerate() {
            for (p, person) in self.people.iter().enumerate() {
                for i in 0..20usize {
                    let k = n * 60 + p * 20 + i;
                    let data = AppointmentData {
                        person: person.clone(),
                        room: self.rooms.get(p).cloned(),
                        day: *day,
                        time: TimeRange::lasting(480 + u16::try_from(i).unwrap() * 30, 30).unwrap(),
                        type_id: None,
                        title: if k % 40 == 20 {
                            "Fortbildung".into()
                        } else {
                            "Folgetermin".into()
                        },
                        note: String::new(),
                    };
                    let who = match k {
                        _ if k % 40 == 20 => NewAttendee::Nobody,
                        _ if k % 12 == 1 => NewAttendee::NewContact(ContactData {
                            name: format!("{} {}", CONTACTS[k % CONTACTS.len()], k % 97),
                            phone: "0171 5550142".into(),
                        }),
                        _ => NewAttendee::Patient(self.patients[k % self.patients.len()]),
                    };
                    let id = store
                        .book_appointments(self.user, &who, &[data])
                        .unwrap()
                        .remove(0);
                    // A blocked time has no other state than „planned“.
                    if k % 40 == 20 {
                        continue;
                    }
                    let state = match k % 10 {
                        0 | 2 | 4 | 6 | 8 => AppointmentState::Done,
                        3 => AppointmentState::Missed,
                        5 => AppointmentState::CancelledByPatient,
                        7 => AppointmentState::CancelledByPractice,
                        _ => continue,
                    };
                    let a = store.appointment(&id).unwrap().unwrap();
                    let cancelled_at = (state == AppointmentState::CancelledByPatient).then(|| {
                        day.at(7, 0, 0, 0)
                            .in_tz("Europe/Berlin")
                            .unwrap()
                            .timestamp()
                    });
                    let changed = Appointment {
                        state,
                        cancelled_at,
                        ..a
                    };
                    store.change_appointments(self.user, &[changed]).unwrap();
                }
            }
        }
    }

    /// 40 series of 26 weeks after the working hours, across the day that is
    /// kept and those ahead.
    fn add_series(&self, store: &mut Store, first: Date) {
        for s in 0..40usize {
            let start = first.saturating_add(i64::try_from(s % 5).unwrap().days());
            let dates: Vec<AppointmentData> = (0..26)
                .map(|week| AppointmentData {
                    person: self.people[s / 5 % 3].clone(),
                    room: None,
                    day: start.saturating_add((week * 7i64).days()),
                    time: TimeRange::lasting(1080 + u16::try_from(s / 15).unwrap() * 30, 30)
                        .unwrap(),
                    type_id: None,
                    title: "Behandlungsreihe".into(),
                    note: String::new(),
                })
                .collect();
            let who = NewAttendee::Patient(self.patients[s * 7 % self.patients.len()]);
            store.book_appointments(self.user, &who, &dates).unwrap();
        }
    }
}

fn setup(dir: &DataDir) {
    let request = SetupRequest {
        practice: PracticeInfo::default(),
        owner_login: "bench".into(),
        owner_name: "Bench".into(),
        owner_password: PASSWORD.into(),
    };
    let (session, _) = setup_practice(dir, &request, KdfParams::default()).unwrap();
    // Fill through the store for speed; the session is measured below.
    let (user, key) = openprax_store::users::unlock(&session.lock(), "bench", PASSWORD).unwrap();
    let mut store = Store::open(dir, &key).unwrap();
    let letters = [
        "a", "e", "i", "o", "u", "ba", "de", "fi", "go", "ku", "la", "me",
    ];
    let patients: Vec<MasterData> = (0..20_000)
        .map(|i| {
            let part = |n: usize| letters[i / n % letters.len()];
            let name = ["Mu", part(1728), part(144), part(12), part(1)].concat();
            MasterData::new(&name, "Max", date(1970, 1, 1))
        })
        .collect();
    let mut resource = |kind, name: &str| {
        let data = ResourceData {
            kind,
            user: None,
            name: name.into(),
            colour: 0,
            active: true,
        };
        store.save_calendar_resource(user, None, &data).unwrap()
    };
    let people = ["Anna", "Berta", "Clara"].map(|n| resource(ResourceKind::Person, n));
    let rooms = ["Raum 1", "Raum 2"].map(|n| resource(ResourceKind::Room, n));
    let practice = Practice {
        user,
        patients: store.import_patients(user, &patients).unwrap(),
        people: people.to_vec(),
        rooms: rooms.to_vec(),
    };
    for year in 0..10i16 {
        let days = working_days(date(2015 + year, 1, 1), 250);
        practice.fill(&mut store, &days);
        let after = date(2016 + year, 6, 1);
        store.clean_up_calendar(after, after, after).unwrap();
    }
    // 250 days that are kept, and 84 that are ahead.
    practice.fill(&mut store, &working_days(date(2026, 7, 1), 334));
    // Mondays to Fridays from 5 April 2027: 26 weeks, until the end of September.
    practice.add_series(&mut store, date(2027, 4, 5));
    let slots = (1..=5)
        .map(|d| WorkSlot {
            weekday: Weekday::from_monday_one_offset(d).unwrap(),
            time: TimeRange::new(480, 1080).unwrap(),
        })
        .collect();
    let hours = WorkHours {
        resource: None,
        valid_from: date(2020, 1, 1),
        slots,
    };
    store.set_work_hours(user, &hours).unwrap();
}

/// What the week view needs: appointments, conflicts of each, places.
fn draw(s: &Session, from: Date, to: Date, now: Timestamp) -> usize {
    let view = s.calendar(from, to, now).unwrap();
    let mut items = Vec::new();
    let mut hints = 0;
    for a in &view.appointments {
        let column = a.data.day.day().unsigned_abs().into();
        items.push((column, a.data.time));
        let booking = Booking {
            id: a.id.clone(),
            day: a.data.day,
            time: a.data.time,
            person: a.data.person.clone(),
            room: a.data.room.clone(),
            patient: None,
        };
        hints += view.agenda.conflicts(&booking).len();
    }
    blocks(&items).len() + hints
}

#[allow(clippy::too_many_lines)] // a linear script
fn main() {
    let tmp = tempfile::TempDir::new().unwrap();
    // OPENPRAX_BUDGETS_DIR keeps the dataset for the memory probe, as in
    // budgets.rs; it must not exist yet.
    let dir = DataDir::new(
        std::env::var_os("OPENPRAX_BUDGETS_DIR")
            .map_or_else(|| tmp.path().join("praxis"), std::path::PathBuf::from),
    );
    let now: Timestamp = NOW.parse().unwrap();
    let begin = Instant::now();
    setup(&dir);
    eprintln!("setup: {:.1} s", begin.elapsed().as_secs_f64());
    let mut s = Session::unlock(&dir, "bench", PASSWORD).unwrap();

    let mut failed = false;
    println!("\n{:<44} {:>12} {:>10}", "Metric", "Median", "Budget");
    let mut check = |name, budget: Option<u64>, median: Duration| {
        let over = budget.is_some_and(|b| median > Duration::from_millis(b));
        failed |= over;
        println!(
            "{name:<44} {:>9.2} ms {:>10} {}",
            median.as_secs_f64() * 1000.0,
            budget.map_or("–".to_owned(), |b| format!("{b} ms")),
            if over { "ÜBERSCHRITTEN" } else { "" }
        );
    };

    let week = (date(2027, 6, 14), date(2027, 6, 20));
    let first = measure(1, || assert!(draw(&s, week.0, week.1, now) >= 300));
    check("Open the first week (300 appointments)", Some(100), first);
    let mut settings = s.calendar_settings().unwrap();
    settings.delete_after_months = 12;
    settings.state = Some(openprax_domain::holiday::State::Bayern);
    s.set_calendar_settings(&settings).unwrap();
    let time = measure(9, || assert!(draw(&s, week.0, week.1, now) >= 300));
    check("Open a week (300 appointments)", Some(100), time);
    let time = measure(9, || assert!(draw(&s, TODAY, TODAY, now) >= 60));
    check("Open a day (60)", Some(100), time);
    let time = measure(9, || {
        let days = s.calendar_overview(date(2027, 5, 31), date(2027, 7, 4));
        assert_eq!(days.unwrap().len(), 35);
    });
    check("Open a month", Some(100), time);

    let view = s.calendar(TODAY, TODAY, now).unwrap();
    let mut wanted = view.appointments[0].data.clone();
    wanted.time = TimeRange::lasting(485, 60).unwrap();
    let patient = view
        .appointments
        .iter()
        .find_map(|a| match &a.who {
            openprax_app::Who::Patient(p) => Some(p.id),
            _ => None,
        })
        .expect("a patient on that day");
    let who = NewAttendee::Patient(patient);
    let one = std::slice::from_ref(&wanted);
    let time = measure(9, || {
        let hints = s.check_appointments(&who, one, &[]).unwrap();
        assert!(!hints[0].conflicts.is_empty());
    });
    check("Conflicts while typing", Some(50), time);

    let mut id = String::new();
    let time = measure(9, || {
        s.check_appointments(&who, one, &[]).unwrap();
        id = s.book_appointments(&who, one, now).unwrap().remove(0);
    });
    check("Book, with the check", Some(30), time);
    let mut back = false;
    let time = measure(9, || {
        let a = s.appointment_history(&id).unwrap().pop().unwrap();
        let mut data = a.data.clone();
        data.day = if back { TODAY } else { date(2027, 6, 16) };
        back = !back;
        let refs = [a.reference()];
        s.check_appointments(&who, std::slice::from_ref(&data), &refs)
            .unwrap();
        let [r] = refs;
        s.change_appointments(&[(r, data)], now).unwrap();
    });
    check("Move, with the check", Some(30), time);
    let mut arrived = false;
    let time = measure(9, || {
        let a = s.appointment_history(&id).unwrap().pop().unwrap();
        arrived = !arrived;
        let next = if arrived {
            AppointmentState::CancelledByPractice
        } else {
            AppointmentState::Planned
        };
        s.set_appointment_state(&[a.reference()], next, None, now)
            .unwrap();
    });
    check("Change the state", Some(30), time);

    // The preview is made before; what is saved is what it showed, checked once
    // more. Both are measured: the preview is the check of 52 dates.
    let first = AppointmentData {
        day: TODAY,
        ..wanted.clone()
    };
    let time = measure(5, || {
        let lines = s.preview_series(&who, &first, 1, MAX_SERIES, now).unwrap();
        assert_eq!(lines.len(), MAX_SERIES);
    });
    check("Preview of a series of 52", Some(200), time);
    let mut saves: Vec<Duration> = (0..5)
        .map(|_| {
            let lines = s.preview_series(&who, &first, 1, MAX_SERIES, now).unwrap();
            let begin = Instant::now();
            assert_eq!(s.book_series(&who, &lines, now).unwrap().len(), MAX_SERIES);
            begin.elapsed()
        })
        .collect();
    saves.sort();
    check("Save a series of 52, with the check", Some(200), saves[2]);

    // Nobody is free for ten hours: every day has to be looked at.
    let search = FreeSearch {
        person: wanted.person.clone(),
        room: wanted.room.clone(),
        minutes: 600,
        weekdays: Vec::new(),
        part: DayPart::Any,
        from: (TODAY, 0),
        until: date(2027, 9, 30),
        grid: 15,
        limit: 10,
    };
    let time = measure(9, || {
        assert!(s.free_times(&search, now).unwrap().is_empty());
    });
    check("Next free time, 3.5 full months", Some(100), time);
    let six_months = FreeSearch {
        minutes: 60,
        until: date(2027, 12, 15),
        ..search
    };
    let time = measure(9, || {
        assert_eq!(s.free_times(&six_months, now).unwrap().len(), 10);
    });
    check("Next free time over six months", Some(100), time);
    let time = measure(9, || {
        s.open_patient(patient, None).unwrap();
        s.timeline(patient, 50, None).unwrap();
        assert!(!s.patient_appointments(patient).unwrap().is_empty());
    });
    check("Open a Karteikarte with „Termine“", Some(100), time);

    // Whoever has a coming appointment is active: asked anew for every search.
    let time = [
        StatusFilter::All,
        StatusFilter::Active,
        StatusFilter::Inactive,
    ]
    .into_iter()
    .flat_map(|status| ["", "p", "patient 1970"].map(|q| (status, q)))
    .map(|(status, q)| {
        let list = PatientList {
            status,
            order: ListOrder::Name,
            today: TODAY,
        };
        measure(9, || drop(s.list_patients(q, &list, 200).unwrap()))
    })
    .max()
    .unwrap();
    check("Patient search by status, slowest", Some(50), time);

    // The lists of what is left of earlier days (REQ-CAL-12): every appointment
    // of the 12 months kept that was not finished, and those that were missed
    // or cancelled. Nobody has a budget for them in the spec, so the ones of
    // the lists of billing apply.
    let mut open_ends = 0;
    let time = measure(5, || {
        open_ends = s.open_ends(now).unwrap().len();
        assert!(open_ends > 1_000, "{open_ends}");
    });
    check("List of open ends", Some(200), time);
    eprintln!("  {open_ends} open ends");
    let mut missed = 0;
    let time = measure(5, || {
        missed = s.missed_appointments(now).unwrap().len();
        assert!(missed > 1_000, "{missed}");
    });
    check("List of missed appointments", Some(200), time);
    eprintln!("  {missed} missed or cancelled late");
    let options = DayListOptions::default();
    let time = measure(5, || {
        let pdf = s.day_list(TODAY, &options, now).unwrap();
        assert!(pdf.starts_with(b"%PDF"));
    });
    check("Day list as PDF (60 appointments)", Some(300), time);

    // One working day after the other. The date is confirmed, and the first run
    // clears what had piled up before.
    let at = |day: Date| {
        let morning = day.at(8, 0, 0, 0).in_tz("Europe/Berlin");
        morning.unwrap().timestamp()
    };
    let mut day = date(2027, 7, 6);
    s.confirm_date(at(day.yesterday().unwrap())).unwrap();
    s.clean_up_calendar(at(day)).unwrap();
    let time = measure(3, || {
        day = day.tomorrow().unwrap();
        let CleanUp::Done(report) = s.clean_up_calendar(at(day)).unwrap() else {
            panic!("nothing deleted")
        };
        assert_eq!(report.appointments, 60);
    });
    check("Daily deletion (60 appointments)", Some(200), time);
    let time = measure(1, || {
        assert!(s.verify(None).unwrap().0.is_ok());
    });
    check("Check of the whole audit log", None, time);

    if failed {
        eprintln!("\nA budget was exceeded.");
        std::process::exit(1);
    }
}
