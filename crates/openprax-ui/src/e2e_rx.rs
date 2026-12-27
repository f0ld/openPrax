//! End-to-end workflows of phase 6 (P6-18): products, sheets, applied and
//! sold products. Part of the one test in `e2e.rs`, on the same practice.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use openprax_app::PracticeInfo;
use openprax_domain::patient::MasterData;
use openprax_domain::product::Supply;
use openprax_domain::{PatientId, Role};
use slint::platform::Key;
use slint::{ComponentHandle, Model, SharedString};

use crate::e2e::{
    PASSWORD, el, el_containing, entries, fill, find, lock_and_unlock, press, session, shortcut,
    sleep, tab_to, type_text, until,
};
use crate::rx_ui::{document_on_screen, is_ready};
use crate::{AppWindow, OPENED, Patients, Products, Rx, Sheets, Used, Users, with_app};

pub(crate) async fn workflows(ui: &AppWindow, dir: &Path) {
    let (anna, bert) = patients();
    product_list(ui);
    unsaved_product_over_locking(ui).await;
    name_and_profession(ui);
    writing_a_sheet_by_keyboard(ui, anna).await;
    repeating_a_sheet_by_keyboard(ui).await;
    changed_products_and_open_questions(ui).await;
    nothing_of_the_last_sheet_is_left(ui, anna, bert).await;
    unsaved_sheets_are_kept(ui, anna).await;
    reprinting_and_withdrawing(ui, anna);
    applied_products(ui, anna, bert).await;
    selling(ui, anna);
    batches(ui);
    list_as_a_file(ui, dir);
}

fn patients() -> (PatientId, PatientId) {
    let new = |surname: &str, given: &str| {
        let data = MasterData::new(surname, given, jiff::civil::date(1970, 1, 2));
        session(|s| s.create_patient(&data)).unwrap().id
    };
    (new("Rezeptmann", "Anna"), new("Andersen", "Bert"))
}

fn shown_products(ui: &AppWindow) -> Vec<String> {
    let rows = ui.global::<Products>().get_rows();
    rows.iter().map(|r| r.name.into()).collect()
}

/// New products through the form, found and changed again.
fn product_list(ui: &AppWindow) {
    let p = ui.global::<Products>();
    press(ui, "Produkte");
    assert_eq!(ui.get_page(), "products");
    press(ui, "Neues Produkt");
    // The cursor is in the name; nothing is saved without one.
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(
        p.get_form_error().contains("Namen"),
        "{}",
        p.get_form_error()
    );
    type_text(ui, "Musterkraut Komplex");
    fill(ui, "Darreichungsform und Stärke", "Tropfen");
    fill(ui, "Packung", "50 ml");
    fill(ui, "PZN", "01234562");
    fill(
        ui,
        "Üblicher Einnahmetext",
        "3 x täglich 20 Tropfen in Wasser",
    );
    p.set_supply(supply_index(Supply::Pharmacy));
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(!p.get_form_open(), "{}", p.get_form_error());
    assert_eq!(p.get_message(), "„Musterkraut Komplex“ ist gespeichert.");

    for (name, supply) in [
        ("Testamin", Supply::Rx),
        ("Zinkkapseln", Supply::NoMedicine),
    ] {
        press(ui, "Neues Produkt");
        fill(ui, "Name *", name);
        fill(ui, "Üblicher Einnahmetext", "1 x täglich");
        p.set_supply(supply_index(supply));
        press(ui, "Speichern (Strg+Enter)");
        assert!(!p.get_form_open(), "{}", p.get_form_error());
    }
    assert_eq!(
        shown_products(ui),
        ["Musterkraut Komplex", "Testamin", "Zinkkapseln"]
    );

    // A list twice the same product is refused, and the input stays.
    press(ui, "Neues Produkt");
    fill(ui, "Name *", "Anderes");
    fill(ui, "PZN", "1234562");
    press(ui, "Speichern (Strg+Enter)");
    assert!(p.get_form_error().contains("Musterkraut Komplex"));
    assert_eq!(p.get_name(), "Anderes");
    shortcut(ui, &[], Key::Escape);
    assert!(!p.get_form_open());

    // Closing the form gives the filter the focus; Enter opens the first.
    fill(ui, "Produkte filtern", "zink");
    assert_eq!(shown_products(ui), ["Zinkkapseln"]);
    tab_to(ui, "Produkte filtern");
    shortcut(ui, &[], Key::Return);
    assert_eq!(p.get_name(), "Zinkkapseln");
    fill(ui, "Hersteller", "Musterfirma");
    press(ui, "Speichern (Strg+Enter)");
    p.invoke_open(0);
    press(ui, "Verlauf zeigen");
    let lines: Vec<SharedString> = p.get_history().iter().collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].contains("Hersteller (vorher: leer)"),
        "{}",
        lines[0]
    );
    press(ui, "Abbrechen (Esc)");
    fill(ui, "Produkte filtern", "");
    p.invoke_refresh();
}

