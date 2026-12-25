//! The calendar (P5-08 to P5-19), used without a mouse. The clock stands on
//! Tuesday, 4 May 2027, 10:20.

use jiff::civil::{Date, date};
use openprax_app::{
    AppointmentData, AppointmentTypeData, AppointmentView, CleanUp as Step, NewAttendee,
    TypeService,
};
use openprax_domain::PatientId;
use openprax_domain::Role;
use openprax_domain::calendar::{AppointmentState as State, TimeRange};
use openprax_domain::patient::MasterData;

use super::*;
use crate::{
    Booking, Calendar, CalendarPaper, CalendarSetup, CardAppointments, CleanUp, FollowUp, OPENED,
    Today, calendar_ui, clean_up_ui, patients_ui, today_ui,
};

const MONDAY: Date = date(2027, 5, 3);
const TUESDAY: Date = date(2027, 5, 4);
const WEDNESDAY: Date = date(2027, 5, 5);

fn clock(at: &str) {
    calendar_ui::set_clock(Some(at.parse().unwrap()));
    calendar_ui::forget_last();
}

pub async fn all(ui: &AppWindow) {
    clock("2027-05-04T08:20:00Z");
    let people = [("Kaiser", "Berta"), ("Kaiser", "Bruno"), ("Voss", "Clara")].map(|(s, g)| {
        let data = MasterData::new(s, g, date(1961, 2, 3));
        session(|s| s.create_patient(&data).unwrap().id)
    });
    setting_up(ui).await;
    booking_on_the_phone(ui).await;
    a_conflict_needs_a_decision(ui).await;
    an_unclear_time_is_asked_about(ui).await;
    somebody_without_a_record(ui).await;
    a_new_patient(ui).await;
    moving_and_cancelling(ui).await;
    somebody_else_was_faster(ui);
    on_paper(ui).await;
    a_blocked_record(ui, people[0]).await;
    today_on_the_start_page(ui, people).await;
    on_the_card(ui, people[2]).await;
    about_an_earlier_day(ui, people[2]);
    done_leads_to_the_services(ui, people[2]).await;
    what_is_left_of_earlier_days(ui, people[2]).await;
    before_the_treatment_ends(ui, people).await;
    nothing_stays_on_screen(ui).await;
    at_large_text(ui).await;
    a_wrong_date_is_noticed(ui).await;
    reception_and_billing(ui).await;
    calendar_ui::set_clock(None);
}

// --- Helpers ------------------------------------------------------------------

/// Name, given name, time and state of everybody on a day.
fn booked(day: Date) -> Vec<(String, String, State)> {
    let view = session(|s| s.calendar(day, day, calendar_ui::now()).unwrap());
    let one = |a: &AppointmentView| (a.who.label().to_owned(), a.data.time.to_string(), a.state);
    let mut all: Vec<_> = view.appointments.iter().map(one).collect();
    all.sort_by(|a, b| a.1.cmp(&b.1));
    all
}

fn appointment(day: Date, who: &str) -> AppointmentView {
    let view = session(|s| s.calendar(day, day, calendar_ui::now()).unwrap());
    let found = view.appointments.into_iter().find(|a| a.who.label() == who);
    found.unwrap_or_else(|| panic!("nobody called {who} on {day}: {:?}", booked(day)))
}

/// Written elsewhere: straight into the data, half an hour long.
fn book(who: PatientId, day: Date, start: u16) -> String {
    book_as(who, day, start, None)
}

fn book_as(who: PatientId, day: Date, start: u16, type_id: Option<String>) -> String {
    session(|s| {
        let person = s.calendar_resources().unwrap().remove(0).id;
        let data = AppointmentData {
            day,
            time: TimeRange::lasting(start, 30).unwrap(),
            person,
            room: None,
            type_id,
            title: String::new(),
            note: String::new(),
        };
        s.book_appointments(&NewAttendee::Patient(who), &[data], calendar_ui::now())
            .unwrap()
            .remove(0)
    })
}

/// Waits until the focus is where the next key belongs: it moves only after the
/// new part of the page exists.
async fn focus_on(ui: &AppWindow, part: &str) {
    let start = Instant::now();
    while !focused(ui).is_some_and(|l| l.contains(part)) {
        assert!(
            start.elapsed() < TIMEOUT,
            "the focus is on {:?} instead of „{part}“ (page {} {}, form open: {}, error „{}“)",
            focused(ui),
            ui.get_page(),
            ui.global::<CalendarSetup>().get_form(),
            ui.global::<Booking>().get_open(),
            ui.global::<Booking>().get_error(),
        );
        // Nothing is drawn here; a search creates the new elements as well.
        let _ = find(ui, part);
        sleep(Duration::from_millis(10)).await;
    }
}

async fn open_calendar(ui: &AppWindow) {
    if ui.get_page() == "calendar" {
        press(ui, "Start");
        sleep(Duration::from_millis(30)).await;
    }
    shortcut(ui, &[Key::Control], "t");
    assert_eq!(ui.get_page(), "calendar");
}

/// A new appointment by its line; the focus is in the line.
async fn new_line(ui: &AppWindow, text: &str) {
    shortcut(ui, &[Key::Control, Key::Shift], "T");
    focus_on(ui, "Termin in einer Zeile").await;
    type_text(ui, text);
}

fn go_to(ui: &AppWindow, day: &str) {
    fill(ui, "Zum Tag", day);
    tab_to(ui, "Zum Tag");
    shortcut(ui, &[], Key::Return);
}

fn message(ui: &AppWindow) -> String {
    ui.global::<Calendar>().get_message().into()
}

fn texts(model: &slint::ModelRc<SharedString>) -> String {
    model.iter().collect::<Vec<_>>().join("\n")
}

/// Everything on screen that has a name or a value.
fn on_screen(ui: &AppWindow) -> String {
    let seen = Rc::new(RefCell::new(String::new()));
    let all = seen.clone();
    ElementQuery::from_root(ui)
        .match_descendants()
        .match_predicate(move |e| {
            for text in [
                e.accessible_label(),
                e.accessible_value(),
                e.accessible_description(),
            ] {
                *all.borrow_mut() += text.as_deref().unwrap_or_default();
                *all.borrow_mut() += "\n";
            }
            false
        })
        .find_first();
    seen.take()
}

// --- Workflows -----------------------------------------------------------------

