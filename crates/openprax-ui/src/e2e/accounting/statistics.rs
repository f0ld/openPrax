//! The page „Auswertung“ (P7-25), used without a mouse, at normal and at double
//! text size in 1100x720. All data is invented.

use openprax_app::{PUBLISHED_NOTE, PUBLISHED_NOTE_BILLING};
use openprax_domain::billing::VatKind;
use openprax_domain::patient::MasterData;
use openprax_domain::tax_year::YearAnswers;

use super::*;
use crate::{OPENED, Stats};

const SECTIONS: [&str; 3] = [
    "Leistungen und Kostenträger",
    "Neue Patienten",
    "Ausgaben und Ergebnis",
];

/// Titles of the tables that are on the page, shown or not.
fn titles(ui: &AppWindow) -> Vec<String> {
    let tables = ui.global::<Stats>().get_tables();
    tables.iter().map(|t| t.title.to_string()).collect()
}

/// A payment, so that there is something to count.
fn an_invoice_paid_today() {
    session(|s| {
        let mut data = MasterData::new("Beispiel", "Zahlfix", jiff::civil::date(1980, 1, 1));
        data.street = "Weg 1".into();
        data.postcode = "12345".into();
        data.city = "Musterstadt".into();
        let patient = s.create_patient(&data).unwrap().id;
        let done = openprax_app::PerformedData {
            day: today(),
            service_id: None,
            number: "21.1".into(),
            title: "Akupunktur der Auswertung".into(),
            by_analogy: false,
            quantity: 1,
            fee: Cents(4_200),
            vat: VatKind::Healing,
        };
        s.record_services(patient, &[done]).unwrap();
        let draft = s.invoice_proposal(patient).unwrap().draft;
        let invoice = s.issue_invoice(patient, &draft).unwrap();
        let payment = openprax_app::NewPayment {
            day: today(),
            amount: Cents(4_200),
            way: openprax_domain::billing::PaymentWay::Transfer,
            reference: String::new(),
            bank_key: String::new(),
        };
        s.add_payment(&invoice.id, &payment).unwrap();
    });
}

pub async fn all(ui: &AppWindow, dir: &Path) {
    let size = ui.window().size();
    an_invoice_paid_today();
    for (scale, tag) in [(1.0, "eins"), (2.0, "zwei")] {
        ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
        ui.set_font_scale(scale);
        sleep(Duration::from_millis(50)).await;
        press(ui, "Start");
        sleep(Duration::from_millis(30)).await;
        opened_by_command(ui).await;
        the_sections(ui).await;
        a_file(ui, dir, tag).await;
        to_the_open_question(ui).await;
    }
    locked_away(ui).await;
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    sleep(Duration::from_millis(30)).await;
}

async fn opened_by_command(ui: &AppWindow) {
    shortcut(ui, &[Key::Control], "k");
    type_text(ui, "Auswertung");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Jahr der Auswertung").await;
    assert_eq!(ui.get_page(), "statistics");
    assert_eq!(
        el(ui, "Jahr der Auswertung").accessible_value().as_deref(),
        Some(year().to_string().as_str()),
        "the current year"
    );
}

async fn section(ui: &AppWindow, name: &str) {
    press(ui, name);
    focus_on(ui, name).await;
}

async fn the_sections(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    el_containing(ui, "Gezählt wird nur, was in openPrax als Zahlung");
    el_containing(ui, &format!("Summe. {}: ", year() - 1));
    // The chart is not read out: its months are only in the table.
    assert!(find(ui, "Jan").is_none() && shows(ui, "Januar. "));
    assert_eq!(s.get_income_bars().row_count(), 24);

    section(ui, "Ausgestellte Rechnungen").await;
    el_containing(ui, "Ausgestellte Rechnungen weniger Stornorechnungen");
    assert!(!shows(ui, "Gezählt wird nur"), "one section at a time");

    section(ui, "Offene Posten und Zahlungsdauer").await;
    el_containing(ui, "Stand heute");
    el_containing(ui, "Noch nicht fällig. Anzahl: ");
    // Longer than the window: the keys scroll.
    tab_to(ui, "Offene Posten nach Alter");
    let at = |ui: &AppWindow| {
        el_containing_now(ui, "Offene Posten nach Alter").map(|e| e.absolute_position().y)
    };
    let before = at(ui);
    shortcut(ui, &[], Key::DownArrow);
    sleep(Duration::from_millis(30)).await;
    if ui.get_font_scale() > 1.5 {
        assert_ne!(at(ui), before, "scrolled");
    }
    shortcut(ui, &[], Key::UpArrow);

    section(ui, SECTIONS[0]).await;
    el_containing(ui, "die heute in der Akte steht");
    el_containing(ui, "Akupunktur der Auswertung. Anzahl");
    section(ui, SECTIONS[1]).await;
    el_containing(ui, "Nach einem Import");
    section(ui, SECTIONS[2]).await;
    el_containing(ui, "nicht der steuerliche Gewinn");
    el_containing(ui, "Vorläufiges Ergebnis. ");
}

/// The first element whose label has this in it, only if it is in view.
fn el_containing_now(ui: &AppWindow, part: &str) -> Option<ElementHandle> {
    let part = part.to_owned();
    ElementQuery::from_root(ui)
        .match_descendants()
        .match_predicate(move |e| e.accessible_label().is_some_and(|l| l.contains(&part)))
        .find_first()
}

