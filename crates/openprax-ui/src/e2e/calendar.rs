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
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::planning::{DayPart, FreeSearch};

use super::*;
use crate::{
    Booking, Calendar, CalendarPaper, CalendarSetup, CardAppointments, CleanUp, FollowUp, OPENED,
    Records, Today, calendar_paper_ui, calendar_ui, clean_up_ui, patients_ui, today_ui,
};

mod link;
mod rights;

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
    names_in_the_file(ui, 1.0).await;
    names_in_the_file(ui, 2.0).await;
    the_kept_file_follows_the_people(ui).await;
    deleting_a_record_takes_the_name_out(ui);
    choosing_the_kept_file_with_care(ui).await;
    a_blocked_record(ui, people[0]).await;
    today_on_the_start_page(ui, people).await;
    on_the_card(ui, people[2]).await;
    about_an_earlier_day(ui, people[2]);
    written_down_days_later(ui).await;
    the_kind_and_the_contract(ui).await;
    the_day_fits_a_small_window(ui).await;
    done_leads_to_the_services(ui, people[2]).await;
    what_is_left_of_earlier_days(ui, people[2]).await;
    before_the_treatment_ends(ui, people).await;
    a_series_with_a_preview(ui).await;
    the_next_free_time(ui).await;
    findings_of_the_review(ui).await;
    link::all(ui).await;
    nothing_stays_on_screen(ui).await;
    at_large_text(ui).await;
    a_wrong_date_is_noticed(ui).await;
    the_kept_file_after_the_daily_deletion(ui).await;
    reception_and_billing(ui).await;
    rights::all(ui).await;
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

/// Names in the calendar file (E-19): off until switched on with a deliberate
/// step, the file that is kept follows at once, and what is on the disk is what
/// the page says, also when the file cannot be written. At 100 and 200 %.
async fn names_in_the_file(ui: &AppWindow, scale: f32) {
    let size = ui.window().size();
    if scale > 1.0 {
        ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
    }
    ui.set_font_scale(scale);
    names_are_chosen(ui, if scale > 1.0 { 720.0 } else { 1500.0 }).await;
    names_in_a_kept_file(ui).await;
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    sleep(Duration::from_millis(30)).await;
}

const NAMES_ON: &str = "Namen einschalten";
const NAMES_SURE: &str = "Ich habe die Hinweise gelesen und möchte Namen in der Kalenderdatei.";

/// At large text the buttons of the calendar are behind „Mehr …“.
fn more(ui: &AppWindow) {
    if find(ui, "Mehr …").is_some() {
        press(ui, "Mehr …");
    }
}

/// Far down a long page, the keyboard reaches what the tree does not list.
fn activate(ui: &AppWindow, label: &str) {
    tab_to(ui, label);
    shortcut(ui, &[], Key::Return);
}

fn names_stored() -> bool {
    session(|s| s.calendar_file_names().unwrap())
}

fn kept_file() -> Option<crate::config::CalendarFile> {
    with_app(|app| app.config.calendar_file.clone())
}

/// The newest lines of the access log.
fn access_lines(n: usize) -> Vec<String> {
    let all = session(|s| s.access_log(None, None, n + 1).unwrap());
    all.into_iter().skip(1).map(|l| l.action).collect()
}

/// Not without the box; then with it, and the box is empty again.
async fn names_are_chosen(ui: &AppWindow, window: f32) {
    let c = ui.global::<CalendarSetup>();
    let in_view = |label: &str| {
        let e = el(ui, label);
        let (top, height) = (e.absolute_position().y, e.size().height);
        assert!(
            top >= 0.0 && top + height <= window,
            "„{label}“ is at {top}"
        );
    };
    open_calendar(ui).await;
    more(ui);
    press(ui, "Kalender einrichten");
    tab_to(ui, NAMES_ON);
    in_view(NAMES_ON);
    // Not without the box; nothing changes, and the page says so.
    activate(ui, NAMES_ON);
    assert!(c.get_names_error() && !names_stored() && !c.get_file_names());
    // The box is read aloud with the whole sentence, and ticks.
    tab_to(ui, NAMES_SURE);
    in_view(NAMES_SURE);
    press(ui, NAMES_SURE);
    assert!(c.get_names_confirm());
    activate(ui, NAMES_ON);
    assert!(
        names_stored() && c.get_file_names(),
        "{}",
        c.get_names_status()
    );
    assert!(
        !c.get_names_error() && !c.get_names_confirm(),
        "ticked again"
    );
    assert!(c.get_names_status().contains("eingeschaltet"));
    tab_to(ui, "Namen ausschalten");
    in_view("Namen ausschalten");
}

async fn names_in_a_kept_file(ui: &AppWindow) {
    let (c, p) = (ui.global::<CalendarSetup>(), ui.global::<CalendarPaper>());
    let (on, sure) = (NAMES_ON, NAMES_SURE);
    let (kept, log, stored) = (kept_file, access_lines, names_stored);
    // A file that is kept up to date: with names from the first line.
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("stick");
    std::fs::create_dir(&folder).unwrap();
    let path = folder.join("praxis.ics");
    tab_to(ui, "← Kalender");
    shortcut(ui, &[], Key::Return);
    more(ui);
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    assert!(p.get_names(), "the page knows");
    tab_to(ui, "Zieldatei der Kalenderdatei");
    fill(ui, "Zieldatei der Kalenderdatei", path.to_str().unwrap());
    tab_to(ui, "Nach jeder Änderung aktualisieren");
    press(ui, "Nach jeder Änderung aktualisieren");
    activate(ui, "Datei speichern");
    let read = || std::fs::read_to_string(&path).unwrap();
    assert!(message(ui).contains("(mit Namen)"), "{}", message(ui));
    assert!(read().contains("SUMMARY:Voss"), "{}", read());
    assert!(!read().contains("SUMMARY:Belegt"));
    assert_eq!(log(1), ["calendar_file_names"]);
    assert!(kept().unwrap().holds_names);
    // The screen is hidden for onlookers; the file is not a screen.
    press(ui, "Namen verbergen");
    calendar_ui::reload(ui);
    assert!(read().contains("SUMMARY:Voss"), "{}", read());
    press(ui, "Namen zeigen");

    // Off, and the stick is gone: the old file with names is still there, the
    // user is told, and the page says it.
    std::fs::rename(&folder, dir.path().join("weg")).unwrap();
    more(ui);
    press(ui, "Kalender einrichten");
    tab_to(ui, "Namen ausschalten");
    activate(ui, "Namen ausschalten");
    assert!(!stored() && !c.get_file_names());
    assert!(c.get_names_error(), "{}", c.get_names_status());
    let said = c.get_names_status();
    assert!(
        said.contains("enthält noch Namen") && said.contains("zurückholen"),
        "{said}"
    );
    assert!(
        kept().unwrap().holds_names,
        "still true: the file is on the stick"
    );
    let held = std::fs::read_to_string(dir.path().join("weg").join("praxis.ics")).unwrap();
    assert!(held.contains("SUMMARY:Voss"));
    // On again with the stick still gone: the page says what the file holds,
    // which is names, not what is set.
    tab_to(ui, sure);
    press(ui, sure);
    activate(ui, on);
    let again = c.get_names_status();
    assert!(
        c.get_names_error()
            && again.contains("enthält noch Namen")
            && !again.contains("keine Namen"),
        "{again}"
    );
    tab_to(ui, "Namen ausschalten");
    activate(ui, "Namen ausschalten");
    assert!(!stored() && kept().unwrap().holds_names);
    tab_to(ui, "← Kalender");
    shortcut(ui, &[], Key::Return);
    assert!(message(ui).contains("noch Namen"), "{}", message(ui));
    more(ui);
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    assert!(p.get_kept_warning() && p.get_kept_note().contains("noch Namen"));
    assert!(!p.get_names());

    // The stick is back: the next change replaces the file, without names.
    std::fs::rename(dir.path().join("weg"), &folder).unwrap();
    activate(ui, "Zurück");
    calendar_ui::reload(ui);
    assert!(
        read().contains("SUMMARY:Belegt") && !read().contains("Voss"),
        "{}",
        read()
    );
    assert!(!kept().unwrap().holds_names);
    assert!(
        message(ui).contains("ohne Namen neu geschrieben"),
        "{}",
        message(ui)
    );
    more(ui);
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    assert!(!p.get_kept_warning() && !p.get_kept_note().contains("noch Namen"));
    assert_eq!(
        p.get_kept_note(),
        "Diese Datei enthält nur Zeiten, keine Namen."
    );

    names_on_and_off_with_the_stick(ui, &path).await;
}

