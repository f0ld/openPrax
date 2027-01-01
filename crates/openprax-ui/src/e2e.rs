//! End-to-end tests of the workflows of spec 7.2 (P3-11, spec 9.4). The real
//! window runs on Slint's testing backend and is driven like a keyboard and
//! screen-reader user would: fields and buttons are found by their accessible
//! label, text is typed key by key, shortcuts are real key events. Results
//! are checked on screen and, where the spec demands it, in the stored data.
//!
//! The testing backend can be set up once per process, so everything runs in
//! one `#[test]`, one workflow after the other on the same synthetic practice.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant, SystemTime};

use i_slint_backend_testing::{AccessibleRole, ElementHandle, ElementQuery};
use i_slint_core::accessibility::AccessibleStringProperty;
use jiff::civil::{Date, date};
use openprax_app::DataDir;
use openprax_app::install::{Installation, Package};
use openprax_app::update::Release;
use openprax_crypto::KdfParams;
use openprax_domain::patient::MasterData;
use sha2::{Digest, Sha256};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};

use crate::config::Config;
use crate::install_ui;
use crate::{
    AppWindow, Billing, Commands, Consents, Documents, Dx, Import, Patients, Phase, RecordFiles,
    Records, Session, Svc, Updates, with_app,
};

mod accounting;
mod calendar;
mod cut_off;
mod fee_lists;
mod patient_list;

pub(crate) const PASSWORD: &str = "ein-langes-passwort";
/// Longest wait for a background task or a timer.
const TIMEOUT: Duration = Duration::from_secs(30);

// --- Driving the window ---

/// The first element labelled `label` that is not plain text: a caption
/// next to a field carries the same label as the field.
pub(crate) fn find(ui: &AppWindow, label: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() != Some(AccessibleRole::Text))
}

pub(crate) fn el(ui: &AppWindow, label: &str) -> ElementHandle {
    find(ui, label).unwrap_or_else(|| {
        panic!(
            "nothing labelled „{label}“ ({}/{}, error „{}“)",
            ui.get_screen(),
            ui.get_page(),
            ui.get_error()
        )
    })
}

/// The first element whose label contains `part` (list rows).
pub(crate) fn el_containing(ui: &AppWindow, part: &str) -> ElementHandle {
    let p = part.to_owned();
    ElementQuery::from_root(ui)
        .match_descendants()
        .match_predicate(move |e| e.accessible_label().is_some_and(|l| l.contains(&p)))
        .find_first()
        .unwrap_or_else(|| panic!("no label contains „{part}“ on page {}", ui.get_page()))
}

/// Sets a text field's content the way a screen reader does.
pub(crate) fn fill(ui: &AppWindow, label: &str, text: &str) {
    // „Volltextsuche“ is also the name of a navigation button.
    let field = ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .unwrap_or_else(|| panic!("no text field labelled „{label}“ on page {}", ui.get_page()));
    field.set_accessible_value(text);
    assert_eq!(
        field.accessible_value().as_deref(),
        Some(text),
        "„{label}“ took the text"
    );
}

/// Activates a button or list row (Enter, Space or the screen reader).
pub(crate) fn press(ui: &AppWindow, label: &str) {
    let e = el(ui, label);
    assert_ne!(e.accessible_enabled(), Some(false), "„{label}“ is disabled");
    e.invoke_accessible_default_action();
}

/// Clicks the middle of an element with the mouse.
fn click(ui: &AppWindow, label: &str) {
    let e = el(ui, label);
    let (at, size) = (e.absolute_position(), e.size());
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
}

/// The name of the element with the focus. The text of a field is some levels
/// below the element that has the name.
fn focused(ui: &AppWindow) -> Option<SharedString> {
    let window = i_slint_core::window::WindowInner::from_pub(ui.window());
    let item = window.focus_item.borrow().upgrade();
    std::iter::successors(item, |i| {
        i.parent_item(i_slint_core::item_tree::ParentItemTraversalMode::StopAtPopups)
    })
    .take(12)
    .find_map(|i| i.accessible_string_property(AccessibleStringProperty::Label))
}

/// Presses Tab until the element with this label has the focus.
pub(crate) fn tab_to(ui: &AppWindow, label: &str) {
    for _ in 0..100 {
        if focused(ui).is_some_and(|l| l == label) {
            return;
        }
        shortcut(ui, &[], Key::Tab);
    }
    panic!(
        "„{label}“ is not reachable with Tab, last: {:?}",
        focused(ui)
    );
}

fn key_event(ui: &AppWindow, text: SharedString, pressed: bool) {
    let event = if pressed {
        WindowEvent::KeyPressed { text }
    } else {
        WindowEvent::KeyReleased { text }
    };
    // As the window's event hook does in the real app.
    crate::keep_focus(ui);
    ui.window().dispatch_event(event);
    crate::scroll::to_focus(ui);
}

/// A key with modifiers held, e.g. `shortcut(ui, &[Key::Control], "n")`.
pub(crate) fn shortcut(ui: &AppWindow, modifiers: &[Key], key: impl Into<SharedString>) {
    let key = key.into();
    for m in modifiers {
        key_event(ui, (*m).into(), true);
    }
    key_event(ui, key.clone(), true);
    key_event(ui, key, false);
    for m in modifiers.iter().rev() {
        key_event(ui, (*m).into(), false);
    }
}

/// Types into the focused field, one key at a time; `\n` is Enter.
pub(crate) fn type_text(ui: &AppWindow, text: &str) {
    for c in text.chars() {
        let key: SharedString = if c == '\n' {
            Key::Return.into()
        } else {
            c.to_string().into()
        };
        shortcut(ui, &[], key);
    }
}

/// Resolves after `d`, letting the event loop run meanwhile.
pub(crate) struct Sleep {
    done: Rc<Cell<bool>>,
    waker: Rc<RefCell<Option<Waker>>>,
    _timer: slint::Timer,
}

impl Future for Sleep {
    type Output = ();
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.done.get() {
            Poll::Ready(())
        } else {
            *self.waker.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

pub(crate) fn sleep(d: Duration) -> Sleep {
    let done = Rc::new(Cell::new(false));
    let waker: Rc<RefCell<Option<Waker>>> = Rc::default();
    let timer = slint::Timer::default();
    let (flag, wake) = (done.clone(), waker.clone());
    timer.start(slint::TimerMode::SingleShot, d, move || {
        flag.set(true);
        if let Some(w) = wake.borrow_mut().take() {
            w.wake();
        }
    });
    Sleep {
        done,
        waker,
        _timer: timer,
    }
}

/// Waits until `cond` holds (background work, timers).
pub(crate) async fn until(what: &str, cond: impl Fn() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for {what}");
        sleep(Duration::from_millis(10)).await;
    }
}

pub(crate) fn session<R>(f: impl FnOnce(&mut Session) -> R) -> R {
    with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => f(s),
        _ => panic!("not unlocked"),
    })
}

pub(crate) fn entries(ui: &AppWindow) -> Vec<crate::EntryRow> {
    ui.global::<Patients>().get_entries().iter().collect()
}

fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

// --- The workflows ---

#[test]
fn workflows_of_spec_7_2() {
    i_slint_backend_testing::init_integration_test_with_system_time();
    let tmp = tempfile::tempdir().unwrap();
    let config = Config {
        data_dir: tmp.path().join("praxis"),
        backup_dir: tmp.path().join("sicherungen"),
        ..Config::default()
    };
    let (ui, _idle) = crate::start(
        config,
        tmp.path().join("config.json"),
        KdfParams::insecure_for_tests(),
    )
    .unwrap();
    ui.window()
        .set_size(slint::LogicalSize::new(1280.0, 1500.0));

    // The last backup before openPrax closes by itself.
    let done = Rc::new(Cell::new(None));
    let finished = done.clone();
    let weak = ui.as_weak();
    let dir = tmp.path().to_owned();
    slint::spawn_local(async move {
        let ui = weak.unwrap();
        setup_wizard(&ui, &dir).await;
        lock_and_unlock(&ui).await;
        prepare(&ui, &dir);
        new_patient(&ui);
        quick_entry(&ui);
        correcting_an_entry(&ui);
        diagnosis_with_icd(&ui);
        price_list(&ui);
        bank_details(&ui).await;
        recording_services(&ui);
        cost_information(&ui);
        writing_an_invoice(&ui).await;
        payments_and_cancelling(&ui, &dir);
        a_draft_never_shows_up_as_an_invoice(&ui).await;
        let attachment = attachments(&ui, &dir);
        closing_treatment(&ui);
        patient_access_request(&ui, &dir, &attachment);
        documents(&ui, &dir);
        new_version(&ui, &dir);
        search_everything(&ui).await;
        import_from_access(&ui);
        calendar::all(&ui).await;
        accounting::all(&ui, &dir).await;
        the_bar_stays_in_the_window(&ui).await;
        cut_off::nowhere(&ui).await;
        import_from_soliprax(&ui, &dir);
        records_from_soliprax(&ui, &dir).await;
        crate::e2e_rx::workflows(&ui, &dir).await;
        access_of_an_inhaber(&ui).await;
        fee_lists::workflow(&ui, &dir).await;
        patient_list::workflow(&ui).await;
        automatic_backup(&ui, &dir).await;
        let last_backup = closing_with_a_backup(&ui, &dir).await;
        finished.set(Some(last_backup));
        // openPrax now closes by itself, as soon as the backup is done.
        sleep(TIMEOUT).await;
        panic!("openPrax did not close for the new version");
    })
    .unwrap();
    ui.run().unwrap();
    let before = done.take().expect("the script did not finish");
    // The new one has taken the place of the one from before.
    let last = written(&tmp.path().join("usb"));
    assert!(last > before, "no backup before the update");
}

