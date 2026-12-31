//! The calendar in the walk-through (P5-10 to P5-19): a made-up week of a
//! practice with two practitioners, a room, a holiday and an absence. The clock
//! is set to a Tuesday in that week, so that the pictures do not depend on the
//! day they are made.

use openprax_domain::Role;
use std::path::Path;

use jiff::ToSpan;
use jiff::civil::{Date, Weekday, date};
use openprax_app::{
    AppointmentData, AppointmentRef, AppointmentTypeData, CalendarSettings, ContactData,
    NewAttendee, ResourceData, ResourceKind, ServiceData, Session, TypeService,
};
use openprax_domain::PatientId;
use openprax_domain::billing::VatKind;
use openprax_domain::calendar::{AppointmentState as State, TimeRange};
use openprax_domain::holiday;
use openprax_domain::money::Cents;
use openprax_domain::patient::MasterData;
use openprax_domain::planning::{Absence, WorkHours, WorkSlot};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::demo::{font_scale, snapshot};
use crate::{
    AppWindow, Booking, Calendar, CalendarLinks, CalendarPaper, CalendarSetup, CardAppointments,
    CleanUp, FollowUp, LinkRow, Patients, Records, Today, calendar_ui, clean_up_ui, patients_ui,
};

const MONDAY: Date = date(2027, 5, 3);
/// Tuesday, 4 May 2027, 10:20 in Berlin.
const NOW: &str = "2027-05-04T08:20:00Z";

const PEOPLE: [(&str, &str); 9] = [
    ("Berger", "Lukas"),
    ("Schneider", "Katharina"),
    ("Schulz", "Peter"),
    ("Yılmaz", "Deniz"),
    ("Hoffmann", "Renate"),
    ("Nowak", "Piotr"),
    ("Lindemann", "Marie-Luise"),
    ("Özdemir", "Elif"),
    ("Krüger", "Hans"),
];

struct Practice {
    erika: String,
    jonas: String,
    room: String,
    types: Vec<String>,
    people: Vec<PatientId>,
}

fn settings(s: &mut Session) {
    let mut settings = CalendarSettings {
        state: Some(holiday::State::Bayern),
        ..CalendarSettings::default()
    };
    settings.local_holidays = vec!["Mariä Himmelfahrt".into()];
    s.set_calendar_settings(&settings).unwrap();
}

fn practice(s: &mut Session) -> Practice {
    settings(s);
    let me = s.user().clone();
    let mut resource = |kind, name: &str, user, colour| {
        let data = ResourceData {
            kind,
            user,
            name: name.into(),
            colour,
            active: true,
        };
        s.save_calendar_resource(None, &data).unwrap()
    };
    let erika = resource(ResourceKind::Person, &me.display_name, Some(me.id), 0);
    let jonas = resource(ResourceKind::Person, "Jonas Beispiel", None, 1);
    let room = resource(ResourceKind::Room, "Raum 1", None, 7);
    let service = ServiceData {
        number: "21.1".into(),
        title: "Akupunktur einschließlich Pulsdiagnose und Auswahl der Punkte".into(),
        fee: Cents(2600),
        vat: VatKind::Healing,
        active: true,
    };
    let service = s.save_service(None, &service).unwrap().id;
    let types = [
        ("Erstgespräch", 90, 3),
        ("Folgetermin", 45, 1),
        ("Akupunktur", 60, 5),
        ("Telefontermin", 15, 6),
    ]
    .map(|(title, minutes, colour)| {
        let data = AppointmentTypeData {
            title: title.into(),
            minutes,
            colour,
            active: true,
            services: if title == "Akupunktur" {
                vec![TypeService {
                    service_id: service.clone(),
                    quantity: 1,
                }]
            } else {
                vec![]
            },
        };
        s.save_appointment_type(None, &data).unwrap()
    });
    let slots = [
        (Weekday::Monday, 9 * 60, 13 * 60),
        (Weekday::Monday, 14 * 60, 18 * 60),
        (Weekday::Tuesday, 9 * 60, 13 * 60),
        (Weekday::Tuesday, 14 * 60, 18 * 60),
        (Weekday::Wednesday, 9 * 60, 13 * 60),
        (Weekday::Thursday, 9 * 60, 18 * 60),
        (Weekday::Friday, 9 * 60, 15 * 60),
    ];
    let slot = |(weekday, from, to)| WorkSlot {
        weekday,
        time: TimeRange::new(from, to).unwrap(),
    };
    s.set_work_hours(&WorkHours {
        resource: None,
        valid_from: date(2027, 1, 1),
        slots: slots.map(slot).to_vec(),
    })
    .unwrap();
    s.save_absence(
        None,
        &Absence {
            resource: Some(jonas.clone()),
            from: day(4),
            to: day(4),
            time: None,
        },
    )
    .unwrap();
    let people = PEOPLE.map(|(surname, given)| {
        let mut data = MasterData::new(surname, given, date(1976, 5, 17));
        data.phone = "030 5550123".into();
        s.create_patient(&data).unwrap().id
    });
    Practice {
        erika,
        jonas,
        room,
        types: types.to_vec(),
        people: people.to_vec(),
    }
}

