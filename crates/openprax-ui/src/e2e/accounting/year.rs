//! The tabs „Anlagen“ and „Jahr“ (P7-17, P7-19), used without a mouse, at
//! normal and at double text size in 1100x720. All data is invented.

use openprax_app::{
    CASH, CASH_BOOK, CASH_NOTE, ELSTER_NOTE, NewBooking, PREVIEW_NOTE, StoredAsset, today,
};
use openprax_catalogs::euer;
use openprax_domain::Cents;
use openprax_domain::accounting::VatRegime;
use openprax_domain::assets::DisposalKind;
use openprax_domain::booking::{BookingData, BookingWay, LineData};
use openprax_domain::tax_year::{FIRST_YEAR, YearAnswers};

use super::*;
use crate::{Assets, OPENED, Records, Year};

/// The year that is over.
fn last_year() -> i16 {
    year() - 1
}

fn assets() -> Vec<StoredAsset> {
    session(|s| s.assets(true).unwrap())
}

fn asset_named(part: &str) -> StoredAsset {
    let found = assets().into_iter().find(|a| a.data.name.contains(part));
    found.unwrap_or_else(|| panic!("no asset „{part}“"))
}

fn space(ui: &AppWindow, label: &str) {
    let _ = find(ui, label);
    tab_to(ui, label);
    shortcut(ui, &[], " ");
}

/// Where the element with this label stands, whatever its role.
fn placed(ui: &AppWindow, label: &str) -> (f32, f32) {
    let e = ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("„{label}“ is not on the screen"));
    (e.absolute_position().y, e.size().height)
}

pub async fn all(ui: &AppWindow, dir: &Path) {
    let size = ui.window().size();
    session(|s| {
        let category = euer::category("rent").unwrap();
        let data = BookingData {
            day: jiff::civil::date(last_year(), 5, 4),
            recurrence: None,
            party: "Vermietung Vorjahr".into(),
            text: String::new(),
            way: BookingWay::Transfer,
            bank: None,
            lines: vec![LineData::new(
                category,
                Cents(80_000),
                0,
                0,
                &YearAnswers::default(),
            )],
        };
        let new = NewBooking {
            data: &data,
            receipts: &[],
            assets: &[],
            draft: None,
        };
        s.add_booking(&new).unwrap();
    });
    for (scale, tag) in [(1.0, "eins"), (2.0, "zwei")] {
        ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
        ui.set_font_scale(scale);
        sleep(Duration::from_millis(50)).await;
        press(ui, "Start");
        sleep(Duration::from_millis(30)).await;
        an_old_asset(ui, tag).await;
        sale_and_special(ui, tag).await;
        change_and_void(ui, tag).await;
        booking_and_asset(ui).await;
        let first = tag == "eins";
        notes_and_questions(ui, first).await;
        lines_and_rows(ui).await;
        yearly_amounts(ui, tag).await;
        cash_months(ui).await;
        months_of_this_year(ui).await;
        files(ui, dir, tag).await;
        locking(ui).await;
        closing(ui, first).await;
    }
    a_year_goes(ui).await;
    locked_away(ui).await;
    ui.set_font_scale(1.0);
    ui.window().set_size(size);
    sleep(Duration::from_millis(30)).await;
}

/// Neither the tabs nor the commands for somebody without the accounting.
pub fn not_offered(ui: &AppWindow) {
    for command in ["Anlagen", "Jahresübersicht"] {
        ui.global::<Commands>().invoke_search(command.into());
        let offered: Vec<String> = ui
            .global::<Commands>()
            .get_rows()
            .iter()
            .map(|r| r.title.to_string())
            .collect();
        assert!(!offered.iter().any(|t| t == command), "{offered:?}");
    }
}