/// From nothing to working hours, a type and an absence.
async fn setting_up(ui: &AppWindow) {
    let c = ui.global::<CalendarSetup>();
    shortcut(ui, &[Key::Control], "t");
    assert_eq!(ui.get_page(), "calendar");
    el_containing(ui, "Für den Kalender braucht openPrax zuerst jemanden");
    press(ui, "Mit „Erika Musterfrau“ beginnen");
    assert!(!ui.global::<Calendar>().get_empty());

    press(ui, "Kalender einrichten");
    assert_eq!(ui.get_page(), "calendar-setup");
    tab_to(ui, "Behandler oder Raum hinzufügen");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Name im Kalender").await;
    type_text(ui, "Jonas Beispiel\n");
    assert_eq!(c.get_form_error(), "");
    assert_eq!(c.get_resources().row_count(), 2);
    // The next one can be added at once.
    focus_on(ui, "Behandler oder Raum hinzufügen").await;

    // Hours: a mistake names the day, and what was typed stays.
    tab_to(ui, "Arbeitszeit Montag");
    type_text(ui, "9-13, 14 bis abends\n");
    assert!(c.get_hours_error());
    assert!(
        c.get_hours_status().starts_with("Montag"),
        "{}",
        c.get_hours_status()
    );
    fill(ui, "Arbeitszeit Montag", "9-13, 14-18");
    press(ui, "Montag auf Dienstag bis Freitag übertragen");
    press(ui, "Arbeitszeiten speichern");
    assert!(!c.get_hours_error(), "{}", c.get_hours_status());
    let hours = session(|s| s.work_hours().unwrap());
    assert_eq!(hours.len(), 1);
    assert_eq!(hours[0].slots.len(), 10, "five days, twice each");

    tab_to(ui, "Terminart hinzufügen");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Bezeichnung, zum Beispiel „Erstgespräch“").await;
    type_text(ui, "Folgetermin");
    shortcut(ui, &[], Key::Tab);
    type_text(ui, "dreiviertel\n");
    assert_ne!(c.get_form_error(), "");
    assert_eq!(c.get_form(), "type", "the form stays open with its input");
    fill(ui, "Dauer in Minuten", "45");
    tab_to(ui, "Speichern");
    shortcut(ui, &[], Key::Return);
    assert_eq!(c.get_form_error(), "");
    assert_eq!(c.get_types().row_count(), 1);

    // An absence over the end of a year, with days as people write them.
    tab_to(ui, "Abwesenheit eintragen");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Erster Tag").await;
    type_text(ui, "24.12.");
    shortcut(ui, &[], Key::Tab);
    type_text(ui, "2.1.\n");
    assert_eq!(c.get_form_error(), "");
    let absences = session(|s| {
        s.absences(date(2027, 12, 1), date(2028, 2, 1))
            .unwrap()
            .into_iter()
            .map(|a| (a.absence.from, a.absence.to))
            .collect::<Vec<_>>()
    });
    assert_eq!(absences, [(date(2027, 12, 24), date(2028, 1, 2))]);

    // Rules: a time zone that does not exist is refused.
    let zone = "Zeitzone der Praxis (in Deutschland: Europe/Berlin)";
    tab_to(ui, zone);
    fill(ui, zone, "Europa/Berlin");
    tab_to(ui, "Regeln speichern");
    shortcut(ui, &[], Key::Return);
    assert!(c.get_rules_error());
    tab_to(ui, zone);
    fill(ui, zone, "Europe/Berlin");
    tab_to(ui, "Absagefrist in Stunden (0: keine)");
    fill(ui, "Absagefrist in Stunden (0: keine)", "24");
    tab_to(ui, "Regeln speichern");
    shortcut(ui, &[], Key::Return);
    assert_eq!(c.get_rules_status(), "Gespeichert.");
    let settings = session(|s| s.calendar_settings().unwrap());
    assert_eq!(settings.notice_hours, 24);

    tab_to(ui, "← Kalender");
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "calendar");
    sleep(Duration::from_millis(30)).await;
    assert_eq!(c.get_resources().row_count(), 0, "the page is emptied");
}

/// What the whole phase is for: from anywhere to a saved appointment with one
/// shortcut, one line and Enter.
async fn booking_on_the_phone(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    press(ui, "Start");
    new_line(ui, "mi 9:30 voss folgetermin").await;
    assert_eq!(ui.get_page(), "calendar", "also from another page");
    assert_eq!(b.get_person(), "Voss, Clara");
    assert_eq!(b.get_length(), "45", "the type brings its length");
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(
        booked(WEDNESDAY),
        [(
            "Voss, Clara".into(),
            "09:30 bis 10:15".into(),
            State::Planned
        )]
    );
    // As it can be repeated on the phone.
    assert_eq!(
        message(ui),
        "Eingetragen: Voss, Clara, Mittwoch, 5. Mai 2027, 09:30 bis 10:15 Uhr, Erika Musterfrau."
    );

    // Two people have this name: Enter alone does not take the first one. The
    // arrows choose, Enter takes that one, and the next Enter saves.
    new_line(ui, "mi 11 uhr kaiser 30").await;
    assert_eq!(b.get_hits().row_count(), 2);
    shortcut(ui, &[], Key::Return);
    assert_ne!(b.get_error(), "");
    assert_eq!(b.get_person(), "");
    shortcut(ui, &[], Key::DownArrow);
    shortcut(ui, &[], Key::DownArrow);
    shortcut(ui, &[], Key::Return);
    assert_eq!(b.get_person(), "Kaiser, Bruno");
    assert_eq!(booked(WEDNESDAY).len(), 1, "nothing is saved yet");
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(booked(WEDNESDAY)[1].0, "Kaiser, Bruno");

    // From a free time in the calendar the line needs only the name.
    focus_on(ui, "Kalender, ").await;
    shortcut(ui, &[], Key::DownArrow);
    let place = ui.global::<Calendar>().get_spoken();
    assert!(place.contains("11:30") && place.contains("frei"), "{place}");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Termin in einer Zeile").await;
    type_text(ui, "berta 15 min");
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(
        booked(WEDNESDAY)[2],
        (
            "Kaiser, Berta".into(),
            "11:30 bis 11:45".into(),
            State::Planned
        )
    );
}

/// Two appointments at the same time are possible, but not by accident.
async fn a_conflict_needs_a_decision(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    new_line(ui, "mi 9:45 berta 30").await;
    let speaks_against = texts(&b.get_conflicts());
    assert!(speaks_against.contains("Voss, Clara"), "{speaks_against}");
    shortcut(ui, &[], Key::Return);
    assert!(b.get_open(), "the first Enter only shows why not");
    assert_eq!(booked(WEDNESDAY).len(), 3);
    focus_on(ui, "Trotzdem eintragen").await;
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(booked(WEDNESDAY).len(), 4);
}