fn day(offset: i32) -> Date {
    MONDAY.saturating_add(offset.days())
}

/// Books one, and returns how it is referred to.
fn book(
    s: &mut Session,
    p: &Practice,
    (offset, start, minutes): (i32, u16, u16),
    kind: Option<usize>,
    (person, room): (&str, bool),
    who: &NewAttendee,
) -> AppointmentRef {
    let data = AppointmentData {
        person: person.to_owned(),
        room: room.then(|| p.room.clone()),
        day: day(offset),
        time: TimeRange::lasting(start, minutes).unwrap(),
        type_id: kind.map(|k| p.types[k].clone()),
        title: if *who == NewAttendee::Nobody {
            "Teambesprechung".into()
        } else {
            String::new()
        },
        note: String::new(),
    };
    let ids = s
        .book_appointments(who, &[data], calendar_ui::now())
        .unwrap();
    AppointmentRef {
        id: ids[0].clone(),
        version: 1,
    }
}

fn week(s: &mut Session, p: &Practice) {
    let patient = |i: usize| NewAttendee::Patient(p.people[i]);
    let (erika, jonas) = (p.erika.as_str(), p.jonas.as_str());
    // Long over: these are due to be deleted.
    calendar_ui::set_clock("2026-03-02T08:00:00Z".parse().ok());
    for weeks in [58, 59, 60] {
        book(
            s,
            p,
            (-7 * weeks, 540, 45),
            Some(1),
            (erika, false),
            &patient(0),
        );
    }
    calendar_ui::set_clock(NOW.parse().ok());
    // Monday is over.
    let mut done = vec![
        book(s, p, (0, 540, 45), Some(1), (erika, true), &patient(0)),
        book(s, p, (0, 600, 60), Some(2), (erika, true), &patient(1)),
        book(s, p, (0, 540, 90), Some(0), (jonas, false), &patient(2)),
    ];
    let missed = book(s, p, (0, 840, 45), Some(1), (erika, false), &patient(3));
    // Today: one is over, one is here, two are at the same time.
    done.push(book(
        s,
        p,
        (1, 540, 60),
        Some(2),
        (erika, true),
        &patient(4),
    ));
    let here = book(s, p, (1, 615, 45), Some(1), (erika, false), &patient(5));
    book(s, p, (1, 660, 60), Some(2), (erika, true), &patient(6));
    book(s, p, (1, 675, 15), Some(3), (erika, false), &patient(7));
    let cancelled = book(s, p, (1, 840, 90), Some(0), (erika, true), &patient(1));
    book(s, p, (1, 540, 45), Some(1), (jonas, false), &patient(0));
    book(s, p, (1, 600, 30), None, (jonas, false), &patient(2));
    let phone = NewAttendee::NewContact(ContactData {
        name: "Neumann".into(),
        phone: "0171 5550199".into(),
    });
    book(s, p, (1, 645, 90), Some(0), (jonas, true), &phone);
    for person in [erika, jonas] {
        book(
            s,
            p,
            (1, 780, 60),
            None,
            (person, false),
            &NewAttendee::Nobody,
        );
    }
    book(s, p, (1, 960, 45), Some(1), (erika, false), &patient(3));
    // The rest of the week.
    for (offset, start, kind, i) in [
        (2, 540, 1, 6),
        (2, 600, 2, 7),
        (2, 675, 0, 5),
        (4, 540, 2, 4),
        (4, 615, 1, 0),
        (4, 660, 3, 1),
        (4, 720, 0, 3),
    ] {
        let minutes = [90, 45, 60, 15][kind];
        book(
            s,
            p,
            (offset, start, minutes),
            Some(kind),
            (erika, kind == 2),
            &patient(i),
        );
    }
    let now = calendar_ui::now();
    s.set_appointment_state(&done, State::Done, None, now)
        .unwrap();
    s.set_appointment_state(&[missed], State::Missed, None, now)
        .unwrap();
    s.set_appointment_state(&[here], State::Arrived, None, now)
        .unwrap();
    let message = "2027-05-04T06:10:00Z".parse().ok();
    s.set_appointment_state(&[cancelled], State::CancelledByPatient, message, now)
        .unwrap();
}