/// „Anlage aus der Zeit vor openPrax“, with what is missing at its field.
async fn an_old_asset(ui: &AppWindow, tag: &str) {
    shortcut(ui, &[Key::Control], "k");
    type_text(ui, "Anlagen");
    shortcut(ui, &[], Key::Return);
    focus_on(ui, "Anlage aus der Zeit vor openPrax").await;
    assert_eq!(ui.global::<Books>().get_tab(), "assets");
    shortcut(ui, &[], " ");
    focus_on(ui, "Bezeichnung").await;
    submit(ui);
    el_containing(ui, "Bitte sagen, was es ist.");
    el_containing(ui, "Bitte die Art wählen.");
    el_containing(ui, "Bitte wählen, wie abgeschrieben wird.");
    focus_on(ui, "Bezeichnung").await;
    let name = format!("Altschrank {tag}");
    fill(ui, "Bezeichnung", &name);
    choose(ui, "Art der Anlage", "Büroausstattung").await;
    fill(ui, "Tag der Anschaffung", "01.03.2023");
    fill(ui, "Anschaffungskosten", "1.300");
    fill(ui, "Preis ohne Umsatzsteuer", "1.300");
    choose(ui, "Abschreibung", "Linear").await;
    el_containing(ui, "Jedes Jahr der Nutzungsdauer");
    fill(ui, "Nutzungsdauer", "13");
    // Bought before openPrax: the app asks for what is left.
    submit(ui);
    el_containing(ui, "bitte den Buchwert");
    fill(ui, "Jahr des Buchwerts", &FIRST_YEAR.to_string());
    fill(ui, "Buchwert", "1.000");
    submit(ui);
    el_containing(ui, "Anlage gespeichert.");
    focus_on(ui, &name).await;
    let a = asset_named(&name);
    assert_eq!(a.data.cost, Cents(130_000));
    assert_eq!(a.data.opening.map(|o| o.value), Some(Cents(100_000)));
    // Year by year, as computed.
    let schedule = a.schedule().unwrap().unwrap();
    for y in schedule.years().iter().take(3) {
        el_containing(ui, &format!("{}: Abschreibung {}", y.year, y.regular));
    }
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Anlage aus der Zeit vor openPrax").await;
    let left = schedule.year(year()).unwrap().closing;
    el_containing(ui, &format!("am Jahresende noch {left}"));
    el_containing(ui, &name).invoke_accessible_default_action();
    focus_on(ui, &name).await;
}

async fn sale_and_special(ui: &AppWindow, tag: &str) {
    let name = format!("Altschrank {tag}");
    press(ui, "Verkauft oder ausgemustert");
    focus_on(ui, "Was ist mit der Anlage geschehen?").await;
    let v = ui.global::<Assets>();
    assert_eq!(v.get_dispose_kind(), 0, "nothing is chosen");
    assert_eq!(v.get_dispose_day(), "", "nothing is guessed");
    press(ui, "Abgang speichern");
    el_containing(ui, "Bitte wählen, was geschehen ist.");
    choose(ui, "Was ist mit der Anlage geschehen?", "Privat übernommen").await;
    fill(ui, "Tag des Abgangs", "heute");
    fill(ui, "Wert bei der Übernahme", "-200");
    press(ui, "Abgang speichern");
    el_containing(ui, "Bitte den Wert angeben.");
    assert!(
        asset_named(&name).disposal.is_none(),
        "a sign is not dropped"
    );
    fill(ui, "Wert bei der Übernahme", "200");
    press(ui, "Abgang speichern");
    el_containing(ui, "Abgang gespeichert.");
    let gone = asset_named(&name).disposal.unwrap();
    assert_eq!(
        (gone.day, gone.kind),
        (
            today(),
            DisposalKind::Withdrawn {
                value: Cents(20_000)
            }
        )
    );
    focus_on(ui, "Abgang zurücknehmen").await;
    shortcut(ui, &[], " ");
    el_containing(ui, "Abgang zurückgenommen.");
    assert!(asset_named(&name).disposal.is_none());
    focus_on(ui, "Verkauft oder ausgemustert").await;

    press(ui, "Sonderabschreibung");
    focus_on(ui, "Jahr der Sonderabschreibung").await;
    el_containing(ui, "Möglich in den Jahren 2023 bis 2027");
    let last = year().min(2027);
    fill(ui, "Jahr der Sonderabschreibung", &last.to_string());
    fill(ui, "Betrag der Sonderabschreibung", "100");
    press(ui, "Sonderabschreibung speichern");
    el_containing(ui, "Bitte beide Voraussetzungen bestätigen.");
    assert!(asset_named(&name).specials.is_empty());
    space(
        ui,
        "Der Gewinn des Jahres vor der Anschaffung war höchstens 200.000 €.",
    );
    space(
        ui,
        "Die Anlage wird zu mindestens 90 % für die Praxis genutzt.",
    );
    press(ui, "Sonderabschreibung speichern");
    el_containing(ui, "Sonderabschreibung gespeichert.");
    assert_eq!(asset_named(&name).specials[0].amount, Cents(10_000));
    press(
        ui,
        &format!("Zurücknehmen: Sonderabschreibung {last}: 100,00 €"),
    );
    el_containing(ui, "Sonderabschreibung zurückgenommen.");
    assert!(asset_named(&name).specials.is_empty());
    focus_on(ui, &name).await;
}