/// „3“ can be in the night or in the afternoon. The line does not guess, and
/// says what to write.
async fn an_unclear_time_is_asked_about(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    new_line(ui, "do um 3 voss").await;
    assert!(texts(&b.get_questions()).contains("15:00"));
    assert_eq!(b.get_start(), "");
    shortcut(ui, &[], Key::Return);
    assert!(b.get_open());
    assert_ne!(b.get_error(), "");
    assert_eq!(b.get_line(), "do um 3 voss", "what was typed stays");
    assert_eq!(b.get_person(), "Voss, Clara");
    // Esc leaves without a trace.
    shortcut(ui, &[], Key::Escape);
    assert!(!b.get_open());
    assert_eq!(b.get_line(), "");
    assert_eq!(booked(date(2027, 5, 6)), []);
}

async fn somebody_without_a_record(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let c = ui.global::<Calendar>();
    new_line(ui, "fr 14:00 neumann 0171 5550142").await;
    shortcut(ui, &[], Key::Return);
    assert!(b.get_open(), "nobody has been chosen");
    assert_ne!(b.get_error(), "");
    tab_to(ui, "Nur Name und Telefon");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Telefon").await;
    assert_eq!(b.get_contact_name(), "Neumann");
    assert_eq!(b.get_contact_phone(), "0171 5550142");
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    let friday = date(2027, 5, 7);
    assert_eq!(booked(friday)[0].0, "Neumann");

    // On the day itself a record is created, and the appointment goes with it.
    press(ui, "Zu einer Akte zuordnen …");
    focus_on(ui, "Akte suchen").await;
    press(ui, "Neue Akte anlegen …");
    assert_eq!(ui.get_page(), "patient-form");
    // The calendar notices that it has been left.
    sleep(Duration::from_millis(30)).await;
    let form = ui.global::<Patients>().get_form();
    assert_eq!(form.surname, "Neumann");
    assert_eq!(form.phone, "0171 5550142");
    fill(ui, "Vorname(n) *", "Nora");
    fill(ui, "Geburtsdatum * (TT.MM.JJJJ)", "01.02.1990");
    press(ui, "Anlegen");
    until("the way back", || ui.get_page() == "calendar").await;
    assert_eq!(booked(friday)[0].0, "Neumann, Nora", "{}", message(ui));
    assert_eq!(c.get_who(), "Neumann, Nora");
    assert_eq!(session(|s| s.contacts().unwrap()).len(), 0);
}

/// Somebody calls for the first time and wants a record at once.
async fn a_new_patient(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    new_line(ui, "fr 16:00 otto lange 60").await;
    tab_to(ui, "Als neuen Patienten anlegen …");
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "patient-form");
    // The calendar notices that it has been left.
    sleep(Duration::from_millis(30)).await;
    let form = ui.global::<Patients>().get_form();
    assert_eq!(
        (form.surname.as_str(), form.given.as_str()),
        ("Lange", "Otto")
    );
    fill(ui, "Geburtsdatum * (TT.MM.JJJJ)", "05.06.1955");
    press(ui, "Anlegen");
    until("the way back", || ui.get_page() == "calendar").await;
    assert!(b.get_open(), "the appointment waited");
    assert_eq!(b.get_person(), "Lange, Otto");
    assert_eq!(b.get_start(), "16:00");
    press(ui, "Eintragen");
    let friday = date(2027, 5, 7);
    assert_eq!(booked(friday)[1].0, "Lange, Otto");

    // Given up half way: the form is still there, nobody has been created.
    new_line(ui, "fr 17:00 paul klein 30").await;
    press(ui, "Als neuen Patienten anlegen …");
    sleep(Duration::from_millis(30)).await;
    press(ui, "Abbrechen");
    until("the way back", || ui.get_page() == "calendar").await;
    assert!(b.get_open());
    assert_eq!(b.get_start(), "17:00");
    press(ui, "Abbrechen (Esc)");
    assert!(!b.get_open());
}

async fn moving_and_cancelling(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    new_line(ui, "heute 15:00 voss 60").await;
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Kalender, ").await;
    assert_eq!(c.get_who(), "Voss, Clara");

    // V, two steps down, Enter.
    type_text(ui, "v");
    assert_eq!(c.get_action(), "move");
    shortcut(ui, &[], Key::DownArrow);
    shortcut(ui, &[], Key::DownArrow);
    assert!(c.get_move_text().contains("15:30"), "{}", c.get_move_text());
    assert_eq!(
        appointment(TUESDAY, "Voss, Clara").data.time.start(),
        15 * 60,
        "only Enter moves it"
    );
    shortcut(ui, &[], Key::Return);
    assert_eq!(c.get_action(), "");
    let a = appointment(TUESDAY, "Voss, Clara");
    assert_eq!((a.data.time.start(), a.version), (15 * 60 + 30, 2));

    // Cancelled today for today: at short notice.
    shortcut(ui, &[], Key::Delete);
    focus_on(ui, "Wer hat abgesagt?").await;
    assert_eq!(c.get_cancel_time(), "10:20");
    fill(ui, "Uhrzeit der Absage", "gestern");
    press(ui, "Absagen");
    assert_eq!(c.get_action(), "cancel", "a mistake keeps the form");
    assert!(c.get_message_is_error(), "{}", message(ui));
    fill(ui, "Uhrzeit der Absage", "9:05");
    press(ui, "Absagen");
    assert_eq!(c.get_action(), "", "{}", message(ui));
    let a = appointment(TUESDAY, "Voss, Clara");
    assert_eq!(a.state, State::CancelledByPatient);
    assert!(a.late, "the notice period is 24 hours");
    assert!(c.get_state().contains("Kurzfristig"), "{}", c.get_state());

    // The history knows every step.
    focus_on(ui, "Kalender, ").await;
    press(ui, "Verlauf");
    focus_on(ui, "Zurück").await;
    assert_eq!(c.get_history().row_count(), 3);
    shortcut(ui, &[], Key::Escape);
    assert_eq!(c.get_action(), "");
}

