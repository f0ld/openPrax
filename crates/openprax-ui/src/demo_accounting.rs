//! The accounting in the walk-through (P7-09 to P7-11), with made-up receipts.
//! `OPENPRAX_DEMO_PART=accounting` shows only this.

use std::path::Path;

use openprax_app::{OwnReceipt, today};
use openprax_domain::Cents;
use openprax_domain::accounting::VatRegime;
use openprax_domain::tax_year::YearAnswers;
use slint::{ComponentHandle, Model};

use crate::accounting_ui::{self, with_session};
use crate::demo::{font_scale, snapshot};
use crate::{AppWindow, Books, Form, FormLine, Journal, Receipts};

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
            b.invoke_load("assets".into());
        }
        42 => shot("b18-anlagen"),
        43 => b.invoke_load("year".into()),
        44 => shot("b19-jahr"),
        45 => ui.set_page("settings".into()),
        46 => accounting_ui::message(ui, "", false),
        47 => shot("b20-einstellungen"),
        48 => return false,
        _ => {}
    }
    true
}