async fn change_and_void(ui: &AppWindow, tag: &str) {
    let name = format!("Altschrank {tag}");
    press(ui, "Angaben ändern");
    focus_on(ui, "Bezeichnung").await;
    submit(ui);
    el_containing(ui, "Nichts geändert.");
    press(ui, "Angaben ändern");
    let renamed = format!("{name} Flur");
    fill(ui, "Bezeichnung", &renamed);
    submit(ui);
    el_containing(ui, "Änderung gespeichert.");
    el_containing(ui, "Fassung 2");
    assert_eq!(asset_named(&name).data.name, renamed);
    assert_eq!(asset_named(&name).data.cost, Cents(130_000));

    press(ui, "Als Irrtum kennzeichnen");
    focus_on(ui, "Warum ist die Anlage ein Irrtum?").await;
    el_containing(ui, "Das lässt sich nicht rückgängig machen.");
    fill(ui, "Warum ist die Anlage ein Irrtum?", "doppelt erfasst");
    // Never by Enter alone.
    tab_to(ui, "Warum ist die Anlage ein Irrtum?");
    shortcut(ui, &[], Key::Return);
    submit(ui);
    assert!(asset_named(&name).void.is_none());
    press(ui, "Jetzt als Irrtum kennzeichnen");
    el_containing(ui, "Als Irrtum gekennzeichnet.");
    assert_eq!(asset_named(&name).void.as_deref(), Some("doppelt erfasst"));
    assert!(find(ui, "Verkauft oder ausgemustert").is_none());
    focus_on(ui, &renamed).await;
    shortcut(ui, &[], Key::Escape);
    focus_on(ui, "Anlage aus der Zeit vor openPrax").await;
    let listed = || {
        let rows = ui.global::<Assets>().get_rows();
        rows.iter().any(|r| r.name == renamed.as_str())
    };
    assert!(!listed(), "hidden behind the filter");
    space(ui, "Auch als Irrtum gekennzeichnete zeigen");
    assert!(listed());
    space(ui, "Auch als Irrtum gekennzeichnete zeigen");
    assert!(!listed());
}

/// From a booking to its asset and back to the booking.
async fn booking_and_asset(ui: &AppWindow) {
    press(ui, "Buchungen");
    focus_on(ui, "Buchungen suchen").await;
    let bought = bookings()
        .into_iter()
        .rfind(|b| {
            !b.assets.is_empty()
                && b.reversed_by.is_none()
                && b.reverses.is_none()
                && assets()
                    .iter()
                    .any(|a| a.id == b.assets[0].1 && a.void.is_none())
        })
        .expect("a booking with an asset");
    let id = bought.assets[0].1.clone();
    let name = assets().into_iter().find(|a| a.id == id).unwrap().data.name;
    crate::journal_ui::open_booking(ui, &bought.id);
    focus_on(ui, "Buchung ").await;
    press(ui, &format!("Anlage „{name}“ ansehen"));
    focus_on(ui, &name).await;
    assert_eq!(ui.global::<Books>().get_tab(), "assets");
    let payment = el_containing(ui, &format!("Buchung {} vom", bought.number));
    payment.invoke_accessible_default_action();
    focus_on(ui, &format!("Buchung {}", bought.number)).await;
    assert_eq!(ui.global::<Books>().get_tab(), "bookings");
    // Nothing of the register stays.
    assert_eq!(ui.global::<Assets>().get_rows().row_count(), 0);
    assert!(!ui.global::<Assets>().get_selected());
}