fn supply_index(supply: Supply) -> i32 {
    let i = Supply::ALL.iter().position(|s| *s == supply).unwrap();
    i32::try_from(i).unwrap()
}

/// The form waits for whoever typed it, and for nobody else.
async fn unsaved_product_over_locking(ui: &AppWindow) {
    let p = ui.global::<Products>();
    session(|s| s.create_user("tom", "Tom Beispiel", Role::Therapeut, PASSWORD)).unwrap();
    p.invoke_open(0);
    fill(ui, "Hersteller", "Halb getippt");
    // Another product has to wait, too.
    p.invoke_open(1);
    assert_eq!(p.get_name(), "Musterkraut Komplex");
    assert!(p.get_form_error().contains("noch nicht gespeichert"));

    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    assert_eq!((p.get_form_open(), p.get_maker()), (false, "".into()));
    assert_eq!(p.get_rows().row_count(), 0);
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
    assert_eq!(ui.get_page(), "products");
    assert!(p.get_form_open() && p.get_form_error().contains("noch nicht gespeichert"));
    assert_eq!(p.get_name(), "Musterkraut Komplex");
    fill(ui, "PZN", "");
    press(ui, "Speichern (Strg+Enter)");
    let saved = session(|s| s.search_products("musterkraut", 1))
        .unwrap()
        .remove(0);
    assert_eq!((saved.version, &*saved.data.maker), (2, "Halb getippt"));

    // Nothing unsaved: nothing comes back.
    p.invoke_open(0);
    lock_and_unlock(ui).await;
    assert_eq!(ui.get_page(), "start");
    assert!(!p.get_form_open());

    // Somebody else logs in between.
    p.invoke_load();
    p.invoke_start_new();
    fill(ui, "Name *", "Geheimes Mittel");
    for login in ["tom", "erika"] {
        shortcut(ui, &[Key::Control], "l");
        ui.set_login(login.into());
        ui.set_password(PASSWORD.into());
        ui.invoke_unlock();
        until("unlocking", || ui.get_screen() == "main").await;
        p.invoke_load();
        assert!(!p.get_form_open(), "{login} sees no form");
        assert_eq!(p.get_name(), "");
    }
}

/// Page „Benutzer“: who signs with which profession.
fn name_and_profession(ui: &AppWindow) {
    let u = ui.global::<Users>();
    press(ui, "Benutzer");
    press(ui, "Name und Berufsbezeichnung von Tom Beispiel ändern");
    fill(ui, "Name", "");
    fill(
        ui,
        "Berufsbezeichnung auf Rezepten und Empfehlungen",
        "Heilpraktiker (Psychotherapie)",
    );
    press(ui, "Name und Berufsbezeichnung speichern");
    assert!(u.get_status_is_error());
    assert_eq!(u.get_edit_profession(), "Heilpraktiker (Psychotherapie)");
    fill(ui, "Name", "Tom Neumann");
    press(ui, "Name und Berufsbezeichnung speichern");
    assert!(!u.get_status_is_error(), "{}", u.get_status());
    let row = |login: &str| u.get_rows().iter().find(|r| r.login == login).unwrap();
    assert_eq!(row("tom").name, "Tom Neumann");
    assert_eq!(row("tom").profession, "Heilpraktiker (Psychotherapie)");
    assert_eq!(row("erika").profession, "");
    press(ui, "Name und Berufsbezeichnung von Tom Neumann ändern");
    assert!(u.get_former_names().starts_with("Tom Beispiel (bis "));
    press(ui, "Abbrechen");

    // The own name also stands in the header.
    let me = ui.get_user_name();
    press(ui, &format!("Name und Berufsbezeichnung von {me} ändern"));
    fill(ui, "Name", "Erika Muster-Frau");
    press(ui, "Name und Berufsbezeichnung speichern");
    assert_eq!(ui.get_user_name(), "Erika Muster-Frau");
}

