//! The accounting in the walk-through (P7-09 to P7-11), with made-up receipts.
//! `OPENPRAX_DEMO_PART=accounting` shows only this.

use std::path::Path;

use jiff::civil::date;
use openprax_app::{NewBooking, NewPayment, OwnReceipt, PerformedData, today};
use openprax_catalogs::euer;
use openprax_domain::Cents;
use openprax_domain::accounting::{AssetKind, VatRegime};
use openprax_domain::assets::AssetData;
use openprax_domain::billing::{PaymentWay, VatKind};
use openprax_domain::booking::{BookingData, BookingWay, LineData};
use openprax_domain::depreciation::{Method, Opening};
use openprax_domain::patient::{InsuranceKind, MasterData};
use openprax_domain::tax_year::YearAnswers;
use openprax_domain::year_items::{Basis, YearItemData};
use slint::{ComponentHandle, Model};

use crate::accounting_ui::{self, with_session};
use crate::demo::{font_scale, snapshot};
use crate::{
    AppWindow, Assets, Billing, Books, Form, FormLine, Journal, Receipts, Records, Stats, Year,
};

fn line(ui: &AppWindow, i: usize, change: impl FnOnce(&mut FormLine)) {
    let f = ui.global::<Form>();
    let lines = f.get_lines();
    if let Some(mut row) = lines.row_data(i) {
        change(&mut row);
        lines.set_row_data(i, row);
        f.invoke_line_edited(i32::try_from(i).unwrap_or(0));
    }
}

fn category(ui: &AppWindow, name: &str) -> i32 {
    let at = ui
        .global::<Form>()
        .get_categories()
        .iter()
        .position(|c| c == name);
    if at.is_none() {
        println!("demo: failed: no category {name}");
    }
    at.and_then(|i| i32::try_from(i).ok()).unwrap_or(0)
}

/// Name, day, category, amount and 19 %.
fn typed(ui: &AppWindow, party: &str, kind: &str, amount: &str) {
    let f = ui.global::<Form>();
    f.set_party(party.into());
    f.set_day("heute".into());
    f.invoke_edited();
    let at = category(ui, kind);
    line(ui, 0, |l| {
        l.category = at;
        l.amount = amount.into();
        l.vat = 3;
    });
}

fn add(ui: &AppWindow, dir: &Path, name: &str, data: &[u8]) {
    let path = dir.join(name);
    if std::fs::write(&path, data).is_err() {
        return println!("demo: failed: {name} not written");
    }
    let r = ui.global::<Receipts>();
    r.set_path(path.to_string_lossy().into_owned().into());
    r.invoke_add();
}

fn prepare() {
    with_session(|s, _| {
        let answers = YearAnswers {
            vat_regime: Some(VatRegime::Regular),
            input_tax: Some(true),
            ..YearAnswers::default()
        };
        let _ = s.save_year_answers(today().year(), &answers);
        let own = OwnReceipt {
            day: today(),
            party: "Parkhaus Beispielstadt".into(),
            text: "Parken beim Hausbesuch".into(),
            amount: Cents(450),
            reason: "Der Automat gibt keine Quittung.".into(),
        };
        if let Err(e) = s.create_own_receipt(&own) {
            println!("demo: failed: {e}");
        }
    });
}

/// An asset from before, and some yearly figures.
fn prepare_year() {
    with_session(|s, _| {
        let year = today().year();
        let asset = AssetData {
            name: "Behandlungsschrank".into(),
            note: "Aus dem bisherigen Anlageverzeichnis".into(),
            kind: AssetKind::Office,
            electric: false,
            acquired_on: date(2023, 3, 1),
            cost: Cents(130_000),
            net: Cents(109_244),
            pieces: 1,
            method: Method::Linear { months: 156 },
            opening: Some(Opening {
                year: year - 1,
                value: Cents(100_000),
                special: Cents::ZERO,
            }),
        };
        if let Err(e) = s.add_asset(&asset) {
            println!("demo: failed: {e}");
        }
        let trip = YearItemData {
            basis: Basis::PrivateCar { kilometres: 240 },
            note: "Hausbesuche".into(),
        };
        if let Err(e) = s.add_year_item(year, &trip) {
            println!("demo: failed: {e}");
        }
    });
}