/// The view is older than the stored appointment.
fn somebody_else_was_faster(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let c = ui.global::<Calendar>();
    let elsewhere = |who: &str, start: u16| {
        let a = appointment(WEDNESDAY, who);
        let mut data = a.data.clone();
        data.time = openprax_domain::calendar::TimeRange::lasting(start, 30).unwrap();
        session(|s| {
            s.change_appointments(&[(a.reference(), data)], calendar_ui::now())
                .unwrap();
        });
    };
    let choose = |who: &str| {
        go_to(ui, "5.5.");
        el_containing(ui, who).invoke_accessible_default_action();
        assert_eq!(c.get_who(), who);
    };
    choose("Kaiser, Bruno");
    press(ui, "Ändern …");
    fill(ui, "Uhrzeit", "16:00");
    fill(ui, "Notiz", "bringt Befunde mit");
    elsewhere("Kaiser, Bruno", 12 * 60);
    press(ui, "Speichern");
    assert!(b.get_open(), "nothing is replaced unseen");
    let error = b.get_error();
    assert!(
        error.contains("inzwischen geändert") && error.contains("12:00"),
        "{error}"
    );
    assert_eq!(b.get_start(), "16:00", "the input stays");
    assert_eq!(b.get_note(), "bringt Befunde mit");
    let start = |who| appointment(WEDNESDAY, who).data.time.start();
    assert_eq!(start("Kaiser, Bruno"), 12 * 60);
    press(ui, "Speichern");
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(start("Kaiser, Bruno"), 16 * 60, "now it was a decision");

    // The same for a state: the page shows what holds now.
    choose("Kaiser, Bruno");
    let a = appointment(WEDNESDAY, "Kaiser, Bruno");
    press(ui, "Absagen (Entf)");
    elsewhere("Kaiser, Bruno", 17 * 60);
    press(ui, "Absagen");
    assert!(c.get_message_is_error(), "{}", message(ui));
    let now = appointment(WEDNESDAY, "Kaiser, Bruno");
    assert_eq!((now.state, now.version), (State::Planned, a.version + 1));
    assert!(texts(&c.get_facts()).contains("17:00"), "read again");
    shortcut(ui, &[], Key::Escape);
}

/// The list of a day, a slip for the patient, and the file for the phone, which
/// follows every change.
async fn on_paper(ui: &AppWindow) {
    let opened = || OPENED.with(RefCell::take);
    opened();
    let c = ui.global::<CalendarPaper>();
    open_calendar(ui).await;
    go_to(ui, "4.5.");
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    assert_eq!(c.get_day(), "04.05.2027", "the day shown");
    fill(ui, "Tag", "gestern vielleicht");
    press(ui, "Liste drucken");
    assert!(ui.global::<Calendar>().get_message_is_error());
    fill(ui, "Tag", "morgen");
    press(ui, "Liste drucken");
    let files = opened();
    assert_eq!(files.len(), 1, "{}", message(ui));
    assert!(files[0].1.starts_with(b"%PDF"));
    assert_eq!(ui.global::<Calendar>().get_action(), "", "closed");
    // Looking at the log is logged as well.
    let log = session(|s| s.access_log(None, None, 2).unwrap());
    assert_eq!(log[1].action, "day_list: 05.05.2027");

    // The file, once by itself and then after a change.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("praxis");
    // The way back to the calendar is over.
    focus_on(ui, "Kalender, ").await;
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    press(ui, "Datei speichern");
    assert!(message(ui).contains("wohin"), "{}", message(ui));
    fill(ui, "Zieldatei der Kalenderdatei", path.to_str().unwrap());
    press(ui, "Nach jeder Änderung aktualisieren");
    press(ui, "Datei speichern");
    let path = path.with_extension("ics");
    let read = || std::fs::read_to_string(&path).unwrap();
    let before = read().matches("SUMMARY:Belegt").count();
    assert!(!read().contains("Voss"));
    new_line(ui, "fr 14.5. 16:00 voss 30").await;
    shortcut(ui, &[], Key::Return);
    assert!(!ui.global::<Booking>().get_open());
    assert_eq!(read().matches("SUMMARY:Belegt").count(), before + 1);
    assert!(read().contains("DTSTART:20270514T140000Z"), "{}", read());

    // The new appointment is chosen: its patient takes a slip along.
    opened();
    go_to(ui, "14.5.");
    until("the appointment", || {
        ui.global::<Calendar>().get_blocks().row_count() > 0
    })
    .await;
    ui.global::<Calendar>().invoke_pick_block(0);
    press(ui, "Terminzettel drucken");
    assert_eq!(opened().len(), 1, "{}", message(ui));

    // No longer kept: another change leaves the file alone.
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    assert!(c.get_kept().contains("praxis.ics"));
    press(ui, "Nicht mehr aktualisieren");
    assert_eq!(c.get_kept(), "");
    press(ui, "Zurück");
    let old = read();
    let a = appointment(date(2027, 5, 14), "Voss, Clara");
    session(|s| {
        s.set_appointment_state(&[a.reference()], State::Withdrawn, None, calendar_ui::now())
            .unwrap();
    });
    calendar_ui::reload(ui);
    assert_eq!(read(), old);
    go_to(ui, "heute");
}

/// The calendar does not say whose it is. The Inhaber gets to the record with a
/// reason, which is logged.
async fn a_blocked_record(ui: &AppWindow, berta: PatientId) {
    let c = ui.global::<Calendar>();
    session(|s| s.set_blocked(berta, true, "Widerspruch").unwrap());
    press(ui, "Start");
    sleep(Duration::from_millis(30)).await;
    open_calendar(ui).await;
    go_to(ui, "5.5.");
    let seen = on_screen(ui);
    assert!(!seen.contains("Berta"), "{seen}");
    el_containing(ui, "Gesperrte Akte").invoke_accessible_default_action();
    assert!(find(ui, "Verschieben (V)").is_none());
    press(ui, "Akte öffnen … (Enter)");
    focus_on(ui, "Grund").await;
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "calendar", "not without a reason");
    assert!(c.get_message_is_error());
    type_text(ui, "Auskunft an die Patientin\n");
    assert_eq!(ui.get_page(), "card", "{}", message(ui));
    let name = ui.global::<Patients>().get_card_name();
    assert!(name.contains("Berta"), "{name}");
    sleep(Duration::from_millis(30)).await;
    assert_eq!(c.get_reason(), "");
    session(|s| s.set_blocked(berta, false, "Versehen").unwrap());
    press(ui, "Start");
}

