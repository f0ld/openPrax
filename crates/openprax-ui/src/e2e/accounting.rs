//! The accounting (P7-09 to P7-11), used without a mouse, as each role, at
//! normal and at double text size in 1100x720. All data is invented.

use openprax_app::{BookingView, ReceiptFilter, ReceiptState, today};
use openprax_domain::accounting::VatRegime;
use openprax_domain::booking::{BookingData, BookingWay};
use openprax_domain::tax_year::YearAnswers;
use openprax_domain::{Cents, Role};

use super::*;
use crate::{Books, Commands, Form, Journal, Receipts, receipts_ui};

mod bank;
mod export;
mod statistics;
mod year;

/// A page longer than the window: the tree lists only what is in view, the
/// keyboard reaches the rest.
fn reach(ui: &AppWindow, label: &str) {
    if find(ui, label).is_none() {
        tab_to(ui, label);
    }
}

fn fill(ui: &AppWindow, label: &str, text: &str) {
    reach(ui, label);
    super::fill(ui, label, text);
}

fn press(ui: &AppWindow, label: &str) {
    reach(ui, label);
    super::press(ui, label);
}

fn el(ui: &AppWindow, label: &str) -> ElementHandle {
    reach(ui, label);
    super::el(ui, label)
}

/// Looks at the page as a whole: texts below the fold are not in the tree.
fn unrolled<R>(ui: &AppWindow, f: impl FnOnce() -> R) -> R {
    let size = ui.window().size();
    let width = size.to_logical(ui.window().scale_factor()).width;
    ui.window().set_size(slint::LogicalSize::new(width, 6000.0));
    let found = f();
    ui.window().set_size(size);
    found
}

fn el_containing(ui: &AppWindow, part: &str) -> ElementHandle {
    unrolled(ui, || super::el_containing(ui, part))
}

fn year() -> i16 {
    today().year()
}

fn bookings() -> Vec<openprax_app::StoredBooking> {
    let all = session(|s| s.year_bookings(year()).unwrap());
    all.into_iter()
        .filter_map(|v| match v {
            BookingView::Visible(b) => Some(*b),
            BookingView::Hidden { .. } => None,
        })
        .collect()
}

fn last() -> BookingData {
    let all = bookings();
    let newest = all.iter().max_by_key(|b| b.number).expect("a booking");
    newest.data.clone()
}

fn gross(data: &BookingData) -> Cents {
    data.lines.iter().fold(Cents::ZERO, |sum, l| sum + l.gross)
}

/// Some label on the screen has this in it.
fn shows(ui: &AppWindow, part: &str) -> bool {
    let part = part.to_owned();
    unrolled(ui, || {
        ElementQuery::from_root(ui)
            .match_descendants()
            .match_predicate(move |e| e.accessible_label().is_some_and(|l| l.contains(&part)))
            .find_first()
            .is_some()
    })
}

async fn focus_on(ui: &AppWindow, part: &str) {
    let start = Instant::now();
    while !focused(ui).is_some_and(|l| l.contains(part)) {
        assert!(
            start.elapsed() < TIMEOUT,
            "the focus is on {:?} instead of „{part}“ (tab {}, message „{}“, form error „{}“)",
            focused(ui),
            ui.global::<Books>().get_tab(),
            ui.global::<Books>().get_message(),
            ui.global::<Form>().get_error(),
        );
        // Nothing is drawn here; a search creates the new elements as well.
        let _ = find(ui, part);
        sleep(Duration::from_millis(10)).await;
    }
    // Scrolled into view a moment later.
    sleep(Duration::from_millis(60)).await;
}

/// Chooses an entry of a list with the arrow keys.
async fn choose(ui: &AppWindow, label: &str, entry: &str) {
    let _ = find(ui, label);
    tab_to(ui, label);
    for key in [Key::DownArrow, Key::UpArrow] {
        for _ in 0..50 {
            if el(ui, label).accessible_value().as_deref() == Some(entry) {
                sleep(Duration::from_millis(20)).await;
                return;
            }
            shortcut(ui, &[], key);
        }
    }
    panic!("no entry „{entry}“ in „{label}“");
}

fn submit(ui: &AppWindow) {
    shortcut(ui, &[Key::Control], Key::Return);
}

fn expense_key(ui: &AppWindow) {
    shortcut(ui, &[Key::Control, Key::Shift], "E");
}

async fn sign_in(ui: &AppWindow, login: &str) {
    if ui.get_screen() == "main" {
        shortcut(ui, &[Key::Control], "l");
    }
    ui.set_login(login.into());
    ui.set_password(PASSWORD.into());
    ui.invoke_unlock();
    until("unlocking", || ui.get_screen() == "main").await;
}