/// What was handed to the PDF program.
fn printed() -> Vec<Vec<u8>> {
    OPENED.with(|o| o.borrow().iter().map(|(_, pdf)| pdf.clone()).collect())
}

fn forget_printed() {
    OPENED.with(|o| o.borrow_mut().clear());
}

/// Strg+R, a product with Enter, Strg+Enter: nothing else is needed.
async fn writing_a_sheet_by_keyboard(ui: &AppWindow, anna: PatientId) {
    let (p, r) = (ui.global::<Patients>(), ui.global::<Rx>());
    forget_printed();
    crate::patients_ui::open_patient(ui, anna);
    session(|s| {
        let mut settings = s.billing_settings().unwrap();
        settings.profession = String::new();
        s.set_billing_settings(&settings).unwrap();
    });
    shortcut(ui, &[Key::Control], "r");
    assert_eq!(ui.get_page(), "rx");
    el_containing(ui, "Rezept für Anna Rezeptmann, geb. 02.01.1970");
    assert!(
        r.get_missing()
            .contains("Berufsbezeichnung (unter „Benutzer“)")
    );
    shortcut(ui, &[], Key::Escape);
    assert_eq!(ui.get_page(), "card");
    session(|s| {
        let practice = PracticeInfo {
            address: "Lindenstraße 1\n12345 Musterstadt".into(),
            ..s.practice().unwrap()
        };
        let mut details = s.practice_details().unwrap();
        details.phone = "01234 56789".into();
        s.set_practice_details(&practice, &details).unwrap();
        let me = s.user().id;
        s.set_user_profession(me, "Heilpraktikerin").unwrap();
    });

    shortcut(ui, &[Key::Control], "r");
    assert_eq!(r.get_missing(), "");
    sleep(Duration::from_millis(20)).await;
    // The first hit is the one whose name begins like this.
    type_text(ui, "mus");
    assert!(r.get_hits().row_count() > 0, "{}", r.get_hits_info());
    shortcut(ui, &[], Key::Return);
    let item = r.get_items().row_data(0).unwrap();
    assert_eq!(item.title, "Musterkraut Komplex, Tropfen, 50 ml");
    assert_eq!(item.instructions, "3 x täglich 20 Tropfen in Wasser");
    // The cursor is in the intake text now.
    tab_to(ui, "Mittel 1, Einnahmetext");
    // To the end of the text: a Mac has Cmd (here: Control) and the down arrow.
    let end = if cfg!(target_os = "macos") {
        Key::DownArrow
    } else {
        Key::End
    };
    shortcut(ui, &[Key::Control], end);
    type_text(ui, ", vor dem Essen");
    let item = r.get_items().row_data(0).unwrap();
    assert!(
        item.instructions.contains("Wasser, vor dem Essen"),
        "{}",
        item.instructions
    );
    assert!(!is_ready(), "nothing is issued that was not shown");
    until("the preview", is_ready).await;
    assert_eq!((r.get_error(), r.get_pages()), ("".into(), 1));
    let before = entries(ui).len();
    shortcut(ui, &[Key::Control], Key::Return);
    assert_eq!(
        ui.get_page(),
        "card",
        "{} {}",
        r.get_error(),
        r.get_confirm()
    );
    assert!(document_on_screen().is_none());
    let list = entries(ui);
    assert_eq!(list.len(), before + 1);
    let body = &list.last().unwrap().body;
    assert!(body.contains("vor dem Essen"), "{body}");
    assert!(
        ui.global::<Sheets>()
            .get_notice()
            .contains("Tatsächliche Größe")
    );
    // What was handed to the PDF viewer is the sheet that is stored.
    let sheet = session(|s| s.sheets(anna, None)).unwrap().remove(0);
    let stored = session(|s| s.sheet_document(&sheet.id)).unwrap();
    assert_eq!(printed(), [stored]);
    assert_eq!(p.get_quick_text(), "");
    assert!(!session(|s| s.sheet_proposal(anna)).unwrap().resumed);
}