async fn a_file(ui: &AppWindow, dir: &Path, tag: &str) {
    section(ui, "Speichern und drucken").await;
    el_containing(ui, PUBLISHED_NOTE);
    press(ui, "Speichern");
    el_containing(ui, "Bitte eine Zieldatei angeben.");
    choose(ui, "Datei der Auswertung", "Auswertung (CSV)").await;
    let path = dir.join(format!("auswertung-{tag}.csv"));
    fill(ui, "Zieldatei", &path.to_string_lossy());
    press(ui, "Speichern");
    el_containing(ui, "Gespeichert: ");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("Kostenträger"), "{text}");
    // One patient had it: its name may be there, its figures not.
    assert!(!text.contains("Zahlfix"), "{text}");
    press(ui, "Speichern");
    el_containing(ui, "existiert bereits");

    OPENED.with(|o| o.borrow_mut().clear());
    press(ui, "Auswertung drucken");
    el_containing(ui, "Zum Drucken geöffnet.");
    let opened = OPENED.with(std::cell::RefCell::take);
    assert!(opened[0].1.starts_with(b"%PDF-"));
    crate::printing::sweep();
}

async fn to_the_open_question(ui: &AppWindow) {
    let old = session(|s| {
        let old = s.year_answers(year()).unwrap();
        s.save_year_answers(year(), &YearAnswers::default())
            .unwrap();
        old
    });
    press(ui, "Start");
    shortcut(ui, &[Key::Control], "k");
    type_text(ui, "Auswertung");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Jahr der Auswertung").await;
    section(ui, SECTIONS[2]).await;
    el_containing(ui, "noch eine Frage offen");
    let open = session(|s| s.statistics_report(year(), today()).unwrap().open_years);
    let open = *open.first().expect("a year with a question");
    press(ui, &format!("Zum Jahr {open} in der Buchhaltung"));
    focus_on(ui, "Jahr der Übersicht").await;
    assert_eq!(ui.global::<Books>().get_tab(), "year");
    assert_eq!(
        el(ui, "Jahr der Übersicht").accessible_value().as_deref(),
        Some(open.to_string().as_str())
    );
    // Nothing of the figures stays while the page is closed.
    sleep(Duration::from_millis(30)).await;
    nothing_kept(ui);
    session(|s| s.save_year_answers(year(), &old).unwrap());
}

fn nothing_kept(ui: &AppWindow) {
    let s = ui.global::<Stats>();
    assert_eq!(s.get_tables().row_count(), 0);
    assert_eq!(s.get_years().row_count(), 0);
    assert_eq!(s.get_income_bars().row_count(), 0);
    assert_eq!(s.get_invoice_bars().row_count(), 0);
    assert_eq!(s.get_open_years().row_count(), 0);
    assert_eq!(s.get_path(), "");
}

async fn locked_away(ui: &AppWindow) {
    ui.global::<Stats>().invoke_load();
    assert!(ui.global::<Stats>().get_tables().row_count() > 0);
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    nothing_kept(ui);
    assert!(!ui.global::<Stats>().get_allowed());
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
}

/// Abrechnung: the figures of the invoices, and no others.
pub async fn as_billing(ui: &AppWindow, dir: &Path) {
    press(ui, "Auswertung");
    focus_on(ui, "Jahr der Auswertung").await;
    let s = ui.global::<Stats>();
    assert!(!s.get_owner());
    for name in SECTIONS {
        assert!(find(ui, name).is_none(), "{name}");
    }
    let all = titles(ui);
    assert!(all.iter().any(|t| t == "Rechnungen je Monat"));
    for none in ["Leistungen", "Kostenträger", "Ergebnis", "Patient"] {
        assert!(!all.iter().any(|t| t.contains(none)), "{all:?}");
    }
    s.invoke_show_section("services".into());
    assert!(!shows(ui, "Akupunktur der Auswertung"));
    section(ui, "Speichern und drucken").await;
    el_containing(ui, PUBLISHED_NOTE_BILLING);
    choose(ui, "Datei der Auswertung", "Auswertung (CSV)").await;
    let path = dir.join("auswertung-abrechnung.csv");
    fill(ui, "Zieldatei", &path.to_string_lossy());
    press(ui, "Speichern");
    el_containing(ui, "Gespeichert: ");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("Akupunktur") && !text.contains("Kostenträger"));
}

/// Neither the entry nor the command nor, called directly, a figure or a file.
pub fn nothing_for(ui: &AppWindow, dir: &Path) {
    assert!(find(ui, "Auswertung").is_none());
    ui.global::<Commands>().invoke_search("Auswertung".into());
    let rows = ui.global::<Commands>().get_rows();
    assert!(!rows.iter().any(|r| r.title == "Auswertung"));
    let s = ui.global::<Stats>();
    s.invoke_load();
    assert_eq!(ui.get_page(), "start");
    // As if the page had been there before.
    let years: Vec<SharedString> = vec![year().to_string().into()];
    s.set_years(slint::ModelRc::new(slint::VecModel::from(years)));
    s.invoke_year_chosen();
    assert_eq!(s.get_tables().row_count(), 0);
    let path = dir.join("verboten.csv");
    s.set_path(path.to_string_lossy().into_owned().into());
    s.invoke_save_file();
    assert!(!path.exists());
    OPENED.with(|o| o.borrow_mut().clear());
    s.invoke_print();
    assert!(OPENED.with(|o| o.borrow().is_empty()));
    s.set_years(slint::ModelRc::default());
}