/// The year before, chosen with the keyboard.
async fn open_year(ui: &AppWindow) {
    press(ui, "Jahr");
    focus_on(ui, "Jahr der Übersicht").await;
    choose(ui, "Jahr der Übersicht", &last_year().to_string()).await;
}

async fn section(ui: &AppWindow, name: &str) {
    press(ui, name);
    focus_on(ui, name).await;
}

async fn notes_and_questions(ui: &AppWindow, first: bool) {
    open_year(ui).await;
    ui.global::<Year>().invoke_show_section("figures".into());
    // Seen at the first look, without scrolling or a press.
    let window = ui.window().size().to_logical(ui.window().scale_factor());
    for note in [PREVIEW_NOTE, ELSTER_NOTE] {
        let (top, height) = placed(ui, note);
        assert!(
            top >= 0.0 && top + height <= window.height,
            "{top} {height}"
        );
    }
    let y = ui.global::<Year>();
    if first {
        // What is missing is empty, not zero.
        el_containing(ui, "Ergebnis: offen");
        el_containing(
            ui,
            "Es ist noch nicht angegeben, ob die Praxis in diesem Jahr",
        );
        press(ui, "Zu den Angaben, Punkt 1");
        focus_on(ui, "Kleinunternehmer").await;
        assert_eq!(
            (y.get_regime(), y.get_small_asset(), y.get_cash_answer()),
            (0, 0, 0)
        );
        choose(ui, "Kleinunternehmer", "Nein, Umsatzsteuer wie üblich").await;
        assert_eq!(y.get_input_tax(), 0);
        choose(ui, "Vorsteuerabzug", "Nein").await;
        choose(ui, "Kleine Anschaffungen", "Sofort").await;
        choose(ui, "Bargeld", "Ja, ich trage die Monatssummen ein").await;
        press(ui, "Angaben speichern");
        el_containing(ui, "gespeichert.");
        focus_on(ui, "Angaben zum Jahr").await;
    } else {
        section(ui, "Angaben zum Jahr").await;
        assert_eq!(y.get_regime(), 2, "what was answered");
    }
    let got = session(|s| s.year_answers(last_year()).unwrap());
    assert_eq!(got.vat_regime, Some(VatRegime::Regular));
    assert_eq!(got.input_tax, Some(false));
    assert_eq!(got.other.get(CASH).map(String::as_str), Some(CASH_BOOK));
}

async fn lines_and_rows(ui: &AppWindow) {
    section(ui, "Zeilen").await;
    let line = el_containing(ui, "Kz 150, Miete");
    let label = line.accessible_label().unwrap();
    assert!(label.ends_with("800,00 €"), "{label}");
    reach(ui, &label);
    tab_to(ui, &label);
    shortcut(ui, &[], Key::Return);
    let y = ui.global::<Year>();
    assert_eq!(y.get_sources().row_count(), 1);
    let row = el_containing(ui, "Vermietung Vorjahr");
    row.invoke_accessible_default_action();
    focus_on(ui, &format!("Buchung {}/", last_year())).await;
    assert_eq!(ui.global::<Books>().get_tab(), "bookings");
    // The sheet is gone while the tab is closed, the year stays chosen.
    assert_eq!(y.get_lines().row_count(), 0);
    crate::accounting_ui::with_state(|a| assert!(a.year.is_empty()));
    press(ui, "Jahr");
    focus_on(ui, "Jahr der Übersicht").await;
    assert_eq!(
        el(ui, "Jahr der Übersicht").accessible_value().as_deref(),
        Some(last_year().to_string().as_str())
    );
}

