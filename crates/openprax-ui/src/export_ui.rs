//! The tab „Für die Steuer“ (P4-14 to P4-16).

use std::path::Path;

use jiff::ToSpan;
use jiff::civil::{Date, date};
use openprax_app::{AppError, DatevSettings, LatePayment, LedgerExport, today};
use slint::{ComponentHandle, Model as _, SharedString};

use crate::billing_ui::{message, model, with_session};
use crate::services_ui::german;
use crate::{AccountRow, AppWindow, Billing};

type Account = fn(&mut DatevSettings) -> &mut u32;

const ACCOUNTS: [(&str, Account); 7] = [
    ("Bank", |s| &mut s.bank),
    ("Heilbehandlungen (steuerfrei)", |s| &mut s.healing),
    ("Umsätze als Kleinunternehmer", |s| &mut s.small_business),
    ("Umsätze zum Regelsteuersatz", |s| &mut s.standard),
    ("Umsätze zum ermäßigten Satz", |s| &mut s.reduced),
    ("Mahnkosten, Zinsen, Überzahlung", |s| &mut s.other),
    ("Forderungen (nur mit Rechnungen)", |s| &mut s.claims),
];

pub fn setup(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let weak = ui.as_weak();
    b.on_export_changed(move || {
        let ui = weak.unwrap();
        message(&ui, "", false);
        propose_file(&ui);
        show_late(&ui);
    });
    let weak = ui.as_weak();
    b.on_export_save(move || save(&weak.unwrap()));
    let weak = ui.as_weak();
    b.on_datev_chart_chosen(move || {
        let ui = weak.unwrap();
        let chart = chart(ui.global::<Billing>().get_datev_chart());
        show_accounts(&ui, chart);
    });
}

pub fn clear(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    b.set_export_kind(0);
    b.set_export_period(0);
    b.set_export_names(true);
    b.set_export_services(false);
    b.set_export_path(SharedString::new());
    b.set_export_late(SharedString::new());
    b.set_export_years(model(Vec::new()));
    b.set_datev_consultant(SharedString::new());
    b.set_datev_client(SharedString::new());
    b.set_datev_accounts(model(Vec::new()));
}

const fn chart(index: i32) -> DatevSettings {
    if index == 1 {
        DatevSettings::skr04()
    } else {
        DatevSettings::skr03()
    }
}

fn show_accounts(ui: &AppWindow, mut s: DatevSettings) {
    let rows = ACCOUNTS
        .iter()
        .map(|(label, account)| AccountRow {
            label: (*label).into(),
            account: account(&mut s).to_string().into(),
        })
        .collect();
    ui.global::<Billing>().set_datev_accounts(model(rows));
}

/// Fills the tab with the years there are and the numbers used last time.
pub fn load(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let result = with_session(|s, _| Ok::<_, AppError>((s.invoice_years()?, s.datev_settings()?)));
    let (years, settings) = match result {
        Some(Ok(found)) => found,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    // Payments can come in later years than the invoices.
    let now = today().year();
    let first = years.into_iter().min().unwrap_or(now).min(now);
    let years: Vec<SharedString> = (first..=now).rev().map(|y| y.to_string().into()).collect();
    let chosen = usize::try_from(b.get_export_year()).unwrap_or(0);
    b.set_export_year(if chosen < years.len() {
        b.get_export_year()
    } else {
        0
    });
    b.set_export_years(model(years));

    let known = |n: u32| match n {
        0 => SharedString::new(),
        n => n.to_string().into(),
    };
    b.set_datev_consultant(known(settings.consultant));
    b.set_datev_client(known(settings.client));
    b.set_datev_mode(i32::from(settings.with_claims));
    // Income has numbers from 8000 in SKR03 and from 4000 in SKR04.
    b.set_datev_chart(i32::from(settings.healing.to_string().starts_with('4')));
    show_accounts(ui, settings);
    propose_file(ui);
    show_late(ui);
}

/// Most corrections named one by one.
const NAMED: usize = 5;

/// Names what was entered for a period after it had been saved: whoever got
/// that file does not know it.
fn show_late(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let what = match b.get_export_kind() {
        1 => LedgerExport::Payments { names: false },
        2 => LedgerExport::Datev(DatevSettings::skr03()),
        _ => return b.set_export_late(SharedString::new()),
    };
    match with_session(|s, _| s.late_payments(&what)) {
        Some(Ok(late)) => b.set_export_late(late_text(&late).into()),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn late_text(late: &[LatePayment]) -> String {
    if late.is_empty() {
        return String::new();
    }
    let mut list: Vec<String> = late
        .iter()
        .take(NAMED)
        .map(|p| {
            format!(
                "{} vom {} zu Rechnung {}",
                p.amount,
                german(p.day),
                p.number
            )
        })
        .collect();
    if late.len() > NAMED {
        list.push(format!("und {} weitere", late.len() - NAMED));
    }
    format!(
        "Nach dem Speichern noch in schon gespeicherte Zeiträume gebucht: {}. In den Dateien von \
         damals fehlt das. Bitte sagen Sie es Ihrer Steuerberatung oder speichern Sie den \
         Zeitraum neu; dann verschwindet dieser Hinweis.",
        list.join("; ")
    )
}

/// First and last day of what was chosen: the year, a quarter or a month.
fn period(year: i16, index: i32) -> (Date, Date) {
    let index = i8::try_from(index).unwrap_or(0);
    let (month, months) = match index {
        1..=4 => (3 * index - 2, 3),
        5..=16 => (index - 4, 1),
        _ => (1, 12),
    };
    let from = date(year, month, 1);
    (from, from + months.months() - 1.day())
}

fn chosen_period(b: &Billing<'_>) -> (Date, Date) {
    let year = usize::try_from(b.get_export_year())
        .ok()
        .and_then(|n| b.get_export_years().row_data(n))
        .and_then(|y| y.parse().ok())
        .unwrap_or_else(|| today().year());
    period(year, b.get_export_period())
}

/// What was chosen; the message names the first field that is not a number.
fn chosen_export(b: &Billing<'_>) -> Result<LedgerExport, String> {
    let names = b.get_export_names();
    Ok(match b.get_export_kind() {
        1 => LedgerExport::Payments { names },
        2 => {
            let number = |label: &str, text: &str| {
                text.trim()
                    .parse()
                    .map_err(|_| format!("Bitte bei „{label}“ nur Ziffern eingeben."))
            };
            let mut s = DatevSettings {
                consultant: number("Beraternummer", &b.get_datev_consultant())?,
                client: number("Mandantennummer", &b.get_datev_client())?,
                with_claims: b.get_datev_mode() == 1,
                ..DatevSettings::skr03()
            };
            for (row, (label, account)) in b.get_datev_accounts().iter().zip(ACCOUNTS) {
                *account(&mut s) = number(label, &row.account)?;
            }
            LedgerExport::Datev(s)
        }
        3 => LedgerExport::Audit {
            names,
            services: b.get_export_services(),
            accounting: false,
            files: false,
        },
        _ => LedgerExport::Invoices { names },
    })
}

/// A name that fits, in the folder used last.
fn propose_file(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let (from, to) = chosen_period(&b);
    // The name depends only on the kind; incomplete numbers do not matter yet.
    let export = match b.get_export_kind() {
        2 => LedgerExport::Datev(DatevSettings::skr03()),
        _ => match chosen_export(&b) {
            Ok(export) => export,
            Err(_) => return,
        },
    };
    let current = b.get_export_path();
    let folder = Path::new(current.as_str())
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf))
        })
        .unwrap_or_default();
    let file = folder.join(export.file_name(from, to));
    b.set_export_path(file.to_string_lossy().into_owned().into());
}