fn line(ui: &AppWindow, text: &str) {
    let b = ui.global::<Booking>();
    b.set_line(text.into());
    b.invoke_line_edited();
}

/// One step after the other; returns whether there are more.
#[allow(clippy::too_many_lines)] // a linear script of UI steps
pub fn step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let c = ui.global::<Calendar>();
    let b = ui.global::<Booking>();
    match n {
        0 => {
            calendar_ui::set_clock(NOW.parse().ok());
            ui.set_font_scale(font_scale());
            snapshot(ui, dir, "c00-start");
            c.invoke_load();
        }
        1 => {
            snapshot(ui, dir, "c01-noch-niemand");
            calendar_ui::with_session(|s, _| {
                let p = practice(s);
                week(s, &p);
            });
            ui.invoke_show_patients();
        }
        2 => c.invoke_load(),
        4 => {
            snapshot(ui, dir, "c02-tag");
            c.invoke_key("down".into());
            c.invoke_key("right".into());
        }
        5 => {
            snapshot(ui, dir, "c03-tag-anderer-termin");
            c.invoke_key("week".into());
        }
        6 => {
            snapshot(ui, dir, "c04-woche");
            c.invoke_key("month".into());
        }
        7 => {
            snapshot(ui, dir, "c05-monat");
            c.invoke_key("list".into());
        }
        8 => {
            snapshot(ui, dir, "c06-liste");
            c.invoke_key("day".into());
            c.invoke_toggle_names();
        }
        9 => {
            snapshot(ui, dir, "c07-namen-verborgen");
            c.invoke_toggle_names();
            c.invoke_key("today".into());
            c.invoke_key("left".into());
            c.invoke_key("left".into());
            c.invoke_new_appointment();
        }
        10 => {
            snapshot(ui, dir, "c08-neuer-termin");
            line(ui, "morgen um 3 schneider");
        }
        11 => {
            snapshot(ui, dir, "c09-frage");
            line(ui, "fr 9:30 s");
        }
        12 => {
            snapshot(ui, dir, "c10-mehrere-personen");
            line(ui, "fr 9:30 schneider folgetermin");
            b.invoke_save(false);
        }
        13 => {
            snapshot(ui, dir, "c11-konflikt");
            line(ui, "fr 14:00 weber 0171 5550142 60");
            b.invoke_without_record();
        }
        14 => {
            snapshot(ui, dir, "c12-ohne-akte");
            b.invoke_save(true);
        }
        15 => {
            snapshot(ui, dir, "c13-eingetragen");
            c.invoke_act("move".into());
            c.invoke_key("up".into());
            c.invoke_key("left".into());
            c.invoke_key("enter".into());
        }
        16 => {
            snapshot(ui, dir, "c14-verschieben");
            c.invoke_back();
            // At large sizes it is the form.
            b.invoke_cancel();
            c.invoke_act("cancel".into());
            c.set_panel_open(true);
        }
        17 => {
            snapshot(ui, dir, "c15-absagen");
            c.invoke_back();
            c.invoke_go("today".into());
            c.invoke_key("up".into());
            c.invoke_key("up".into());
            c.invoke_act("history".into());
            c.set_panel_open(true);
        }
        18 => {
            snapshot(ui, dir, "c16-verlauf");
            c.invoke_back();
            c.invoke_act("edit".into());
        }
        19 => {
            snapshot(ui, dir, "c17-aendern");
            b.invoke_cancel();
            ui.set_dark(true);
        }
        20 => {
            snapshot(ui, dir, "c18-dunkel");
            c.invoke_key("week".into());
        }
        21 => {
            snapshot(ui, dir, "c19-woche-dunkel");
            ui.set_dark(false);
            c.invoke_key("day".into());
            ui.global::<CalendarPaper>().invoke_open();
        }
        22.. => return setup_step(ui, dir, n),
        _ => {}
    }
    true
}