/// Strg+R, Enter, Strg+Enter.
async fn repeating_a_sheet_by_keyboard(ui: &AppWindow) {
    let r = ui.global::<Rx>();
    forget_printed();
    shortcut(ui, &[Key::Control], "r");
    assert_eq!(r.get_earlier().row_count(), 1);
    sleep(Duration::from_millis(20)).await;
    shortcut(ui, &[], Key::Return);
    assert_eq!(r.get_items().row_count(), 1, "the last sheet is taken over");
    // Too fast: nothing is issued that nobody has seen.
    shortcut(ui, &[Key::Control], Key::Return);
    assert_eq!(ui.get_page(), "rx");
    assert!(r.get_status().contains("Vorschau"), "{}", r.get_status());
    assert_eq!(printed().len(), 0);
    until("the preview", is_ready).await;
    shortcut(ui, &[Key::Control], Key::Return);
    assert_eq!(ui.get_page(), "card", "{}", r.get_error());
    assert_eq!(printed().len(), 1);
    assert_eq!(ui.global::<Sheets>().get_rows().row_count(), 2);
}

/// What the list says differently by now is shown, what is open is asked
/// for once, and a medicine that must not be prescribed blocks.
async fn changed_products_and_open_questions(ui: &AppWindow) {
    let (r, v) = (ui.global::<Rx>(), ui.global::<Sheets>());
    session(|s| {
        let p = s.search_products("musterkraut", 1).unwrap().remove(0);
        let mut data = p.data;
        data.package = "100 ml".into();
        data.supply = Supply::Unknown;
        s.save_product(Some(&p.id), &data).unwrap();
    });
    v.invoke_select(0);
    press(ui, "Wiederholen: Musterkraut Komplex");
    let item = r.get_items().row_data(0).unwrap();
    assert!(item.title.contains("100 ml"));
    assert!(item.change.contains("Packung"), "{}", item.change);
    assert!(item.hint.contains("Abgabe unbekannt"), "{}", item.hint);
    until("the preview", is_ready).await;
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(r.get_confirm().contains("Mittel 1: Abgabe unbekannt"));
    // Esc takes the question away, not the sheet.
    shortcut(ui, &[], Key::Escape);
    assert_eq!((ui.get_page(), r.get_confirm()), ("rx".into(), "".into()));

    r.set_query("testamin".into());
    r.invoke_search("testamin".into());
    press(ui, "Testamin, verschreibungspflichtig. Übernehmen");
    let item = r.get_items().row_data(1).unwrap();
    assert!(item.refusal.contains("§ 48 AMG"));
    r.invoke_prepare();
    assert!(r.get_error().contains("Mittel 2"), "{}", r.get_error());
    assert!(!is_ready());
    assert_eq!(
        el(ui, "Ausstellen und drucken (Strg+Enter)").accessible_enabled(),
        Some(false)
    );
    press(ui, "Mittel 2 entfernen: Testamin");

    // A Rezeptur by hand: nothing without its composition.
    press(ui, "Rezeptur aufschreiben");
    fill(ui, "Mittel 2, Bezeichnung", "Salbe");
    fill(ui, "Mittel 2, Einnahmetext", "dünn auftragen");
    fill(ui, "Mittel 2, Anzahl", "eins");
    r.invoke_prepare();
    assert!(r.get_error().contains("ganze Zahl"), "{}", r.get_error());
    fill(ui, "Mittel 2, Anzahl", "1");
    r.invoke_prepare();
    assert!(r.get_error().contains("Zusammensetzung"));
    fill(ui, "Mittel 2, Zusammensetzung", "Zinkoxid 10,0 g");
    r.invoke_prepare();
    until("the preview", is_ready).await;

    press(ui, "Verwerfen");
    assert_eq!(ui.get_page(), "card");
    assert!(!v.get_draft());
}

/// Nothing on the page, in the preview or in memory.
fn assert_nothing_left(ui: &AppWindow, when: &str) {
    let r = ui.global::<Rx>();
    assert!(document_on_screen().is_none(), "document after {when}");
    assert!(!is_ready(), "issuable after {when}");
    assert_eq!(r.get_page_image().size().width, 0, "picture after {when}");
    assert_eq!(r.get_items().row_count(), 0, "items after {when}");
    assert_eq!(r.get_earlier().row_count(), 0, "sheets after {when}");
    for (what, text) in [
        ("title", r.get_title()),
        ("warnings", r.get_warnings()),
        ("note", r.get_note()),
        ("info", r.get_info()),
        ("error", r.get_error()),
        ("confirm", r.get_confirm()),
        ("query", r.get_query()),
    ] {
        assert_eq!(text, "", "{what} after {when}");
    }
}

