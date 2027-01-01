//! Status, filter and order of the patient list, and the mark „Verstorben“.

use jiff::ToSpan;
use openprax_domain::PatientId;
use openprax_domain::patient::MasterData;
use slint::platform::Key;
use slint::{ComponentHandle, Model};

use super::{
    el, el_containing, focused, lock_and_unlock, press, session, shortcut, tab_to, type_text, until,
};
use crate::{AppWindow, Booking, Commands, PatientRow, Patients};

fn create(surname: &str) -> PatientId {
    let data = MasterData::new(surname, "Toni", jiff::civil::date(1970, 1, 2));
    session(|s| s.create_patient(&data).unwrap().id)
}

fn rows(ui: &AppWindow) -> Vec<PatientRow> {
    ui.global::<Patients>().get_rows().iter().collect()
}

/// „name status“ of every row whose name begins with `prefix`.
fn states(ui: &AppWindow, prefix: &str) -> Vec<String> {
    rows(ui)
        .iter()
        .filter(|r| r.name.starts_with(prefix))
        .map(|r| format!("{} {}", r.name, r.status))
        .collect()
}

/// Chooses in one of the two boxes with the keyboard: `steps` down from the
/// first entry.
fn choose(ui: &AppWindow, label: &str, steps: usize) {
    tab_to(ui, label);
    for _ in 0..3 {
        shortcut(ui, &[], Key::UpArrow);
    }
    for _ in 0..steps {
        shortcut(ui, &[], Key::DownArrow);
    }
}

/// Somebody who has not been here for two years, and somebody who has died.
fn mark(ui: &AppWindow) -> (PatientId, PatientId) {
    let old = create("Statusalt");
    let at = crate::calendar_ui::now();
    let then = at.checked_sub((24 * 800).hours()).unwrap();
    session(|s| {
        s.add_quick_entry_about(old, "V: lange her", then, at)
            .unwrap()
    });
    let dead = create("Statusgedenk");
    crate::patients_ui::open_patient(ui, dead);
    let p = ui.global::<Patients>();
    assert_eq!(p.get_card_status(), "");
    press(ui, "Bearbeiten");
    el(ui, "Verstorben").invoke_accessible_default_action();
    assert!(p.get_form().deceased);
    press(ui, "Speichern");
    assert_eq!(ui.get_page(), "card", "{}", p.get_form_error());
    let status = p.get_card_status();
    assert!(status.starts_with("Verstorben, zuletzt da am "), "{status}");
    assert!(session(|s| s.is_deceased(dead).unwrap()));

    // The card of the other one: inactive, until something is written.
    crate::patients_ui::open_patient(ui, old);
    let status = p.get_card_status();
    assert!(status.starts_with("Inaktiv, zuletzt da am "), "{status}");
    (old, dead)
}

fn filter_and_order(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    choose(ui, "Status", 3);
    assert_eq!(
        states(ui, "Statusgedenk"),
        ["Statusgedenk, Toni verstorben"]
    );
    assert!(rows(ui).iter().all(|r| r.status == "verstorben"));
    assert!(
        p.get_status().contains("nur verstorbene"),
        "{}",
        p.get_status()
    );
    el_containing(ui, "Statusgedenk, Toni, geb. 02.01.1970, verstorben");
    choose(ui, "Status", 2);
    assert_eq!(states(ui, "Statusalt"), ["Statusalt, Toni inaktiv"]);
    assert_eq!(states(ui, "Statusgedenk").len(), 0);
    choose(ui, "Status", 0);
    choose(ui, "Reihenfolge", 1);
    assert!(
        p.get_status().starts_with("Alphabetisch"),
        "{}",
        p.get_status()
    );
}

/// More than the list shows at first, and back from a card to the same place.
fn more_and_back(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    assert_eq!(rows(ui).len(), 200);
    assert!(p.get_more());
    assert!(
        p.get_status().contains("200 angezeigt"),
        "{}",
        p.get_status()
    );
    p.set_selected(150);
    let chosen = rows(ui)[150].clone();
    tab_to(ui, "Weitere anzeigen");
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "patients", "Enter belongs to the button");
    assert!(rows(ui).len() > 200, "{}", p.get_status());
    assert_eq!(p.get_selected(), 150);
    assert_eq!(rows(ui)[150], chosen);
    let shown = rows(ui).len();

    p.invoke_open(150);
    assert_eq!(ui.get_page(), "card");
    shortcut(ui, &[], Key::Escape);
    assert_eq!(ui.get_page(), "patients");
    assert_eq!((p.get_status_filter(), p.get_order()), (0, 1));
    assert_eq!(rows(ui).len(), shown);
    assert_eq!(rows(ui)[150], chosen);
    assert_eq!(p.get_selected(), 150);
}