/// Moves the focus with Tab until it is on the element with this name, as
/// somebody without a mouse has to.
fn tab_to(ui: &AppWindow, label: &str) {
    use i_slint_core::item_tree::ParentItemTraversalMode::StopAtPopups;
    use slint::platform::{Key, WindowEvent};
    let focused = || {
        let window = i_slint_core::window::WindowInner::from_pub(ui.window());
        let mut item = window.focus_item.borrow().upgrade();
        for _ in 0..8 {
            let i = item?;
            let what = i_slint_core::accessibility::AccessibleStringProperty::Label;
            if let Some(name) = i.accessible_string_property(what) {
                return Some(name);
            }
            item = i.parent_item(StopAtPopups);
        }
        None
    };
    for _ in 0..100 {
        if focused().is_some_and(|name| name == label) {
            return crate::scroll::to_focus(ui);
        }
        let text: slint::SharedString = Key::Tab.into();
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        // As the window's event hook does in the real app.
        crate::scroll::to_focus(ui);
    }
    println!("demo: failed: {label} not reached with Tab");
}

/// „Kalender einrichten“ and the question about the date.
fn setup_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let c = ui.global::<CalendarSetup>();
    match n {
        22 => {
            snapshot(ui, dir, "c29-drucken");
            ui.global::<Calendar>().invoke_back();
            c.invoke_load();
        }
        23 => {
            snapshot(ui, dir, "c20-einrichten");
            c.invoke_start_resource(1);
        }
        24 => tab_to(ui, "Benutzer dazu"),
        25 => {
            snapshot(ui, dir, "c21-behandler");
            c.invoke_close_form();
            tab_to(ui, "Arbeitszeiten gelten ab");
        }
        26 => {
            snapshot(ui, dir, "c22-arbeitszeiten");
            c.invoke_start_absence(-1);
        }
        27 => {
            c.set_absence_from("fr".into());
            c.set_absence_time("9 bis abends".into());
            c.invoke_save_absence();
            tab_to(ui, "Abbrechen");
        }
        28 => {
            snapshot(ui, dir, "c23-abwesenheit");
            c.invoke_close_form();
            c.invoke_start_type(0);
        }
        29 => tab_to(ui, "Leistung zur Terminart suchen"),
        30 => {
            snapshot(ui, dir, "c24-terminart");
            c.invoke_close_form();
            tab_to(ui, "Absagefrist in Stunden (0: keine)");
        }
        31 => {
            snapshot(ui, dir, "c25-regeln");
            c.set_months_index(0);
            c.invoke_months_chosen();
            tab_to(ui, "Speichern und diese Termine löschen lassen");
        }
        32 => {
            snapshot(ui, dir, "c26-frist");
            calendar_ui::with_session(|s, _| {
                s.confirm_date("2027-02-01T08:00:00Z".parse().unwrap())
                    .unwrap();
            });
            clean_up_ui::run(ui);
            ui.set_page("start".into());
        }
        33 => {
            snapshot(ui, dir, "c27-datum");
            ui.global::<CleanUp>().invoke_deny();
        }
        34 => {
            snapshot(ui, dir, "c28-datum-falsch");
            calendar_ui::with_session(|s, _| s.confirm_date(calendar_ui::now()).unwrap());
            clean_up_ui::run(ui);
            tab_to(ui, "Termine heute");
        }
        35.. => return card_step(ui, dir, n),
        _ => return false,
    }
    true
}