fn pdf(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("%PDF-1.7 erfunden: {name}")).unwrap();
    path
}

async fn add_file(ui: &AppWindow, path: &Path) {
    fill(ui, "Datei eines Belegs", &path.to_string_lossy());
    tab_to(ui, "Datei eines Belegs");
    shortcut(ui, &[], Key::Return);
    sleep(Duration::from_millis(30)).await;
}

pub async fn all(ui: &AppWindow, dir: &Path) {
    sign_in(ui, "erika").await;
    ui.set_page("start".into());
    sleep(Duration::from_millis(50)).await;
    let size = ui.window().size();
    session(|s| {
        s.create_user("abra", "Abra Rechnung", Role::Abrechnung, PASSWORD)
            .unwrap();
        let answers = YearAnswers {
            vat_regime: Some(VatRegime::Regular),
            input_tax: Some(true),
            ..YearAnswers::default()
        };
        s.save_year_answers(year(), &answers).unwrap();
    });
    let files = dir.join("belege");
    std::fs::create_dir_all(&files).unwrap();
    for (scale, tag) in [(1.0, "eins"), (2.0, "zwei")] {
        ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
        ui.set_font_scale(scale);
        sleep(Duration::from_millis(50)).await;
        press(ui, "Start");
        sleep(Duration::from_millis(30)).await;
        an_expense_without_a_receipt(ui, tag).await;
        receipts_one_after_the_other(ui, &files, tag).await;
        leaving_the_page_drops_it(ui).await;
        a_draft_survives_locking(ui, tag).await;
        an_asset_and_taking_it_back(ui, tag).await;
        other_income(ui, tag).await;
    }
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    sleep(Duration::from_millis(30)).await;
    from_the_folder(ui, dir).await;
    an_own_receipt(ui).await;
    a_late_picture_is_recognised(ui, &files).await;
    a_share_in_euros_is_not_claimed(ui).await;
    closing_keeps_the_last_word(ui).await;
    e_invoices(ui, &files).await;
    bank::all(ui, dir).await;
    what_is_missing_at_the_field(ui).await;
    wages(ui, &files).await;
    year::all(ui, dir).await;
    statistics::all(ui, dir).await;
    export::all(ui, dir).await;
    as_billing(ui, dir).await;
    for login in ["theo", "rosa"] {
        nothing_for(ui, dir, login).await;
    }
    sign_in(ui, "erika").await;
    // As it was, for what comes after.
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    sleep(Duration::from_millis(30)).await;
}

async fn an_expense_without_a_receipt(ui: &AppWindow, tag: &str) {
    expense_key(ui);
    assert_eq!(ui.get_page(), "accounting");
    focus_on(ui, "Name").await;
    el_containing(
        ui,
        "Vorschau: Diese Buchhaltung hat noch niemand fachlich geprüft",
    );
    // The Inhaber has the two tabs more.
    el(ui, "Anlagen");
    el(ui, "Jahr");

    submit(ui);
    el_containing(ui, "Bitte angeben, an wen gezahlt wurde.");
    el_containing(ui, "Bitte den Tag der Zahlung angeben.");
    el_containing(ui, "Bitte wählen, wofür das war.");
    // The first one is also at the top, in view at every text size.
    assert_eq!(
        ui.global::<Books>().get_message(),
        "Bitte angeben, an wen gezahlt wurde."
    );
    focus_on(ui, "Name").await;

    let name = format!("Vermietung Beispiel {tag}");
    fill(ui, "Name", &name);
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Miete der Praxis").await;
    fill(ui, "Betrag 1", "1.000+190");
    el_containing(ui, "Zusammen 1.190,00 €");
    submit(ui);
    el_containing(ui, "Bitte die Umsatzsteuer wählen");
    focus_on(ui, "Umsatzsteuer 1").await;
    choose(ui, "Umsatzsteuer 1", "19 %").await;
    submit(ui);
    el_containing(ui, "Gebucht als");
    focus_on(ui, "Noch nicht gebucht").await;
    let b = last();
    assert_eq!(b.party, name);
    assert_eq!(gross(&b), Cents(119_000));
    assert_eq!(b.lines[0].vat_apart, Cents(19_000));
    assert!(!ui.global::<Form>().get_open());

    // The next one for this name proposes what was chosen.
    expense_key(ui);
    focus_on(ui, "Name").await;
    fill(ui, "Name", &name);
    sleep(Duration::from_millis(30)).await;
    assert_eq!(
        el(ui, "Kategorie 1").accessible_value().as_deref(),
        Some("Miete der Praxis")
    );
    el_containing(ui, "wie bei der letzten Buchung");
    // What the person changes afterwards stays, also when they go on typing.
    choose(ui, "Zahlungsweg", BookingWay::ALL[1].label()).await;
    fill(ui, "Tag der Zahlung", "heute");
    assert_eq!(ui.global::<Form>().get_way(), 1);
    // Half typed: the draft is kept, and can be thrown away.
    until("the draft", || ui.global::<Form>().get_has_draft()).await;
    press(ui, "Eingaben verwerfen");
    assert_eq!(ui.global::<Form>().get_party(), "");
    assert!(session(|s| s.booking_drafts().unwrap()).is_empty());
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
    assert!(!ui.global::<Form>().get_open());
}