/// The bar at the bottom holds the warnings, so it must be in the window at
/// every text size and in the smallest window the program allows, however much
/// the pages want; the navigation scrolls for it and stays usable with Tab.
async fn the_bar_stays_in_the_window(ui: &AppWindow) {
    let paper = ui.global::<crate::CalendarPaper>();
    let clean = ui.global::<crate::CleanUp>();
    let size = ui.window().size();
    clean.set_text("Bitte das Datum prüfen".into());
    let names = (ui.get_practice_name(), ui.get_user_name());
    ui.set_practice_name("Naturheilpraxis am Lindenplatz".into());
    ui.set_user_name("Dr. Katharina Müller-Lüdenscheidt".into());
    let patient = session(|s| s.search_patients("", 1).unwrap().hits[0].id);
    for (width, height) in [(1100.0, 720.0), (760.0, 520.0)] {
        for scale in [1.0, 1.5, 2.0] {
            ui.window().set_size(slint::LogicalSize::new(width, height));
            ui.set_font_scale(scale);
            for page in ["start", "card", "calendar"] {
                match page {
                    // The navigation may have scrolled „Start“ away.
                    "start" => ui.set_page("start".into()),
                    "card" => crate::patients_ui::open_patient(ui, patient),
                    _ => shortcut(ui, &[Key::Control], "t"),
                }
                sleep(Duration::from_millis(30)).await;
                assert_eq!(ui.get_page(), page);
                // After the page: opening the calendar writes the kept file.
                paper.set_kept_failure_short(
                    "Kalenderdatei nicht aktualisiert, sie enthält noch alte Namen. Siehe Kalender."
                        .into(),
                );
                sleep(Duration::from_millis(30)).await;
                let at = |label: &str| {
                    let e = el_containing(ui, label);
                    let (p, s) = (e.absolute_position(), e.size());
                    (p.x, p.y, p.x + s.width, p.y + s.height)
                };
                let what = format!("{width}x{height} at {scale} on {page}");
                let (left, _, right, _) = at("Sperren (Strg+L)");
                assert!(
                    left > 0.0 && right <= width + 0.5,
                    "{what}: „Sperren“ is at {left} to {right}"
                );
                let (_, top, _, bottom) = at("Statusleiste");
                assert!(bottom <= height + 0.5, "{what}: the bar ends at {bottom}");
                assert!(
                    bottom - top <= height * 0.34,
                    "{what}: the bar takes {}",
                    bottom - top
                );
                for part in [
                    "Kalenderdatei nicht aktualisiert",
                    "prüfen, siehe Startseite",
                ] {
                    let (left, above, right, below) = at(part);
                    assert!(
                        left >= 0.0
                            && above >= top
                            && right <= width + 0.5
                            && below <= height + 0.5,
                        "{what}: „{part}“ is at {left},{above} to {right},{below}"
                    );
                }
            }
            // The tightest cases.
            if scale > 1.5 || (scale <= 1.0 && width < 800.0) {
                navigation_is_reachable(ui, height, &format!("{width}x{height} at {scale}")).await;
            }
        }
    }
    paper.set_kept_failure_short("".into());
    clean.set_text("".into());
    ui.set_practice_name(names.0);
    ui.set_user_name(names.1);
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    ui.set_page("start".into());
    sleep(Duration::from_millis(30)).await;
}

/// Every item gets the focus with Tab and is then in view, above the bar.
async fn navigation_is_reachable(ui: &AppWindow, height: f32, what: &str) {
    ui.set_page("start".into());
    sleep(Duration::from_millis(30)).await;
    let bar = el(ui, "Statusleiste").absolute_position().y;
    assert!(bar < height, "{what}");
    let mut left = vec![
        "Start",
        "Kalender",
        "Patienten",
        "Volltextsuche",
        "Rechnungen",
        "Produkte",
        "Aufbewahrung",
        "Zugriffsprotokoll",
        "Benutzer",
        "Datenschutz",
        "Einstellungen",
    ];
    for _ in 0..200 {
        let now = focused(ui);
        if let Some(i) = left.iter().position(|l| now.as_deref() == Some(*l)) {
            let item = left.remove(i);
            let e = el(ui, item);
            let top = e.absolute_position().y;
            let bottom = top + e.size().height;
            assert!(
                top >= 0.0 && bottom <= bar + 0.5,
                "{what}: „{item}“ is at {top} to {bottom}, the bar at {bar}"
            );
        }
        if left.is_empty() {
            return;
        }
        shortcut(ui, &[], Key::Tab);
    }
    panic!("{what}: not reached with Tab: {left:?}");
}

/// First run: practice, account, storage locations, recovery key.
async fn setup_wizard(ui: &AppWindow, dir: &Path) {
    assert_eq!(ui.get_screen(), "setup");
    press(ui, "Weiter");
    fill(ui, "Name der Praxis *", "Naturheilpraxis Sonnenblume");
    fill(ui, "Inhaber/in *", "Erika Musterfrau");
    press(ui, "Weiter");
    fill(ui, "Anmeldename *", "erika");
    fill(ui, "Passwort * (mindestens 10 Zeichen)", PASSWORD);
    fill(ui, "Passwort wiederholen *", PASSWORD);
    press(ui, "Weiter");
    fill(
        ui,
        "Datenverzeichnis",
        &dir.join("praxis").to_string_lossy(),
    );
    fill(
        ui,
        "Sicherungsziel",
        &dir.join("sicherungen").to_string_lossy(),
    );
    press(ui, "Praxis einrichten");
    until("the practice to be set up", || ui.get_setup_step() == 4).await;
    assert_eq!(ui.get_error(), "");
    let key = ui.get_recovery_key();
    fill(
        ui,
        "Zur Bestätigung den Schlüssel hier erneut eingeben",
        &key,
    );
    press(ui, "Bestätigen");
    assert_eq!(ui.get_screen(), "main", "{}", ui.get_error());
    assert_eq!(ui.get_user_name(), "Erika Musterfrau");
}

/// Ctrl+L locks; the login is remembered, so the password field has the
/// cursor and Enter unlocks.
pub(crate) async fn lock_and_unlock(ui: &AppWindow) {
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
}

/// Settings the workflows rely on: a snippet and a small ICD code list.
fn prepare(ui: &AppWindow, dir: &Path) {
    press(ui, "Einstellungen");
    fill(ui, "Kürzel", "aku");
    fill(
        ui,
        "Text des Bausteins",
        "Akupunktur, 8 Nadeln, 20 Minuten Liegezeit.",
    );
    // The snippet's „Speichern“ comes first on the page.
    press(ui, "Speichern");
    assert_eq!(
        ui.global::<crate::Snippets>().get_rows().row_count(),
        1,
        "snippet saved"
    );

    let list = dir.join("icd10gm2026.csv");
    std::fs::write(
        &list,
        "M54.5;Kreuzschmerz\nM54.4;Lumboischialgie\nG47.0;Ein- und Durchschlafstörungen\nR51;Kopfschmerz\n",
    )
    .unwrap();
    fill(ui, "ICD-Datei", &list.to_string_lossy());
    press(ui, "Importieren");
    let status = ui.global::<Dx>().get_import_status();
    assert!(status.starts_with("4 Kodes"), "{status}");
}

/// Ctrl+N, three required fields, duplicate warning, found right away.
fn new_patient(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    shortcut(ui, &[Key::Control], "n");
    assert_eq!(ui.get_page(), "patient-form", "Ctrl+N opens the form");

    press(ui, "Anlegen");
    assert_ne!(
        p.get_form_error(),
        "",
        "surname, given name and birth date are required"
    );

    // The cursor is in the first field.
    type_text(ui, "Müller");
    assert_eq!(p.get_form().surname, "Müller");
    fill(ui, "Vorname(n) *", "Anna");
    fill(ui, "Geburtsdatum * (TT.MM.JJJJ)", "12.03.1980");
    fill(
        ui,
        "Warnhinweise (Allergien, Unverträglichkeiten)",
        "Allergie: Nickel",
    );
    press(ui, "Anlegen");
    assert_eq!(ui.get_page(), "card", "{}", p.get_form_error());
    assert!(
        p.get_card_name().contains("Müller"),
        "{}",
        p.get_card_name()
    );
    el_containing(ui, "Warnhinweis: Allergie: Nickel");

    // Same name and birth date: a warning, nothing saved.
    shortcut(ui, &[Key::Control], "n");
    fill(ui, "Nachname *", "müller");
    fill(ui, "Vorname(n) *", "Anna");
    fill(ui, "Geburtsdatum * (TT.MM.JJJJ)", "12.03.1980");
    press(ui, "Anlegen");
    assert_eq!(ui.get_page(), "patient-form");
    assert_eq!(p.get_duplicates().row_count(), 1, "duplicate warning");
    press(ui, "Abbrechen");

    press(ui, "Patienten");
    fill(ui, "Patientensuche", "1980");
    assert_eq!(p.get_rows().row_count(), 1, "{}", p.get_status());
    fill(ui, "Patientensuche", "mül");
    assert_eq!(p.get_rows().row_count(), 1, "{}", p.get_status());
    el_containing(ui, "geb. 12.03.1980").invoke_accessible_default_action();
    assert_eq!(ui.get_page(), "card");
}