/// „Heute“ on the start page, and the appointments on the card.
fn card_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let p = ui.global::<Patients>();
    let r = ui.global::<Records>();
    let open = |surname: &str| {
        let found = calendar_ui::with_session(|s, _| {
            let hits = s.search_patients(surname, 1).unwrap().hits;
            let id = hits.first()?.id;
            Some((id, s.patient_appointments(id).unwrap()))
        });
        let (id, all) = found.flatten().unwrap();
        patients_ui::open_patient(ui, id);
        all
    };
    match n {
        35 => {
            snapshot(ui, dir, "c30-heute");
            ui.global::<Today>().invoke_key("arrived".into());
            ui.global::<Today>().invoke_toggle_earlier();
        }
        36 => {
            snapshot(ui, dir, "c31-heute-angekommen");
            open("Nowak");
        }
        37 => {
            snapshot(ui, dir, "c32-karte-termine");
            // The one of yesterday that he did not come to.
            let all = open("Yılmaz");
            calendar_ui::show_appointment(ui, &all[0]);
            ui.global::<Calendar>().invoke_act("note".into());
            ui.global::<CardAppointments>().invoke_toggle_all();
        }
        38 => {
            snapshot(ui, dir, "c33-karte-vermerk");
            p.invoke_save_quick_entry();
            r.set_closing(true);
        }
        39 => {
            snapshot(ui, dir, "c34-behandlung-abschliessen");
            r.set_cancel_coming(true);
            r.invoke_close_treatment();
        }
        40 => {
            snapshot(ui, dir, "c35-abgeschlossen");
            ui.global::<CardAppointments>().invoke_book();
            line(ui, "fr 14.5. 9:00");
        }
        41 => {
            snapshot(ui, dir, "c36-behandlung-beendet");
            ui.global::<Booking>().invoke_reopen();
        }
        42 => {
            snapshot(ui, dir, "c37-wieder-aufgenommen");
            ui.global::<Booking>().invoke_cancel();
            ui.set_page("start".into());
        }
        43 => {
            snapshot(ui, dir, "c38-heute-frueheres-offen");
            ui.global::<FollowUp>().invoke_load();
        }
        44 => {
            snapshot(ui, dir, "c39-nachbereitung");
            ui.global::<FollowUp>().invoke_step(0, 0, "done".into());
        }
        45 => {
            snapshot(ui, dir, "c40-nachbereitung-schritt");
            tab_to(ui, "Nicht erschienen und kurzfristig abgesagt");
        }
        46 => {
            snapshot(ui, dir, "c41-versaeumt");
            // At noon the one of eleven o'clock is done.
            calendar_ui::set_clock("2027-05-04T10:05:00Z".parse().ok());
            let all = open("Lindemann");
            calendar_ui::show_appointment(ui, &all[0]);
            ui.global::<Calendar>().invoke_act("done".into());
        }
        47 => {
            snapshot(ui, dir, "c42-erledigt-leistungen");
            ui.set_page("calendar".into());
            ui.global::<Calendar>().invoke_new_appointment();
        }
        48.. => return series_step(ui, dir, n),
        _ => return false,
    }
    true
}