/// A bill that says it all, and one with a part taken off.
async fn e_invoices(ui: &AppWindow, files: &Path) {
    let whole = include_str!("../../../openprax-app/tests/fixtures/einvoice/cii-invoice.xml");
    let less = whole
        .replace(">12.50<", ">-12.50<")
        .replace(">2.38<", ">-2.38<")
        .replace(">262.50<", ">237.50<")
        .replace(">264.88<", ">235.12<");
    press(ui, "Buchhaltung");
    for (name, text) in [("rechnung.xml", whole), ("pfand.xml", less.as_str())] {
        focus_on(ui, "Noch nicht gebucht").await;
        let path = files.join(name);
        std::fs::write(&path, text).unwrap();
        add_file(ui, &path).await;
        // The day decides the tax year: it is asked, not taken from the bill.
        focus_on(ui, "Tag der Zahlung").await;
        let f = ui.global::<Form>();
        assert_eq!(f.get_day(), "");
        el_containing(ui, "Bitte den Tag eintragen, an dem gezahlt wurde.");
        let amounts: Vec<_> = f.get_lines().iter().map(|l| l.amount).collect();
        if name == "rechnung.xml" {
            assert_eq!(amounts, ["250,00", "14,88"]);
        } else {
            assert_eq!(amounts, [""], "no amount with the wrong sign");
            el_containing(ui, "Ein Teil der Rechnung ist abgezogen");
        }
        shortcut(ui, &[], Key::Escape);
    }
    focus_on(ui, "Noch nicht gebucht").await;
}

async fn receipts_one_after_the_other(ui: &AppWindow, files: &Path, tag: &str) {
    let first = pdf(files, &format!("strom-{tag}.pdf"));
    let second = pdf(files, &format!("telefon-{tag}.pdf"));
    add_file(ui, &first).await;
    el_containing(ui, "Gespeichert als Beleg");
    focus_on(ui, "Name").await;
    let v = ui.global::<Receipts>();
    assert!(v.get_title().ends_with(&format!("strom-{tag}.pdf")));
    // The same file again is pointed out and stored once.
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
    let kept = session(|s| s.receipts(ReceiptFilter::Year(year())).unwrap().len());
    add_file(ui, &first).await;
    el_containing(ui, "schon als Beleg");
    assert_eq!(
        session(|s| s.receipts(ReceiptFilter::Year(year())).unwrap().len()),
        kept
    );
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;

    // Dropped on the window, the same way.
    assert!(receipts_ui::dropped(ui, &second));
    focus_on(ui, "Name").await;
    // Back to the first, book it, and the other one comes by itself.
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
    let row = el_containing(ui, &format!("strom-{tag}.pdf"));
    row.invoke_accessible_default_action();
    focus_on(ui, "Name").await;
    fill(ui, "Name", &format!("Werk Beispiel {tag}"));
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Praxisbedarf und Übriges").await;
    fill(ui, "Betrag 1", "80");
    choose(ui, "Umsatzsteuer 1", "19 %").await;
    fill(ui, "Privater Anteil 1", "25");
    submit(ui);
    el_containing(ui, "Gebucht als");
    let b = last();
    assert_eq!(
        (b.lines[0].private, gross(&b)),
        (Cents(2_000), Cents(8_000))
    );
    assert_eq!(bookings().last().unwrap().receipts.len(), 1);
    until("the next receipt", || {
        ui.global::<Receipts>()
            .get_title()
            .ends_with(&format!("telefon-{tag}.pdf"))
    })
    .await;
    focus_on(ui, "Name").await;

    // Put aside with a reason, and brought back.
    press(ui, "Aussortieren");
    focus_on(ui, "Warum wird der Beleg nicht gebraucht?").await;
    press(ui, "Jetzt aussortieren");
    el_containing(ui, "Bitte angeben, warum");
    fill(ui, "Warum wird der Beleg nicht gebraucht?", "privat");
    press(ui, "Jetzt aussortieren");
    el_containing(ui, "Aussortiert.");
    focus_on(ui, "Noch nicht gebucht").await;
    let id = |name: &str| {
        let all = session(|s| s.receipts(ReceiptFilter::Year(year())).unwrap());
        all.into_iter().find(|r| r.name == name).unwrap()
    };
    let name = format!("telefon-{tag}.pdf");
    assert!(matches!(id(&name).state, ReceiptState::Discarded { .. }));
    // Visible with all receipts of the year.
    tab_to(ui, &ui.global::<Receipts>().get_open_label());
    shortcut(ui, &[], " ");
    assert!(!ui.global::<Receipts>().get_open_only());
    el_containing(ui, &name).invoke_accessible_default_action();
    el_containing(ui, "Aussortiert von Erika Musterfrau: privat");
    press(ui, "Zurückholen");
    assert_eq!(id(&name).state, ReceiptState::New);
    ui.global::<Receipts>().set_open_only(true);
    ui.global::<Receipts>().invoke_refresh();
}