/// The word wherever somebody is chosen.
async fn search_palette_and_booking(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    choose(ui, "Status", 3);
    tab_to(ui, "Patientensuche");
    type_text(ui, "status");
    assert_eq!(states(ui, "Status"), ["Statusgedenk, Toni verstorben"]);
    assert!(p.get_status().contains("nach Namen sortiert"));
    assert_eq!(el(ui, "Reihenfolge").accessible_enabled(), Some(false));
    choose(ui, "Status", 0);
    assert_eq!(states(ui, "Status").len(), 2);

    let c = ui.global::<Commands>();
    c.invoke_search("statusgedenk".into());
    let hints: Vec<String> = c.get_rows().iter().map(|r| r.hint.into()).collect();
    assert!(
        hints.iter().any(|h| h.contains("02.01.1970 · verstorben")),
        "{hints:?}"
    );

    let b = ui.global::<Booking>();
    shortcut(ui, &[Key::Control, Key::Shift], "T");
    until("the line", || {
        focused(ui).is_some_and(|l| l == "Termin in einer Zeile")
    })
    .await;
    let day = crate::patients_ui::today().saturating_add(14.days());
    type_text(
        ui,
        &format!("{} 10:00 statusgedenk 30", day.strftime("%d.%m.%Y")),
    );
    assert!(
        b.get_person_info().contains("verstorben"),
        "{}",
        b.get_person_info()
    );
    let against: Vec<String> = b.get_conflicts().iter().map(Into::into).collect();
    assert!(
        against
            .iter()
            .any(|t| t.contains("als verstorben markiert")),
        "{against:?} {}",
        b.get_error()
    );
    shortcut(ui, &[], Key::Escape);
    assert!(!b.get_open());
}

/// Whoever is expected is active, until the appointment is called off.
async fn a_coming_appointment_counts(ui: &AppWindow, old: PatientId) {
    let p = ui.global::<Patients>();
    let b = ui.global::<Booking>();
    shortcut(ui, &[Key::Control, Key::Shift], "T");
    until("the line", || {
        focused(ui).is_some_and(|l| l == "Termin in einer Zeile")
    })
    .await;
    let day = crate::patients_ui::today().saturating_add(15.days());
    type_text(
        ui,
        &format!("{} 10:00 statusalt 30", day.strftime("%d.%m.%Y")),
    );
    assert!(
        b.get_person_info().contains("inaktiv"),
        "{}",
        b.get_person_info()
    );
    shortcut(ui, &[], Key::Return);
    if b.get_open() {
        // A Sunday or a holiday: the first Enter only says so.
        tab_to(ui, "Trotzdem eintragen");
        shortcut(ui, &[], Key::Return);
    }
    assert!(!b.get_open(), "{}", b.get_error());
    crate::patients_ui::open_patient(ui, old);
    assert_eq!(p.get_card_status(), "");
    ui.invoke_show_patients();
    choose(ui, "Status", 2);
    assert_eq!(states(ui, "Statusalt").len(), 0);
    choose(ui, "Status", 1);
    tab_to(ui, "Patientensuche");
    // Going there with Tab marks what is in the field, but not on a Mac.
    shortcut(ui, &[Key::Control], "a");
    type_text(ui, "statusalt");
    assert_eq!(states(ui, "Statusalt"), ["Statusalt, Toni "]);
    choose(ui, "Status", 0);

    session(|s| {
        let a = s.patient_appointments(old).unwrap().remove(0);
        let state = openprax_domain::calendar::AppointmentState::CancelledByPractice;
        s.set_appointment_state(&[a.reference()], state, None, crate::calendar_ui::now())
            .unwrap();
    });
    crate::patients_ui::open_patient(ui, old);
    let status = p.get_card_status();
    assert!(status.starts_with("Inaktiv, zuletzt da am "), "{status}");
}

pub(crate) async fn workflow(ui: &AppWindow) {
    // Invented names that differ in two letters; more than the list shows.
    let letters = || 'a'..='o';
    for name in letters().flat_map(|a| letters().map(move |b| format!("Reihe{a}{b}"))) {
        create(&name);
    }
    let (old, dead) = mark(ui);
    ui.invoke_show_patients();
    filter_and_order(ui);
    more_and_back(ui);
    search_palette_and_booking(ui).await;
    a_coming_appointment_counts(ui, old).await;

    // Writing something makes active again.
    crate::patients_ui::open_patient(ui, old);
    let p = ui.global::<Patients>();
    p.set_quick_text("V: wieder da".into());
    p.invoke_save_quick_entry();
    assert_eq!(p.get_card_status(), "", "{}", p.get_card_error());

    // Taking the mark back.
    crate::patients_ui::open_patient(ui, dead);
    press(ui, "Bearbeiten");
    assert!(p.get_form().deceased);
    el(ui, "Verstorben").invoke_accessible_default_action();
    press(ui, "Speichern");
    assert_eq!(p.get_card_status(), "", "{}", p.get_form_error());

    // Locked, the list is as at the start again.
    p.set_status_filter(2);
    p.set_order(1);
    lock_and_unlock(ui).await;
    assert_eq!((p.get_status_filter(), p.get_order()), (0, 0));
}