/// Who comes today, and one key for each step. What was wrong is taken back.
async fn today_on_the_start_page(ui: &AppWindow, [berta, bruno, _]: [PatientId; 3]) {
    let t = ui.global::<Today>();
    book(berta, TUESDAY, 10 * 60);
    book(bruno, TUESDAY, 11 * 60);
    ui.set_page("settings".into());
    until("an empty start page", || t.get_rows().row_count() == 0).await;
    press(ui, "Start");
    until("today", || t.get_rows().row_count() > 0).await;
    let title = t.get_title();
    assert_eq!(title, "Heute, Dienstag, 4. Mai 2027 · noch 2 Termine");
    // Two that are open, and the one that was cancelled for this afternoon.
    assert_eq!(t.get_rows().row_count(), 3);

    tab_to(ui, "Termine heute");
    assert!(t.get_spoken().contains("Berta"), "{}", t.get_spoken());
    type_text(ui, "a");
    let state = |who| appointment(TUESDAY, who).state;
    assert_eq!(
        state("Kaiser, Berta"),
        State::Arrived,
        "{}",
        t.get_message()
    );
    press(ui, "Rückgängig");
    assert_eq!(
        state("Kaiser, Berta"),
        State::Planned,
        "{}",
        t.get_message()
    );
    assert!(!t.get_can_undo(), "once");
    tab_to(ui, "Termine heute");
    type_text(ui, "a");
    assert_eq!(state("Kaiser, Berta"), State::Arrived);

    // Bruno has not arrived yet: only that is offered.
    press(ui, "Angekommen");
    assert_eq!(
        state("Kaiser, Bruno"),
        State::Arrived,
        "{}",
        t.get_message()
    );

    tab_to(ui, "Termine heute");
    type_text(ui, "n");
    let seen = on_screen(ui);
    assert!(
        !seen.contains("Kaiser") && seen.contains("K., B."),
        "{seen}"
    );
    type_text(ui, "n");
    assert!(on_screen(ui).contains("Kaiser, Bruno"));

    // An hour later nobody has said that they are done.
    clock("2027-05-04T09:45:00Z");
    today_ui::refresh(ui);
    el_containing(ui, "Kaiser, Bruno").invoke_accessible_default_action();
    assert_eq!(ui.get_page(), "card");
    let p = ui.global::<Patients>();
    assert!(p.get_card_name().contains("Bruno"));
    assert_eq!(p.get_entry_about(), "", "today needs no other date");
    until("an empty start page", || t.get_rows().row_count() == 0).await;
    press(ui, "Start");
    until("today", || t.get_rows().row_count() > 0).await;
    assert!(on_screen(ui).contains("noch offen"));
    for who in ["Kaiser, Berta", "Kaiser, Bruno"] {
        let a = appointment(TUESDAY, who);
        session(|s| {
            s.set_appointment_state(&[a.reference()], State::Done, None, calendar_ui::now())
                .unwrap();
        });
    }
    today_ui::refresh(ui);
    // What is over is out of the way, but not gone.
    assert_eq!(t.get_rows().row_count(), 1);
    press(ui, "Vergangene zeigen (2)");
    assert_eq!(t.get_rows().row_count(), 3);
    press(ui, "Vergangene ausblenden");
    clock("2027-05-04T08:20:00Z");
}

/// The next appointment is on the card, and a new one is one line away.
async fn on_the_card(ui: &AppWindow, clara: PatientId) {
    let c = ui.global::<CardAppointments>();
    let b = ui.global::<Booking>();
    patients_ui::open_patient(ui, clara);
    assert_eq!(ui.get_page(), "card");
    assert_eq!(c.get_rows().row_count(), 1);
    el_containing(ui, "Mittwoch, 5. Mai 2027, 09:30 bis 10:15");
    press(ui, "Neuer Termin …");
    assert_eq!(ui.get_page(), "calendar");
    assert_eq!(b.get_person(), "Voss, Clara");
    focus_on(ui, "Termin in einer Zeile").await;
    type_text(ui, "do 20.5. 9:00 30");
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(booked(date(2027, 5, 20))[0].0, "Voss, Clara");

    patients_ui::open_patient(ui, clara);
    assert_eq!(c.get_rows().row_count(), 2);
    // What was cancelled is there on demand.
    assert!(!on_screen(ui).contains("Kurzfristig abgesagt"));
    let all = c.get_more();
    assert!(all.starts_with("Alle anzeigen"), "{all}");
    press(ui, &all);
    assert!(c.get_rows().row_count() > 2);
    press(ui, "Nur die nächsten zeigen");
    el_containing(ui, "Donnerstag, 20. Mai 2027").invoke_accessible_default_action();
    assert_eq!(ui.get_page(), "calendar");
    let calendar = ui.global::<Calendar>();
    assert_eq!(calendar.get_who(), "Voss, Clara");
    let facts = texts(&calendar.get_facts());
    assert!(facts.contains("20. Mai 2027"), "{facts}");
}

/// Written today about yesterday: the entry has the date of the appointment,
/// and nothing about it is saved without the user.
fn about_an_earlier_day(ui: &AppWindow, clara: PatientId) {
    let p = ui.global::<Patients>();
    let id = book(clara, MONDAY, 10 * 60);
    let a = appointment(MONDAY, "Voss, Clara");
    assert_eq!(a.id, id);
    session(|s| {
        s.set_appointment_state(&[a.reference()], State::Missed, None, calendar_ui::now())
            .unwrap();
    });
    let entries = || session(|s| s.timeline(clara, 50, None).unwrap());
    let before = entries().len();
    calendar_ui::show_appointment(ui, &a);
    press(ui, "In Karteikarte vermerken …");
    assert_eq!(ui.get_page(), "card");
    let note = "Termin am 03.05.2027, 10:00 Uhr: nicht erschienen.";
    assert_eq!(p.get_quick_text(), format!("N: {note}"));
    assert_eq!(p.get_entry_about(), "Termin am Montag, 3. Mai 2027");
    assert_eq!(entries().len(), before, "only a draft");

    press(ui, "Speichern\n(Strg+Enter)");
    assert_eq!(p.get_card_error(), "");
    let new = entries().into_iter().find(|e| e.body == note).unwrap();
    assert_eq!(new.created_at, "2027-05-03T08:00:00Z");
    assert_ne!(new.recorded_at, new.created_at, "when it was written stays");
    el_containing(ui, "eingetragen am");

    // The next entry is about the same day, until the user says otherwise.
    assert_ne!(p.get_entry_about(), "");
    press(ui, "Datum von heute");
    assert_eq!(p.get_entry_about(), "");
    fill(ui, "Neuer Eintrag", "N: angerufen");
    press(ui, "Speichern\n(Strg+Enter)");
    let new = entries()
        .into_iter()
        .find(|e| e.body == "angerufen")
        .unwrap();
    assert_eq!(new.recorded_at[..10], new.created_at[..10]);

    // Another card starts without it.
    calendar_ui::show_appointment(ui, &a);
    press(ui, "Karteikarte öffnen (Enter)");
    assert_ne!(p.get_entry_about(), "");
    patients_ui::open_patient(ui, clara);
    assert_eq!(p.get_entry_about(), "");
}