/// Typing in the quick-entry box, prefixes, snippets, Ctrl+Enter. The open
/// card has the cursor in the box.
fn quick_entry(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    let save = |text: &str| {
        type_text(ui, text);
        shortcut(ui, &[Key::Control], Key::Return);
        assert_eq!(p.get_card_error(), "");
        assert_eq!(p.get_quick_text(), "", "the box is empty after saving");
    };
    save("A: Seit drei Wochen Kopfschmerzen, morgens stärker.");
    save("B: RR 125/80 mmHg\nPuls 72/min\nZunge belegt");
    // `#aku` expands while typing, before the entry is saved.
    type_text(ui, "T: #aku ");
    assert!(
        p.get_quick_text().contains("Akupunktur, 8 Nadeln"),
        "{}",
        p.get_quick_text()
    );
    shortcut(ui, &[Key::Control], Key::Return);
    save("Verträgt die Behandlung gut.");

    let rows = entries(ui);
    let kinds: Vec<&str> = rows.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["Anamnese", "Befund", "Therapie", "Verlauf"]);
    assert_eq!(rows[1].body, "RR 125/80 mmHg\nPuls 72/min\nZunge belegt");
    assert!(
        rows[2].body.starts_with("Akupunktur, 8 Nadeln"),
        "{}",
        rows[2].body
    );
    for e in &rows {
        assert_eq!(e.author, "Erika Musterfrau");
        assert_ne!(e.date, "");
    }
}

/// Edit → new version with reason; the original stays readable.
fn correcting_an_entry(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    el_containing(ui, "Befund: RR 125/80").invoke_accessible_default_action();
    assert_eq!(p.get_selected_entry(), 1);
    assert_eq!(
        p.get_edit_text(),
        "RR 125/80 mmHg\nPuls 72/min\nZunge belegt"
    );
    fill(
        ui,
        "Korrigierter Text",
        "RR 130/80 mmHg\nPuls 72/min\nZunge belegt",
    );
    fill(ui, "Grund der Korrektur", "Messwert korrigiert");
    press(ui, "Korrektur speichern");
    assert_eq!(p.get_selected_entry(), -1);
    let row = &entries(ui)[1];
    assert!(row.body.starts_with("RR 130/80"), "{}", row.body);
    assert!(row.note.starts_with("geändert am"), "{}", row.note);
    assert!(row.note.contains("Version 2"), "{}", row.note);

    // The history shows the original next to the correction.
    el_containing(ui, "Befund: RR 130/80").invoke_accessible_default_action();
    press(ui, "Verlauf");
    assert!(p.get_show_history());
    let history: Vec<_> = p.get_history().iter().collect();
    assert_eq!(history.len(), 2);
    assert!(history.iter().any(|h| h.body.starts_with("RR 125/80")));
    assert!(history.iter().any(|h| h.diff.contains("130")));
    shortcut(ui, &[], Key::Escape);
    shortcut(ui, &[], Key::Escape);
    assert!(!p.get_show_history());
    assert_eq!(p.get_selected_entry(), -1);

    let (report, problems) = session(|s| s.verify(None)).unwrap();
    assert!(report.is_ok(), "audit chain: {:?}", report.problems);
    assert!(problems.is_empty(), "{problems:?}");
}

/// Ctrl+D, umlaut-tolerant ICD search, free text without a code.
fn diagnosis_with_icd(ui: &AppWindow) {
    let d = ui.global::<Dx>();
    shortcut(ui, &[Key::Control], "d");
    assert!(d.get_open(), "Ctrl+D opens the diagnosis panel");
    fill(ui, "ICD-Suche", "durchschlafstorung");
    // With the mouse: the hit disappears, and the focus must not go with it.
    click(ui, "G47.0 Ein- und Durchschlafstörungen");
    assert_eq!(d.get_items().row_count(), 1);
    shortcut(ui, &[], Key::Escape);
    assert!(!d.get_open(), "keys reach the panel after a click on a hit");
    shortcut(ui, &[Key::Control], "d");
    fill(ui, "ICD-Suche", "durchschlafstorung");
    el(ui, "G47.0 Ein- und Durchschlafstörungen").invoke_accessible_default_action();
    fill(ui, "ICD-Suche", "KREUZ");
    el(ui, "M54.5 Kreuzschmerz");
    fill(ui, "Freitext-Diagnose", "Erschöpfungssyndrom");
    press(ui, "Hinzufügen");
    assert_eq!(d.get_items().row_count(), 2);
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!d.get_open(), "{}", d.get_error());
    let last = entries(ui).pop().unwrap();
    assert_eq!(last.kind, "Diagnose");
    assert!(last.body.contains("G47.0"), "{}", last.body);
    assert!(last.body.contains("Erschöpfungssyndrom"), "{}", last.body);
}

/// The palette opens the price list; an entry of the Beihilfe list is taken
/// over with an own price, and a service of the practice is added.
fn price_list(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    shortcut(ui, &[Key::Control], "k");
    type_text(ui, "preisliste");
    shortcut(ui, &[], Key::Return);
    assert_eq!(ui.get_page(), "billing");
    for (number, fee) in [("4", "24,50"), ("21.1", "26,00")] {
        fill(ui, "Im Verzeichnis suchen", number);
        b.invoke_list_search(); // `edited` needs real typing
        let first = b.get_list_rows().row_data(0).unwrap();
        assert_eq!(first.number, number);
        b.invoke_list_take(0);
        assert!(b.get_price_open());
        fill(ui, "Preis (€)", fee);
        press(ui, "Speichern");
        assert!(!b.get_price_open(), "{}", b.get_price_error());
    }
    press(ui, "Neue Leistung");
    fill(ui, "Text auf der Rechnung", "Blutegel,\n 4 Stück");
    press(ui, "Speichern");
    assert!(b.get_price_error().starts_with("Bitte einen Preis"));
    fill(ui, "Preis (€)", "60");
    press(ui, "Speichern");
    assert!(!b.get_price_open(), "{}", b.get_price_error());
    let titles: Vec<String> = b.get_prices().iter().map(|p| p.title.into()).collect();
    assert_eq!(titles.len(), 3);
    assert!(titles.contains(&"Blutegel, 4 Stück".to_owned()));
}

/// The bank details are only saved with the password (threat T30, E-14).
async fn bank_details(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let iban = || session(|s| s.billing_settings().unwrap().iban);
    press(ui, "Angaben");
    assert_eq!(b.get_tab(), "settings");
    fill(
        ui,
        "Anschrift der Praxis (Straße, PLZ Ort)",
        "Lindenstraße 1, 12345 Musterstadt",
    );
    fill(ui, "Steuernummer", "06/123/45678");
    fill(ui, "IBAN", "DE89 3704 0044 0532 0130 01");
    press(ui, "Rechnungsangaben speichern");
    assert!(b.get_settings_error(), "a wrong IBAN is refused");
    assert!(find(ui, "Ihr Passwort").is_none(), "one thing at a time");
    fill(ui, "IBAN", "DE89 3704 0044 0532 0130 00");
    press(ui, "Rechnungsangaben speichern");
    assert_eq!(b.get_settings_status(), "", "asked, not told off");
    assert_eq!(iban(), "");
    el(ui, "Ihr Passwort"); // looking makes the new field
    sleep(Duration::from_millis(30)).await;
    assert_eq!(focused(ui).as_deref(), Some("Ihr Passwort"));

    // Without one, and with a wrong one.
    shortcut(ui, &[], Key::Return);
    assert!(b.get_settings_status().contains("mit Ihrem eigenen"));
    type_text(ui, "falsches-passwort");
    shortcut(ui, &[], Key::Return);
    until("the wrong password", || !ui.get_busy()).await;
    assert!(b.get_settings_status().contains("Passwort ist falsch"));
    assert_eq!(b.get_bank_password(), "");
    assert_eq!(iban(), "");
    assert!(b.get_iban().starts_with("DE89"), "what was typed stays");

    fill(ui, "Ihr Passwort", PASSWORD);
    press(ui, "Rechnungsangaben speichern");
    until("saving", || !ui.get_busy()).await;
    assert!(!b.get_settings_error(), "{}", b.get_settings_status());
    assert_eq!(iban(), "DE89 3704 0044 0532 0130 00");
    assert!(find(ui, "Ihr Passwort").is_none());

    // The next change asks again, everything else does not.
    fill(ui, "Berufsbezeichnung", "Heilpraktikerin");
    press(ui, "Rechnungsangaben speichern");
    assert_eq!(b.get_settings_status(), "Gespeichert.");
    fill(ui, "BIC (optional)", "COBADEFFXXX");
    press(ui, "Rechnungsangaben speichern");
    fill(ui, "Ihr Passwort", "halb getippt");
    press(ui, "Preisliste");
    press(ui, "Angaben");
    assert!(find(ui, "Ihr Passwort").is_none(), "gone with the change");
    assert_eq!((b.get_bic(), b.get_bank_password()), Default::default());
}