async fn yearly_amounts(ui: &AppWindow, tag: &str) {
    section(ui, "Beträge zum Jahr").await;
    let y = ui.global::<Year>();
    let items = || session(|s| s.year_items(last_year()).unwrap());
    let before = items().len();
    assert_eq!(y.get_kind(), 0);
    choose(ui, "Art des Betrags", "Dienstfahrten mit dem privaten Auto").await;
    fill(ui, "Kilometer", "100");
    press(ui, "Betrag eintragen");
    el_containing(
        ui,
        "Eingetragen: Dienstfahrten mit dem privaten Auto, 30,00 €.",
    );
    focus_on(ui, "Art des Betrags").await;
    choose(ui, "Art des Betrags", "Verpflegungsmehraufwand").await;
    space(ui, "Frühstück Tag 1");
    fill(ui, "Bemerkung zum Betrag", &format!("Kongress {tag}"));
    press(ui, "Betrag eintragen");
    // 28 € less 5,60 € for the breakfast.
    el_containing(ui, "Verpflegungsmehraufwand, 22,40 €.");
    choose(ui, "Art des Betrags", "Private Nutzung des Praxisautos").await;
    fill(ui, "Betrag zum Jahr", "-10");
    press(ui, "Betrag eintragen");
    el_containing(ui, "Bitte einen Betrag ohne Minus angeben");
    fill(ui, "Betrag zum Jahr", "10");
    press(ui, "Betrag eintragen");
    el_containing(ui, "Bitte kurz angeben, wie der Betrag ermittelt wurde.");
    fill(ui, "Bemerkung zum Betrag", "Fahrtenliste");
    press(ui, "Betrag eintragen");
    el_containing(ui, "Eingetragen:");
    assert_eq!(items().len(), before + 3);
    for kind in [
        "Dienstfahrten mit dem privaten Auto",
        "Verpflegungsmehraufwand",
        "Private Nutzung des Praxisautos",
    ] {
        press(ui, &format!("Zurücknehmen: {kind}"));
        el_containing(ui, "Zurückgenommen.");
    }
    assert_eq!(items().len(), before);
}

async fn cash_months(ui: &AppWindow) {
    let y = ui.global::<Year>();
    let items = || session(|s| s.year_items(last_year()).unwrap());
    // In full, always, above the field.
    el_containing(ui, CASH_NOTE);
    reach(ui, "Monat");
    tab_to(ui, "Monat");
    sleep(Duration::from_millis(60)).await;
    let field = el(ui, "Monat").absolute_position().y;
    let (top, height) = unrolled(ui, || placed(ui, CASH_NOTE));
    let unrolled_field = unrolled(ui, || super::super::el(ui, "Monat").absolute_position().y);
    assert!(top + height <= unrolled_field, "{top} {height} {field}");
    assert_eq!(y.get_cash_months().row_count(), 13);
    press(ui, "Monatssumme eintragen");
    el_containing(ui, "Bitte den Monat wählen.");
    choose(ui, "Monat", "Januar").await;
    fill(ui, "Summe Heilbehandlungen", "100");
    press(ui, "Monatssumme eintragen");
    el_containing(ui, "Monatssumme eingetragen.");
    focus_on(ui, "Monat").await;
    assert_eq!(items().len(), 1);
    assert_eq!(items()[0].amount, Cents(10_000));
    assert_eq!(y.get_cash_months().row_count(), 12);
    el_containing(ui, "Januar: Heilbehandlungen 100,00 €");
    press(ui, "Zurücknehmen: Januar");
    assert!(items().is_empty());
}