/// Nothing of a closed page stays in memory.
async fn leaving_the_page_drops_it(ui: &AppWindow) {
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    ui.global::<Receipts>().invoke_open(0);
    assert!(ui.global::<Receipts>().get_selected());
    ui.set_page("start".into());
    sleep(Duration::from_millis(30)).await;
    assert_eq!(ui.global::<Receipts>().get_rows().row_count(), 0);
    assert!(!ui.global::<Form>().get_open());
    crate::accounting_ui::with_state(|a| {
        assert!(a.form.is_none() && a.receipts.is_empty() && a.preview_pdf.is_none());
    });
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
}

async fn a_draft_survives_locking(ui: &AppWindow, tag: &str) {
    let name = format!("telefon-{tag}.pdf");
    el_containing(ui, &name).invoke_accessible_default_action();
    focus_on(ui, "Name").await;
    let typed = format!("Angefangen {tag}");
    fill(ui, "Name", &typed);
    fill(ui, "Betrag 1", "12,50+3");
    // At once: locking has to save what the timer has not yet.
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    let (r, f, j) = (
        ui.global::<Receipts>(),
        ui.global::<Form>(),
        ui.global::<Journal>(),
    );
    assert_eq!((r.get_rows().row_count(), r.get_title()), (0, "".into()));
    assert_eq!((f.get_party(), f.get_lines().row_count()), ("".into(), 0));
    assert!(!f.get_open() && !r.get_has_image());
    assert_eq!(j.get_rows().row_count(), 0);
    crate::accounting_ui::with_state(|a| {
        assert!(a.form.is_none() && a.receipts.is_empty() && a.preview_pdf.is_none());
    });
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;

    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    el_containing(ui, "angefangen").invoke_accessible_default_action();
    // The name is there; the day is what comes next.
    focus_on(ui, "Tag der Zahlung").await;
    assert_eq!(ui.global::<Form>().get_party(), typed.as_str());
    assert_eq!(
        el(ui, "Betrag 1").accessible_value().as_deref(),
        Some("12,50+3")
    );
    el_containing(ui, "Ihre Eingaben von vorhin");
    press(ui, "Eingaben verwerfen");
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
}