/// Whoever is Inhaber can change the bank details, so an unlocked screen is not
/// enough to become one or to take over such an account (T30).
async fn access_of_an_inhaber(ui: &AppWindow) {
    const OWN: &str = "Ihr eigenes, jetziges Passwort";
    let u = ui.global::<crate::Users>();
    let has = |login: &str, role: openprax_domain::Role| {
        session(|s| s.users().unwrap())
            .iter()
            .any(|u| u.login == login && u.role == role)
    };
    let inhaber = u.get_inhaber();
    press(ui, "Benutzer");
    let form = |own: Option<&str>| {
        fill(ui, "Name *", "Ida Zweite");
        fill(ui, "Anmeldename *", "ida");
        u.set_new_role(inhaber);
        fill(ui, "Passwort * (mindestens 10 Zeichen)", "idas-passwort");
        fill(ui, "Passwort wiederholen *", "idas-passwort");
        if let Some(own) = own {
            fill(ui, OWN, own);
        }
        press(ui, "Benutzer anlegen");
    };
    for (own, error) in [(None, "mit Ihrem eigenen"), (Some("falsch"), "falsch")] {
        form(own);
        until("creating", || !ui.get_busy()).await;
        assert!(u.get_status_is_error() && u.get_status().contains(error));
        assert!(!has("ida", openprax_domain::Role::Inhaber));
    }
    form(Some(PASSWORD));
    until("creating", || !ui.get_busy()).await;
    assert!(!u.get_status_is_error(), "{}", u.get_status());
    assert!(has("ida", openprax_domain::Role::Inhaber));

    // Down again without, up only with the password.
    let row = |login: &str| {
        let at = u.get_rows().iter().position(|r| r.login == login).unwrap();
        i32::try_from(at).unwrap()
    };
    u.invoke_set_role(row("ida"), 1);
    assert!(!has("ida", openprax_domain::Role::Inhaber));
    u.invoke_set_role(row("ida"), inhaber);
    assert!(!has("ida", openprax_domain::Role::Inhaber), "asks first");
    el(ui, OWN); // looking makes the new field
    sleep(Duration::from_millis(30)).await;
    assert_eq!(focused(ui).as_deref(), Some(OWN));
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("the role", || !ui.get_busy()).await;
    assert!(
        has("ida", openprax_domain::Role::Inhaber),
        "{}",
        u.get_status()
    );

    // The own password, and back.
    let me = ui.get_user_name();
    for (old, new, works) in [
        ("falsch-falsch", "ganz-neues-passwort", false),
        (PASSWORD, "ganz-neues-passwort", true),
        ("ganz-neues-passwort", PASSWORD, true),
    ] {
        press(ui, "Passwort ändern …");
        el(ui, OWN);
        sleep(Duration::from_millis(30)).await;
        assert_eq!(focused(ui).as_deref(), Some(OWN));
        type_text(ui, old);
        fill(
            ui,
            &format!("Neues Passwort für {me} (mindestens 10 Zeichen)"),
            new,
        );
        fill(ui, "Neues Passwort wiederholen", new);
        press(ui, "Neues Passwort speichern");
        until("the password", || !ui.get_busy()).await;
        assert_eq!(!u.get_status_is_error(), works, "{}", u.get_status());
        assert_eq!(u.get_own_password(), "", "never left in the form");
    }
    session(|s| {
        let ida = s.users().unwrap().into_iter().find(|u| u.login == "ida");
        s.deactivate_user(ida.unwrap().id).unwrap();
    });
    press(ui, "Start");
}

/// Ctrl+G and three services without a mouse (P4-06), then a correction.
fn recording_services(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let patient = session(|s| s.search_patients("müller", 1).unwrap().hits[0].id);
    crate::patients_ui::open_patient(ui, patient);
    shortcut(ui, &[Key::Control], "g");
    assert!(v.get_open(), "Ctrl+G opens the services");
    for query in ["4", "21.1", "blutegel"] {
        type_text(ui, query); // the focus is in the search field
        shortcut(ui, &[], Key::Return);
        assert_eq!(v.get_query(), "", "taken over, ready for the next");
    }
    assert_eq!(v.get_items().row_count(), 3, "{}", v.get_error());
    assert_eq!(v.get_sum(), "110,50 €");
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!v.get_open(), "{}", v.get_error());
    assert_eq!(v.get_rows().row_count(), 3);
    assert!(
        v.get_rows_info().contains("110,50 €"),
        "{}",
        v.get_rows_info()
    );

    // Typing a quantity keeps the field: the list is not rebuilt.
    let row = |part: &str| {
        let rows = v.get_rows();
        let i = rows.iter().position(|r| r.title.contains(part)).unwrap();
        i32::try_from(i).unwrap()
    };
    v.invoke_select(row("Blutegel"));
    assert!(v.get_editing());
    v.invoke_set_quantity(0, "x".into());
    v.invoke_save();
    assert!(v.get_error().contains("Anzahl"), "{}", v.get_error());
    v.invoke_set_quantity(0, "2".into());
    assert_eq!(v.get_sum(), "120,00 €");
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!v.get_open(), "{}", v.get_error());
    assert!(
        v.get_rows_info().contains("170,50 €"),
        "{}",
        v.get_rows_info()
    );

    // The same again is offered, and Escape throws it away.
    press(ui, "Leistungen erfassen");
    assert!(v.get_open());
    shortcut(ui, &[], Key::Escape);
    assert!(!v.get_open());
    assert_eq!(ui.get_page(), "card");
}

/// Planned services become a PDF in the record, not recorded services.
fn cost_information(ui: &AppWindow) {
    let v = ui.global::<Svc>();
    let p = ui.global::<Patients>();
    v.invoke_start();
    assert!(v.get_info().contains("Kosteninformation"), "a reminder");
    let (recorded, files) = (v.get_rows().row_count(), p.get_attachments().row_count());
    v.invoke_start_plan();
    assert!(v.get_planning() && v.get_info().is_empty());
    type_text(ui, "21.1");
    shortcut(ui, &[], Key::Return);
    v.invoke_set_quantity(0, "6".into());
    assert_eq!(v.get_sum(), "156,00 €");
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!v.get_open(), "{}", v.get_error());
    assert_eq!(v.get_rows().row_count(), recorded, "nothing was recorded");
    assert_eq!(p.get_attachments().row_count(), files + 1);
    assert!(p.get_preview_open());
    assert!(p.get_preview_title().starts_with("Kosteninformation"));
    let consents = ui.global::<Consents>().get_rows();
    assert!(
        consents
            .iter()
            .any(|c| c.label == "Kosteninformation erhalten"),
        "noted as handed out"
    );
    p.invoke_close_preview();
    v.invoke_start();
    assert_eq!(v.get_info(), "", "no reminder any more");
    v.invoke_cancel();
}

/// From the card to an issued invoice; the draft survives a lock.
async fn writing_an_invoice(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    press(ui, "Rechnung schreiben");
    assert_eq!(ui.get_page(), "invoice-edit");
    assert_eq!(b.get_error(), "");
    assert_eq!(b.get_services().row_count(), 3);
    assert_eq!(b.get_total(), "170,50 €");
    until("the preview", || b.get_pages() == 1).await;
    b.invoke_choose_service(2, false);
    b.set_closing("Gute Besserung".into());
    b.invoke_changed();
    ui.invoke_lock(); // before the draft timer fires
    assert_eq!(ui.get_screen(), "unlock");
    assert_eq!(b.get_recipient(), "", "nothing stays behind");
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
    press(ui, "Rechnungen");
    press(ui, "Nicht abgerechnet");
    assert_eq!(b.get_unbilled().row_count(), 1);
    b.invoke_write_for(0);
    assert_eq!(b.get_closing(), "Gute Besserung");
    assert!(!b.get_services().row_data(2).unwrap().chosen);
    let left = b.get_total();
    b.invoke_choose_service(2, true);
    until("the new total", || b.get_total() != left).await;
    assert_eq!(b.get_total(), "170,50 €");

    press(ui, "Rechnung ausstellen …");
    press(ui, "Jetzt ausstellen");
    assert_eq!(ui.get_page(), "invoice", "{}", b.get_error());
    let year = jiff::Zoned::now().year();
    assert_eq!(b.get_title(), format!("Rechnung {year}-00001").as_str());
    until("the invoice", || b.get_pages() == 1).await;
    // Showing it again after a payment reads (and logs) it only once.
    let opened = || {
        session(|s| s.access_log(None, None, 1000))
            .unwrap()
            .iter()
            .filter(|e| e.action.starts_with("invoice_open"))
            .count()
    };
    assert_eq!(opened(), 1);
}

/// Part payment, taking it back, full payment, then cancelling.
fn payments_and_cancelling(ui: &AppWindow, dir: &Path) {
    let b = ui.global::<Billing>();
    press(ui, "Zahlung erfassen");
    assert_eq!(b.get_pay_amount(), "170,50", "the open amount is filled in");
    fill(ui, "Betrag (€)", "100");
    press(ui, "Speichern");
    assert!(!b.get_message_is_error(), "{}", b.get_message());
    assert!(
        b.get_state().starts_with("70,50 € offen"),
        "{}",
        b.get_state()
    );
    b.invoke_start_undo(0);
    press(ui, "Zurücknehmen");
    assert!(b.get_state().starts_with("Offen bis"), "{}", b.get_state());
    assert_eq!(b.get_payments().row_count(), 2, "nothing is erased");

    bank_statement(ui, dir);
    exports(ui, dir);
    b.invoke_load("all".into());
    b.invoke_open(0);
    assert_eq!(b.get_state(), "Bezahlt");
    let pdf = dir.join("rechnung.pdf");
    press(ui, "PDF speichern …");
    fill(ui, "Zieldatei", &pdf.to_string_lossy());
    press(ui, "Speichern");
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF"));

    press(ui, "Stornieren …");
    press(ui, "Stornieren");
    assert!(b.get_message().contains("-00002"), "{}", b.get_message());
    assert!(b.get_pay_back(), "the money has to go back");
    let open = |tab: &str| {
        b.invoke_load(tab.into());
        b.get_rows().row_count()
    };
    assert_eq!(open("all"), 2);
    b.invoke_load("unbilled".into());
    assert_eq!(b.get_unbilled().row_count(), 1, "free for a new invoice");
}