/// Only months that are over can be entered.
async fn months_of_this_year(ui: &AppWindow) {
    session(|s| {
        let mut answers = s.year_answers(year()).unwrap();
        answers.other.insert(CASH.into(), CASH_BOOK.into());
        s.save_year_answers(year(), &answers).unwrap();
    });
    choose(ui, "Jahr der Übersicht", &year().to_string()).await;
    let months = ui.global::<Year>().get_cash_months().row_count();
    // „bitte wählen“ and the months before this one.
    assert_eq!(months, usize::try_from(today().month()).unwrap());
    choose(ui, "Jahr der Übersicht", &last_year().to_string()).await;
}

async fn files(ui: &AppWindow, dir: &Path, tag: &str) {
    section(ui, "Drucken und abschließen").await;
    let path = dir.join(format!("posten-{tag}.csv"));
    press(ui, "Speichern");
    el_containing(ui, "Bitte eine Zieldatei angeben.");
    choose(ui, "Datei des Jahres", "Alle Posten, Stand jetzt (CSV)").await;
    fill(ui, "Zieldatei", &path.to_string_lossy());
    el_containing(ui, "nicht verschlüsselt");
    press(ui, "Speichern");
    el_containing(ui, "Gespeichert: ");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("Vermietung Vorjahr"), "{text}");
    press(ui, "Speichern");
    el_containing(ui, "existiert bereits");

    OPENED.with(|o| o.borrow_mut().clear());
    press(ui, "Ausfüllhilfe drucken");
    el_containing(ui, "Zum Drucken geöffnet.");
    let opened = OPENED.with(std::cell::RefCell::take);
    assert!(opened[0].1.starts_with(b"%PDF-"));
    crate::printing::sweep();
}

async fn locking(ui: &AppWindow) {
    let locked = || session(|s| s.locked_until().unwrap());
    let y = ui.global::<Year>();
    press(ui, "Festschreiben …");
    el_containing(ui, "Bitte");
    assert_eq!(y.get_confirm(), "", "no day is guessed");
    let day = format!("31.01.{}", last_year());
    fill(ui, "Festschreiben bis", &day);
    press(ui, "Festschreiben …");
    focus_on(ui, "festschreiben?").await;
    // Neither Enter nor Ctrl+Enter.
    shortcut(ui, &[], Key::Return);
    submit(ui);
    assert_eq!(locked(), None);
    shortcut(ui, &[], Key::Escape);
    assert_eq!(y.get_confirm(), "");
    press(ui, "Festschreiben …");
    press(ui, "Jetzt festschreiben");
    el_containing(ui, "Festgeschrieben bis einschließlich");
    assert_eq!(locked(), Some(jiff::civil::date(last_year(), 1, 31)));
    focus_on(ui, "Drucken und abschließen").await;
    press(ui, "Wieder öffnen");
    el_containing(ui, "Bitte den Grund angeben.");
    fill(ui, "Begründung zum Öffnen", "zu früh");
    press(ui, "Wieder öffnen");
    el_containing(ui, "Wieder geöffnet.");
    assert_eq!(locked(), None);
    el_containing(ui, "Begründung: zu früh");
}