async fn write(ui: &AppWindow, patient: PatientId, note: &str) -> Arc<Vec<u8>> {
    let r = ui.global::<Rx>();
    crate::patients_ui::open_patient(ui, patient);
    r.invoke_start();
    if r.get_items().row_count() == 0 {
        r.invoke_search("zink".into());
        r.invoke_add(0);
    }
    fill(ui, "Hinweis der Praxis auf dem Blatt", note);
    r.invoke_note_edited(note.into());
    r.invoke_prepare();
    until("the preview", is_ready).await;
    document_on_screen().unwrap()
}

async fn nothing_of_the_last_sheet_is_left(ui: &AppWindow, anna: PatientId, bert: PatientId) {
    let r = ui.global::<Rx>();
    forget_printed();

    // Another patient.
    let annas = write(ui, anna, "Nur für Anna").await;
    crate::patients_ui::open_patient(ui, bert);
    assert_eq!(ui.get_page(), "card");
    sleep(Duration::from_millis(20)).await;
    assert_nothing_left(ui, "opening another card");
    assert_eq!(ui.global::<Sheets>().get_rows().row_count(), 0);
    // Neither key nor button issues or prints anything of it.
    r.invoke_issue(true);
    ui.global::<Sheets>().invoke_reprint(0);
    assert_eq!(printed().len(), 0);
    r.invoke_start();
    assert!(r.get_title().contains("Bert Andersen"));
    assert_eq!((r.get_items().row_count(), r.get_note()), (0, "".into()));
    assert!(document_on_screen().is_none() && !is_ready());

    // From sheet to sheet, while the preview of the first is being drawn.
    crate::patients_ui::open_patient(ui, anna);
    r.invoke_start();
    assert_eq!(r.get_note(), "Nur für Anna", "the draft was saved");
    r.set_note("Immer noch für Anna".into());
    r.invoke_note_edited("Immer noch für Anna".into());
    r.invoke_prepare();
    crate::patients_ui::open_patient(ui, bert);
    r.invoke_start();
    sleep(Duration::from_millis(900)).await;
    assert!(
        document_on_screen().is_none() && !is_ready(),
        "a preview that comes late belongs to nobody"
    );
    assert_eq!(r.get_page_image().size().width, 0);
    let berts = write(ui, bert, "Nur für Bert").await;
    assert_ne!(berts, annas);
    sleep(Duration::from_millis(900)).await;
    assert_eq!(document_on_screen().unwrap(), berts);
    r.invoke_issue(true);
    let sheets = session(|s| s.sheets(bert, None)).unwrap();
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].note, "Nur für Bert");
    assert_eq!(printed().len(), 1);
    assert_nothing_left(ui, "issuing");

    // Locking, with a preview on its way.
    write(ui, anna, "Vor dem Sperren").await;
    r.invoke_note_edited("".into());
    r.set_note("Vor dem Sperren, neu".into());
    r.invoke_prepare();
    shortcut(ui, &[Key::Control], "l");
    assert_nothing_left(ui, "locking");
    r.invoke_issue(true);
    sleep(Duration::from_millis(900)).await;
    assert_nothing_left(ui, "locking for a while");
    assert_eq!(printed().len(), 1);
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
    assert_nothing_left(ui, "unlocking");

    // Leaving for another page.
    write(ui, anna, "Vor dem Verlassen").await;
    press(ui, "Rechnungen");
    sleep(Duration::from_millis(20)).await;
    assert_nothing_left(ui, "leaving the page");
    r.invoke_issue(true);
    assert_eq!(printed().len(), 1);
}