/// On and off again with the stick in place: rewritten at once, both ways.
async fn names_on_and_off_with_the_stick(ui: &AppWindow, path: &std::path::Path) {
    let c = ui.global::<CalendarSetup>();
    let (on, sure) = (NAMES_ON, NAMES_SURE);
    let (kept, log) = (kept_file, access_lines);
    let read = || std::fs::read_to_string(path).unwrap();
    activate(ui, "Zurück");
    more(ui);
    press(ui, "Kalender einrichten");
    tab_to(ui, sure);
    press(ui, sure);
    activate(ui, on);
    assert!(read().contains("SUMMARY:Voss"), "{}", read());
    assert_eq!(log(1), ["calendar_file_kept_names"]);
    tab_to(ui, "Namen ausschalten");
    activate(ui, "Namen ausschalten");
    assert!(!c.get_names_error(), "{}", c.get_names_status());
    assert!(read().contains("SUMMARY:Belegt") && !read().contains("Voss"));
    assert!(!kept().unwrap().holds_names);
    tab_to(ui, "← Kalender");
    shortcut(ui, &[], Key::Return);
    more(ui);
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
    activate(ui, "Nicht mehr aktualisieren");
    activate(ui, "Zurück");
    assert!(kept().is_none());
}

/// Names on: the file that is to be kept is only written if the program can
/// write down that it holds names. At the same place it holds them until the
/// new text is there.
async fn choosing_the_kept_file_with_care(ui: &AppWindow) {
    let p = ui.global::<CalendarPaper>();
    let dir = tempfile::Builder::new().prefix("stick-").tempdir().unwrap();
    let path = dir.path().join("praxis.ics");
    session(|s| s.set_calendar_file_names(true).unwrap());
    let save = |ui: &AppWindow| {
        fill(ui, "Zieldatei der Kalenderdatei", path.to_str().unwrap());
        activate(ui, "Datei speichern");
    };

    // The settings of this computer cannot be written: nothing is written.
    let good = with_app(|app| app.config_path.clone());
    let broken = dir.path().join("einstellungen.json");
    std::fs::create_dir(&broken).unwrap();
    with_app(|app| app.config_path = broken.clone());
    open_paper_page(ui).await;
    tab_to(ui, "Nach jeder Änderung aktualisieren");
    press(ui, "Nach jeder Änderung aktualisieren");
    save(ui);
    with_app(|app| app.config_path = good);
    assert!(
        message(ui).contains("ließ sich nicht speichern"),
        "{}",
        message(ui)
    );
    assert!(!path.exists(), "a file with names without a note of it");
    assert!(kept_file().is_none());

    // At the same place: it holds names, and is replaced by one that does not.
    // (The page is open first: opening the calendar would already write it.)
    session(|s| s.set_calendar_file_names(false).unwrap());
    let person = session(|s| s.calendar_resources().unwrap().remove(0).id);
    open_paper_page(ui).await;
    let text = session(|s| s.calendar_file(&person, calendar_ui::now()).unwrap().text);
    std::fs::write(&path, text).unwrap();
    with_app(|app| {
        app.config.calendar_file = Some(crate::config::CalendarFile {
            person: person.clone(),
            path: path.clone(),
            holds_names: true,
        });
    });
    tab_to(ui, "Nach jeder Änderung aktualisieren");
    press(ui, "Nach jeder Änderung aktualisieren");
    save(ui);
    assert!(file_text(&path).contains("Belegt"));
    assert!(!kept_file().unwrap().holds_names);
    assert!(!p.get_kept_warning());
    keep_off();
    press(ui, "Start");
}

async fn open_paper_page(ui: &AppWindow) {
    open_calendar(ui).await;
    more(ui);
    press(ui, "Drucken …");
    focus_on(ui, "Tag").await;
}

/// A kept file in a folder of its own, for the first person of the calendar;
/// names on. Returns the path. The Inhaber is signed in.
fn keep_here(holds_names: bool) -> std::path::PathBuf {
    let dir = tempfile::Builder::new()
        .prefix("stick-")
        .tempdir()
        .unwrap()
        .keep();
    let path = dir.join("praxis.ics");
    let person = session(|s| {
        s.set_calendar_file_names(true).unwrap();
        s.calendar_resources().unwrap().remove(0).id
    });
    with_app(|app| {
        app.config.calendar_file = Some(crate::config::CalendarFile {
            person,
            path: path.clone(),
            holds_names,
        });
    });
    path
}

fn keep_off() {
    session(|s| s.set_calendar_file_names(false).unwrap());
    with_app(|app| app.config.calendar_file = None);
}