async fn an_asset_and_taking_it_back(ui: &AppWindow, tag: &str) {
    expense_key(ui);
    focus_on(ui, "Name").await;
    let what = format!("Behandlungsliege {tag}");
    fill(ui, "Name", &format!("Liegenbau Beispiel {tag}"));
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Anlage").await;
    fill(ui, "Betrag 1", "1.428");
    choose(ui, "Umsatzsteuer 1", "19 %").await;
    submit(ui);
    el_containing(ui, "Bitte sagen, was es ist.");
    focus_on(ui, "Bezeichnung der Anlage 1").await;
    fill(ui, "Bezeichnung der Anlage 1", &what);
    fill(ui, "Nutzungsdauer 1", "10");
    sleep(Duration::from_millis(30)).await;
    el_containing(ui, "Abschreibung: ");
    submit(ui);
    el_containing(ui, "Gebucht als");
    let asset = |id: &str| session(|s| s.asset(id).unwrap());
    let bought = bookings().last().unwrap().assets[0].1.clone();
    assert_eq!(asset(&bought).data.name, what);
    assert_eq!(asset(&bought).data.cost, Cents(120_000));

    press(ui, "Buchungen");
    focus_on(ui, "Buchungen suchen").await;
    type_text(ui, &format!("Liegenbau {tag}"));
    assert_eq!(ui.global::<Journal>().get_rows().row_count(), 1);
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Buchung ").await;
    press(ui, "Zurücknehmen");
    focus_on(ui, "Warum wird zurückgenommen?").await;
    press(ui, "Jetzt zurücknehmen");
    el_containing(ui, "Bitte den Grund angeben.");
    fill(ui, "Warum wird zurückgenommen?", "falscher Betrag");
    choose(
        ui,
        "Was geschieht mit der Anlage?",
        "Die Anlage wurde nie angeschafft",
    )
    .await;
    press(ui, "Jetzt zurücknehmen");
    el_containing(ui, "Zurückgenommen mit");
    focus_on(ui, "Mit den alten Werten neu erfassen").await;
    assert!(asset(&bought).void.is_some());

    press(ui, "Mit den alten Werten neu erfassen");
    focus_on(ui, "Betrag 1").await;
    // The old values, without a sign, and the asset is described again.
    assert_eq!(
        el(ui, "Betrag 1").accessible_value().as_deref(),
        Some("1428,00")
    );
    fill(ui, "Betrag 1", "1.190");
    fill(ui, "Bezeichnung der Anlage 1", &what);
    fill(ui, "Nutzungsdauer 1", "8");
    submit(ui);
    el_containing(ui, "Gebucht als");
    focus_on(ui, "Buchungen suchen").await;
    let again = bookings().last().unwrap().assets[0].1.clone();
    assert_ne!(again, bought);
    assert_eq!(asset(&again).data.cost, Cents(100_000));

    // Kept: the asset stays for the corrected booking.
    el_containing(ui, "Ausgabe · Anlage").invoke_accessible_default_action();
    focus_on(ui, "Buchung ").await;
    press(ui, "Zurücknehmen");
    fill(ui, "Warum wird zurückgenommen?", "falscher Weg");
    press(ui, "Jetzt zurücknehmen");
    assert!(asset(&again).void.is_none());
    press(ui, "Mit den alten Werten neu erfassen");
    focus_on(ui, "Betrag 1").await;
    assert!(shows(ui, "Die Anlage der zurückgenommenen Buchung bleibt"));
    submit(ui);
    el_containing(ui, "Gebucht als");
    assert_eq!(bookings().last().unwrap().assets[0].1, again);
    shortcut(ui, &[], Key::Escape);
}

/// A form that takes the place of an open one starts empty: no choice of the
/// one before stays in its lists.
async fn a_form_in_place_of_another(ui: &AppWindow) {
    let empty = || Some(SharedString::from("bitte wählen"));
    press(ui, "Belege");
    focus_on(ui, "Noch nicht gebucht").await;
    press(ui, "Ausgabe ohne Beleg");
    choose(ui, "Kategorie 1", "Miete der Praxis").await;
    ui.global::<Books>().invoke_load("bookings".into());
    ui.global::<Journal>().invoke_record_income();
    sleep(Duration::from_millis(60)).await;
    assert_eq!(el(ui, "Kategorie 1").accessible_value(), empty());
    assert_eq!(
        ui.global::<Form>()
            .get_lines()
            .row_data(0)
            .unwrap()
            .category,
        0
    );
    choose(ui, "Kategorie 1", "Sonstige Einnahmen ohne Umsatzsteuer").await;
    // Again while one is open, with its button in sight.
    ui.global::<Journal>().invoke_record_income();
    sleep(Duration::from_millis(60)).await;
    let chosen = ui
        .global::<Form>()
        .get_lines()
        .row_data(0)
        .unwrap()
        .category;
    assert_eq!(
        el(ui, "Kategorie 1").accessible_value(),
        ui.global::<Form>()
            .get_categories()
            .row_data(usize::try_from(chosen).unwrap())
    );
    press(ui, "Eingaben verwerfen");
    assert_eq!(el(ui, "Kategorie 1").accessible_value(), empty());
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Buchungen suchen").await;
    // The expense of before was kept, and goes now.
    expense_key(ui);
    focus_on(ui, "Name").await;
    el_containing(ui, "Ihre Eingaben von vorhin");
    press(ui, "Eingaben verwerfen");
    press(ui, "Buchungen");
    focus_on(ui, "Buchungen suchen").await;
}