/// Invented patients with invoices and payments over two years, so that the
/// statistics have something to count.
fn prepare_statistics() {
    with_session(|s, _| {
        let (year, now) = (today().year(), today());
        // Without it no invoice can be issued.
        if let Ok(mut practice) = s.practice() {
            practice.tax_number = "06/123/45678".into();
            if let Err(e) = s.update_practice(&practice) {
                println!("demo: failed: {e}");
            }
        }
        let names = [
            "Ada", "Ben", "Cleo", "Dora", "Emil", "Fritz", "Gerda", "Hans", "Ida", "Jan", "Kurt",
            "Lea", "Mia", "Nils", "Olga", "Paul",
        ];
        for (n, name) in (0i8..).zip(names) {
            let mut data = MasterData::new("Beispiel", name, date(1980, 1, 1));
            data.street = "Weg 1".into();
            data.postcode = "12345".into();
            data.city = "Musterstadt".into();
            data.insurance_kind = InsuranceKind::ALL[usize::from(n >= 7) + usize::from(n >= 14)];
            let patient = match s.create_patient(&data) {
                Ok(p) => p,
                Err(e) => return println!("demo: failed: no patient: {e}"),
            };
            let month = 1 + n % now.month();
            let (title, fee, vat) = match n {
                15 => ("Seltene Behandlung", 12_300, VatKind::Healing),
                n if n % 3 == 0 => ("Massage zur Entspannung", 6_900, VatKind::Standard),
                _ => ("Akupunktur", 4_500 + i64::from(n) * 100, VatKind::Healing),
            };
            let done = PerformedData {
                day: date(year, month, 1),
                service_id: None,
                number: "21.1".into(),
                title: title.into(),
                by_analogy: false,
                quantity: 1,
                fee: Cents(fee),
                vat,
            };
            let billed = s.record_services(patient.id, &[done]).and_then(|()| {
                let draft = s.invoice_proposal(patient.id)?.draft;
                s.issue_invoice(patient.id, &draft)
            });
            let invoice = match billed {
                Ok(i) => i,
                Err(e) => return println!("demo: failed: {e}"),
            };
            // Some stay open.
            if n % 5 == 4 {
                continue;
            }
            let paid_on = if n % 2 == 0 {
                date(year - 1, 1 + n % 12, 10)
            } else {
                date(year, month, 1)
            };
            let payment = NewPayment {
                day: paid_on,
                amount: invoice.gross,
                way: PaymentWay::Transfer,
                reference: String::new(),
                bank_key: String::new(),
            };
            if let Err(e) = s.add_payment(&invoice.id, &payment) {
                println!("demo: failed: {e}");
            }
        }
    });
}

/// The expenses of this year and all of the last one, as a small practice has
/// them: some every month, some once.
fn prepare_expenses() {
    const MONTHLY: [(&str, &str, i64); 4] = [
        ("Vermietung Muster", "rent", 62_000),
        ("Telefon Beispiel AG", "telecom", 3_990),
        ("Programmhaus Beispiel", "it", 2_900),
        ("Bürobedarf Muster", "supplies", 2_450),
    ];
    /// Month, payee, category and amount.
    const ONCE: [(i8, &str, &str, i64); 5] = [
        (1, "Versicherung Beispiel", "fees_insurance", 31_800),
        (3, "Akademie Beispiel", "training", 24_000),
        (5, "Labor Beispiel GbR", "services", 26_488),
        (9, "Steuerkanzlei Muster", "advice", 48_000),
        (11, "Gerätedienst Muster", "repair", 13_500),
    ];
    let now = today();
    with_session(|s, _| {
        for year in [now.year() - 1, now.year()] {
            let answers = s.year_answers(year).unwrap_or_default();
            let mut book = |month: i8, party: &str, key: &str, cents: i64| {
                let day = date(year, month, 2);
                let Some(category) = euer::category(key).filter(|_| day <= now) else {
                    return;
                };
                let data = BookingData {
                    day,
                    recurrence: None,
                    party: party.into(),
                    text: String::new(),
                    way: BookingWay::Transfer,
                    bank: None,
                    lines: vec![LineData::new(category, Cents(cents), 0, 0, &answers)],
                };
                let new = NewBooking {
                    data: &data,
                    receipts: &[],
                    assets: &[],
                    draft: None,
                };
                if let Err(e) = s.add_booking(&new) {
                    println!("demo: failed: {party}: {e}");
                }
            };
            for month in 1..=12 {
                for (party, key, cents) in MONTHLY {
                    // A little less in the year before.
                    let less = if year == now.year() { 0 } else { cents / 20 };
                    book(month, party, key, cents - less);
                }
            }
            for (month, party, key, cents) in ONCE {
                book(month, party, key, cents);
            }
        }
    });
}