async fn closing(ui: &AppWindow, first: bool) {
    let closings = || session(|s| s.year_closings(last_year()).unwrap().len());
    let y = ui.global::<Year>();
    let before = closings();
    if !first {
        // Something new since the last closing.
        session(|s| {
            let category = euer::category("rent").unwrap();
            let answers = s.year_answers(last_year()).unwrap();
            let data = BookingData {
                day: jiff::civil::date(last_year(), 6, 1),
                recurrence: None,
                party: "Nachtrag".into(),
                text: String::new(),
                way: BookingWay::Transfer,
                bank: None,
                lines: vec![LineData::new(category, Cents(100), 0, 0, &answers)],
            };
            let new = NewBooking {
                data: &data,
                receipts: &[],
                assets: &[],
                draft: None,
            };
            s.add_booking(&new).unwrap();
        });
    }
    press(ui, "Jahr abschließen …");
    focus_on(ui, "abschließen?").await;
    el_containing(ui, "Ein Abschluss lässt sich nicht löschen.");
    if !first {
        el_containing(ui, "im letzten Abschluss 800,00 €, jetzt 801,00 €");
    }
    shortcut(ui, &[], Key::Return);
    submit(ui);
    assert_eq!(closings(), before);
    press(ui, "Jetzt abschließen");
    el_containing(ui, &format!("Abschluss Nr. {} für", before + 1));
    assert_eq!(closings(), before + 1);
    focus_on(ui, "Drucken und abschließen").await;
    press(ui, "Jahr abschließen …");
    press(ui, "Jetzt abschließen");
    el_containing(ui, "nichts geändert");
    assert_eq!(closings(), before + 1);
    assert_eq!(y.get_files().row_count(), 3 + 2 * (before + 1));
    // Closing locked the year: opened again for what follows.
    assert!(session(|s| s.locked_until().unwrap()).is_some());
    fill(ui, "Begründung zum Öffnen", "Nachtrag");
    press(ui, "Wieder öffnen");
    el_containing(ui, "Wieder geöffnet.");
    assert_eq!(session(|s| s.locked_until().unwrap()), None);
    focus_on(ui, "Drucken und abschließen").await;

    // A year that still runs cannot be closed.
    choose(ui, "Jahr der Übersicht", &year().to_string()).await;
    el_containing(ui, "erst, wenn es vorbei ist");
    assert!(find(ui, "Jahr abschließen …").is_none());
    choose(ui, "Jahr der Übersicht", &last_year().to_string()).await;
}

/// REQ-ACC-20: the page „Aufbewahrung“ of a day long after the period.
async fn a_year_goes(ui: &AppWindow) {
    let r = ui.global::<Records>();
    let name = format!("Buchhaltung {}", last_year());
    let row = || r.get_book_rows().iter().find(|y| y.name == name.as_str());
    r.invoke_load_review();
    assert_eq!(ui.get_page(), "retention");
    assert!(!row().expect("a year with books").deletable);
    el_containing(ui, "Noch nicht festgeschrieben.");

    session(|s| {
        s.lock_books(jiff::civil::date(last_year(), 12, 31))
            .unwrap()
    });
    // Nothing is needed for longer than the life of an asset and ten years.
    let later = jiff::civil::date(year() + 60, 1, 1);
    crate::records_ui::load_review_on(ui, later);
    assert!(row().unwrap().deletable, "{:?}", row());
    let button = format!("{name} löschen …");
    press(ui, &button);
    el_containing(ui, "Festsetzungsfrist");
    assert!(find(ui, &button).is_none(), "one at a time");
    press(ui, "Abbrechen");
    assert!(row().is_some());

    press(ui, &button);
    press(ui, &format!("{name} endgültig löschen"));
    assert_eq!(r.get_book_error(), "");
    el_containing(ui, &format!("{name} gelöscht ("));
    assert!(row().is_none());
    let log = r.get_deletion_rows().row_data(0).unwrap();
    assert_eq!(log.name, name.as_str());
    assert!(session(|s| s.year_bookings(last_year()).unwrap()).is_empty());
}

async fn locked_away(ui: &AppWindow) {
    shortcut(ui, &[Key::Control], "l");
    assert_eq!(ui.get_screen(), "unlock");
    let (y, a) = (ui.global::<Year>(), ui.global::<Assets>());
    assert_eq!(
        (y.get_lines().row_count(), y.get_findings().row_count()),
        (0, 0)
    );
    assert_eq!((y.get_history().row_count(), y.get_year_index()), (0, 0));
    assert_eq!(
        (a.get_rows().row_count(), a.get_history().row_count()),
        (0, 0)
    );
    assert_eq!((a.get_title(), y.get_profit()), ("".into(), "".into()));
    crate::accounting_ui::with_state(|s| assert!(s.year.is_empty()));
    type_text(ui, PASSWORD);
    shortcut(ui, &[], Key::Return);
    until("unlocking", || ui.get_screen() == "main").await;
}