/// „Erledigt“ goes on to the card with the services of the type. They are
/// recorded when the user saves them, and offered once.
async fn done_leads_to_the_services(ui: &AppWindow, clara: PatientId) {
    let t = ui.global::<Today>();
    let v = ui.global::<Svc>();
    let c = ui.global::<Calendar>();
    // Nothing can be recorded ahead of the real clock.
    clock("2026-05-05T08:20:00Z");
    let day = date(2026, 5, 5);
    let kind = session(|s| {
        let price = s.services(false).unwrap().remove(0);
        let data = AppointmentTypeData {
            title: "Nadeln".into(),
            minutes: 30,
            colour: 1,
            active: true,
            services: vec![TypeService {
                service_id: price.id,
                quantity: 2,
            }],
        };
        s.save_appointment_type(None, &data).unwrap()
    });
    for start in [540, 570, 600] {
        book_as(clara, day, start, Some(kind.clone()));
    }
    let recorded = || {
        let mut all = session(|s| s.performed_services(clara).unwrap());
        all.retain(|p| p.data.day == day);
        all.iter().map(|p| p.data.quantity).collect::<Vec<_>>()
    };
    let done = || {
        let all = booked(day);
        all.iter().filter(|a| a.2 == State::Done).count()
    };
    let start_page = async || {
        ui.set_page("settings".into());
        until("an empty start page", || t.get_rows().row_count() == 0).await;
        press(ui, "Start");
        until("today", || t.get_rows().row_count() > 0).await;
        tab_to(ui, "Termine heute");
    };

    // Others can see the screen: no record opens by itself.
    start_page().await;
    type_text(ui, "n");
    type_text(ui, "e");
    assert_eq!((ui.get_page().as_str(), done()), ("start", 1));
    assert!(t.get_can_undo(), "{}", t.get_message());
    type_text(ui, "n");
    assert!(!c.get_hide_names());

    type_text(ui, "e");
    assert_eq!(done(), 2, "{}", t.get_message());
    assert_eq!(ui.get_page(), "card");
    assert!(v.get_open());
    assert_eq!(v.get_day(), "05.05.2026");
    let items: Vec<_> = v.get_items().iter().map(|i| i.quantity).collect();
    assert_eq!(items, ["2"]);
    assert!(v.get_info().contains("Vorschlag für „Nadeln“"));
    assert_eq!(recorded(), [] as [u32; 0], "only a proposal");
    fill(
        ui,
        &el_containing(ui, "Anzahl ").accessible_label().unwrap(),
        "3",
    );
    press(ui, "Speichern (Strg+Enter)");
    assert_eq!(v.get_error(), "");
    assert!(!v.get_open());
    assert_eq!(recorded(), [3]);
    press(ui, "← Start (Esc)");
    assert_eq!(ui.get_page(), "start");

    // The third one of that day: a second bill for the same is not offered.
    start_page().await;
    type_text(ui, "e");
    assert_eq!((ui.get_page().as_str(), done()), ("start", 3));
    assert_eq!(recorded(), [3]);
    clock("2027-05-04T08:20:00Z");
}

/// Everything on „Nachbereitung“ with the keyboard alone (REQ-CAL-12).
async fn what_is_left_of_earlier_days(ui: &AppWindow, clara: PatientId) {
    let f = ui.global::<FollowUp>();
    let group = |n: usize| f.get_groups().row_data(n).unwrap();
    let rows = |n: usize| group(n).rows.row_count();
    let page = async || {
        shortcut(ui, &[Key::Control], "k");
        type_text(ui, "nachbereiten");
        shortcut(ui, &[], Key::Return);
        assert_eq!(ui.get_page(), "follow-up");
        // The list exists after the page was drawn.
        until("the page", || find(ui, "Noch offen").is_some()).await;
    };
    let kind = session(|s| {
        let types = s.appointment_types().unwrap();
        types.into_iter().find(|t| t.data.title == "Nadeln")
    });
    let kind = kind.map(|t| t.id);
    for start in [7 * 60, 8 * 60, 9 * 60] {
        book_as(clara, date(2027, 4, 30), start, kind.clone());
    }
    press(ui, "Einstellungen");
    sleep(Duration::from_millis(30)).await;
    press(ui, "Start");
    let due = "Von früheren Tagen: 3 Termine noch offen.";
    until("what is due", || f.get_due() == due).await;
    press(ui, "Nachbereiten …");
    assert_eq!(ui.get_page(), "follow-up");
    // One that she missed, and one that was cancelled too late.
    assert_eq!((rows(0), rows(1), rows(2)), (3, 0, 2));
    el_containing(ui, "Wird am 31.07.2027 gelöscht");

    tab_to(ui, "Noch offen");
    assert!(group(0).spoken.contains("07:00"), "{}", group(0).spoken);
    shortcut(ui, &[], Key::DownArrow);
    assert!(group(0).spoken.contains("08:00"), "{}", group(0).spoken);
    type_text(ui, "e");
    assert_eq!((rows(0), rows(1)), (2, 1), "{}", f.get_message());
    assert_eq!(ui.get_page(), "follow-up", "there may be more of them");
    assert_eq!(f.get_message(), "Voss, Clara: erledigt.");
    assert!(group(0).spoken.contains("09:00"), "the next one is chosen");
    press(ui, "Rückgängig");
    assert_eq!((rows(0), rows(1)), (3, 0));

    // The buttons of the chosen row can be reached, and the focus stays.
    tab_to(ui, "Noch offen");
    tab_to(ui, "Nicht erschienen");
    shortcut(ui, &[], Key::Return);
    assert_eq!((rows(0), rows(2)), (2, 3), "{}", f.get_message());
    assert_eq!(focused(ui).as_deref(), Some("Noch offen"));
    type_text(ui, "ee");
    assert_eq!((rows(0), rows(1), rows(2)), (0, 2, 3));
    el_containing(ui, "Es ist kein früherer Termin offen.");

    // From there to the card: the entry gets the day of the appointment.
    let unrecorded = "Erledigt, aber nicht in der Karteikarte";
    until("the second list", || find(ui, unrecorded).is_some()).await;
    tab_to(ui, unrecorded);
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "card");
    let p = ui.global::<Patients>();
    assert_eq!(p.get_entry_about(), "Termin am Freitag, 30. April 2027");
    // The services of the type are one key away, and come once.
    let v = ui.global::<Svc>();
    assert!(!v.get_open(), "the entry comes first");
    for _ in 0..2 {
        shortcut(ui, &[Key::Control], "g");
        assert!(v.get_open());
        assert_eq!(v.get_items().row_count(), 1);
    }
    assert_eq!(v.get_day(), "30.04.2027");
    press(ui, "Abbrechen (Esc)");
    fill(ui, "Neuer Eintrag", "B: Nacken weicher");
    press(ui, "Speichern\n(Strg+Enter)");
    assert_eq!(p.get_card_error(), "");
    shortcut(ui, &[], Key::Escape);
    assert_eq!(ui.get_page(), "follow-up", "back to where it began");
    assert_eq!((rows(0), rows(1), rows(2)), (0, 0, 3), "one for both");
    press(ui, "Einstellungen");
    sleep(Duration::from_millis(30)).await;
    page().await;
    assert_eq!(rows(2), 3);

    let missed = "Nicht erschienen und kurzfristig abgesagt";
    tab_to(ui, missed);
    tab_to(ui, "Behalten");
    shortcut(ui, &[], Key::Return);
    assert!(f.get_message().contains("längstens bis 31.12.2030"));
    el_containing(ui, "wird behalten, längstens bis 31.12.2030");
    tab_to(ui, "Nicht behalten");
    shortcut(ui, &[], Key::Return);
    assert!(find(ui, "Nicht behalten").is_none());

    assert!(on_screen(ui).contains("Voss"), "the check would find it");
    tab_to(ui, missed);
    type_text(ui, "n");
    let seen = on_screen(ui);
    assert!(!seen.contains("Voss") && seen.contains("V., C."), "{seen}");
    type_text(ui, "n");
    let g = group(2);
    let chosen = usize::try_from(g.row).unwrap();
    let name = g.rows.row_data(chosen).unwrap().row.title;
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "calendar");
    assert_eq!(ui.global::<Calendar>().get_who(), name);
    until("an empty page", || f.get_groups().row_count() == 0).await;
}