async fn other_income(ui: &AppWindow, tag: &str) {
    press(ui, "Buchungen");
    focus_on(ui, "Buchungen suchen").await;
    a_form_in_place_of_another(ui).await;
    press(ui, "Sonstige Einnahme");
    focus_on(ui, "Name").await;
    el(ui, "Name");
    fill(ui, "Name", &format!("Förderstelle {tag}"));
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Sonstige Einnahmen ohne Umsatzsteuer").await;
    fill(ui, "Betrag 1", "50");
    submit(ui);
    el_containing(ui, "Gebucht als");
    el_containing(ui, ": 50,00 €.");
    focus_on(ui, "Buchungen suchen").await;
    assert_eq!(gross(&last()), Cents(-5_000), "money that comes in");
    fill(ui, "Buchungen suchen", &format!("förderstelle {tag}"));
    ui.global::<Journal>().invoke_refresh();
    el_containing(
        ui,
        "Einnahme · Sonstige Einnahmen ohne Umsatzsteuer, 50,00 €",
    );
    // No sign anywhere, and nothing that sounds like money in the till.
    assert!(!shows(ui, "-50") && !shows(ui, "−50"));
    fill(ui, "Buchungen suchen", "");
    ui.global::<Journal>().invoke_refresh();
    assert!(ui.global::<Journal>().get_rows().row_count() > 1);
    shortcut(ui, &[], Key::Escape);
}

async fn from_the_folder(ui: &AppWindow, dir: &Path) {
    let folder = dir.join("beleg-eingang");
    std::fs::create_dir_all(&folder).unwrap();
    press(ui, "Einstellungen");
    fill(
        ui,
        "Beleg-Ordner",
        &dir.join("gibt-es-nicht").to_string_lossy(),
    );
    press(ui, "Beleg-Ordner speichern");
    el_containing(ui, "ist kein Ordner");
    fill(ui, "Beleg-Ordner", &dir.join("praxis").to_string_lossy());
    press(ui, "Beleg-Ordner speichern");
    el_containing(ui, "außerhalb der Daten");
    fill(ui, "Beleg-Ordner", &folder.to_string_lossy());
    press(ui, "Beleg-Ordner speichern");
    el_containing(ui, "Beleg-Ordner gespeichert.");

    let file = pdf(&folder, "eingang.pdf");
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    until("the file to be seen as complete", || {
        ui.global::<Receipts>().get_waiting().row_count() == 1
    })
    .await;
    assert!(file.exists(), "nothing is taken without a press");
    press(ui, "eingang.pdf übernehmen");
    assert!(!file.exists(), "stored encrypted, so the original goes");
    el_containing(ui, "Gespeichert als Beleg");
    assert_eq!(ui.global::<Receipts>().get_waiting().row_count(), 0);
    shortcut(ui, &[], Key::Escape);

    press(ui, "Einstellungen");
    fill(ui, "Beleg-Ordner", "");
    press(ui, "Beleg-Ordner speichern");
    el_containing(ui, "ausgeschaltet");
}

async fn an_own_receipt(ui: &AppWindow) {
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    press(ui, "Eigenbeleg erstellen");
    focus_on(ui, "Gezahlt an").await;
    press(ui, "Eigenbeleg anlegen");
    el_containing(ui, "Bitte den Betrag angeben");
    fill(ui, "Gezahlt an", "Parkhaus Beispiel");
    fill(ui, "Wofür", "Parken beim Hausbesuch");
    fill(ui, "Betrag des Eigenbelegs", "4,50");
    fill(ui, "Datum der Ausgabe", "heute");
    fill(ui, "Warum gibt es keine Rechnung?", "Automat ohne Quittung");
    press(ui, "Eigenbeleg anlegen");
    el_containing(ui, "Eigenbeleg B");
    focus_on(ui, "Kategorie 1").await;
    assert_eq!(
        el(ui, "Betrag 1").accessible_value().as_deref(),
        Some("4,50")
    );
    assert_eq!(ui.global::<Form>().get_party(), "Parkhaus Beispiel");
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
}

