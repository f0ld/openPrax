//! What a bank statement says beyond the payments of invoices (P7-15): money
//! that went out, and other income. Each is booked by itself in the form of the
//! accounting, which leads back here.
//!
//! A mixed account shows private life. So the list is only on the screen, and
//! nothing of an entry is stored before somebody books it (A-52).

use openprax_app::{BankDebit, BankDebits};
use openprax_catalogs::euer;
use slint::{ComponentHandle, SharedString};

use crate::booking_input::category_label;
use crate::form_ui::{self, Payment};
use crate::services_ui::german;
use crate::{AppWindow, Books, DebitRow, accounting_ui, billing_ui};

fn row(d: &BankDebit) -> DebitRow {
    let e = &d.debit;
    let mut notes = Vec::new();
    if let Some(number) = d.maybe_booked {
        notes.push(format!(
            "Die Buchung {number} hat den gleichen Betrag und fast den gleichen Tag. Vielleicht \
             ist diese Zahlung schon gebucht."
        ));
    }
    if let Some((_, number)) = &d.receipt {
        notes.push(format!("Beleg {number} passt dazu."));
    }
    let last = d.like.as_ref().and_then(|b| b.data.lines.first());
    if let Some(c) = last.and_then(|l| euer::category(&l.category)) {
        notes.push(format!(
            "Zuletzt gebucht als „{}“.",
            category_label(c, false)
        ));
    }
    DebitRow {
        payee: if e.payee.is_empty() {
            "Ohne Namen".into()
        } else {
            e.payee.as_str().into()
        },
        amount: e.amount.to_string().into(),
        info: if e.reference.is_empty() {
            german(e.day)
        } else {
            format!("{} · {}", german(e.day), e.reference)
        }
        .into(),
        note: notes.join(" ").into(),
        check: d.maybe_booked.is_some(),
    }
}

pub fn rows(debits: &BankDebits) -> Vec<DebitRow> {
    debits.entries.iter().map(row).collect()
}

pub fn summary(debits: &BankDebits) -> String {
    let mut text = match debits.entries.len() {
        0 => "Keine neuen Abbuchungen.".to_owned(),
        1 => "1 Abbuchung.".to_owned(),
        n => format!("{n} Abbuchungen."),
    };
    let left_out: Vec<String> = [
        (debits.booked, "schon gebucht"),
        (debits.left_out, "in fremder Währung oder ohne Buchungstag"),
        (debits.repeated, "in mehreren Dateien gleich"),
        (debits.later, "mit Buchungstag in der Zukunft"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    if !left_out.is_empty() {
        text = format!("{text} Ausgelassen: {}.", left_out.join(", "));
    }
    text
}

/// Opens the form for a payment of the statement.
pub fn open(ui: &AppWindow, payment: &Payment) {
    if !ui.global::<Books>().get_allowed() {
        return;
    }
    accounting_ui::load(ui, "receipts");
    form_ui::open_for_payment(ui, payment);
}

pub fn book(ui: &AppWindow, i: i32) {
    let debit = billing_ui::with_statement(|import| {
        let i = usize::try_from(i).ok()?;
        import.paid_out.as_ref()?.entries.get(i).cloned()
    });
    if let Some(d) = debit {
        open(
            ui,
            &Payment {
                day: d.debit.day,
                entry: d.debit.entry_ref(),
                receipt: d.receipt.map(|(id, _)| id),
            },
        );
    }
}

/// Back to the statement, which is read again: what was booked is gone from it.
pub fn back(ui: &AppWindow, said: impl Into<SharedString>) {
    accounting_ui::with_state(|a| a.payment = None);
    let side = ui.global::<crate::Billing>().get_bank_side();
    ui.global::<crate::Billing>().invoke_load("bank".into());
    ui.global::<crate::Billing>().set_bank_side(side);
    billing_ui::said_after_reading(ui, &said.into());
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_app::camt::Debit;
    use openprax_domain::Cents;
    use openprax_domain::accounting::ReceiptNumber;
    use openprax_domain::booking::BookingNumber;

    use super::*;

    fn debit(payee: &str, reference: &str) -> BankDebit {
        BankDebit {
            debit: Debit {
                day: date(2026, 5, 4),
                amount: Cents(80_000),
                payee: payee.into(),
                reference: reference.into(),
                key: "k".into(),
            },
            receipt: None,
            like: None,
            maybe_booked: None,
        }
    }

    #[test]
    fn a_row_says_what_may_help() {
        let plain = row(&debit("", ""));
        assert_eq!(
            (plain.payee.as_str(), plain.info.as_str()),
            ("Ohne Namen", "04.05.2026")
        );
        assert!(plain.note.is_empty() && !plain.check);
        let mut d = debit("Vermietung Beispiel", "Miete Mai");
        d.maybe_booked = Some(BookingNumber { year: 2026, no: 7 });
        d.receipt = Some(("id".into(), ReceiptNumber { year: 2026, no: 3 }));
        let r = row(&d);
        assert_eq!(r.info, "04.05.2026 · Miete Mai");
        assert!(r.check);
        assert!(r.note.starts_with("Die Buchung 2026/0007"), "{}", r.note);
        assert!(r.note.ends_with("Beleg B2026-0003 passt dazu."));
    }

    #[test]
    fn a_summary_names_what_is_missing() {
        let mut all = BankDebits::default();
        assert_eq!(summary(&all), "Keine neuen Abbuchungen.");
        all.entries = vec![debit("A", ""), debit("B", "")];
        all.booked = 3;
        all.later = 1;
        assert_eq!(
            summary(&all),
            "2 Abbuchungen. Ausgelassen: 3 schon gebucht, 1 mit Buchungstag in der Zukunft."
        );
    }
}