/// Nobody ends a treatment, blocks or deletes a record and forgets that the
/// patient still has an appointment.
async fn before_the_treatment_ends(ui: &AppWindow, [berta, bruno, _]: [PatientId; 3]) {
    let r = ui.global::<Records>();
    let b = ui.global::<Booking>();
    let state = |day, who| appointment(day, who).state;
    patients_ui::open_patient(ui, bruno);
    press(ui, "Behandlung abschließen");
    el_containing(
        ui,
        "noch ein Termin eingetragen, am Mittwoch, 5. Mai 2027 um 17:00 Uhr",
    );
    press(ui, "Abschließen");
    assert_eq!(r.get_error(), "");
    let bruno_comes = || state(WEDNESDAY, "Kaiser, Bruno");
    assert_eq!(bruno_comes(), State::Planned, "only if the user wants that");
    press(ui, "Wieder aufnehmen");
    press(ui, "Behandlung abschließen");
    press(ui, "Kommende Termine absagen");
    press(ui, "Abschließen");
    assert_eq!(r.get_error(), "");
    assert_eq!(bruno_comes(), State::CancelledByPractice);
    el_containing(ui, "Kein kommender Termin");

    // Bruno comes again after all.
    new_line(ui, "do 20.5. 10:00 bruno 30").await;
    let against = texts(&b.get_conflicts());
    assert!(against.contains("beendet"), "{against}");
    press(ui, "Behandlung wieder aufnehmen");
    assert_eq!(texts(&b.get_conflicts()), "", "{}", b.get_error());
    assert!(b.get_open(), "the appointment is not saved by that");
    focus_on(ui, "Eintragen").await;
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    let kept = session(|s| s.retention(bruno).unwrap());
    assert_eq!(kept.treatment_end, None);

    patients_ui::open_patient(ui, berta);
    press(ui, "Akte sperren …");
    el_containing(ui, "Im Kalender steht dann nur noch");
    press(ui, "Kommende Termine absagen");
    fill(ui, "Grund der Sperrung", "Löschwunsch");
    press(ui, "Sperren");
    assert_eq!(r.get_error(), "");
    session(|s| s.set_blocked(berta, false, "Versehen").unwrap());
    let coming = session(|s| s.coming_appointments(berta, calendar_ui::now()).unwrap());
    assert!(coming.is_empty(), "{coming:?}");

    // The treatment is long over, but there is still an appointment.
    let rosa = session(|s| {
        let data = MasterData::new("Alt", "Rosa", date(1950, 1, 1));
        s.create_patient(&data).unwrap().id
    });
    let day = date(2027, 5, 20);
    book(rosa, day, 12 * 60);
    session(|s| s.set_treatment_end(rosa, Some(date(2010, 6, 30))).unwrap());
    patients_ui::open_patient(ui, rosa);
    assert!(r.get_deletable(), "the period of the record itself is over");
    press(ui, "Akte endgültig löschen …");
    assert!(!r.get_delete_confirm());
    assert!(r.get_error().contains("Termine zuerst absagen"));
    let a = appointment(day, "Alt, Rosa");
    let practice = State::CancelledByPractice;
    session(|s| {
        s.set_appointment_state(&[a.reference()], practice, None, calendar_ui::now())
            .unwrap();
    });
    patients_ui::open_patient(ui, rosa);
    press(ui, "Akte endgültig löschen …");
    assert!(r.get_delete_confirm(), "{}", r.get_error());
    press(ui, "Start");
}

/// Nobody who comes to the desk later sees who was on the phone.
async fn nothing_stays_on_screen(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let c = ui.global::<Calendar>();
    let empty = |after: &str, names: bool| {
        assert!(!b.get_open(), "{after}");
        assert_eq!(b.get_line(), "", "{after}");
        assert_eq!(b.get_person(), "", "{after}");
        assert_eq!(b.get_query(), "", "{after}");
        assert_eq!(b.get_note(), "", "{after}");
        assert_eq!(b.get_hits().row_count(), 0, "{after}");
        assert_eq!(b.get_conflicts().row_count(), 0, "{after}");
        assert_eq!(c.get_blocks().row_count(), 0, "{after}");
        assert_eq!(c.get_rows().row_count(), 0, "{after}");
        for text in [c.get_who(), c.get_spoken(), c.get_message(), c.get_reason()] {
            assert_eq!(text, "", "{after}");
        }
        assert_eq!(c.get_facts().row_count(), 0, "{after}");
        let seen = on_screen(ui);
        assert!(!seen.contains("Befunde"), "{after}: {seen}");
        for name in ["Voss", "Kaiser", "Bruno"] {
            assert!(names || !seen.contains(name), "{name} {after}: {seen}");
        }
    };
    open_calendar(ui).await;
    assert!(on_screen(ui).contains("Voss"), "the check would find it");
    new_line(ui, "mi 9:30 voss 30").await;
    fill(ui, "Notiz", "bringt Befunde mit");
    press(ui, "Einstellungen");
    sleep(Duration::from_millis(50)).await;
    empty("on another page", false);

    open_calendar(ui).await;
    new_line(ui, "mi 9:30 voss 30").await;
    fill(ui, "Notiz", "bringt Befunde mit");
    press(ui, "Start");
    until("today", || ui.global::<Today>().get_rows().row_count() > 0).await;
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    empty("after locking", false);
    let card = ui.global::<CardAppointments>();
    assert_eq!(card.get_rows().row_count(), 0);
    assert_eq!(ui.global::<Patients>().get_entry_about(), "");
    assert_eq!(ui.global::<Today>().get_rows().row_count(), 0);
    let follow_up = ui.global::<FollowUp>();
    assert_eq!(
        (follow_up.get_groups().row_count(), follow_up.get_due()),
        (0, "".into())
    );
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
    // The names of today are on the start page again.
    empty("after unlocking", true);

    // Hidden names: initials only, also for the screen reader.
    open_calendar(ui).await;
    press(ui, "Namen verbergen");
    let seen = on_screen(ui);
    assert!(!seen.contains("Voss") && seen.contains("V., C."), "{seen}");
    press(ui, "Namen zeigen");
    assert!(on_screen(ui).contains("Voss"));
}