/// Typed a moment ago, and then the practice is locked or closed.
async fn unsaved_sheets_are_kept(ui: &AppWindow, anna: PatientId) {
    let r = ui.global::<Rx>();
    let kept = || session(|s| s.sheet_proposal(anna)).unwrap().draft.note;
    crate::patients_ui::open_patient(ui, anna);
    press(ui, "Entwurf des Rezepts fortsetzen");
    assert_eq!(r.get_note(), "Vor dem Verlassen");
    let type_note = |text: &str| {
        r.set_note(text.into());
        r.invoke_note_edited(text.into());
    };
    type_note("Kurz vor dem Sperren");
    lock_and_unlock(ui).await;
    assert_eq!(kept(), "Kurz vor dem Sperren");

    // Closing without a backup, which was put off for today.
    crate::patients_ui::open_patient(ui, anna);
    r.invoke_start();
    type_note("Kurz vor dem Schließen");
    crate::jobs::without_backup_today(true);
    crate::jobs::close_requested(ui);
    crate::jobs::without_backup_today(false);
    assert_eq!(kept(), "Kurz vor dem Schließen");
    press(ui, "Verwerfen");
}

fn reprinting_and_withdrawing(ui: &AppWindow, anna: PatientId) {
    let v = ui.global::<Sheets>();
    forget_printed();
    crate::patients_ui::open_patient(ui, anna);
    let sheet = session(|s| s.sheets(anna, None)).unwrap().remove(0);
    press(
        ui,
        "Musterkraut Komplex, 24.12.2026 · Privatrezept"
            .replace("24.12.2026", &day())
            .as_str(),
    );
    press(ui, "Erneut drucken: Musterkraut Komplex");
    let stored = session(|s| s.sheet_document(&sheet.id)).unwrap();
    assert_eq!(printed(), [stored]);
    press(ui, "Zurückziehen: Musterkraut Komplex");
    press(ui, "Zurückziehen");
    assert!(v.get_status_is_error(), "a reason is needed");
    fill(ui, "Grund für das Zurückziehen", "Falsche Packung");
    press(ui, "Zurückziehen");
    assert!(!v.get_status_is_error(), "{}", v.get_status());
    assert!(v.get_rows().row_data(0).unwrap().withdrawn);
    let body = entries(ui).pop().unwrap().body;
    assert!(body.contains("Falsche Packung"), "{body}");
}

fn day() -> String {
    openprax_app::today().strftime("%d.%m.%Y").to_string()
}

/// Strg+M: product, amount and batch with Enter, then the entry.
async fn applied_products(ui: &AppWindow, anna: PatientId, bert: PatientId) {
    let (p, u) = (ui.global::<Patients>(), ui.global::<Used>());
    crate::patients_ui::open_patient(ui, anna);
    shortcut(ui, &[Key::Control], "m");
    assert_eq!(u.get_open(), "apply");
    sleep(Duration::from_millis(20)).await;
    type_text(ui, "muster\n2 ml i.m.\n12A34\n");
    assert_eq!(u.get_open(), "", "{}", u.get_error());
    assert_eq!(
        p.get_quick_text(),
        "M: Musterkraut Komplex, 2 ml i.m., Ch.-B. 12A34"
    );
    press(ui, "Speichern\n(Strg+Enter)");
    let last = entries(ui).pop().unwrap();
    assert_eq!(last.kind, "Medikation");

    // Noted and then locked, or another card opened: it is in the draft.
    shortcut(ui, &[Key::Control], "m");
    fill(ui, "Mittel", "Mittel X");
    press(ui, "Weiteres Mittel");
    fill(ui, "Mittel", "Mittel Y");
    fill(ui, "Chargenbezeichnung", "77-B");
    lock_and_unlock(ui).await;
    assert_eq!((u.get_open(), u.get_name()), ("".into(), "".into()));
    crate::patients_ui::open_patient(ui, anna);
    assert_eq!(p.get_quick_text(), "M: Mittel X\nMittel Y, Ch.-B. 77-B");
    p.set_quick_text("".into());
    shortcut(ui, &[Key::Control], "m");
    fill(ui, "Mittel", "Mittel Z");
    crate::patients_ui::open_patient(ui, bert);
    assert_eq!((u.get_open(), p.get_quick_text()), ("".into(), "".into()));
    crate::patients_ui::open_patient(ui, anna);
    assert_eq!(p.get_quick_text(), "M: Mittel Z");
    p.set_quick_text("".into());
}