/// The page „Auswertung“, section by section.
fn statistics_step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let s = ui.global::<Stats>();
    let shot = |name: &str| snapshot(ui, dir, name);
    let section = |name: &str| s.invoke_show_section(name.into());
    match n {
        0 => {
            prepare_statistics();
            prepare_expenses();
            s.invoke_load();
        }
        1 => {
            shot("s01-einnahmen");
            accounting_ui::focus(ui, "table-0");
        }
        // Down to the chart.
        2 => {
            let text: slint::SharedString = slint::platform::Key::PageDown.into();
            ui.window()
                .dispatch_event(slint::platform::WindowEvent::KeyPressed { text });
        }
        3 => shot("s01b-diagramm"),
        4 => accounting_ui::focus(ui, "table-1"),
        5 => shot("s02-einnahmen-steuerart"),
        6 => section("invoices"),
        7 => shot("s03-rechnungen"),
        8 => section("open"),
        9 => shot("s04-offene-posten"),
        10 => section("services"),
        11 => shot("s05-leistungen"),
        12 => section("patients"),
        13 => shot("s06-patienten"),
        14 => section("expenses"),
        15 => shot("s07-ausgaben"),
        16 => section("file"),
        17 => shot("s08-speichern"),
        18 => return false,
        _ => {}
    }
    true
}