fn file_text(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// REQ-CAL-10: what the file that is kept says about a person changes with the
/// person, not only with an appointment. Each of these changes must write it
/// again; without that the name of a blocked person stays in a file that lies
/// on a phone.
async fn the_kept_file_follows_the_people(ui: &AppWindow) {
    let path = keep_here(false);
    let (dora, emil) = (new_patient("Teil", "Dora"), new_patient("Teil", "Emil"));
    for who in [dora, emil] {
        book(who, date(2027, 5, 25), 10 * 60);
    }
    let day = date(2027, 5, 26);
    book(emil, day, 11 * 60);
    // The first writing: with names, and the program knows it.
    calendar_paper_ui::keep_up_to_date(ui);
    let held = || with_app(|app| app.config.calendar_file.clone().unwrap().holds_names);
    assert!(file_text(&path).contains("Teil\\, Dora") && held());

    // A blocked record, without cancelling what is ahead.
    patients_ui::open_patient(ui, dora);
    press(ui, "Akte sperren …");
    fill(ui, "Grund der Sperrung", "Löschwunsch");
    press(ui, "Sperren");
    assert_eq!(ui.global::<Records>().get_error(), "");
    let blocked = file_text(&path);
    assert!(
        !blocked.contains("Dora"),
        "a blocked record is named: {blocked}"
    );
    assert!(
        blocked.contains("Teil\\, Emil"),
        "the others stay: {blocked}"
    );
    assert!(blocked.contains("SUMMARY:Belegt"));
    press(ui, "Sperrung aufheben");
    assert!(file_text(&path).contains("Teil\\, Dora"), "named again");

    // A corrected name (Art. 16 DSGVO).
    patients_ui::open_patient(ui, emil);
    press(ui, "Bearbeiten");
    fill(ui, "Nachname *", "Neumann");
    press(ui, "Speichern");
    let corrected = file_text(&path);
    assert!(corrected.contains("Neumann\\, Emil"), "{corrected}");
    assert!(
        !corrected.contains("Teil\\, Emil"),
        "the old name stays: {corrected}"
    );

    // The stick is gone: the page it happens on says so, and says that the
    // file still holds the name of the person who was just blocked.
    let folder = path.parent().unwrap().to_owned();
    let away = folder.with_file_name(format!(
        "{}-weg",
        folder.file_name().unwrap().to_string_lossy()
    ));
    std::fs::rename(&folder, &away).unwrap();
    patients_ui::open_patient(ui, dora);
    press(ui, "Akte sperren …");
    fill(ui, "Grund der Sperrung", "Löschwunsch");
    press(ui, "Sperren");
    let said = ui.global::<CalendarPaper>().get_kept_failure();
    assert!(
        said.contains("nicht aktualisiert")
            && said.contains("gesperrt")
            && said.contains("noch Namen"),
        "{said}"
    );
    assert!(
        !said.contains("os error") && !said.contains(".tmp") && !said.contains(".."),
        "{said}"
    );
    assert_eq!(ui.get_page(), "card", "this is not the calendar page");
    let on_the_card = ui.global::<Records>().get_error();
    assert!(on_the_card.contains("nicht aktualisiert"), "{on_the_card}");
    let _ = el_containing(ui, "Die Kalenderdatei wurde nicht aktualisiert");
    assert!(held(), "still on the stick, with the name");
    // Back: the next change writes it, and the message is gone.
    std::fs::rename(&away, &folder).unwrap();
    press(ui, "Sperrung aufheben");
    assert_eq!(ui.global::<CalendarPaper>().get_kept_failure(), "");
    assert!(file_text(&path).contains("Dora"));

    // Names on and an old file: opening the calendar writes it again, it holds
    // past days and people that are gone.
    std::fs::write(
        &path,
        "BEGIN:VCALENDAR\r\nSUMMARY:Alt\\, Name\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    open_calendar(ui).await;
    calendar_paper_ui::catch_up(ui);
    assert!(!file_text(&path).contains("Alt"), "{}", file_text(&path));
    press(ui, "Start");
    keep_off();
}

/// A record that may be deleted, with an appointment of today that is done:
/// the file that is kept names the person until the record is gone.
fn deletable_today(surname: &str, start: u16) -> PatientId {
    let patient = new_patient(surname, "Rosa");
    let today = date(2027, 5, 4);
    book(patient, today, start);
    let a = appointment(today, &format!("{surname}, Rosa"));
    session(|s| {
        s.set_appointment_state(&[a.reference()], State::Done, None, calendar_ui::now())
            .unwrap();
        s.set_treatment_end(patient, Some(date(2010, 6, 30)))
            .unwrap();
    });
    patient
}

fn delete_for_good(ui: &AppWindow, patient: PatientId) {
    patients_ui::open_patient(ui, patient);
    press(ui, "Akte endgültig löschen …");
    let r = ui.global::<Records>();
    assert!(r.get_delete_confirm(), "{}", r.get_error());
    press(ui, "Endgültig löschen");
    assert_eq!(r.get_error(), "");
}

/// Deleting a record takes its name out of the kept file; if the file cannot
/// be written, the page says that the old one still holds names.
fn deleting_a_record_takes_the_name_out(ui: &AppWindow) {
    let path = keep_here(false);
    let first = deletable_today("Weg", 9 * 60);
    let second = deletable_today("Fort", 9 * 60 + 30);
    calendar_paper_ui::keep_up_to_date(ui);
    let text = file_text(&path);
    assert!(
        text.contains("Weg\\, Rosa") && text.contains("Fort\\, Rosa"),
        "{text}"
    );

    delete_for_good(ui, first);
    let after = file_text(&path);
    assert!(!after.contains("Weg"), "a deleted record is named: {after}");
    assert!(after.contains("Fort\\, Rosa"), "the others stay: {after}");

    let folder = path.parent().unwrap().to_owned();
    let away = folder.with_file_name(format!(
        "{}-weg",
        folder.file_name().unwrap().to_string_lossy()
    ));
    std::fs::rename(&folder, &away).unwrap();
    delete_for_good(ui, second);
    let said = ui.global::<Records>().get_page_message();
    assert!(said.contains("gelöscht"), "{said}");
    assert!(said.contains("Die alte Datei enthält noch Namen"), "{said}");
    let bar = ui.global::<CalendarPaper>().get_kept_failure_short();
    assert!(bar.contains("noch alte Namen"), "{bar}");
    std::fs::rename(&away, &folder).unwrap();
    calendar_paper_ui::keep_up_to_date(ui);
    assert!(!file_text(&path).contains("Fort"));
    keep_off();
    press(ui, "Start");
}

/// The daily deletion removes appointments; the kept file must not go on
/// naming the people. The calendar is not open then.
async fn the_kept_file_after_the_daily_deletion(ui: &AppWindow) {
    session(|s| {
        let mut st = s.calendar_settings().unwrap();
        st.delete_after_months = 1;
        s.set_calendar_settings(&st).unwrap();
    });
    clock("2029-05-05T08:20:00Z");
    let path = keep_here(false);
    let ina = new_patient("Alt", "Ina");
    book(ina, date(2029, 5, 20), 9 * 60);
    calendar_paper_ui::keep_up_to_date(ui);
    assert!(file_text(&path).contains("Alt\\, Ina"));
    press(ui, "Start");
    // Day by day, as the program is used; nothing is due before the period is over.
    for at in ["2029-05-30T08:20:00Z", "2029-06-20T08:20:00Z"] {
        clock(at);
        clean_up_ui::run(ui);
    }
    assert!(file_text(&path).contains("Alt\\, Ina"), "not yet due");
    clock("2029-06-25T08:20:00Z");
    clean_up_ui::run(ui);
    assert!(session(|s| s.coming_appointments(ina, calendar_ui::now()).unwrap()).is_empty());
    let after = file_text(&path);
    assert!(
        !after.contains("Ina"),
        "a deleted appointment is named: {after}"
    );
    keep_off();
    session(|s| {
        let mut st = s.calendar_settings().unwrap();
        st.delete_after_months = 3;
        s.set_calendar_settings(&st).unwrap();
    });
    clock("2029-05-05T08:20:00Z");
    sleep(Duration::from_millis(30)).await;
}

/// Abrechnung may not see the calendar, but corrects names: the kept file is
/// written for it, and it sees nothing of it.
fn billing_corrects_a_name(ui: &AppWindow) {
    let path = with_app(|app| app.config.calendar_file.clone().unwrap().path);
    let clara = session(|s| s.search_patients("Voss", 10).unwrap().hits)
        .into_iter()
        .find(|h| h.display_name.contains("Clara"))
        .unwrap()
        .id;
    patients_ui::open_patient(ui, clara);
    press(ui, "Bearbeiten");
    fill(ui, "Nachname *", "Vossen");
    press(ui, "Speichern");
    let text = file_text(&path);
    assert!(text.contains("Vossen\\, Clara"), "{text}");
    assert_eq!(ui.global::<CalendarPaper>().get_kept_failure(), "");
    assert!(
        find(ui, "Kalender").is_none(),
        "and nothing of the calendar shows"
    );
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

/// Notes of Friday, typed in on Tuesday: the day goes to the entry, the
/// diagnosis, the service and so the invoice, and survives locking.
async fn written_down_days_later(ui: &AppWindow) {
    const DAY_FIELD: &str = "Behandlungstag des Eintrags";
    let p = ui.global::<Patients>();
    let v = ui.global::<Svc>();
    // Nothing can be recorded ahead of the real clock. A Tuesday, too.
    clock("2026-05-05T08:20:00Z");
    let data = MasterData::new("Winter", "Karla", date(1970, 1, 2));
    let karla = session(|s| s.create_patient(&data).unwrap().id);
    let other = MasterData::new("Winter", "Olaf", date(1971, 1, 2));
    let olaf = session(|s| s.create_patient(&other).unwrap().id);
    let day_of = |body: &str| {
        let entries = session(|s| s.timeline(karla, 50, None).unwrap());
        let e = entries.into_iter().find(|e| e.body == body);
        e.unwrap_or_else(|| panic!("no entry „{body}“")).created_at
    };
    let save = || press(ui, "Speichern\n(Strg+Enter)");

    patients_ui::open_patient(ui, karla);
    assert_eq!(
        (p.get_entry_day(), p.get_entry_about()),
        ("".into(), "".into())
    );
    press(ui, "Gestern");
    assert_eq!(p.get_entry_day(), "04.05.2026");
    assert_eq!(p.get_entry_about(), "Montag, 4. Mai 2026");
    fill(ui, "Neuer Eintrag", "Befund: verspannt");
    save();
    assert_eq!(day_of("verspannt"), "2026-05-04T10:00:00Z");
    assert_eq!(entries(ui).last().unwrap().kind, "Befund");

    // Any other day, with the time if it is known.
    fill(ui, DAY_FIELD, "Freitag 14:30");
    assert_eq!(p.get_entry_about(), "Freitag, 1. Mai 2026, 14:30 Uhr");
    fill(ui, "Neuer Eintrag", "Therapie: Quaddeln");
    // Locked while writing: neither the text nor the day is lost.
    lock_and_unlock(ui).await;
    assert_eq!(p.get_entry_day(), "");
    patients_ui::open_patient(ui, olaf);
    assert_eq!(
        (p.get_entry_day(), p.get_quick_text()),
        ("".into(), "".into())
    );
    patients_ui::open_patient(ui, karla);
    assert_eq!(p.get_quick_text(), "Therapie: Quaddeln");
    assert_eq!(p.get_entry_day(), "01.05.2026 14:30");
    assert_eq!(p.get_entry_about(), "Freitag, 1. Mai 2026, 14:30 Uhr");
    save();
    assert_eq!(p.get_card_error(), "");
    assert_eq!(day_of("Quaddeln"), "2026-05-01T12:30:00Z");
    assert_eq!(entries(ui)[0].body, "Quaddeln", "before that of Monday");

    // What cannot be read, or is still ahead, never becomes today.
    for wrong in ["31.4.", "6.5.2026", "heute 23:00", "Frei"] {
        fill(ui, "Neuer Eintrag", "N: nicht gespeichert");
        fill(ui, DAY_FIELD, wrong);
        assert_eq!(
            (p.get_entry_about(), p.get_entry_day_error()),
            ("".into(), "".into())
        );
        save();
        assert_ne!(p.get_entry_day_error(), "", "{wrong}");
        assert_eq!(p.get_quick_text(), "N: nicht gespeichert");
        shortcut(ui, &[Key::Control], "g");
        assert!(!v.get_open(), "{wrong}");
    }
    let all = session(|s| s.entry_count(karla).unwrap());
    assert_eq!(all, 2);

    // The service, and with it the invoice.
    fill(ui, "Neuer Eintrag", "");
    fill(ui, DAY_FIELD, "Fr 1.5.");
    shortcut(ui, &[Key::Control], "g");
    assert_eq!(v.get_day(), "01.05.2026");
    let number = session(|s| s.services(false).unwrap().remove(0).data.number);
    fill(ui, "Leistung suchen", &number);
    v.invoke_add(0);
    press(ui, "Speichern (Strg+Enter)");
    assert_eq!(v.get_error(), "");
    let day = date(2026, 5, 1);
    let recorded = session(|s| s.performed_services(karla).unwrap());
    assert_eq!(recorded[0].data.day, day);
    let proposal = session(|s| s.invoice_proposal(karla).unwrap());
    let days: Vec<_> = proposal.services.iter().map(|p| p.data.day).collect();
    assert_eq!((days, proposal.draft.services.len()), (vec![day], 1));

    // „heute“ and an empty field are the same as before.
    for today in ["heute", ""] {
        fill(ui, DAY_FIELD, today);
        assert_eq!(p.get_entry_about(), "");
        assert!(patients_ui::check_day(ui));
        assert_eq!(patients_ui::entry_about(), None);
    }
    clock("2027-05-04T08:20:00Z");
}

/// The kind of an entry can be chosen from a list, which always says what the
/// text begins with. The signed contract is one of the consents, and what is
/// still missing is offered first.
async fn the_kind_and_the_contract(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let c = ui.global::<Consents>();
    let data = MasterData::new("Sommer", "Karla", date(1970, 1, 2));
    let karla = session(|s| s.create_patient(&data).unwrap().id);
    patients_ui::open_patient(ui, karla);
    let index = |kind: EntryKind| {
        let i = EntryKind::ALL.iter().position(|k| *k == kind).unwrap();
        i32::try_from(i).unwrap()
    };
    let label = |i: i32| p.get_kind_labels().row_data(usize::try_from(i).unwrap());
    fill(ui, "Neuer Eintrag", "s: schläft schlecht");
    until("the kind of the text", || {
        p.get_entry_kind() == index(EntryKind::Spontanbericht)
    })
    .await;
    assert_eq!(label(p.get_entry_kind()).unwrap(), "Spontanbericht");
    el(ui, "Art des Eintrags");
    p.set_entry_kind(index(EntryKind::Ueberlegungen));
    p.invoke_entry_kind_chosen();
    assert_eq!(p.get_quick_text(), "Überlegungen: schläft schlecht");
    focus_on(ui, "Neuer Eintrag").await;
    press(ui, "Speichern\n(Strg+Enter)");
    let last = entries(ui).pop().unwrap();
    assert_eq!(
        (last.kind, last.body),
        ("Überlegungen".into(), "schläft schlecht".into())
    );
    until("nothing typed", || {
        p.get_entry_kind() == index(EntryKind::Verlauf)
    })
    .await;

    let chosen = || {
        c.get_kind_labels()
            .row_data(usize::try_from(c.get_new_kind()).unwrap())
    };
    press(ui, "Heute ausgehändigt");
    press(ui, "Einwilligung erfassen");
    assert_eq!(chosen().unwrap(), "Behandlungsvertrag unterschrieben");
    press(ui, "Speichern");
    assert_eq!(c.get_error(), "");
    let row = c
        .get_rows()
        .iter()
        .find(|r| r.label.contains("vertrag"))
        .unwrap();
    assert!(
        row.active && row.info.starts_with("unterschrieben am"),
        "{}",
        row.info
    );
    press(ui, "Einwilligung erfassen");
    assert_eq!(chosen().unwrap(), "Kosteninformation erhalten");
    press(ui, "Abbrechen");
}

/// The day, the entry and its button stay in view in the smallest window at
/// the largest text.
async fn the_day_fits_a_small_window(ui: &AppWindow) {
    let size = ui.window().size();
    for (width, height, scale) in [(760.0, 520.0, 1.0), (1100.0, 720.0, 2.0)] {
        ui.window().set_size(slint::LogicalSize::new(width, height));
        ui.set_font_scale(scale);
        sleep(Duration::from_millis(50)).await;
        for (day, button) in [
            ("", "Gestern"),
            ("Donnerstag 14:30", "Heute"),
            ("Dienstag", "Heute"),
        ] {
            fill(ui, "Behandlungstag des Eintrags", day);
            patients_ui::check_day(ui);
            sleep(Duration::from_millis(30)).await;
            let day_shown = ui.global::<Patients>().get_entry_about();
            let error = ui.global::<Patients>().get_entry_day_error();
            for label in [
                "Behandlungstag des Eintrags",
                button,
                day_shown.as_str(),
                error.as_str(),
                "Neuer Eintrag",
                "Speichern\n(Strg+Enter)",
            ] {
                if label.is_empty() {
                    continue;
                }
                let e = find(ui, label).unwrap_or_else(|| el_containing(ui, label));
                let (at, size) = (e.absolute_position(), e.size());
                assert!(
                    at.x >= 0.0 && at.x + size.width <= width && at.y + size.height <= height,
                    "„{label}“ at {at:?}, {size:?} in {width} × {height}, {scale}"
                );
            }
        }
        press(ui, "Heute");
    }
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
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
        assert_eq!(b.get_series_rows().row_count(), 0, "{after}");
        assert_eq!(b.get_free_rows().row_count(), 0, "{after}");
        assert!(!b.get_series_on() && !b.get_free_on(), "{after}");
        assert_eq!(b.get_series_every(), "", "{after}");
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
    // The preview of a series and a search for free times are gone with it.
    press(ui, "Wiederholen");
    fill(ui, "Abstand in Wochen", "1");
    fill(ui, "Anzahl der Termine, 2 bis 52", "2");
    press(ui, "Vorschau");
    assert_eq!(b.get_series_rows().row_count(), 2, "{}", b.get_error());
    press(ui, "Freie Zeit suchen");
    assert_eq!(b.get_free_rows().row_count(), 10, "{}", b.get_error());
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

    // The series and the search for free times: everything can be reached, the
    // dates are not cut off, the button stays in view.
    new_line(ui, "di 25.5. 9:30 voss 30").await;
    activate(ui, "Freie Zeit suchen");
    for field in ["Mittwoch", "Tageszeit", "Suchen"] {
        tab_to(ui, field);
        in_view(field);
    }
    assert_eq!(b.get_free_rows().row_count(), 10, "{}", b.get_error());
    assert!(!b.get_editing() && b.get_open(), "{}", b.get_error());
    // Below the fold: the focus brings it into view.
    tab_to(ui, "Wiederholen");
    press(ui, "Wiederholen");
    for (field, text) in [
        ("Abstand in Wochen", "1"),
        ("Anzahl der Termine, 2 bis 52", "3"),
    ] {
        tab_to(ui, field);
        in_view(field);
        fill(ui, field, text);
    }
    // Enter in the last field shows the preview.
    shortcut(ui, &[], Key::Return);
    assert_eq!(b.get_series_rows().row_count(), 3, "{}", b.get_error());
    focus_on(ui, "Dienstag, 25. Mai 2027").await;
    tab_to(ui, "Uhrzeit des gewählten Termins");
    in_view("Uhrzeit des gewählten Termins");
    // The marks wrap: no row is higher than the window.
    let row = el_containing(ui, "Dienstag, 8. Juni 2027");
    assert!(row.size().height < window, "{}", row.size().height);
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(booked(date(2027, 6, 8)).len(), 1);

    // The start page is as wide as the window, and its list can be reached.
    // The navigation is longer than the window here and follows the focus.
    activate(ui, "Start");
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

// --- Series and the next free time (P5-14, P5-15) --------------------------------

fn appointments_of(who: PatientId) -> Vec<AppointmentView> {
    session(|s| s.patient_appointments(who).unwrap())
}

/// The dates of a series: the first one typed, interval and count typed too, the
/// preview marks what speaks against a date, one is skipped and one moved with
/// the keyboard, and what changed since the preview is noticed.
async fn a_series_with_a_preview(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let patient = |s: &str, g: &str| {
        let data = MasterData::new(s, g, date(1980, 5, 5));
        session(|s| s.create_patient(&data).unwrap().id)
    };
    let (jan, eva) = (patient("Lenz", "Jan"), patient("Brandt", "Eva"));
    // Somebody else has the practitioner on 19 May at two.
    book(eva, date(2027, 5, 19), 14 * 60);
    open_calendar(ui).await;
    new_line(ui, "12.5. 14:00 lenz 30").await;
    assert_eq!(b.get_person(), "Lenz, Jan");

    // Nothing is proposed: without an interval the form asks.
    press(ui, "Wiederholen");
    focus_on(ui, "Abstand in Wochen").await;
    shortcut(ui, &[], Key::Return);
    assert!(
        b.get_error().contains("alle wie viele Wochen"),
        "{}",
        b.get_error()
    );
    assert_eq!(b.get_series_rows().row_count(), 0);
    type_text(ui, "1");
    shortcut(ui, &[], Key::Tab);
    type_text(ui, "4\n");
    assert_eq!(b.get_series_rows().row_count(), 4, "{}", b.get_error());
    // The first date that needs a look has the focus.
    focus_on(ui, "Mittwoch, 19. Mai 2027").await;
    let rows: Vec<_> = b.get_series_rows().iter().collect();
    assert_eq!(rows[0].marks, "");
    assert!(
        rows[1].marks.contains("schon einen Termin"),
        "{}",
        rows[1].marks
    );
    assert!(
        rows[1].marks.contains("Brandt, Eva"),
        "the name of the other one is shown"
    );
    assert!(b.get_conflicts().row_count() == 0 && appointments_of(jan).is_empty());

    // Skip it; move the 26th to Friday three o'clock; all by keyboard.
    press(ui, "Überspringen");
    assert_eq!(
        b.get_series_rows().row_data(1).unwrap().marks,
        "Übersprungen."
    );
    assert_eq!(
        el(ui, "Wieder aufnehmen").accessible_label().as_deref(),
        Some("Wieder aufnehmen")
    );
    el_containing(ui, "Mittwoch, 26. Mai 2027").invoke_accessible_default_action();
    assert_eq!(b.get_series_row(), 2);
    fill(ui, "Tag des gewählten Termins", "28.5.");
    fill(ui, "Uhrzeit des gewählten Termins", "15:00");
    press(ui, "Auf diesen Tag und diese Uhrzeit legen");
    let moved = b.get_series_rows().row_data(2).unwrap();
    assert!(
        moved.text.contains("28. Mai 2027") && moved.text.contains("15:00"),
        "{}",
        moved.text
    );
    focus_on(ui, "Freitag, 28. Mai 2027").await;
    shortcut(ui, &[], Key::UpArrow);
    assert_eq!(b.get_series_row(), 1);
    shortcut(ui, &[], Key::DownArrow);
    assert_eq!(b.get_series_row(), 2);
    assert!(appointments_of(jan).is_empty(), "nothing is saved yet");

    press(ui, "Serie eintragen");
    assert!(!b.get_open(), "{}", b.get_error());
    assert!(
        message(ui).starts_with("Serie eingetragen: Lenz, Jan, 3 Termine"),
        "{}",
        message(ui)
    );
    let all = appointments_of(jan);
    let at: Vec<_> = all
        .iter()
        .map(|a| (a.data.day, a.data.time.start()))
        .collect();
    assert_eq!(
        at,
        [
            (date(2027, 5, 12), 840),
            (date(2027, 5, 28), 900),
            (date(2027, 6, 2), 840)
        ]
    );
    assert!(all[0].series.is_some() && all.iter().all(|a| a.series == all[0].series));

    a_series_that_changes(ui, jan, eva).await;
    this_and_all_following(ui, jan, eva).await;
}

/// A preview is void when a field changes; a change in the calendar after it is
/// noticed when saving.
async fn a_series_that_changes(ui: &AppWindow, jan: PatientId, eva: PatientId) {
    let b = ui.global::<Booking>();
    // If a field changes after the preview, the preview is void.
    new_line(ui, "9.6. 14:00 lenz 30").await;
    press(ui, "Wiederholen");
    fill(ui, "Abstand in Wochen", "1");
    fill(ui, "Anzahl der Termine, 2 bis 52", "3");
    press(ui, "Vorschau");
    assert_eq!(b.get_series_rows().row_count(), 3, "{}", b.get_error());
    fill(ui, "Uhrzeit", "15:00");
    b.invoke_field_edited("start".into());
    assert_eq!(b.get_series_rows().row_count(), 0);
    assert!(
        b.get_error().contains("Eingaben haben sich geändert"),
        "{}",
        b.get_error()
    );
    fill(ui, "Uhrzeit", "14:00");
    b.invoke_field_edited("start".into());

    // Somebody takes the 16th after the preview: nothing is saved, the preview
    // shows it, and saving then is a decision.
    press(ui, "Vorschau");
    assert_eq!(b.get_series_rows().row_count(), 3, "{}", b.get_error());
    book(eva, date(2027, 6, 16), 14 * 60);
    press(ui, "Serie eintragen");
    assert!(
        b.get_error().contains("Seit der Vorschau"),
        "{}",
        b.get_error()
    );
    assert_eq!(appointments_of(jan).len(), 3);
    assert!(
        b.get_series_rows()
            .row_data(1)
            .unwrap()
            .marks
            .contains("schon einen Termin")
    );
    press(ui, "Serie eintragen");
    assert_eq!(
        b.get_conflicts().row_count(),
        1,
        "the first press only says so"
    );
    assert_eq!(appointments_of(jan).len(), 3);
    press(ui, "Serie trotzdem eintragen");
    assert!(!b.get_open(), "{}", b.get_error());
    assert_eq!(appointments_of(jan).len(), 6);
}

/// Moving and cancelling reach the later dates of a series if asked to.
async fn this_and_all_following(ui: &AppWindow, jan: PatientId, eva: PatientId) {
    let c = ui.global::<Calendar>();
    let b = ui.global::<Booking>();
    // This and all following: moving, then cancelling.
    go_to(ui, "12.5.");
    el_containing(ui, "Lenz, Jan").invoke_accessible_default_action();
    press(ui, "Ändern …");
    assert_eq!(b.get_scope_count(), 3, "12 May, 28 May and 2 June");
    b.set_scope_all(true);
    fill(ui, "Uhrzeit", "16:00");
    press(ui, "Speichern");
    assert!(!b.get_open(), "{}", b.get_error());
    assert!(
        message(ui).contains("Dazu 2 spätere Termine"),
        "{}",
        message(ui)
    );
    let starts: Vec<_> = appointments_of(jan)
        .iter()
        .map(|a| a.data.time.start())
        .collect();
    assert_eq!(starts[..3], [960, 960, 960]);
    assert_eq!(
        starts[3..],
        [840, 840, 840],
        "the other series is untouched"
    );

    go_to(ui, "12.5.");
    el_containing(ui, "Lenz, Jan").invoke_accessible_default_action();
    shortcut(ui, &[], Key::Delete);
    focus_on(ui, "Wer hat abgesagt?").await;
    assert_eq!(c.get_series_count(), 3);
    press(ui, "Absagen");
    let states: Vec<_> = appointments_of(jan)
        .iter()
        .take(3)
        .map(|a| a.state)
        .collect();
    assert_eq!(
        states,
        [State::CancelledByPatient, State::Planned, State::Planned]
    );
    go_to(ui, "28.5.");
    el_containing(ui, "Lenz, Jan").invoke_accessible_default_action();
    shortcut(ui, &[], Key::Delete);
    focus_on(ui, "Wer hat abgesagt?").await;
    assert_eq!(c.get_series_count(), 2, "the cancelled one is not reached");
    c.set_series_all(true);
    press(ui, "Absagen");
    let states: Vec<_> = appointments_of(jan)
        .iter()
        .take(3)
        .map(|a| a.state)
        .collect();
    assert_eq!(states, [State::CancelledByPatient; 3]);
    assert!(
        message(ui).contains("Dazu 1 spätere Termine"),
        "{}",
        message(ui)
    );
    assert_eq!(
        c.get_series_count(),
        0,
        "the next form begins again with only this one"
    );

    moving_a_series(ui, jan, eva).await;
}

async fn moving_a_series(ui: &AppWindow, jan: PatientId, eva: PatientId) {
    let c = ui.global::<Calendar>();
    // Moving in the calendar reaches the later ones if asked to.
    let template = appointments_of(jan)[0].data.clone();
    let eva_series = session(|s| {
        let data = AppointmentData {
            day: date(2027, 7, 6),
            time: TimeRange::lasting(11 * 60, 30).unwrap(),
            ..template
        };
        let who = NewAttendee::Patient(eva);
        let lines = s
            .preview_series(&who, &data, 1, 3, calendar_ui::now())
            .unwrap();
        s.book_series(&who, &lines, calendar_ui::now()).unwrap()
    });
    go_to(ui, "6.7.");
    el_containing(ui, "Brandt, Eva").invoke_accessible_default_action();
    focus_on(ui, "Kalender, ").await;
    type_text(ui, "v");
    assert_eq!(c.get_series_count(), 3);
    c.set_series_all(true);
    focus_on(ui, "Kalender, ").await;
    let before = c.get_move_text();
    shortcut(ui, &[], Key::DownArrow);
    let first = c.get_move_text();
    shortcut(ui, &[], Key::DownArrow);
    assert!(
        c.get_move_text().contains("11:30 bis"),
        "{before}|{first}|{}",
        c.get_move_text()
    );
    shortcut(ui, &[], Key::Return);
    let hints = texts(&c.get_move_hints());
    assert_eq!(
        c.get_action(),
        "",
        "{hints} {} {} {} {}",
        c.get_move_text(),
        message(ui),
        c.get_spoken(),
        c.get_message_is_error()
    );
    assert!(
        message(ui).contains("Dazu 2 spätere Termine"),
        "{}",
        message(ui)
    );
    let ours = appointments_of(eva);
    let ours = ours.iter().filter(|a| eva_series.contains(&a.id));
    let at: Vec<_> = ours.map(|a| (a.data.day, a.data.time.start())).collect();
    let expected = [date(2027, 7, 6), date(2027, 7, 13), date(2027, 7, 20)];
    assert_eq!(at, expected.map(|d| (d, 11 * 60 + 30)));
    assert_eq!(eva_series.len(), 3);
}

/// Length, practitioner and room from the form, weekdays and part of the day
/// beside it: the next ten times, one of which goes into the form.
async fn the_next_free_time(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    open_calendar(ui).await;
    new_line(ui, "lenz 30").await;
    press(ui, "Freie Zeit suchen");
    assert_eq!(b.get_free_rows().row_count(), 10, "{}", b.get_error());
    let person = b
        .get_persons()
        .row_data(usize::try_from(b.get_person_index()).unwrap());
    let expected = |weekdays: Vec<jiff::civil::Weekday>, part| {
        session(|s| {
            let all = s.calendar_resources().unwrap();
            let person = all
                .iter()
                .find(|r| Some(r.data.name.as_str()) == person.as_deref());
            let search = FreeSearch {
                person: person.unwrap().id.clone(),
                room: None,
                minutes: 30,
                weekdays,
                part,
                from: (TUESDAY, 0),
                until: date(2027, 11, 4),
                grid: 15,
                limit: 10,
            };
            s.free_times(&search, calendar_ui::now()).unwrap()
        })
    };
    let first = expected(Vec::new(), DayPart::Any);
    let row = |(day, start): (Date, u16)| {
        let time = TimeRange::lasting(start, 30).unwrap();
        format!("{}, {time} Uhr", openprax_domain::typed::long_day(day))
    };
    let shown: Vec<_> = b.get_free_rows().iter().map(|r| r.to_string()).collect();
    assert_eq!(shown, first.iter().map(|f| row(*f)).collect::<Vec<_>>());
    assert!(
        first[0].0 > TUESDAY || first[0].1 > 10 * 60 + 20,
        "not in the past"
    );
    assert!(
        !on_screen(ui).contains("Berta"),
        "a blocked record is named nowhere"
    );

    // Choosing one takes it into the form.
    el_containing(ui, &format!("Übernehmen: {}", row(first[0]))).invoke_accessible_default_action();
    assert_eq!(
        b.get_day().to_string(),
        crate::services_ui::german(first[0].0)
    );
    assert_eq!(
        b.get_start().to_string(),
        openprax_domain::calendar::clock(first[0].1)
    );
    assert!(b.get_free_note().contains("Übernommen"));

    // Only Wednesdays, only the afternoon.
    press(ui, "Mittwoch");
    press(ui, "Suchen");
    let wednesdays = expected(vec![jiff::civil::Weekday::Wednesday], DayPart::Any);
    let shown: Vec<_> = b.get_free_rows().iter().map(|r| r.to_string()).collect();
    assert_eq!(
        shown,
        wednesdays.iter().map(|f| row(*f)).collect::<Vec<_>>()
    );
    assert!(shown.iter().all(|r| r.starts_with("Mittwoch")));
    b.set_free_part(2);
    press(ui, "Suchen");
    let afternoon = expected(vec![jiff::civil::Weekday::Wednesday], DayPart::Afternoon);
    assert!(afternoon.iter().all(|(_, start)| *start >= 12 * 60));
    assert_eq!(b.get_free_rows().row_count(), afternoon.len());
    shortcut(ui, &[], Key::Escape);
    assert!(!b.get_open());
    // Back where the next workflow expects to be.
    go_to(ui, "5.5.");
}

// --- Findings of the review of the series form -------------------------------

fn new_patient(surname: &str, given: &str) -> PatientId {
    let data = MasterData::new(surname, given, date(1980, 5, 5));
    session(|s| s.create_patient(&data).unwrap().id)
}

/// A preview of weekly dates for the patient, from the quick line.
async fn preview_of(ui: &AppWindow, line: &str, times: &str) {
    let b = ui.global::<Booking>();
    new_line(ui, line).await;
    press(ui, "Wiederholen");
    fill(ui, "Abstand in Wochen", "1");
    fill(ui, "Anzahl der Termine, 2 bis 52", times);
    press(ui, "Vorschau");
    assert_eq!(
        b.get_series_rows().row_count().to_string(),
        times,
        "{}",
        b.get_error()
    );
}

async fn findings_of_the_review(ui: &AppWindow) {
    old_data_is_not_saved(ui).await;
    a_typed_move_is_not_dropped(ui).await;
    the_scope_is_for_the_cancel_form_only(ui);
    the_weekday_filter_is_what_is_shown(ui).await;
    an_old_confirmation_does_not_count(ui).await;
    many_hints_leave_room_for_the_buttons(ui);
    the_preview_counts_the_skipped(ui).await;
    // Back where the next workflow expects to be.
    go_to(ui, "5.5.");
}

/// Finding 1: what is booked is what is on the screen, also if a field was
/// changed without an event (a screen reader sets the text) or the event does
/// not exist for it.
async fn old_data_is_not_saved(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let hansen = new_patient("Hansen", "Lina");
    preview_of(ui, "14.6. 9:00 hansen 30", "3").await;
    // Set from outside, so that no event comes: only the check at saving helps.
    b.set_note("Befund".into());
    b.invoke_save(false);
    assert!(appointments_of(hansen).is_empty(), "the note was not shown");
    assert!(b.get_error().contains("geändert"), "{}", b.get_error());
    assert_eq!(b.get_series_rows().row_count(), 0);

    // Typing into the fields voids the preview at once.
    for field in ["Notiz", "Abstand in Wochen", "Anzahl der Termine, 2 bis 52"] {
        press(ui, "Vorschau");
        assert_eq!(b.get_series_rows().row_count(), 3, "{}", b.get_error());
        tab_to(ui, field);
        type_text(ui, "7");
        assert_eq!(
            b.get_series_rows().row_count(),
            0,
            "typing in „{field}“ left the preview"
        );
        assert!(b.get_error().contains("geändert"), "{}", b.get_error());
        fill(ui, field, if field == "Notiz" { "" } else { "1" });
        let _ = b.get_series_every();
    }
    b.invoke_cancel();
    assert!(appointments_of(hansen).is_empty());
}

/// Finding 2: a day or time that is typed for a date but not taken over is
/// neither booked nor thrown away without a word.
async fn a_typed_move_is_not_dropped(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let maier = new_patient("Maier", "Jan");
    preview_of(ui, "14.6. 9:00 maier 30", "3").await;
    b.invoke_series_pick(1);
    fill(ui, "Tag des gewählten Termins", "16.6.");
    b.invoke_save(false);
    b.invoke_save(true);
    assert!(appointments_of(maier).is_empty(), "booked on the old day");
    assert!(
        b.get_error().contains("noch nicht übernommen"),
        "{}",
        b.get_error()
    );
    // Another date by arrow or mouse does not discard it either.
    b.invoke_series_step(1);
    b.invoke_series_pick(0);
    assert_eq!(b.get_series_row(), 1, "the typed day would have been lost");
    assert_eq!(b.get_series_day(), "16.6.");
    // Taken over, it is booked as typed.
    press(ui, "Auf diesen Tag und diese Uhrzeit legen");
    b.invoke_save(false);
    if b.get_open() {
        b.invoke_save(true);
    }
    assert!(!b.get_open(), "{}", b.get_error());
    let days: Vec<_> = appointments_of(maier).iter().map(|a| a.data.day).collect();
    assert_eq!(
        days,
        [date(2027, 6, 14), date(2027, 6, 16), date(2027, 6, 28)]
    );
}

/// Finding 3: the choice in the form „Absagen“ is for „Absagen“ only.
fn the_scope_is_for_the_cancel_form_only(ui: &AppWindow) {
    let c = ui.global::<Calendar>();
    let jansen = new_patient("Jansen", "Mia");
    let ids = session(|s| {
        let who = NewAttendee::Patient(jansen);
        let first = AppointmentData {
            day: TUESDAY,
            time: TimeRange::lasting(10 * 60, 30).unwrap(),
            person: s.calendar_resources().unwrap().remove(0).id,
            room: None,
            type_id: None,
            title: String::new(),
            note: String::new(),
        };
        let lines = s
            .preview_series(&who, &first, 1, 3, calendar_ui::now())
            .unwrap();
        s.book_series(&who, &lines, calendar_ui::now()).unwrap()
    });
    let first = appointments_of(jansen).remove(0);
    calendar_ui::show_appointment(ui, &first);
    c.invoke_act("cancel".into());
    assert_eq!(c.get_series_count(), 3);
    c.set_series_all(true);
    c.invoke_act("arrived".into());
    let states: Vec<_> = appointments_of(jansen).iter().map(|a| a.state).collect();
    assert_eq!(
        states,
        [State::Arrived, State::Planned, State::Planned],
        "{}",
        message(ui)
    );
    assert_eq!((c.get_series_all(), c.get_series_count()), (false, 0));

    // Choosing another place closes the form and with it the choice.
    let second = appointments_of(jansen).remove(1);
    calendar_ui::show_appointment(ui, &second);
    c.invoke_act("cancel".into());
    c.set_series_all(true);
    c.invoke_key("down".into());
    assert_eq!((c.get_series_all(), c.get_series_count()), (false, 0));
    c.invoke_act("withdraw-save".into());
    let states: Vec<_> = appointments_of(jansen).iter().map(|a| a.state).collect();
    assert_eq!(states[0], State::Arrived);
    assert_eq!(ids.len(), 3);
    assert!(states[2] == State::Planned, "{states:?}");
}

/// Finding 4: the boxes show what is searched for.
async fn the_weekday_filter_is_what_is_shown(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let _ = new_patient("Nolte", "Ida");
    new_line(ui, "nolte 30").await;
    press(ui, "Freie Zeit suchen");
    press(ui, "Montag");
    press(ui, "Suchen");
    let rows = || -> Vec<String> { b.get_free_rows().iter().map(|r| r.to_string()).collect() };
    assert!(
        rows().iter().all(|r| r.starts_with("Montag")),
        "{:?}",
        rows()
    );
    press(ui, "Freie Zeit suchen");
    press(ui, "Freie Zeit suchen");
    assert_eq!(el(ui, "Montag").accessible_checked(), Some(false));
    assert!(
        rows().iter().any(|r| !r.starts_with("Montag")),
        "the boxes show nothing chosen but Mondays are searched: {:?}",
        rows()
    );

    // The result belongs to the question: another length asks again.
    fill(ui, "Dauer in Minuten", "60");
    b.invoke_field_edited("length".into());
    assert_eq!(b.get_free_rows().row_count(), 0, "30 minutes, but 60 asked");
    assert!(
        b.get_free_note().contains("noch einmal"),
        "{}",
        b.get_free_note()
    );
    b.invoke_cancel();
}

/// Finding 5: a confirmation is for the hints that were shown.
async fn an_old_confirmation_does_not_count(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let busy = new_patient("Vogt", "Tim");
    for day in [date(2027, 6, 23), date(2027, 6, 30), date(2027, 7, 1)] {
        book(busy, day, 14 * 60);
    }
    let berg = new_patient("Berg", "Eva");
    preview_of(ui, "16.6. 14:00 berg 30", "5").await;
    b.invoke_save(false);
    assert_eq!(b.get_conflicts().row_count(), 1, "the summary");
    let before = b.get_conflicts().row_data(0).unwrap();
    // 30 June has a hint, so has 1 July: the same numbers, other hints.
    b.invoke_series_pick(2);
    b.set_series_day("1.7.".into());
    b.invoke_series_move();
    b.invoke_save(true);
    assert!(appointments_of(berg).is_empty(), "booked on an old answer");
    assert_eq!(b.get_conflicts().row_data(0), Some(before));
    b.invoke_save(true);
    assert_eq!(appointments_of(berg).len(), 5);
}

/// Finding 7: a change that reaches many dates does not push out the buttons.
fn many_hints_leave_room_for_the_buttons(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let lorenz = new_patient("Lorenz", "Emil");
    let first = AppointmentData {
        day: date(2027, 7, 6),
        time: TimeRange::lasting(22 * 60, 30).unwrap(),
        person: session(|s| s.calendar_resources().unwrap().remove(0).id),
        room: None,
        type_id: None,
        title: String::new(),
        note: String::new(),
    };
    session(|s| {
        let who = NewAttendee::Patient(lorenz);
        let lines = s
            .preview_series(&who, &first, 1, 20, calendar_ui::now())
            .unwrap();
        s.book_series(&who, &lines, calendar_ui::now()).unwrap();
        s.set_treatment_end(lorenz, Some(date(2020, 5, 1))).unwrap();
    });
    let a = appointments_of(lorenz).remove(0);
    calendar_ui::show_appointment(ui, &a);
    ui.global::<Calendar>().invoke_act("edit".into());
    assert_eq!(b.get_scope_count(), 20);
    b.set_scope_all(true);
    fill(ui, "Uhrzeit", "22:15");
    b.invoke_field_edited("start".into());
    let shown: Vec<String> = b.get_conflicts().iter().map(|c| c.to_string()).collect();
    assert!(shown.len() <= 6, "{} lines: {shown:?}", shown.len());
    let last = shown.last().unwrap();
    assert!(last.contains("17 weiteren Terminen"), "{last}");
    let ended = shown
        .iter()
        .filter(|t| t.contains("Behandlung wurde"))
        .count();
    assert!(ended <= 1, "{shown:?}");
    b.invoke_cancel();
}

/// Finding 8.
async fn the_preview_counts_the_skipped(ui: &AppWindow) {
    let b = ui.global::<Booking>();
    let _ = new_patient("Sander", "Tom");
    preview_of(ui, "14.6. 9:00 sander 30", "4").await;
    b.invoke_series_pick(1);
    b.invoke_series_skip();
    let _ = el_containing(ui, "Vorschau: 4 Termine, davon 1 übersprungen");
    b.invoke_cancel();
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
    let _ = keep_here(true);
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
    billing_corrects_a_name(ui);
    assert!(find(ui, "Kalender").is_none());
    shortcut(ui, &[Key::Control], "t");
    assert_ne!(ui.get_page(), "calendar");
    shortcut(ui, &[Key::Control, Key::Shift], "T");
    assert_ne!(ui.get_page(), "calendar");
    assert!(!ui.global::<Booking>().get_open());

    sign_in(ui, "erika").await;
}