/// Required details of gifts and entertainment, a recurring payment.
async fn what_is_missing_at_the_field(ui: &AppWindow) {
    expense_key(ui);
    focus_on(ui, "Name").await;
    fill(ui, "Name", "Gasthaus Beispiel");
    fill(ui, "Tag der Zahlung", "morgen oder so");
    choose(ui, "Kategorie 1", "Bewirtung").await;
    fill(ui, "Betrag 1", "100");
    choose(ui, "Umsatzsteuer 1", "0 % oder keine").await;
    submit(ui);
    el_containing(ui, "Bitte ein Datum eingeben");
    el_containing(ui, "Bitte angeben, wer dabei war.");
    el_containing(ui, "Bitte den Anlass angeben.");
    el_containing(ui, "Bitte den Ort angeben.");
    focus_on(ui, "Tag der Zahlung").await;
    fill(ui, "Tag der Zahlung", "heute");
    fill(ui, "Teilnehmer 1", "Dr. Beispiel");
    fill(ui, "Anlass 1", "Zusammenarbeit");
    fill(ui, "Ort der Bewirtung 1", "Musterstadt");
    fill(ui, "Tag der Bewirtung 1", "heute");
    press(ui, "Weitere Position");
    focus_on(ui, "Kategorie 2").await;
    choose(ui, "Kategorie 2", "Geschenke").await;
    fill(ui, "Betrag 2", "20");
    choose(ui, "Umsatzsteuer 2", "0 % oder keine").await;
    submit(ui);
    el_containing(ui, "Bitte angeben, wer das Geschenk bekommen hat.");
    focus_on(ui, "Empfänger des Geschenks 2").await;
    press(ui, "Position 2 entfernen");
    focus_on(ui, "Betrag 1").await;
    submit(ui);
    el_containing(ui, "Gebucht als");
    assert_eq!(last().lines.len(), 1);

    // Recurring: the due day is asked for.
    expense_key(ui);
    focus_on(ui, "Name").await;
    fill(ui, "Name", "Verband Beispiel");
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Beiträge, Gebühren, Versicherungen").await;
    fill(ui, "Betrag 1", "10");
    choose(ui, "Umsatzsteuer 1", "0 % oder keine").await;
    let recurring =
        "Regelmäßig wiederkehrende Zahlung, zum Beispiel Miete, Beitrag oder Umsatzsteuer";
    tab_to(ui, recurring);
    shortcut(ui, &[], " ");
    submit(ui);
    el_containing(ui, "Bitte angeben, wann die Zahlung fällig war.");
    focus_on(ui, "Fällig am").await;
    fill(ui, "Fällig am", "heute");
    // Needed around the turn of the year only.
    fill(ui, "Gezahlt für das Jahr", &today().year().to_string());
    submit(ui);
    el_containing(ui, "Gebucht als");
    assert!(last().recurrence.is_some());
}

/// A picture that is ready late is recognised by its number, so the
/// number must never be given twice while openPrax runs.
async fn a_late_picture_is_recognised(ui: &AppWindow, files: &Path) {
    let number = || crate::accounting_ui::with_state(|a| a.preview_gen);
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    add_file(ui, &pdf(files, "spaet-1.pdf")).await;
    focus_on(ui, "Name").await;
    let asked = number();
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    add_file(ui, &pdf(files, "spaet-2.pdf")).await;
    focus_on(ui, "Name").await;
    assert!(
        number() > asked,
        "the picture of the first receipt would be shown for the second"
    );
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
}

/// The note may only name what was really taken over.
async fn a_share_in_euros_is_not_claimed(ui: &AppWindow) {
    let name = "Telefon Beispiel in Euro";
    expense_key(ui);
    focus_on(ui, "Name").await;
    fill(ui, "Name", name);
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Telefon und Internet").await;
    fill(ui, "Betrag 1", "50");
    choose(ui, "Umsatzsteuer 1", "19 %").await;
    fill(ui, "Privater Anteil 1", "12,50");
    choose(ui, "Einheit des privaten Anteils 1", "€").await;
    submit(ui);
    el_containing(ui, "Gebucht als");
    assert_eq!(last().lines[0].private, Cents(1_250));

    expense_key(ui);
    focus_on(ui, "Name").await;
    fill(ui, "Name", name);
    sleep(Duration::from_millis(30)).await;
    let form = ui.global::<Form>();
    let share = form.get_lines().row_data(0).unwrap().private;
    let note = form.get_note();
    until("the draft", || ui.global::<Form>().get_has_draft()).await;
    press(ui, "Eingaben verwerfen");
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
    assert!(
        !share.is_empty() || !note.contains("privater Anteil wie"),
        "the note says „{note}“, the field for the share is empty"
    );
}

/// As for a prescription.
async fn closing_keeps_the_last_word(ui: &AppWindow) {
    expense_key(ui);
    focus_on(ui, "Name").await;
    fill(ui, "Name", "Kurz vor dem Schließen");
    crate::jobs::without_backup_today(true);
    crate::jobs::close_requested(ui);
    crate::jobs::without_backup_today(false);
    // At once: openPrax ends here, no timer saves it later.
    let drafts = session(|s| s.booking_drafts().unwrap());
    assert!(
        drafts
            .iter()
            .any(|d| d.content.contains("Kurz vor dem Schließen")),
        "what was typed just before closing is lost"
    );
    press(ui, "Eingaben verwerfen");
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Noch nicht gebucht").await;
}