/// One step after the other; returns whether there are more.
// A linear script of UI steps, named as short as the pages they drive.
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::match_same_arms
)]
pub fn step(ui: &AppWindow, dir: &Path, n: u32) -> bool {
    let b = ui.global::<Books>();
    let f = ui.global::<Form>();
    let r = ui.global::<Receipts>();
    let j = ui.global::<Journal>();
    let shot = |name: &str| snapshot(ui, dir, name);
    match n {
        0 => {
            ui.set_font_scale(font_scale());
            b.invoke_load("receipts".into());
        }
        1 => {
            shot("b01-belege-leer");
            prepare();
            b.invoke_load("receipts".into());
        }
        2 => shot("b02-belege-liste"),
        3 => r.invoke_open(0),
        5 => shot("b03-beleg-mit-formular"),
        6 => f.invoke_book(),
        7 => shot("b04-was-fehlt"),
        8 => {
            typed(ui, "Parkhaus Beispielstadt", "Fahrtkosten", "4,50");
        }
        9 => shot("b05-ausgefuellt"),
        10 => f.invoke_book(),
        11 => shot("b06-gebucht"),
        12 => add(
            ui,
            dir,
            "e-rechnung.xml",
            include_bytes!("../../openprax-app/tests/fixtures/einvoice/cii-invoice.xml"),
        ),
        14 => shot("b07-e-rechnung"),
        15 => r.invoke_start_discard(),
        16 => shot("b08-aussortieren"),
        17 => {
            r.invoke_cancel_discard();
            b.invoke_record_expense();
        }
        18 => typed(ui, "Liegenbau Beispiel", "Anlage", "1.428"),
        19 => line(ui, 0, |l| {
            l.asset_name = "Behandlungsliege".into();
            l.asset_years = "10".into();
        }),
        20 => {
            shot("b09-anlage");
            accounting_ui::focus(ui, "0.note");
        }
        21 => {
            shot("b09b-anlage-fragen");
            f.invoke_book();
        }
        22 => {
            b.invoke_record_expense();
            typed(ui, "Gasthaus Beispiel", "Bewirtung", "80");
            f.set_recurring(true);
            f.invoke_edited();
            f.invoke_add_line();
        }
        23 => f.invoke_book(),
        24 => shot("b10-bewirtung-fehlt"),
        25 => r.invoke_own_start(),
        26 => shot("b11-eigenbeleg"),
        27 => {
            r.invoke_own_cancel();
            b.invoke_load("bookings".into());
        }
        28 => shot("b12-journal"),
        29 => j.invoke_open(0),
        30 => shot("b13-buchung"),
        31 => j.invoke_start_undo(),
        32 => shot("b14-zuruecknehmen"),
        33 => {
            j.set_reason("falscher Betrag".into());
            j.invoke_undo();
        }
        34 => shot("b15-zurueckgenommen"),
        35 => j.invoke_enter_again(),
        36 => shot("b16-neu-erfassen"),
        37 => {
            b.invoke_back();
            j.invoke_record_income();
        }
        38 => shot("b17-einnahme"),
        39 => {
            b.invoke_back();
            b.invoke_load("bookings".into());
            // The second booking bought the asset.
            j.invoke_open(1);
            j.invoke_start_undo();
        }
        // Down to the buttons below the question.
        40 => accounting_ui::focus(ui, "undo-reason"),
        41 => {
            shot("b17b-zuruecknehmen-anlage");
            b.invoke_back();
            prepare_year();
            b.invoke_load("assets".into());
        }
        42 => shot("b18-anlagen"),
        43 => ui.global::<Assets>().invoke_open(0),
        44 => shot("b19-anlage-einzeln"),
        45 => {
            ui.global::<Assets>().invoke_start_dispose();
            ui.global::<Assets>().invoke_dispose();
        }
        46 => shot("b20-abgang"),
        47 => {
            ui.global::<Assets>().invoke_cancel();
            ui.global::<Assets>().invoke_start_special();
        }
        48 => shot("b21-sonderabschreibung"),
        49 => {
            ui.global::<Assets>().invoke_cancel();
            ui.global::<Assets>().invoke_start_void();
        }
        50 => shot("b22-irrtum"),
        51 => {
            ui.global::<Assets>().invoke_start_add();
            ui.global::<Assets>().invoke_save();
        }
        52 => shot("b23-anlage-was-fehlt"),
        // The year before has no answers yet.
        53 => {
            b.invoke_load("year".into());
            ui.global::<Year>().set_year_index(1);
            ui.global::<Year>().invoke_year_chosen();
        }
        54 => shot("b24-jahr-offen"),
        55 => {
            ui.global::<Year>().set_year_index(0);
            ui.global::<Year>().invoke_year_chosen();
        }
        56 => shot("b25-jahr"),
        57 => {
            let at = ui
                .global::<Year>()
                .get_lines()
                .iter()
                .position(|l| l.value != "offen");
            ui.global::<Year>()
                .invoke_toggle_line(at.and_then(|i| i32::try_from(i).ok()).unwrap_or(0));
            accounting_ui::focus(ui, &format!("line-{}", ui.global::<Year>().get_opened()));
        }
        58 => shot("b26-zeile-offen"),
        59 => ui.global::<Year>().invoke_show_section("answers".into()),
        60 => shot("b27-angaben"),
        61 => {
            // With totals of months to take over, so their fields are there.
            ui.global::<Year>().set_cash_answer(2);
            ui.global::<Year>().invoke_save_answers();
            ui.global::<Year>().invoke_show_section("items".into());
            ui.global::<Year>().set_kind(3);
            ui.global::<Year>().invoke_kind_chosen();
            accounting_ui::focus(ui, "item-note");
        }
        62 => shot("b28-betraege"),
        63 => accounting_ui::focus(ui, "cash-healing"),
        64 => shot("b29-bargeld"),
        65 => {
            let y = ui.global::<Year>();
            y.set_year_index(1);
            y.invoke_year_chosen();
            y.set_regime(2);
            y.set_input_tax(2);
            y.set_small_asset(1);
            y.set_cash_answer(1);
            y.invoke_save_answers();
            y.invoke_show_section("close".into());
        }
        66 => shot("b30-drucken"),
        67 => {
            ui.global::<Year>()
                .set_lock_until(format!("31.01.{}", today().year() - 1).into());
            ui.global::<Year>().invoke_start_lock();
        }
        68 => shot("b31-festschreiben"),
        69 => {
            ui.global::<Year>().invoke_cancel();
            ui.global::<Year>().invoke_start_close();
        }
        70 => shot("b32-abschliessen"),
        71 => ui.set_page("settings".into()),
        72 => accounting_ui::message(ui, "", false),
        73 => shot("b33-einstellungen"),
        74 => ui.global::<Records>().invoke_load_review(),
        75 => shot("b34-aufbewahrung"),
        76 => {
            let file = dir.join("auszug-ausgaben.xml");
            std::fs::write(&file, crate::demo::bank_statement()).unwrap();
            let b = ui.global::<Billing>();
            b.invoke_load("bank".into());
            b.set_bank_path(file.to_string_lossy().into_owned().into());
            b.invoke_bank_read();
            b.set_bank_side(1);
        }
        77 => shot("b35-abbuchungen"),
        78 => ui.global::<Billing>().invoke_debit_book(0),
        79 => shot("b36-abbuchung-buchen"),
        80 => {
            ui.window().set_size(slint::PhysicalSize::new(1100, 1900));
            let b = ui.global::<Billing>();
            b.invoke_load("export".into());
            b.set_export_kind(2);
            b.set_datev_books(true);
            b.invoke_export_changed();
        }
        81 => shot("b37-steuer-datev"),
        82 => {
            let b = ui.global::<Billing>();
            b.set_export_kind(3);
            b.invoke_export_changed();
        }
        83 => shot("b38-steuer-pruefung"),
        84 => ui.window().set_size(slint::PhysicalSize::new(1100, 720)),
        85.. => return statistics_step(ui, dir, n - 85),
        _ => {}
    }
    true
}