/// A series with its preview, the search for free times, and the choice for
/// „dieser und alle folgenden“.
fn series_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let b = ui.global::<Booking>();
    match n {
        48 => {
            line(ui, "do 6.5. 10:00 schneider 30");
            b.set_series_on(true);
            b.invoke_series_toggled(true);
            b.set_series_every("1".into());
            b.set_series_times("4".into());
            b.invoke_series_preview();
        }
        49 => {
            snapshot(ui, dir, "c43-serie-vorschau");
            b.invoke_series_pick(1);
            b.invoke_series_skip();
        }
        50 => {
            snapshot(ui, dir, "c44-serie-uebersprungen");
            b.invoke_series_pick(2);
            b.set_series_day("28.5.".into());
            b.set_series_start("15:00".into());
            b.invoke_series_move();
        }
        51 => {
            snapshot(ui, dir, "c45-serie-verlegt");
            // The first Enter only says what the hints are about.
            b.invoke_save(false);
        }
        52 => {
            snapshot(ui, dir, "c46-serie-hinweise");
            b.invoke_save(true);
        }
        53 => {
            snapshot(ui, dir, "c47-serie-eingetragen");
            b.invoke_cancel();
            ui.global::<Calendar>().invoke_new_appointment();
        }
        54 => {
            line(ui, "15:00 schneider 30");
            b.set_free_on(true);
            b.invoke_free_toggled(true);
            tab_to(ui, "Suchen");
        }
        55 => {
            snapshot(ui, dir, "c48-freie-zeit");
            b.invoke_free_pick(1);
        }
        56 => {
            snapshot(ui, dir, "c49-freie-zeit-uebernommen");
            b.invoke_cancel();
            let found = calendar_ui::with_session(|s, _| {
                let id = s.search_patients("Schneider", 1).unwrap().hits.first()?.id;
                s.patient_appointments(id)
                    .unwrap()
                    .into_iter()
                    .find(|a| a.series.is_some())
            });
            let a = found.flatten().unwrap();
            calendar_ui::show_appointment(ui, &a);
            let c = ui.global::<Calendar>();
            c.invoke_act("cancel".into());
            c.set_panel_open(true);
        }
        57 => {
            snapshot(ui, dir, "c50-serie-absagen");
            ui.global::<Calendar>().invoke_back();
            // A series of 20 after the working hours, and the whole of it moved.
            let found = calendar_ui::with_session(|s, _| {
                let id = s.search_patients("Krüger", 1).unwrap().hits.first()?.id;
                let first = AppointmentData {
                    day: "2027-07-07".parse().ok()?,
                    time: TimeRange::lasting(22 * 60, 30)?,
                    person: s.calendar_resources().unwrap().remove(0).id,
                    room: None,
                    type_id: None,
                    title: String::new(),
                    note: String::new(),
                };
                let who = NewAttendee::Patient(id);
                let lines = s
                    .preview_series(&who, &first, 1, 20, calendar_ui::now())
                    .unwrap();
                s.book_series(&who, &lines, calendar_ui::now()).unwrap();
                s.patient_appointments(id)
                    .unwrap()
                    .into_iter()
                    .find(|a| a.series.is_some())
            });
            let a = found.flatten().unwrap();
            calendar_ui::show_appointment(ui, &a);
            ui.global::<Calendar>().invoke_act("edit".into());
            b.set_scope_all(true);
            b.set_start("22:15".into());
            b.invoke_field_edited("start".into());
        }
        58 => {
            snapshot(ui, dir, "c51-serie-viele-hinweise");
            b.invoke_cancel();
        }
        59.. => return names_step(ui, dir, n),
        _ => return false,
    }
    true
}

/// The calendar file with names: the choice, and the file that is kept, once
/// it holds names, and once the stick is gone and the old file still has them.
fn names_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let (c, p) = (ui.global::<CalendarSetup>(), ui.global::<CalendarPaper>());
    let keep = |folder: &str, holds_names| {
        let person = calendar_ui::with_session(|s, _| s.calendar_resources().unwrap().remove(0).id);
        crate::with_app(|app| {
            app.config.calendar_file = Some(crate::config::CalendarFile {
                person: person.unwrap(),
                path: dir.join(folder).join("praxis.ics"),
                holds_names,
            });
        });
    };
    let sure = "Ich habe die Hinweise gelesen und möchte Namen in der Kalenderdatei.";
    let cal = ui.global::<Calendar>();
    // Every move of the focus needs a step of its own: the new page takes it
    // when it is drawn.
    match n {
        59 => {
            std::fs::create_dir_all(dir.join("stick")).unwrap();
            keep("stick", false);
            ui.set_page("calendar".into());
            cal.invoke_back();
            p.invoke_open();
        }
        60 | 66 | 72 => tab_to(ui, "Zieldatei der Kalenderdatei"),
        61 => {
            snapshot(ui, dir, "c52-datei-ohne-namen");
            cal.invoke_back();
            c.invoke_load();
        }
        62 => tab_to(ui, "Namen einschalten"),
        63 => {
            snapshot(ui, dir, "c53-namen-einrichten");
            tab_to(ui, sure);
            c.set_names_confirm(true);
            tab_to(ui, "Namen einschalten");
            c.invoke_set_names(true);
        }
        64 => {
            snapshot(ui, dir, "c54-namen-eingeschaltet");
            c.invoke_back();
        }
        65 | 71 => p.invoke_open(),
        67 => {
            snapshot(ui, dir, "c55-datei-mit-namen");
            // The stick is pulled out.
            keep("weg", true);
            cal.invoke_back();
            c.invoke_load();
        }
        68 => tab_to(ui, "Namen ausschalten"),
        69 => c.invoke_set_names(false),
        70 => {
            snapshot(ui, dir, "c56-namen-aus-fehler");
            c.invoke_back();
        }
        73 => {
            snapshot(ui, dir, "c57-datei-warnung");
            cal.invoke_back();
        }
        _ => return rights_step(ui, dir, n),
    }
    true
}