/// A draft and an invoice share the right side of the window. The draft of
/// one person must not be shown, printed or logged as the invoice of another.
async fn a_draft_never_shows_up_as_an_invoice(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let opened = || {
        session(|s| s.access_log(None, None, 1000))
            .unwrap()
            .iter()
            .filter(|e| e.action.starts_with("invoice_open"))
            .count()
    };
    let open_first = || {
        b.invoke_load("all".into());
        b.invoke_open(1);
        assert!(b.get_title().ends_with("-00001"), "{}", b.get_title());
    };
    open_first();
    let shown = crate::billing_ui::document_on_screen;
    until("the invoice", || shown().is_some()).await;
    let (invoice, before) = (shown(), opened());

    b.invoke_load("unbilled".into());
    b.invoke_write_for(0);
    assert!(shown().is_none(), "nothing of the invoice is left");
    until("the draft", || shown().is_some()).await;
    assert_ne!(shown(), invoice);
    // Leaving while the next preview is still to come.
    b.set_closing("Vielen Dank".into());
    b.invoke_changed();
    open_first();
    assert_ne!(ui.get_page(), "invoice-edit");
    assert_eq!(opened(), before + 1, "a second look is logged as one");
    until("the invoice again", || shown().is_some()).await;
    sleep(Duration::from_millis(900)).await;
    assert_eq!(shown(), invoice, "no late preview on this page");

    b.invoke_load("unbilled".into());
    b.invoke_write_for(0);
    assert_eq!(b.get_closing(), "Vielen Dank", "the draft was saved");
    b.invoke_discard_draft();

    // What the owner can set about numbers and § 19 UStG.
    b.invoke_load("settings".into());
    assert_eq!(b.get_number_hints(), "");
    let next = b.get_next_number();
    fill(ui, "Weiter mit Nummer", "90");
    press(ui, "Festlegen");
    assert!(b.get_settings_error(), "a reason is needed");
    fill(ui, "Weiter mit Nummer", "1");
    fill(ui, "Grund", "Probe");
    press(ui, "Festlegen");
    assert!(b.get_settings_status().contains("doppelt"));
    assert_eq!(b.get_next_number(), next);
    b.set_small_business(true);
    fill(ui, "Bis einschließlich (leer: weiterhin)", "31.12.");
    press(ui, "Rechnungsangaben speichern");
    assert!(b.get_settings_status().contains("TT.MM.JJJJ"));
    fill(ui, "Bis einschließlich (leer: weiterhin)", "31.12.2025");
    press(ui, "Rechnungsangaben speichern");
    assert!(!b.get_settings_error(), "{}", b.get_settings_status());
    assert_eq!(b.get_small_business_until(), "31.12.2025");
    b.set_small_business(false);
    press(ui, "Rechnungsangaben speichern");
    assert_eq!(b.get_small_business_until(), "");

    let patient = session(|s| s.search_patients("müller", 1).unwrap().hits[0].id);
    crate::patients_ui::open_patient(ui, patient);
}

/// The payment is found on a bank statement and booked after a look at it.
fn bank_statement(ui: &AppWindow, dir: &Path) {
    let b = ui.global::<Billing>();
    let day = openprax_app::today();
    let entry = |amount: &str, kind: &str, payer: &str, text: &str| {
        format!(
            "<Ntry><Amt Ccy=\"EUR\">{amount}</Amt><CdtDbtInd>{kind}</CdtDbtInd><Sts>BOOK</Sts>\
             <BookgDt><Dt>{day}</Dt></BookgDt><NtryDtls><TxDtls><RltdPties><Dbtr><Nm>{payer}</Nm>\
             </Dbtr></RltdPties><RmtInf><Ustrd>{text}</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>"
        )
    };
    let number = format!("{}-00001", day.year());
    let xml = format!(
        "<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>\
         {}{}{}</Stmt></BkToCstmrStmt></Document>",
        entry("500.00", "CRDT", "Finanzamt", "Erstattung"),
        entry("170.50", "CRDT", "Anna Mueller", &format!("RG {number}")),
        entry("20.00", "DBIT", "Praxis", "Strom"),
    );
    let file = dir.join("auszug.xml");
    std::fs::write(&file, xml).unwrap();

    b.invoke_load("bank".into());
    press(ui, "Einlesen");
    assert!(b.get_message_is_error(), "a file is needed");
    fill(ui, "Datei des Kontoauszugs", &file.to_string_lossy());
    press(ui, "Einlesen");
    assert!(!b.get_message_is_error(), "{}", b.get_message());
    assert_eq!(b.get_bank_warning(), "");
    assert_eq!(b.get_bank_rows().row_count(), 1, "the other one is hidden");
    assert_eq!(b.get_debit_summary(), "1 Abbuchung.");
    press(ui, "Auch Eingänge ohne passende Rechnung zeigen (1)");
    assert_eq!(b.get_bank_rows().row_count(), 2);

    // Both by hand and beforehand: only what is ticked is booked.
    let button = "Eine Zahlung buchen (170,50 €)";
    assert_eq!(b.get_bank_button(), button);
    press(ui, "Anna Mueller, 170,50 € buchen");
    assert_eq!(b.get_bank_button(), "Nichts ausgewählt");
    assert!(!b.get_bank_can_book());
    press(ui, "Anna Mueller, 170,50 € buchen");
    press(ui, button);
    assert!(b.get_message().contains("gebucht"), "{}", b.get_message());
    assert!(!b.get_message_is_error());
    assert!(b.get_summary().contains("1 schon gebucht"), "not again");
    assert_eq!(b.get_bank_rows().row_count(), 1);
}

/// All four files for the tax adviser and audits.
fn exports(ui: &AppWindow, dir: &Path) {
    let b = ui.global::<Billing>();
    let year = jiff::Zoned::now().year();
    b.invoke_load("export".into());
    assert_eq!(b.get_message(), "");
    assert!(
        b.get_export_path()
            .ends_with(&format!("Rechnungen_{year}-01-01_{year}-12-31.csv")),
        "{}",
        b.get_export_path()
    );
    let save = |kind: i32, name: &str| {
        b.set_export_kind(kind);
        b.invoke_export_changed();
        let proposed = b.get_export_path();
        assert!(proposed.contains(name), "{proposed}");
        let file = dir.join(Path::new(proposed.as_str()).file_name().unwrap());
        b.set_export_path(file.to_string_lossy().into_owned().into());
        b.invoke_export_save();
        file
    };
    let list = std::fs::read_to_string(save(0, "Rechnungen_")).unwrap();
    assert!(!b.get_message_is_error(), "{}", b.get_message());
    assert!(list.contains(";170,50;0,00;Bezahlt"), "{list}");
    b.invoke_export_save();
    assert!(b.get_message_is_error(), "nothing is overwritten");

    let list = std::fs::read_to_string(save(1, "Zahlungen_")).unwrap();
    assert_eq!(list.lines().count(), 4, "with the one taken back: {list}");

    let file = save(2, "EXTF_Buchungsstapel_");
    assert!(b.get_message().contains("Beraternummer"));
    assert!(!file.exists());
    assert_eq!(b.get_datev_accounts().row_count(), 7);
    b.set_datev_chart(1);
    b.invoke_datev_chart_chosen();
    assert_eq!(b.get_datev_accounts().row_data(0).unwrap().account, "1800");
    b.set_datev_consultant("1001".into());
    b.set_datev_client("1".into());
    b.invoke_export_save();
    assert!(!b.get_message_is_error(), "{}", b.get_message());
    assert!(
        std::fs::read(&file)
            .unwrap()
            .starts_with(b"\"EXTF\";700;21;")
    );

    assert!(
        std::fs::read(save(3, "Betriebspruefung_"))
            .unwrap()
            .starts_with(b"PK")
    );
    assert!(
        b.get_message().starts_with("Gespeichert"),
        "{}",
        b.get_message()
    );
    // A month without anything: said, not saved.
    if jiff::Zoned::now().month() > 1 {
        b.set_export_period(5);
        assert!(!save(3, "-01-31.zip").exists());
        assert!(b.get_message().contains("nichts gebucht"));
    }
    b.invoke_load("open".into());
    b.invoke_load("export".into());
    assert_eq!(b.get_datev_consultant(), "1001", "kept for next time");
    assert_eq!(b.get_datev_chart(), 1);
}

