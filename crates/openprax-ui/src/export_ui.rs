//! The tab „Für die Steuer“ (P4-14 to P4-16).

use std::collections::BTreeMap;
use std::path::Path;

use jiff::ToSpan;
use jiff::civil::{Date, date};
use openprax_app::{
    AppError, DatevSettings, LatePayment, LedgerExport, Session, StoredBooking, expense_accounts,
    today,
};
use openprax_domain::Permission;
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

/// The accounts for the bookings of the accounting.
#[derive(Default)]
pub struct BookAccounts {
    /// Those with a row, in their order.
    shown: Vec<&'static str>,
    /// What was typed or used last time, by key.
    numbers: BTreeMap<String, String>,
}

pub fn on_unlocked(ui: &AppWindow, s: &Session) {
    let owner = s.user().role.allows(Permission::Accounting);
    ui.global::<Billing>().set_export_owner(owner);
}

pub fn setup(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let weak = ui.as_weak();
    b.on_export_changed(move || {
        let ui = weak.unwrap();
        message(&ui, "", false);
        propose_file(&ui);
        show_book_accounts(&ui);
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
    b.set_export_owner(false);
    b.set_export_books(true);
    b.set_export_files(false);
    b.set_datev_books(false);
    b.set_datev_book_accounts(model(Vec::new()));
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

/// Keeps what was typed when the rows change.
fn take_typed(b: &Billing<'_>) {
    let rows: Vec<AccountRow> = b.get_datev_book_accounts().iter().collect();
    with_session(|_, a| {
        for (key, row) in a.export.shown.iter().zip(rows) {
            let number = row.account.trim();
            if number.is_empty() {
                a.export.numbers.remove(*key);
            } else {
                a.export
                    .numbers
                    .insert((*key).to_owned(), number.to_owned());
            }
        }
    });
}

fn with_books(b: &Billing<'_>) -> bool {
    b.get_export_owner() && b.get_export_kind() == 2 && b.get_datev_books()
}

/// A row for every account that the period needs, and for those known: all
/// of them must have the same number of digits.
fn show_book_accounts(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    take_typed(&b);
    let (from, to) = chosen_period(&b);
    let needed = if with_books(&b) {
        with_session(|s, _| s.needed_accounts(from, to))
    } else {
        Some(Ok(Vec::new()))
    };
    let needed = match needed {
        Some(Ok(needed)) => needed,
        Some(Err(e)) => return message(ui, e.to_string(), true),
        None => return,
    };
    let shown = with_books(&b);
    let rows = with_session(|_, a| {
        let numbers = &a.export.numbers;
        let rows: Vec<(&str, AccountRow)> = expense_accounts()
            .filter(|(key, _)| {
                shown && (numbers.contains_key(*key) || needed.iter().any(|(n, _)| n == key))
            })
            .map(|(key, label)| {
                let account = numbers.get(key).cloned().unwrap_or_default().into();
                let label = label.into();
                (key, AccountRow { label, account })
            })
            .collect();
        a.export.shown = rows.iter().map(|(key, _)| *key).collect();
        rows.into_iter().map(|(_, row)| row).collect()
    });
    b.set_datev_book_accounts(model(rows.unwrap_or_default()));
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
    let numbers = settings.accounts.iter();
    let numbers = numbers.map(|(key, n)| (key.clone(), n.to_string()));
    let books = BookAccounts {
        shown: Vec::new(),
        numbers: numbers.collect(),
    };
    with_session(|_, a| a.export = books);
    b.set_datev_book_accounts(model(Vec::new()));
    b.set_datev_books(b.get_export_owner() && settings.expenses);
    show_accounts(ui, settings);
    propose_file(ui);
    show_book_accounts(ui);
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
    let books = b.get_export_kind() == 2 && b.get_export_owner();
    let late = with_session(|s, _| {
        let books = if books {
            s.late_bookings()?
        } else {
            Vec::new()
        };
        Ok::<_, AppError>((s.late_payments(&what)?, books))
    });
    match late {
        Some(Ok((late, books))) => b.set_export_late(late_text(&late, &books).into()),
        Some(Err(e)) => message(ui, e.to_string(), true),
        None => {}
    }
}

fn late_text(late: &[LatePayment], books: &[StoredBooking]) -> String {
    let paid = late.iter().map(|p| {
        let day = german(p.day);
        format!("{} vom {day} zu Rechnung {}", p.amount, p.number)
    });
    let booked = books.iter().map(|b| {
        let day = german(b.data.day);
        format!("{} vom {day}, Buchung {}", b.gross, b.number)
    });
    let all = late.len() + books.len();
    if all == 0 {
        return String::new();
    }
    let mut list: Vec<String> = paid.chain(booked).take(NAMED).collect();
    if all > NAMED {
        list.push(format!("und {} weitere", all - NAMED));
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
            s.expenses = with_books(b);
            take_typed(b);
            let numbers = with_session(|_, a| a.export.numbers.clone()).unwrap_or_default();
            for (key, label) in expense_accounts() {
                match numbers.get(key).map(|n| number(label, n)) {
                    Some(Ok(n)) => {
                        s.accounts.insert(key.to_owned(), n);
                    }
                    Some(Err(e)) if s.expenses => return Err(e),
                    _ => {}
                }
            }
            LedgerExport::Datev(s)
        }
        3 => LedgerExport::Audit {
            names,
            services: b.get_export_services(),
            accounting: b.get_export_owner() && b.get_export_books(),
            files: b.get_export_owner() && b.get_export_books() && b.get_export_files(),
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
    let books = match &export {
        LedgerExport::Datev(s) => s.expenses,
        LedgerExport::Audit { accounting, .. } => *accounting,
        _ => false,
    };
    let (from, to) = chosen_period(&b);
    match with_session(|s, _| s.export_ledger(from, to, &export, Path::new(&path))) {
        Some(Ok(sum)) => {
            let count = |n: usize, one: &str, many: &str| match n {
                0 => format!("keine {many}"),
                1 => format!("eine {one}"),
                n => format!("{n} {many}"),
            };
            let invoices = count(sum.invoices, "Rechnung", "Rechnungen");
            let payments = count(sum.payments, "Zahlung", "Zahlungen");
            let what = if books {
                let bookings = count(sum.bookings, "Buchung", "Buchungen");
                format!("{invoices}, {payments} und {bookings} der Buchhaltung")
            } else {
                format!("{invoices} und {payments}")
            };
            let mut text = format!("Gespeichert, {} bis {}: {what}.", german(from), german(to));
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
        assert_eq!(late_text(&[], &[]), "");
        let late = |no| LatePayment {
            number: InvoiceNumber { year: 2026, no },
            day: date(2026, 11, 15),
            amount: Cents(-5_000),
        };
        let one = late_text(&[late(7)], &[]);
        assert!(
            one.contains("gebucht: -50,00 € vom 15.11.2026 zu Rechnung 2026-00007. "),
            "{one}"
        );
        let many = late_text(&(1..=8).map(late).collect::<Vec<_>>(), &[]);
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