/// Wages, as the Inhaber books them: with a receipt.
async fn wages(ui: &AppWindow, files: &Path) {
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    add_file(ui, &pdf(files, "lohnzettel.pdf")).await;
    focus_on(ui, "Name").await;
    fill(ui, "Name", "Angela Aushilfe");
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Löhne und Sozialabgaben").await;
    fill(ui, "Betrag 1", "520");
    submit(ui);
    el_containing(ui, "Gebucht als");
}

async fn as_billing(ui: &AppWindow, dir: &Path) {
    sign_in(ui, "abra").await;
    ui.set_font_scale(2.0);
    ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
    press(ui, "Buchhaltung");
    focus_on(ui, "Noch nicht gebucht").await;
    assert!(find(ui, "Anlagen").is_none() && find(ui, "Jahr").is_none());
    assert!(!ui.global::<Books>().get_owner());
    for tab in ["assets", "year"] {
        ui.global::<Books>().invoke_load(tab.into());
        assert_eq!(ui.global::<Books>().get_tab(), "receipts", "{tab}");
    }
    year::not_offered(ui);
    // The receipt of the wages has no name here.
    ui.global::<Receipts>().set_open_only(false);
    ui.global::<Receipts>().invoke_refresh();
    assert!(!shows(ui, "lohnzettel"));
    el_containing(ui, "Nur für den Inhaber sichtbar").invoke_accessible_default_action();
    el_containing(ui, "Diesen Beleg sieht nur der Inhaber.");
    assert!(!ui.global::<Receipts>().get_selected());

    press(ui, "Buchungen");
    focus_on(ui, "Buchungen suchen").await;
    assert!(!shows(ui, "Aushilfe") && !shows(ui, "520,00"));
    let row = el_containing(ui, "nur für den Inhaber");
    row.invoke_accessible_default_action();
    el_containing(ui, "Diese Buchung sieht nur der Inhaber.");
    assert!(find(ui, "Zurücknehmen").is_none());
    // At this size the booking stands where the list was.
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Buchungen suchen").await;
    fill(ui, "Buchungen suchen", "Aushilfe");
    ui.global::<Journal>().invoke_refresh();
    assert_eq!(ui.global::<Journal>().get_rows().row_count(), 0);
    shortcut(ui, &[], Key::Escape);

    // Books an expense, without wages to choose.
    expense_key(ui);
    focus_on(ui, "Name").await;
    let categories: Vec<SharedString> = ui.global::<Form>().get_categories().iter().collect();
    assert!(!categories.iter().any(|c| c.contains("Löhne")));
    assert!(!categories.iter().any(|c| c.contains("Privatentnahme")));
    fill(ui, "Name", "Papier Beispiel");
    fill(ui, "Tag der Zahlung", "heute");
    choose(ui, "Kategorie 1", "Bürobedarf, Porto, Fachliteratur").await;
    fill(ui, "Betrag 1", "9,90");
    choose(ui, "Umsatzsteuer 1", "19 %").await;
    submit(ui);
    el_containing(ui, "Gebucht als");

    shortcut(ui, &[Key::Control], "k");
    ui.global::<Commands>()
        .invoke_search("Ausgabe buchen".into());
    assert!(ui.global::<Commands>().get_rows().row_count() > 0);
    shortcut(ui, &[], Key::Escape);
    // The booking with an asset has no way to the register.
    ui.set_font_scale(1.0);
    press(ui, "Buchungen");
    focus_on(ui, "Buchungen suchen").await;
    el_containing(ui, "Ausgabe · Anlage").invoke_accessible_default_action();
    focus_on(ui, "Buchung ").await;
    assert!(!shows(ui, "ansehen\u{201c}") && !shows(ui, "Anlage „"));
    statistics::as_billing(ui, dir).await;
    export::as_billing(ui).await;
}

async fn nothing_for(ui: &AppWindow, dir: &Path, login: &str) {
    sign_in(ui, login).await;
    statistics::nothing_for(ui, dir);
    assert!(find(ui, "Buchhaltung").is_none(), "{login}");
    expense_key(ui);
    assert_eq!(ui.get_page(), "start", "{login}");
    ui.global::<Books>().invoke_load("receipts".into());
    assert_eq!(ui.get_page(), "start", "{login}");
    ui.global::<Commands>()
        .invoke_search("Ausgabe buchen".into());
    let offered: Vec<String> = ui
        .global::<Commands>()
        .get_rows()
        .iter()
        .map(|r| r.title.to_string())
        .collect();
    assert!(
        !offered.iter().any(|t| t == "Ausgabe buchen"),
        "{offered:?}"
    );
}