fn save(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let path = b.get_export_path().trim().to_owned();
    if path.is_empty() {
        return message(ui, "Bitte eine Zieldatei angeben.", true);
    }
    let export = match chosen_export(&b) {
        Ok(export) => export,
        Err(e) => return message(ui, e, true),
    };
    let (from, to) = chosen_period(&b);
    match with_session(|s, _| s.export_ledger(from, to, &export, Path::new(&path))) {
        Some(Ok(sum)) => {
            let count = |n: usize, one: &str, many: &str| match n {
                0 => format!("keine {many}"),
                1 => format!("eine {one}"),
                n => format!("{n} {many}"),
            };
            let mut text = format!(
                "Gespeichert, {} bis {}: {} und {}.",
                german(from),
                german(to),
                count(sum.invoices, "Rechnung", "Rechnungen"),
                count(sum.payments, "Zahlung", "Zahlungen"),
            );
            if sum.settled_without_payment > 0 {
                let which = match sum.settled_without_payment {
                    1 => "Eine Rechnung ist".to_owned(),
                    n => format!("{n} Rechnungen sind"),
                };
                text = format!(
                    "{text} {which} im Zeitraum als erledigt markiert, ohne dass hier eine \
                     Zahlung steht. Bar bezahltes Geld steht in Ihrem Kassenbuch, nicht in \
                     dieser Datei."
                );
            }
            message(ui, text, false);
            show_late(ui);
        }
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use openprax_domain::Cents;
    use openprax_domain::billing::InvoiceNumber;

    use super::*;

    #[test]
    fn late_corrections_are_named() {
        assert_eq!(late_text(&[]), "");
        let late = |no| LatePayment {
            number: InvoiceNumber { year: 2026, no },
            day: date(2026, 11, 15),
            amount: Cents(-5_000),
        };
        let one = late_text(&[late(7)]);
        assert!(
            one.contains("gebucht: -50,00 € vom 15.11.2026 zu Rechnung 2026-00007. "),
            "{one}"
        );
        let many = late_text(&(1..=8).map(late).collect::<Vec<_>>());
        assert!(many.contains("2026-00005; und 3 weitere. "), "{many}");
    }

    #[test]
    fn periods() {
        for (index, from, to) in [
            (0, date(2028, 1, 1), date(2028, 12, 31)),
            (1, date(2028, 1, 1), date(2028, 3, 31)),
            (4, date(2028, 10, 1), date(2028, 12, 31)),
            (5, date(2028, 1, 1), date(2028, 1, 31)),
            (6, date(2028, 2, 1), date(2028, 2, 29)),
            (16, date(2028, 12, 1), date(2028, 12, 31)),
        ] {
            assert_eq!(period(2028, index), (from, to), "{index}");
        }
    }
}