/// A file attached through the path field is encrypted on disk, previewed,
/// and exported with the same SHA-256. Returns the original.
fn attachments(ui: &AppWindow, dir: &Path) -> PathBuf {
    let p = ui.global::<Patients>();
    let original = dir.join("Zungenbefund.png");
    image::RgbImage::from_fn(64, 40, |x, y| {
        image::Rgb([
            u8::try_from(x * 4).unwrap(),
            u8::try_from(y * 6).unwrap(),
            160,
        ])
    })
    .save(&original)
    .unwrap();
    let bytes = std::fs::read(&original).unwrap();

    let before = p.get_attachments().row_count();
    fill(ui, "Datei", &original.to_string_lossy());
    press(ui, "Anhängen");
    assert!(
        p.get_attach_status().contains("verschlüsselt"),
        "{}",
        p.get_attach_status()
    );
    assert_eq!(p.get_attachments().row_count(), before + 1);

    // Nothing under the data directory holds the file in the clear.
    let stored = DataDir::new(dir.join("praxis")).attachments();
    let mut files = 0;
    for f in walk(&stored) {
        files += 1;
        let data = std::fs::read(&f).unwrap();
        assert!(
            !data.windows(32).any(|w| w == &bytes[..32]),
            "{} holds the plain file",
            f.display()
        );
    }
    assert!(files > 0, "no attachment stored under {}", stored.display());

    el_containing(ui, "Anhang Zungenbefund.png").invoke_accessible_default_action();
    assert!(p.get_preview_open());
    assert!(p.get_preview_is_image(), "images get an inline preview");
    let export = dir.join("export.png");
    fill(ui, "Zieldatei für den Export", &export.to_string_lossy());
    press(ui, "Exportieren …");
    assert!(p.get_export_confirm(), "the export asks first");
    press(ui, "Ja, exportieren");
    assert_eq!(sha256(&std::fs::read(&export).unwrap()), sha256(&bytes));
    shortcut(ui, &[], Key::Escape);
    assert!(!p.get_preview_open());
    original
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// „Behandlung abschließen“ sets the end and shows the retention date;
/// reopening works and is logged.
fn closing_treatment(ui: &AppWindow) {
    let r = ui.global::<Records>();
    let events = || session(|s| s.verify(None)).unwrap().0.events;
    let before = events();
    // Without a mouse: the button goes away with the focus on it; the
    // shortcuts must not.
    tab_to(ui, "Behandlung abschließen");
    shortcut(ui, &[], Key::Return);
    assert!(r.get_closing());
    shortcut(ui, &[Key::Control], "d");
    assert!(ui.global::<Dx>().get_open(), "shortcut of the card");
    shortcut(ui, &[], Key::Escape);
    shortcut(ui, &[Key::Control], "k");
    assert!(ui.global::<Commands>().get_open(), "global shortcut");
    shortcut(ui, &[], Key::Escape);
    assert!(!ui.global::<Commands>().get_open());
    let today = jiff::Zoned::now().date();
    fill(
        ui,
        "Behandlungsende",
        &today.strftime("%d.%m.%Y").to_string(),
    );
    press(ui, "Abschließen");
    assert!(r.get_closed(), "{}", r.get_error());
    assert!(
        r.get_status().starts_with("Abgeschlossen am"),
        "{}",
        r.get_status()
    );
    let year = (today.year() + 10).to_string();
    assert!(
        r.get_info().starts_with("Aufzubewahren bis") && r.get_info().contains(&year),
        "{}",
        r.get_info()
    );

    let closed = events();
    assert!(closed > before, "closing is in the audit chain");

    // Keeping the record longer needs a date and a reason (P3-30).
    let later = today.checked_add(jiff::Span::new().years(12)).unwrap();
    let later = later.strftime("%d.%m.%Y").to_string();
    press(ui, "Länger aufbewahren …");
    fill(ui, "Aufbewahren bis", &later);
    press(ui, "Verlängern");
    assert_eq!(r.get_error(), "Bitte einen Grund angeben.");
    fill(ui, "Grund der Verlängerung", "laufendes Verfahren");
    press(ui, "Verlängern");
    assert_eq!(
        r.get_info(),
        format!("Aufzubewahren bis {later} (verlängert: laufendes Verfahren).")
    );
    let extended = events();
    assert!(extended > closed, "the extension is in the audit chain");
    press(ui, "Verlängerung aufheben …");
    fill(ui, "Grund der Aufhebung", "Verfahren beendet");
    press(ui, "Aufheben");
    assert!(r.get_info().contains(&year), "{}", r.get_info());
    assert!(events() > extended);

    press(ui, "Wieder aufnehmen");
    assert!(!r.get_closed());
    assert_eq!(r.get_status(), "In Behandlung");
    assert!(events() > closed, "reopening is in the audit chain");
}

/// A signed notice shows up on the start page; a download that is not part of
/// the release is refused (P3-19). Signed with the test key, without a network.
fn new_version(ui: &AppWindow, dir: &Path) {
    let u = ui.global::<Updates>();
    assert!(u.get_can_change() && !u.get_enabled(), "off unless chosen");
    let release = Release::verify(
        include_bytes!("../../openprax-app/tests/data/update/update.json"),
        include_str!("../../openprax-app/tests/data/update/update.json.minisig"),
        &[
            include_str!("../../openprax-app/tests/data/update/test.pub")
                .lines()
                .nth(1)
                .unwrap(),
        ],
    )
    .unwrap();
    crate::updates_ui::finished(ui, Ok(release));
    press(ui, "Start");
    assert!(u.get_found().contains("0.2.0"), "{}", u.get_found());
    assert!(u.get_security());

    let file = dir.join("openprax.msi");
    std::fs::write(&file, "openPrax Testdatei\n").unwrap();
    u.invoke_check_file(file.to_str().unwrap().into());
    assert!(u.get_file_ok(), "{}", u.get_file_status());
    std::fs::write(&file, "etwas anderes").unwrap();
    u.invoke_check_file(file.to_str().unwrap().into());
    assert!(!u.get_file_ok());

    // Without a network nothing changes but the message.
    crate::updates_ui::finished(ui, Err("kein Netz".into()));
    assert!(u.get_status_is_error());
    assert!(u.get_found().contains("0.2.0"));
}

/// Answers → approval → patient information; the card notes the day it was
/// handed out (P3-22, P3-23).
fn documents(ui: &AppWindow, dir: &Path) {
    let d = ui.global::<Documents>();
    let c = ui.global::<Consents>();
    assert!(c.get_notice_due() && !c.get_notice_printable());
    // Buttons further down the page are out of the testing backend's reach,
    // so the callbacks are called directly.
    press(ui, "Datenschutz");
    assert_eq!(ui.get_page(), "documents");
    assert!(!d.get_notice_complete(), "{}", d.get_notice_status());
    fill(ui, "Anschrift", "Lindenstraße 1, 12345 Musterstadt");
    d.set_phone("0761 123456".into());
    d.invoke_pick_state(2);
    assert!(d.get_authority().starts_with("Bayerisches Landesamt"));
    d.set_recipients("Labor Muster".into());
    d.invoke_save_answers();
    assert!(!d.get_status_is_error(), "{}", d.get_status());
    assert!(d.get_notice_complete() && !d.get_notice_approved());
    d.invoke_approve();
    assert!(d.get_notice_approved(), "{}", d.get_notice_status());

    for i in 0..5 {
        d.invoke_prepare(i);
        let file = dir.join(format!("unterlage-{i}.pdf"));
        d.set_path(file.to_string_lossy().into_owned().into());
        d.invoke_save_document();
        assert!(!d.get_save_error(), "{}", d.get_save_status());
        assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF-"));
    }

    ui.set_page("card".into());
    crate::consents_ui::refresh(ui);
    assert!(c.get_notice_printable());
    press(ui, "Heute ausgehändigt");
    assert!(!c.get_notice_due(), "{}", c.get_error());
    let row = slint::Model::row_data(&c.get_rows(), 0).unwrap();
    assert!(row.info.starts_with("ausgehändigt am"), "{}", row.info);
}

/// Export → Art. 15: a ZIP with PDF, schema-valid JSON and the attachment.
fn patient_access_request(ui: &AppWindow, dir: &Path, attachment: &Path) {
    let r = ui.global::<Records>();
    // The card alone, for someone else who treats the patient: only on
    // request with what was charged.
    let card = |name: &str, with_billing: bool| {
        press(ui, "Karteikarte als PDF …");
        assert!(r.get_pdf_can_billing() && !r.get_pdf_billing());
        if with_billing {
            press(ui, "Mit Rechnungen");
        }
        let dest = dir.join(name);
        fill(ui, "Zieldatei", &dest.to_string_lossy());
        press(ui, "Speichern");
        std::fs::metadata(&dest).unwrap().len()
    };
    let without = card("karteikarte.pdf", false);
    assert!(card("karteikarte-rechnungen.pdf", true) > without);

    press(ui, "Datenauskunft (Art. 15) …");
    assert!(!r.get_pdf_can_billing(), "always complete");
    let dest = dir.join("auskunft.zip");
    fill(ui, "Zieldatei", &dest.to_string_lossy());
    press(ui, "Speichern");
    assert_eq!(
        r.get_pdf_saved(),
        dest.to_string_lossy().as_ref(),
        "{}",
        r.get_pdf_status()
    );

    let mut zip = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
    let mut read = |name: &str| {
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut zip.by_name(name).unwrap(), &mut buf).unwrap();
        buf
    };
    assert!(read("karteikarte.pdf").starts_with(b"%PDF-"));
    assert_eq!(
        sha256(&read("anhaenge/02-Zungenbefund.png")),
        sha256(&std::fs::read(attachment).unwrap())
    );
    let json: serde_json::Value = serde_json::from_slice(&read("patient.json")).unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../schema/patient-export-v5.json")).unwrap();
    let errors: Vec<String> = jsonschema::validator_for(&schema)
        .unwrap()
        .iter_errors(&json)
        .map(|e| e.to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");

    // Every invoice is there, with the document as it was issued.
    let invoices = json["invoices"].as_array().unwrap();
    assert!(invoices.iter().any(|i| i["kind"] == "cancellation"));
    for i in invoices {
        assert!(read(i["file"].as_str().unwrap()).starts_with(b"%PDF-"));
    }
    assert!(!json["services"].as_array().unwrap().is_empty());

    // Diagnosis with ICD: code, catalogue version and text are stored together.
    let dx = json["entries"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| {
            e["versions"][0]["diagnoses"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect::<Vec<_>>();
    assert_eq!(dx.len(), 2, "{dx:#?}");
    assert_eq!(dx[0]["icd_code"], "G47.0");
    assert_eq!(dx[0]["text"], "Ein- und Durchschlafstörungen");
    assert_ne!(dx[0]["icd_version"].as_str().unwrap_or(""), "");
    assert_eq!(dx[1]["icd_code"], "", "free text has no code");
    assert_eq!(dx[1]["text"], "Erschöpfungssyndrom");

    let no = crate::patients_ui::current_patient_no();
    let log = session(|s| s.access_log(None, no, 100)).unwrap();
    assert!(log.iter().any(|a| a.action == "export_art15"), "{log:#?}");
}

/// Ctrl+Shift+F, a word part finds the entry, the hit opens the card there.
async fn search_everything(ui: &AppWindow) {
    let p = ui.global::<Patients>();
    shortcut(ui, &[Key::Control, Key::Shift], "F");
    assert_eq!(ui.get_page(), "fulltext");
    fill(ui, "Volltextsuche", "kopfschmerz");
    until("full-text hits", || p.get_ft_rows().row_count() > 0).await;
    assert_eq!(p.get_ft_rows().row_count(), 1, "{}", p.get_ft_status());
    el_containing(ui, "Seit drei Wochen").invoke_accessible_default_action();
    assert_eq!(ui.get_page(), "card");
    let hit = usize::try_from(p.get_highlight_entry()).expect("an entry is highlighted");
    assert!(entries(ui)[hit].body.contains("Kopfschmerzen"));
}

/// Patients out of another program's Access database (P3-20): password, the
/// right table among several, check, import.
fn import_from_access(ui: &AppWindow) {
    let im = ui.global::<Import>();
    press(ui, "Einstellungen");
    im.invoke_open_page();
    // The guide is open until a file is read.
    el_containing(ui, "1. In SoliPrax die Patientendaten exportieren");
    el(ui, "Anleitung für SoliPrax ausblenden");
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../openprax-app/tests/fixtures/access/praxis-2000-kennwort.mdb"
    );
    fill(ui, "Importdatei", file);
    press(ui, "Datei lesen");
    assert!(im.get_needs_password(), "{}", im.get_error());
    fill(ui, "Kennwort der Access-Datei", "falsch");
    press(ui, "Öffnen");
    assert_eq!(im.get_error(), "Das Kennwort der Access-Datei ist falsch.");
    fill(ui, "Kennwort der Access-Datei", "Übung-1");
    press(ui, "Öffnen");
    assert_eq!((im.get_error(), im.get_password()), ("".into(), "".into()));
    let tables: Vec<SharedString> = im.get_tables().iter().collect();
    let chosen = usize::try_from(im.get_table()).unwrap();
    assert_eq!(tables[chosen], "Patienten");
    el(ui, "Tabelle mit den Patienten");

    // This program stores the sex as a number: nothing is guessed, the rows
    // are refused until the column is left out.
    assert_eq!(im.get_ready(), 0, "{}", im.get_summary());
    let sex = im
        .get_columns()
        .iter()
        .position(|c| c.header == "Geschlecht")
        .unwrap();
    im.invoke_set_target(i32::try_from(sex).unwrap(), 0);
    assert_eq!(im.get_ready(), 23, "{}", im.get_summary());
    // The button is below the visible part of the page, where the testing
    // backend finds nothing.
    im.invoke_run();
    assert_eq!(im.get_done(), "23 Patienten importiert.");
    assert_eq!(im.get_tables().row_count(), 0);
    assert_eq!(
        session(|s| s.search_patients("Šimek", 10).unwrap().hits.len()),
        7,
        "four patients with that name, three with it in a double name"
    );
}

/// The export of `SoliPrax` (P3-20): recognised without assigning columns. A
/// missing birth date is shown as missing and added later.
fn import_from_soliprax(ui: &AppWindow, dir: &Path) {
    let im = ui.global::<Import>();
    let p = ui.global::<Patients>();
    press(ui, "Einstellungen");
    im.invoke_open_page();

    // The lists SoliPrax also writes do not name everybody.
    let other = dir.join("Behandlungen.csv");
    std::fs::write(&other, "1;2;3\r\n").unwrap();
    fill(ui, "Importdatei", &other.to_string_lossy());
    press(ui, "Datei lesen");
    assert!(im.get_error().contains("„Patientendaten.xls“"));
    assert!(!im.get_loaded());

    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../openprax-app/tests/fixtures/excel/patientendaten.xls"
    );
    fill(ui, "Importdatei", file);
    press(ui, "Datei lesen");
    assert_eq!(im.get_error(), "");
    assert_eq!(im.get_columns().row_count(), 0, "nothing to assign");
    let info = im.get_file_info();
    assert!(info.contains("SoliPrax erkannt: 5 Patienten"), "{info}");
    assert!(info.contains("Nicht übernommen: Rechnungseingangstext"));
    // One of the five has no surname.
    assert_eq!(im.get_ready(), 4, "{}", im.get_summary());
    el_containing(ui, "Probe, Kim, Geburtsdatum fehlt");
    im.invoke_run();
    assert_eq!(
        im.get_done(),
        "4 Patienten importiert. Bei einem Patienten fehlt das Geburtsdatum; bitte in den \
         Stammdaten ergänzen, zum Beispiel beim nächsten Besuch."
    );
    // The same file again: nobody is there twice.
    press(ui, "Datei lesen");
    assert_eq!(im.get_ready(), 0, "{}", im.get_summary());

    press(ui, "Patienten");
    fill(ui, "Patientensuche", "müßig");
    el_containing(ui, "geb. 12.03.1935").invoke_accessible_default_action();
    el_containing(ui, "Warnhinweis: Allergie: Nickel");
    press(ui, "Patienten");
    fill(ui, "Patientensuche", "probe kim");
    el_containing(ui, "Geburtsdatum fehlt").invoke_accessible_default_action();
    assert_eq!(ui.get_page(), "card");
    // Other things can be changed without knowing the date.
    p.invoke_edit();
    assert_eq!(p.get_form().birth, "");
    fill(ui, "Telefon", "0761 123456");
    press(ui, "Speichern");
    assert_eq!(ui.get_page(), "card", "{}", p.get_form_error());
    p.invoke_edit();
    fill(ui, "Geburtsdatum * (TT.MM.JJJJ)", "03.04.1975");
    press(ui, "Speichern");
    assert_eq!(ui.get_page(), "card", "{}", p.get_form_error());
    let found = session(|s| s.search_patients("probe 1975", 10).unwrap().hits.len());
    assert_eq!(found, 1);
}

fn record_detail(ui: &AppWindow, i: usize) -> SharedString {
    let files = ui.global::<RecordFiles>().get_files();
    files.row_data(i).unwrap().detail
}

/// Chooses a folder on the import page and waits until its files are read.
async fn read_records(ui: &AppWindow, folder: &Path) {
    press(ui, "Einstellungen");
    ui.global::<Import>().invoke_open_page();
    fill(ui, "Importdatei", &folder.to_string_lossy());
    press(ui, "Datei lesen");
    let r = ui.global::<RecordFiles>();
    until("the folder", || r.get_progress().is_empty()).await;
}

/// Records of single patients (P3-21): a file finds its patient, shows what is
/// new, and adds it once. A folder does the same for many.
async fn records_from_soliprax(ui: &AppWindow, dir: &Path) {
    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../openprax-app/tests/fixtures/soliprax/"
    );
    let im = ui.global::<Import>();
    let r = ui.global::<RecordFiles>();
    let detail = |i| record_detail(ui, i);
    let timeline = format!("{FIXTURES}akte.rps");
    press(ui, "Einstellungen");
    im.invoke_open_page();

    // Nobody of that name yet.
    fill(ui, "Importdatei", &timeline);
    press(ui, "Datei lesen");
    press(ui, "Anleitung für SoliPrax anzeigen");
    el_containing(ui, "1. In SoliPrax die Patientendaten exportieren");
    press(ui, "Anleitung für SoliPrax ausblenden");
    assert_eq!((im.get_error(), im.get_loaded()), ("".into(), false));
    assert!(detail(0).contains("noch nicht"), "{}", detail(0));
    assert!(!r.get_can_run() && !r.get_can_open());

    let data = MasterData::new("Müller-Lüdenscheidt", "Erika", None::<Date>);
    let first = session(|s| s.create_patient(&data).unwrap().id);
    press(ui, "Datei lesen");
    assert!(detail(0).contains("4 neue Einträge"), "{}", detail(0));
    assert_eq!(r.get_run_text(), "4 Einträge übernehmen");
    let remarks = r.get_remarks();
    assert!(remarks.contains("kein Geburtsdatum") && remarks.contains("Bild"));
    el_containing(ui, "20.11.2026, Therapieplan, neu: Akupunktur, 6 Sitzungen");
    press(ui, "4 Einträge übernehmen");
    assert_eq!(im.get_done(), "4 Einträge übernommen.");
    assert!(detail(0).contains("alles schon übernommen"));
    assert_eq!(r.get_run_text(), "Nichts zu übernehmen");
    press(ui, "Karteikarte öffnen");
    let shown = entries(ui);
    assert_eq!(shown.len(), 4);
    assert_eq!(
        (&*shown[0].date, &*shown[0].note),
        ("07.03.2025", "importiert aus SoliPrax")
    );

    // A folder: the timeline again, the report, a damaged file, other things.
    let folder = dir.join("karteikarten");
    std::fs::create_dir(&folder).unwrap();
    for name in ["akte.rps", "auskunft.pdf"] {
        std::fs::copy(format!("{FIXTURES}{name}"), folder.join(name)).unwrap();
    }
    std::fs::write(folder.join("kaputt.RPS"), b"kaputt").unwrap();
    std::fs::write(folder.join("notiz.txt"), b"Notiz").unwrap();
    read_records(ui, &folder).await;
    assert_eq!(
        r.get_summary(),
        "3 Dateien: 1 mit neuen Angaben, 1 ohne Neues, 1 nicht lesbar."
    );
    let names: Vec<_> = r.get_files().iter().map(|f| f.name).collect();
    assert_eq!(
        names,
        [
            "kaputt.RPS",
            "Erika Müller-Lüdenscheidt · Auskunft (PDF)",
            "Müller-Lüdenscheidt, Erika · Journal"
        ]
    );
    assert!(detail(1).ends_with("5 neue Einträge · ergänzt Geburtsdatum, Anschrift, Versicherung"));
    press(ui, "5 Einträge übernehmen");
    assert_eq!(
        im.get_done(),
        "5 Einträge übernommen. Stammdaten bei einem Patienten ergänzt."
    );
    let record = session(|s| s.open_patient(first, None).unwrap());
    assert_eq!(record.data.birth_date, Some(date(1961, 3, 7)));
    records_of_namesakes(ui, &folder, data).await;
}

/// Two patients of one name: the program does not choose between them.
async fn records_of_namesakes(ui: &AppWindow, folder: &Path, mut data: MasterData) {
    let r = ui.global::<RecordFiles>();
    let detail = |i| record_detail(ui, i);
    // The PDF file knows the birth date, the timeline does not.
    data.birth_date = Some(date(1935, 1, 2));
    session(|s| s.create_patient(&data).unwrap());
    read_records(ui, folder).await;
    assert!(
        detail(0).contains("Mehrere Patienten heißen so"),
        "{}",
        detail(0)
    );
    assert!(detail(2).contains("alles schon übernommen"));
    assert!(!r.get_can_run() && !r.get_can_open());
    let owners: Vec<_> = r.get_owners().iter().collect();
    assert_eq!(owners.len(), 3);
    assert!(owners[1].contains("geb. 07.03.1961") && owners[2].contains("geb. 02.01.1935"));
    el(ui, "Gehört zu");
    r.invoke_choose_owner(1);
    assert!(detail(0).contains("alles schon übernommen"));
    r.invoke_choose_owner(2);
    assert_eq!(r.get_run_text(), "4 Einträge übernehmen");

    // Or somebody who is called differently here.
    fill(ui, "Anderen Patienten suchen", "Niemand Dessen");
    r.invoke_search(r.get_query());
    assert_eq!(r.get_problem(), "Niemand gefunden für „Niemand Dessen“.");
    assert!(r.get_can_run(), "the choice from before stays");
    fill(ui, "Anderen Patienten suchen", "Müßig");
    r.invoke_search(r.get_query());
    assert_eq!((r.get_owner(), r.get_can_run()), (0, false));
    r.invoke_choose_owner(1);
    assert_eq!(r.get_run_text(), "4 Einträge übernehmen");

    // A damaged file says so, and nothing of the others stays on screen.
    el_containing(ui, "kaputt.RPS").invoke_accessible_default_action();
    assert_eq!((r.get_file(), r.get_entries().row_count()), (1, 0));
    assert!(!r.get_can_choose() && !r.get_can_open());

    // Locking forgets the files.
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    assert_eq!(
        (r.get_files().row_count(), r.get_entries().row_count()),
        (0, 0)
    );
    assert_eq!((r.get_owners().row_count(), r.get_query()), (1, "".into()));
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
}

/// When the only backup in a folder was written.
fn written(dir: &Path) -> SystemTime {
    let all = openprax_store::backup::list_backups(dir).unwrap();
    assert_eq!(all.len(), 1, "one per day is kept");
    std::fs::metadata(&all[0].1).unwrap().modified().unwrap()
}

fn backups(dir: &Path) -> usize {
    openprax_store::backup::list_backups(dir).unwrap().len()
}

/// The check after the start (P3-31) and the backups (P3-32) run by themselves.
async fn automatic_backup(ui: &AppWindow, dir: &Path) {
    let target = dir.join("sicherungen");
    // By now the check has long finished; the first daily backup followed it.
    until("the first daily backup", || {
        ui.get_backup().activity.is_empty() && backups(&target) == 1
    })
    .await;
    let info = ui.get_backup();
    assert_eq!((info.problems, info.warning), ("".into(), "".into()));
    assert!(
        info.check.contains("keine Auffälligkeiten"),
        "{}",
        info.check
    );
    assert_ne!(info.last_backup, "noch nie");

    // Locking must not hide what the check found: it runs once a day, and
    // there are no automatic backups until somebody has seen to it.
    with_app(|app| app.jobs.checked(vec!["Kette unterbrochen (Test)".into()]));
    lock_and_unlock(ui).await;
    let info = ui.get_backup();
    assert_eq!(
        (info.problems, info.check),
        ("• Kette unterbrochen (Test)".into(), "".into())
    );
    with_app(|app| app.jobs.checked(Vec::new()));

    press(ui, "Start");
    press(ui, "Jetzt sichern");
    // The page stays usable meanwhile.
    assert!(!ui.get_busy());
    until("the backup by hand", || !ui.get_backup().message.is_empty()).await;
    let info = ui.get_backup();
    assert!(!info.message_is_error, "{}", info.message);
    assert_eq!(backups(&target), 1, "one per day is kept");

    // Settings: another target, which has no backup yet.
    ui.set_backup_dir(
        dir.join("praxis/sicherungen")
            .to_string_lossy()
            .as_ref()
            .into(),
    );
    ui.invoke_save_backup_settings();
    assert!(ui.get_backup_settings_error());
    ui.set_backup_dir(dir.join("usb").to_string_lossy().as_ref().into());
    ui.invoke_save_backup_settings();
    assert!(
        !ui.get_backup_settings_error(),
        "{}",
        ui.get_backup_settings_status()
    );
}

/// Closing the window: first a drive that is missing, then a backup.
async fn closing_with_a_backup(ui: &AppWindow, dir: &Path) -> SystemTime {
    let usb = dir.join("usb");
    let close = || ui.window().dispatch_event(WindowEvent::CloseRequested);
    std::fs::remove_dir_all(&usb).unwrap();
    close();
    assert!(ui.get_closing());
    until("the missing drive to be reported", || {
        !ui.get_closing_error().is_empty()
    })
    .await;
    assert!(
        ui.get_closing_error().contains("nicht erreichbar"),
        "{}",
        ui.get_closing_error()
    );
    assert!(!usb.exists());
    press(ui, "Zurück zu openPrax");
    assert!(!ui.get_closing());
    assert!(ui.get_backup().warning.contains("nicht erreichbar"));
    el_containing(ui, "Problem mit der Datensicherung");

    // Going back while the backup is running: it ends, openPrax stays.
    std::fs::create_dir(&usb).unwrap();
    close();
    press(ui, "Zurück zu openPrax");
    until("the backup in the background", || {
        ui.get_backup().activity.is_empty() && backups(&usb) == 1
    })
    .await;
    assert!(!ui.get_closing());

    updating(ui, dir, &usb).await
}

/// The last step: one click, a backup, and openPrax makes room for the new
/// version. Everything but the download itself. Returns when the backup before
/// that was written.
async fn updating(ui: &AppWindow, dir: &Path, usb: &Path) -> SystemTime {
    let u = ui.global::<Updates>();
    let running = dir.join("openPrax.AppImage");
    std::fs::write(&running, "alt").unwrap();
    let here = Installation::AppImage(running.clone());
    install_ui::set_installation(here.clone());
    let name = format!("openprax-v0.2.0-linux-{}.AppImage", std::env::consts::ARCH);
    let release: Release = serde_json::from_value(serde_json::json!({
        "format": 1, "version": "0.2.0", "date": "2027-05-02",
        "files": [{ "name": name, "sha256": hex::encode(Sha256::digest("neu")) }],
    }))
    .unwrap();
    let package = Package::of(&release, &here).unwrap();
    let download = |content: &str| {
        let mut content = content.as_bytes();
        package
            .receive(&mut content, &here, dir, &mut |_| true)
            .map_err(|e| e.to_string())
    };
    let left = || {
        let names = std::fs::read_dir(dir).unwrap();
        names
            .filter(|n| {
                let name = n.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with(".openprax-neu-")
            })
            .count()
    };
    crate::updates_ui::finished(ui, Ok(release.clone()));
    press(ui, "Start");
    assert_eq!(u.get_installs(), 2);
    el(ui, "Jetzt aktualisieren");

    // A file that is not genuine is not installed.
    ui.set_closing(true);
    let stop = install_ui::loading(ui);
    el_containing(ui, "openPrax wird aktualisiert");
    install_ui::received(ui, &stop, download("falsch"));
    assert!(!ui.get_closing() && !u.get_loading());
    assert!(u.get_file_status().contains("nicht echt"));

    // Given up: a file that arrives later is thrown away.
    ui.set_closing(true);
    let stop = install_ui::loading(ui);
    press(ui, "Abbrechen");
    assert!(!ui.get_closing() && !u.get_loading());
    install_ui::received(ui, &stop, download("neu"));
    assert!(!u.get_restarting());
    assert_eq!(left(), 0);

    // Without a backup the program stays as it is.
    let away = dir.join("usb-weg");
    std::fs::rename(usb, &away).unwrap();
    session(|s| {
        let mut practice = s.practice().unwrap();
        practice.name.push_str(" am See");
        s.update_practice(&practice).unwrap();
    });
    let stop = install_ui::loading(ui);
    install_ui::received(ui, &stop, download("neu"));
    assert!(u.get_restarting() && ui.get_closing());
    until("the missing drive to be reported again", || {
        !ui.get_closing_error().is_empty()
    })
    .await;
    assert_eq!(left(), 1);
    press(ui, "Zurück zu openPrax");
    assert!(!u.get_restarting());
    assert_eq!(left(), 0);

    std::fs::rename(&away, usb).unwrap();
    let before = written(usb);
    let stop = install_ui::loading(ui);
    install_ui::received(ui, &stop, download("neu"));
    el_containing(ui, "Danach startet openPrax mit der neuen Version.");
    before
}