fn selling(ui: &AppWindow, anna: PatientId) {
    let (p, u) = (ui.global::<Products>(), ui.global::<Used>());
    assert!(!u.get_can_sell(), "switched off by default");
    assert!(find(ui, "Mittel verkauft").is_none());
    p.invoke_load();
    p.invoke_open(2);
    assert!(p.get_no_price().contains("nicht eingeschaltet"));
    press(ui, "Abbrechen (Esc)");
    press(ui, "Verkauf …");
    press(
        ui,
        "Diese Praxis verkauft Produkte an Patientinnen und Patienten",
    );
    assert!(session(|s| s.sells_products()).unwrap());
    press(ui, "Zurück zur Produktliste");
    p.invoke_open(2);
    assert_eq!(
        (p.get_name(), p.get_no_price()),
        ("Zinkkapseln".into(), "".into())
    );
    fill(ui, "Verkaufspreis (€)", "12,9o");
    press(ui, "Speichern (Strg+Enter)");
    assert!(p.get_form_error().contains("kein Betrag"));
    fill(ui, "Verkaufspreis (€)", "12,90");
    press(ui, "Speichern (Strg+Enter)");
    assert!(!p.get_form_open(), "{}", p.get_form_error());

    crate::patients_ui::open_patient(ui, anna);
    press(ui, "Mittel verkauft");
    fill(ui, "Produkt", "zink");
    press(ui, "Zinkkapseln, 12,90 €. Übernehmen");
    fill(ui, "Anzahl", "0");
    press(ui, "Erfassen (Strg+Enter)");
    assert!(u.get_error().contains("ganze Zahl"));
    fill(ui, "Anzahl", "2");
    fill(ui, "Chargenbezeichnung", "12a34");
    shortcut(ui, &[Key::Control], Key::Return);
    assert!(
        u.get_status().contains("2 × Zinkkapseln"),
        "{}",
        u.get_error()
    );
    el_containing(ui, "Ch.-B. 12a34");
    shortcut(ui, &[], Key::Escape);
    assert_eq!(u.get_open(), "");
}

fn batches(ui: &AppWindow) {
    let p = ui.global::<Products>();
    p.invoke_load();
    press(ui, "Charge suchen …");
    fill(ui, "Chargenbezeichnung", "12 a-34");
    press(ui, "Suchen");
    assert_eq!(p.get_batch_rows().row_count(), 2, "{}", p.get_message());
    assert_eq!(p.get_batch_info(), "Eine Person gefunden.");
    assert_eq!(p.get_batch_more(), "");
    el_containing(ui, "Angewendet am").invoke_accessible_default_action();
    assert_eq!(ui.get_page(), "card");
    p.invoke_load();
    assert_eq!(p.get_batch_rows().row_count(), 0, "forgotten on leaving");
}

fn list_as_a_file(ui: &AppWindow, dir: &Path) {
    let p = ui.global::<Products>();
    p.invoke_load();
    press(ui, "Exportieren …");
    let file = dir.join("produkte.csv");
    fill(ui, "Zieldatei", &file.to_string_lossy());
    press(ui, "Liste speichern");
    assert!(!p.get_message_is_error(), "{}", p.get_message());
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), 4);

    // The same file again changes nothing; then with one new and two changed.
    let changed = text
        .replace("3 x täglich 20 Tropfen", "2 x täglich 20 Tropfen")
        .replace("verschreibungspflichtig", "freiverkäuflich")
        + "Neues Mittel\n";
    let next = dir.join("produkte-neu.csv");
    std::fs::write(&next, changed).unwrap();
    press(ui, "Zurück zur Produktliste");
    press(ui, "Importieren …");
    fill(ui, "CSV-Datei", &file.to_string_lossy());
    press(ui, "Lesen");
    assert!(!p.get_plan_ready(), "{}", p.get_plan());
    fill(ui, "CSV-Datei", &next.to_string_lossy());
    press(ui, "Lesen");
    assert!(
        p.get_plan().contains("„Neues Mittel“ ist neu"),
        "{}",
        p.get_plan()
    );
    assert_eq!(p.get_questions().row_count(), 2);
    // All at once, but not what makes a product less strict.
    press(ui, "Alle ankreuzen");
    let yes = |field: &str| {
        let q = p.get_questions().iter().find(|q| q.title.contains(field));
        q.unwrap().yes
    };
    assert!(yes("Einnahmetext") && !yes("Abgabe"));
    press(ui, "Importieren");
    assert_eq!(p.get_message(), "Importiert: 1 neu, 1 geändert.");
    let testamin = session(|s| s.search_products("testamin", 1)).unwrap();
    assert_eq!(testamin[0].data.supply, Supply::Rx);
    with_app(|app| assert!(app.products.file.is_empty()));
}