/// Twice the size: the day is a list, and whatever has the focus is in view.
async fn at_large_text(ui: &AppWindow) {
    let size = ui.window().size();
    ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
    ui.set_font_scale(2.0);
    let b = ui.global::<Booking>();
    open_calendar(ui).await;
    until("the list", || {
        find(ui, "Termine, Dienstag, 4. Mai 2027").is_some()
    })
    .await;
    focus_on(ui, "Termine, ").await;
    new_line(ui, "di 11.5. 9:30 voss 30").await;
    let window = 720.0;
    let in_view = |label: &str| {
        let e = el(ui, label);
        let (top, height) = (e.absolute_position().y, e.size().height);
        assert!(
            top >= 0.0 && top + height <= window,
            "„{label}“ is at {top} to {} of {window}",
            top + height
        );
    };
    in_view("Eintragen");
    for field in ["Uhrzeit", "Bei", "Notiz"] {
        tab_to(ui, field);
        in_view(field);
    }
    shortcut(ui, &[], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(booked(date(2027, 5, 11))[0].0, "Voss, Clara");

    // The start page is as wide as the window, and its list can be reached.
    press(ui, "Start");
    let t = ui.global::<Today>();
    until("today", || t.get_rows().row_count() > 0).await;
    tab_to(ui, "Termine heute");
    let rows = el(ui, "Termine heute");
    let right = rows.absolute_position().x + rows.size().width;
    assert!(right <= 1100.0, "the list ends at {right}");
    let top = rows.absolute_position().y;
    assert!((0.0..window).contains(&top), "the list begins at {top}");
    open_calendar(ui).await;

    // The long page of the settings follows the focus, too.
    press(ui, "Mehr …");
    press(ui, "Kalender einrichten");
    let last = "Zeitzone der Praxis (in Deutschland: Europe/Berlin)";
    tab_to(ui, last);
    in_view(last);
    tab_to(ui, "← Kalender");
    shortcut(ui, &[], Key::Return);

    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    sleep(Duration::from_millis(30)).await;
}

/// A computer that believes it is a year later would delete all of them.
async fn a_wrong_date_is_noticed(ui: &AppWindow) {
    let c = ui.global::<CleanUp>();
    let count = || booked(TUESDAY).len() + booked(WEDNESDAY).len();
    let before = count();
    let today = "2027-05-04T08:20:00Z".parse().unwrap();
    session(|s| s.confirm_date(today).unwrap());
    clean_up_ui::run(ui);
    assert_eq!(c.get_text(), "", "nothing to ask about today");

    clock("2029-05-04T08:20:00Z");
    clean_up_ui::run(ui);
    press(ui, "Start");
    let text = c.get_text();
    for part in [
        "Freitag, 4. Mai 2029",
        "Dienstag, 4. Mai 2027",
        "vergangene Termine",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    el_containing(ui, "Bitte das Datum prüfen, siehe Startseite");
    press(ui, "Nein, das Datum ist falsch");
    el_containing(ui, "Bitte stellen Sie das Datum");
    clean_up_ui::run(ui);
    assert!(c.get_asking(), "it goes on asking");
    assert_eq!(count(), before, "nothing is deleted meanwhile");

    // The day has changed since the question: it is asked again.
    clock("2029-05-05T08:20:00Z");
    press(ui, "Ja, heute ist Freitag, 4. Mai 2029");
    assert!(c.get_asking());
    assert!(c.get_text().contains("Samstag, 5. Mai 2029"));

    // The date is put right.
    clock("2027-05-04T08:25:00Z");
    clean_up_ui::run(ui);
    assert_eq!(c.get_text(), "");

    // Confirmed: from the next day on, old appointments go.
    clock("2029-05-04T08:20:00Z");
    clean_up_ui::run(ui);
    press(ui, "Ja, heute ist Freitag, 4. Mai 2029");
    assert!(!c.get_asking());
    assert_eq!(count(), before);
    let next = "2029-05-05T08:20:00Z".parse().unwrap();
    let step = session(|s| s.clean_up_calendar(next).unwrap());
    assert!(matches!(step, Step::Done(r) if r.appointments >= before));
    assert_eq!(count(), 0);
    clock("2029-05-05T08:20:00Z");
    sleep(Duration::from_millis(30)).await;
}

async fn sign_in(ui: &AppWindow, login: &str) {
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    fill(ui, "Anmeldename", login);
    fill(ui, "Passwort", PASSWORD);
    press(ui, "Entsperren");
    until("signing in", || ui.get_screen() == "main").await;
}

/// The reception books but sets nothing up; whoever only writes invoices has no
/// calendar at all.
async fn reception_and_billing(ui: &AppWindow) {
    session(|s| {
        for (login, role) in [("rita", Role::Empfang), ("bernd", Role::Abrechnung)] {
            s.create_user(login, login, role, PASSWORD).unwrap();
        }
    });
    sign_in(ui, "rita").await;
    // A date that nobody has confirmed: the reception cannot, and is told who can.
    clock("2030-05-06T08:20:00Z");
    clean_up_ui::run(ui);
    let c = ui.global::<CleanUp>();
    assert!(c.get_text().contains("Inhaber") && !c.get_asking());
    new_line(ui, "mi 9:30 voss 30").await;
    shortcut(ui, &[], Key::Return);
    assert_eq!(booked(date(2030, 5, 8))[0].0, "Voss, Clara");
    assert!(find(ui, "Kalender einrichten").is_none());

    sign_in(ui, "bernd").await;
    assert!(find(ui, "Kalender").is_none());
    shortcut(ui, &[Key::Control], "t");
    assert_ne!(ui.get_page(), "calendar");
    shortcut(ui, &[Key::Control, Key::Shift], "T");
    assert_ne!(ui.get_page(), "calendar");
    assert!(!ui.global::<Booking>().get_open());

    sign_in(ui, "erika").await;
}