/// Therapeuten limited to their own appointments (E-18): the setting, and the
/// calendar of one who has a calendar and of one who has none.
fn rights_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let c = ui.global::<CalendarSetup>();
    let cal = ui.global::<Calendar>();
    let sign_in = |login: &str| {
        ui.invoke_lock();
        ui.set_login(login.into());
        ui.set_password("ein-langes-passwort".into());
        ui.invoke_unlock();
    };
    match n {
        74 => {
            calendar_ui::with_session(|s, _| {
                for (login, name) in [("jonas", "Jonas Beispiel"), ("theo", "Theo Ohnekalender")] {
                    s.create_user(login, name, Role::Therapeut, "ein-langes-passwort")
                        .unwrap();
                }
                let users = s.users().unwrap();
                let jonas = users.iter().find(|u| u.login == "jonas").map(|u| u.id);
                let all = s.calendar_resources().unwrap();
                let own = all.into_iter().find(|r| r.data.name == "Jonas Beispiel");
                let own = own.unwrap();
                let data = openprax_app::ResourceData {
                    user: jonas,
                    ..own.data
                };
                s.save_calendar_resource(Some(&own.id), &data).unwrap();
            });
            c.invoke_load();
        }
        // The hint names who would see nothing; reaching the button brings the
        // checkbox and the sentence into view.
        75 => tab_to(ui, "Therapeuten sehen und ändern die Termine aller"),
        76 => {
            c.set_therapists_see_all(false);
            tab_to(ui, "Regeln speichern");
        }
        77 => {
            snapshot(ui, dir, "c58-rechte-einrichten");
            c.invoke_save_rules(false);
        }
        78 => sign_in("jonas"),
        82 | 90 => cal.invoke_load(),
        84 => {
            snapshot(ui, dir, "c59-nur-eigene-termine");
            sign_in("theo");
        }
        92 => {
            snapshot(ui, dir, "c60-ohne-eigenen-kalender");
            sign_in("erika");
        }
        93.. => return link_step(ui, dir, n),
        _ => {}
    }
    true
}

/// A calendar at a provider. The demo goes nowhere: what a provider would have
/// answered is put on the page.
fn link_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let c = ui.global::<CalendarSetup>();
    let l = ui.global::<CalendarLinks>();
    match n {
        100 => c.invoke_load(),
        101 => tab_to(ui, "Kalender verbinden"),
        102 => {
            snapshot(ui, dir, "c61-handy");
            l.invoke_start();
        }
        103 => tab_to(ui, "Kalender suchen"),
        104 => {
            snapshot(ui, dir, "c62-handy-anmelden");
            l.set_calendars(ModelRc::new(VecModel::from(vec!["Praxis".into()])));
            l.set_names(true);
        }
        105 => tab_to(ui, "Verbinden"),
        106 => {
            snapshot(ui, dir, "c63-handy-namen");
            l.invoke_cancel();
            let row = |title: &str, info: &str, failed| LinkRow {
                title: title.into(),
                info: info.into(),
                failed,
            };
            l.set_rows(ModelRc::new(VecModel::from(vec![
                row(
                    "Erika Musterfrau → „Praxis“ bei p12-caldav.icloud.com",
                    "Nur Zeiten, keine Namen; zuletzt übertragen am 04.05.2027 um 10:20.",
                    false,
                ),
                row(
                    "Jonas Beispiel → „Arbeit“ bei cloud.example.org",
                    "Zeiten und Namen; nicht aktuell. Benutzername oder Passwort stimmen nicht. \
                     Viele Anbieter verlangen ein eigenes App-Passwort.",
                    true,
                ),
            ])));
            l.set_failure_short(
                "Kalender auf dem Handy nicht aktuell. Siehe Kalender → Einrichten.".into(),
            );
        }
        107 => tab_to(ui, "Jetzt übertragen"),
        108 => {
            snapshot(ui, dir, "c64-handy-verbunden");
            return false;
        }
        _ => {}
    }
    true
}
