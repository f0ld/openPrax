//! Finds the invoices that the payments on a bank statement belong to (P4-12).
//!
//! Only what is certain is chosen beforehand: the invoice number together with
//! the right amount. Everything else is a proposal that someone has to look at.
//! Nothing is booked without a click.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use jiff::ToSpan;
use jiff::civil::Date;

use openprax_domain::billing::{InvoiceNumber, PaymentWay};
use openprax_domain::patient::search_key;
use openprax_domain::{Cents, Permission};
use openprax_store::StoreError;
use openprax_store::invoices::{
    BankBooking, Closing, HandPayment, Invoice, InvoiceFilter, InvoiceKind, NewPayment,
};
use openprax_store::retention::today;

use crate::bank_debits::BankDebits;
use crate::camt::{self, Credit};
use crate::{AppError, Session};

/// Longest text of a statement kept with a payment.
const MAX_REFERENCE: usize = 300;
/// Someone who enters a payment by hand may be some days off.
const HAND_DAYS: i32 = 7;

/// How well an entry matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    /// Number and amount are right.
    Sure,
    /// Someone has to look at it.
    Check,
    Nothing,
}

/// Share of a payment that goes to an invoice (its id).
pub type Part = (String, Cents);

/// One payment on the statement with the invoice it seems to belong to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankEntry {
    pub credit: Credit,
    pub fit: Fit,
    /// Together the amount of the payment; empty if nothing fits.
    pub parts: Vec<Part>,
    /// What to look at.
    pub note: String,
    /// The name of these invoices' patients occurs in the entry (ids).
    pub named: Vec<String>,
}

/// A statement that was read, ready to be checked and booked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BankImport {
    pub entries: Vec<BankEntry>,
    /// Those that wait for money, and those named in an entry.
    pub invoices: Vec<Invoice>,
    /// Entries that were booked before and are left out.
    pub booked: usize,
    /// Dated in the future: at weekends banks list the next working day.
    pub later: usize,
    pub debits: usize,
    /// The payments that went out, only for those who enter expenses.
    pub paid_out: Option<BankDebits>,
    pub returned: usize,
    pub foreign: usize,
    /// Equal entries in several files of the ZIP, counted once.
    pub repeated: usize,
    /// The statement is not of the account on the invoices.
    pub other_account: Option<String>,
}

/// Invoice numbers in a text.
#[derive(Debug, Default, PartialEq, Eq)]
struct Numbers {
    /// Year and five digits, as printed.
    full: HashSet<InvoiceNumber>,
    /// Without zeros („2026-1“) or without the year („00001“).
    short: HashSet<(Option<i16>, u32)>,
}

fn year(digits: &str) -> Option<i16> {
    digits.parse().ok().filter(|y| (2000..2100).contains(y))
}

fn numbers(text: &str) -> Numbers {
    let mut found = Numbers::default();
    // Banks break the text anywhere, also inside a number.
    let compact: String = text.split_whitespace().collect();
    for (text, is_compact) in [(text, false), (&compact, true)] {
        let runs: Vec<(usize, &str)> = digit_runs(text);
        // Start of digits that follow a year.
        let mut with_year = None;
        for (n, &(at, run)) in runs.iter().enumerate() {
            let mut full = |y: &str, no: &str| {
                let Some(year) = year(y) else { return };
                // Something else may follow without a space, such as a date.
                for no in [Some(no), no.get(..5)].into_iter().flatten() {
                    if let Some(no) = no.parse().ok().filter(|no| *no > 0) {
                        found.full.insert(InvoiceNumber { year, no });
                    }
                }
            };
            if run.len() >= 9 {
                full(&run[..4], &run[4..]);
            }
            if run.len() == 4
                && let Some(&(next_at, next)) = runs.get(n + 1)
            {
                let between = &text[at + run.len()..next_at];
                let separated = between.chars().count() <= 3
                    && between
                        .chars()
                        .all(|c| c.is_whitespace() || "-–—/._:".contains(c));
                if separated && next.len() >= 5 {
                    full(run, next);
                    with_year = Some(next_at);
                } else if separated && !is_compact && !between.trim().is_empty() {
                    // Not a date such as 2026-12-21.
                    let mut behind = text[next_at + next.len()..].chars();
                    let date = behind.next().is_some_and(|c| "-./".contains(c))
                        && behind.next().is_some_and(|c| c.is_ascii_digit());
                    if !date && let (Some(y), Ok(no)) = (year(run), next.parse()) {
                        found.short.insert((Some(y), no));
                    }
                }
            }
            if !is_compact
                && with_year != Some(at)
                && run.len() == 5
                && run.starts_with('0')
                && let Some(no) = run.parse().ok().filter(|no| *no > 0)
            {
                found.short.insert((None, no));
            }
        }
    }
    found
}

fn digit_runs(text: &str) -> Vec<(usize, &str)> {
    let mut runs = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_ascii_digit(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                runs.push((s, &text[s..i]));
                start = None;
            }
            _ => {}
        }
    }
    runs
}

/// Words of a name. Banks write „Mueller“ for „Müller“, so both become the same.
fn words(text: &str) -> Vec<String> {
    search_key(text)
        .replace("ae", "a")
        .replace("oe", "o")
        .replace("ue", "u")
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether the entry names the patient (surname) or the recipient (all).
fn names(text: &HashSet<String>, i: &Invoice) -> bool {
    let all = |name: &str| {
        let words = words(name);
        !words.is_empty() && words.iter().all(|w| text.contains(w))
    };
    all(i.patient_name.split(',').next().unwrap_or_default())
        || all(i.recipient.lines().next().unwrap_or_default())
}

/// Finds the invoices for the payments. `by_hand` are payments entered
/// without a statement: the money on it may be the same.
fn propose(credits: Vec<Credit>, invoices: &[Invoice], by_hand: &[HandPayment]) -> Vec<BankEntry> {
    // What is still open after the entries before.
    let mut open: HashMap<&str, Cents> =
        invoices.iter().map(|i| (i.id.as_str(), i.open())).collect();
    credits
        .into_iter()
        .map(|credit| {
            let e = propose_one(credit, invoices, &open, by_hand);
            if e.fit == Fit::Sure {
                for (id, amount) in &e.parts {
                    if let Some(open) = open.get_mut(id.as_str()) {
                        *open = *open - *amount;
                    }
                }
            }
            e
        })
        .collect()
}

/// Whether two days are at most [`HAND_DAYS`] apart.
fn near(a: Date, b: Date) -> bool {
    let days = HAND_DAYS.days();
    b >= a.saturating_sub(days) && b <= a.saturating_add(days)
}

/// What a short number such as „2026/12“ says about an invoice.
fn short_number(numbers: &Numbers, n: InvoiceNumber) -> Option<bool> {
    let with_zeros = numbers.short.contains(&(None, n.no));
    let with_year = numbers.short.contains(&(Some(n.year), n.no));
    // „Behandlung 2026/12“ is December.
    (with_zeros || with_year).then_some(with_zeros || n.no > 12)
}

/// A payment entered by hand that may be the same money: one of the parts, or
/// the whole amount on an invoice that is meant.
fn entered_by_hand<'a>(
    credit: &Credit,
    parts: &[Part],
    meant: &[&Invoice],
    by_hand: &'a [HandPayment],
) -> Option<&'a HandPayment> {
    by_hand
        .iter()
        .filter(|h| near(h.day, credit.day))
        .find(|h| {
            let part = |(id, amount): &Part| *id == h.invoice_id && *amount == h.amount;
            parts.iter().any(part)
                || h.amount == credit.amount && meant.iter().any(|i| i.id == h.invoice_id)
        })
}

/// What a payment is for if the number is missing, short or unknown.
fn by_name(
    numbers: &Numbers,
    named: &[&Invoice],
    waits: impl Fn(&Invoice) -> bool + Copy,
    fits: impl Fn(&Invoice) -> bool,
    split: impl Fn(&[&Invoice]) -> Option<Vec<Part>>,
    total: Cents,
) -> (Fit, Vec<Part>, &'static str) {
    let whole = |i: &Invoice| vec![(i.id.clone(), total)];
    let fitting: Vec<&&Invoice> = named.iter().filter(|i| fits(i)).collect();
    let short: Vec<(&&Invoice, bool)> = fitting
        .iter()
        .filter_map(|i| Some((*i, short_number(numbers, i.number)?)))
        .collect();
    if let [(i, clear)] = short.as_slice() {
        return if *clear {
            (Fit::Sure, whole(i), "Nummer, Name und Betrag passen.")
        } else {
            let note = "Name und Betrag passen. Die Nummer kann auch ein Monat sein.";
            (Fit::Check, whole(i), note)
        };
    }
    if let [i, others @ ..] = fitting.as_slice() {
        let note = if !numbers.full.is_empty() {
            "Name und Betrag passen, die genannte Rechnungsnummer gibt es hier aber nicht."
        } else if others.is_empty() {
            "Name und Betrag passen, die Nummer fehlt."
        } else {
            "Name und Betrag passen zu mehreren Rechnungen, eine klare Nummer fehlt."
        };
        return (Fit::Check, whole(i), note);
    }
    if let Some(parts) = all_of_one(named, waits).and_then(|list| split(&list)) {
        let note = "Name und Summe aller offenen Rechnungen passen, die Nummern fehlen.";
        (Fit::Check, parts, note)
    } else if named.iter().any(|i| waits(i)) {
        (Fit::Check, Vec::new(), "Der Name passt, der Betrag nicht.")
    } else {
        (Fit::Nothing, Vec::new(), "")
    }
}

fn propose_one(
    credit: Credit,
    invoices: &[Invoice],
    open: &HashMap<&str, Cents>,
    by_hand: &[HandPayment],
) -> BankEntry {
    let text = format!("{} {}", credit.payer, credit.reference);
    let numbers = numbers(&credit.reference);
    let words: HashSet<String> = words(&text).into_iter().collect();
    let total = credit.amount;
    let rest = |i: &Invoice| open[i.id.as_str()];
    let waits = |i: &Invoice| rest(i) > Cents::ZERO && i.closing.is_none();
    // With or without the costs of a reminder.
    let fits = |i: &Invoice| waits(i) && (total == rest(i) || total == rest(i) + i.charges);
    let whole = |i: &Invoice| vec![(i.id.clone(), total)];
    let split = |list: &[&Invoice]| {
        let sum = list.iter().fold(Cents::ZERO, |sum, i| sum + rest(i));
        (list.len() > 1 && list.iter().all(|i| waits(i)) && sum == total)
            .then(|| list.iter().map(|i| (i.id.clone(), rest(i))).collect())
    };

    let mut named: Vec<&Invoice> = invoices.iter().filter(|i| names(&words, i)).collect();
    named.sort_by_key(|i| (i.due(), i.number));
    let full: Vec<&Invoice> = invoices
        .iter()
        .filter(|i| numbers.full.contains(&i.number))
        .collect();

    let (mut fit, parts, mut note) = if let Some(parts) = split(&full) {
        (Fit::Sure, parts, "Nummern und Summe passen.".to_owned())
    } else if let [i] = full.as_slice() {
        let (rest, n) = (rest(i), i.number);
        if fits(i) {
            (Fit::Sure, whole(i), "Nummer und Betrag passen.".to_owned())
        } else if i.cancelled_by.is_some() {
            (Fit::Check, whole(i), format!("{n} ist storniert."))
        } else if let Some(closing) = &i.closing {
            // Paid in cash, for example: then this money has to go back.
            let how = match closing {
                Closing::Settled => "erledigt",
                Closing::Waived(_) => "erlassen",
            };
            let note = format!("{n} ist schon als {how} markiert.");
            (Fit::Check, whole(i), note)
        } else if rest <= Cents::ZERO {
            (Fit::Check, whole(i), format!("{n} ist schon bezahlt."))
        } else if total < rest {
            let note = format!("Teilzahlung: Auf {n} sind {rest} offen.");
            (Fit::Check, whole(i), note)
        } else {
            let note = format!("Zu viel: Auf {n} sind nur {rest} offen.");
            (Fit::Check, whole(i), note)
        }
    } else if !full.is_empty() {
        let note = if full.iter().all(|i| waits(i)) {
            "Nennt mehrere Rechnungen, die Summe passt aber nicht."
        } else {
            "Nennt mehrere Rechnungen, die nicht alle offen sind."
        };
        (Fit::Check, Vec::new(), note.to_owned())
    } else {
        let (fit, parts, note) = by_name(&numbers, &named, waits, fits, split, total);
        (fit, parts, note.to_owned())
    };
    // Only what the number says, if there is one.
    let meant = if full.is_empty() { &named } else { &full };
    if let Some(h) = entered_by_hand(&credit, &parts, meant, by_hand) {
        fit = Fit::Check;
        let on = invoices.iter().find(|i| i.id == h.invoice_id);
        let on = on.map_or(String::new(), |i| format!(" auf {}", i.number));
        note = format!(
            "Vielleicht schon von Hand erfasst: {} am {}{on}. {note}",
            h.amount,
            h.day.strftime("%d.%m.%Y")
        );
    }
    if credit.booked > Cents::ZERO {
        note = format!(
            "Rest einer Zahlung, {} sind schon gebucht. {note}",
            credit.booked
        );
    }
    note.truncate(note.trim_end().len());
    let named = named.iter().map(|i| i.id.clone()).collect();
    BankEntry {
        credit,
        fit,
        parts,
        note,
        named,
    }
}

/// All that wait for money, if they are of the same patient.
fn all_of_one<'a>(
    list: &[&'a Invoice],
    waits: impl Fn(&Invoice) -> bool,
) -> Option<Vec<&'a Invoice>> {
    let list: Vec<&Invoice> = list.iter().copied().filter(|i| waits(i)).collect();
    let first = list.first()?.patient_id;
    list.iter().all(|i| i.patient_id == first).then_some(list)
}

/// What is kept of the entry with the payment.
fn reference(c: &Credit) -> String {
    let text = match (c.payer.as_str(), c.reference.as_str()) {
        ("", text) | (text, "") => text.to_owned(),
        (payer, text) => format!("{payer}: {text}"),
    };
    match text.char_indices().nth(MAX_REFERENCE) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

impl Session {
    /// Reads a bank statement (CAMT) and proposes which invoices were paid.
    /// The file itself is not kept: it lists all payments of the practice.
    pub fn read_bank_statement(&self, file: &Path) -> Result<BankImport, AppError> {
        self.require(Permission::Billing)?;
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .and_then(|f| f.take(camt::MAX_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|source| StoreError::Io {
                path: file.to_owned(),
                source,
            })?;
        let statement = camt::read_statement(&bytes)?;

        let mut credits = Vec::new();
        let (mut booked, mut later) = (0, 0);
        for c in statement.credits {
            let before = self.store.booked_of_bank_entry(&c.key)?;
            if before >= c.amount {
                booked += 1;
            } else if c.day > today() {
                later += 1;
            } else {
                // One part of it may have been taken back.
                credits.push(Credit {
                    amount: c.amount - before,
                    booked: before,
                    ..c
                });
            }
        }
        let mut invoices = self.store.invoices(&InvoiceFilter {
            only_open: true,
            ..Default::default()
        })?;
        // Also those that are paid, so that a second payment is noticed.
        let mentioned: HashSet<InvoiceNumber> = credits
            .iter()
            .flat_map(|c| numbers(&c.reference).full)
            .collect();
        for n in mentioned {
            if invoices.iter().all(|i| i.number != n)
                && let Some(i) = self.store.invoice_by_number(n)?
                && i.kind == InvoiceKind::Invoice
            {
                invoices.push(i);
            }
        }
        let by_hand = self.payments_by_hand(&credits)?;
        for h in &by_hand {
            if credits
                .iter()
                .any(|c| c.amount == h.amount && near(h.day, c.day))
                && invoices.iter().all(|i| i.id != h.invoice_id)
                && let Some(i) = self.store.invoice(&h.invoice_id)?
            {
                invoices.push(i);
            }
        }
        invoices.sort_by_key(|i| (i.due(), i.number));

        let own: String = self.billing_settings()?.iban.split_whitespace().collect();
        let other_account = statement
            .accounts
            .iter()
            .all(|a| *a != own)
            .then(|| statement.accounts.first().cloned())
            .flatten()
            .filter(|_| !own.is_empty());
        Ok(BankImport {
            entries: propose(credits, &invoices, &by_hand),
            invoices,
            booked,
            later,
            debits: statement.debits,
            paid_out: self.bank_debits(statement.paid_out)?,
            returned: statement.returned,
            foreign: statement.foreign,
            repeated: statement.repeated,
            other_account,
        })
    }

    /// Payments entered by hand around the days of the statement.
    fn payments_by_hand(&self, credits: &[Credit]) -> Result<Vec<HandPayment>, AppError> {
        let days = || credits.iter().map(|c| c.day);
        let (Some(first), Some(last)) = (days().min(), days().max()) else {
            return Ok(Vec::new());
        };
        let more = HAND_DAYS.days();
        Ok(self
            .store
            .hand_payments(first.saturating_sub(more), last.saturating_add(more))?)
    }

    /// Books payments from a statement on invoices: all or none.
    pub fn book_bank_entries(&mut self, entries: &[(Credit, Vec<Part>)]) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let bookings: Vec<BankBooking> = entries
            .iter()
            .map(|(c, parts)| {
                let parts = parts.iter().map(|(invoice, amount)| {
                    let payment = NewPayment {
                        day: c.day,
                        amount: *amount,
                        way: PaymentWay::Transfer,
                        reference: reference(c),
                        bank_key: c.key.clone(),
                    };
                    (invoice.clone(), payment)
                });
                BankBooking {
                    key: c.key.clone(),
                    booked: c.booked,
                    parts: parts.collect(),
                }
            })
            .collect();
        let me = self.me();
        Ok(self.store.add_payments(me, &bookings)?)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{Date, date};
    use openprax_domain::PatientId;

    use super::*;

    const DAY: Date = date(2026, 12, 21);

    fn n(year: i16, no: u32) -> InvoiceNumber {
        InvoiceNumber { year, no }
    }

    #[test]
    fn numbers_as_people_write_them() {
        for text in [
            "Rechnung 2026-00001",
            "RG.NR.2026-00001 VOM 01.12.2026",
            "2026-00 001",
            "20 26-00001",
            "2026/00001",
            "2026 - 00001",
            "2026 00001",
            "RE202600001",
            "2026–00001",
            "1 2026-00001",
            "2026-0000121.12.2026",
            "2026-00001 21.12.2026",
        ] {
            assert!(numbers(text).full.contains(&n(2026, 1)), "{text}");
        }
        for (text, short) in [
            ("Rg 2026-1", (Some(2026), 1)),
            ("2026/12 Danke", (Some(2026), 12)),
            ("Rechnung 00017", (None, 17)),
        ] {
            let found = numbers(text);
            assert!(found.short.contains(&short), "{text}");
            assert!(found.full.is_empty(), "{text}");
        }
        for text in [
            "Behandlung 2026-12-21",
            "vom 21.12.2026",
            "Dezember 2026",
            "Kunde 12345, 12345 Musterstadt",
            "1999-00001",
            "2026-00000",
            "",
            "ä2026ö-ü",
        ] {
            assert_eq!(numbers(text), Numbers::default(), "{text}");
        }
        assert_eq!(
            numbers("2026-00001, 2026-00002").full,
            HashSet::from([n(2026, 1), n(2026, 2)])
        );
    }

    fn invoice(no: u32, name: &str, gross: i64) -> Invoice {
        Invoice {
            id: format!("i{no}"),
            patient_id: PatientId::new(),
            patient_name: name.into(),
            number: n(2026, no),
            kind: InvoiceKind::Invoice,
            cancels: None,
            cancelled_by: None,
            issued_on: date(2026, 12, 1),
            due_on: date(2026, 12, 15),
            recipient: name
                .split(", ")
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" "),
            net: Cents(gross),
            tax: Cents::ZERO,
            gross: Cents(gross),
            paid: Cents::ZERO,
            closing: None,
            reminder: None,
            charges: Cents::ZERO,
            pdf: openprax_store::attachments::ContentHash::of(b""),
        }
    }

    fn credit(amount: i64, payer: &str, reference: &str) -> Credit {
        Credit {
            day: DAY,
            amount: Cents(amount),
            payer: payer.into(),
            reference: reference.into(),
            key: format!("{amount}{payer}{reference}"),
            booked: Cents::ZERO,
        }
    }

    /// Fit, invoices with amounts, note.
    fn one(c: Credit, invoices: &[Invoice]) -> (Fit, Vec<(String, i64)>, String) {
        let mut e = propose(vec![c], invoices, &[]);
        assert_eq!(e.len(), 1);
        let e = e.remove(0);
        let parts: Vec<_> = e.parts.into_iter().map(|(id, a)| (id, a.0)).collect();
        if !parts.is_empty() {
            let sum: i64 = parts.iter().map(|p| p.1).sum();
            assert_eq!(sum, e.credit.amount.0, "nothing is lost");
        }
        (e.fit, parts, e.note)
    }

    fn part(id: &str, amount: i64) -> (String, i64) {
        (id.into(), amount)
    }

    #[test]
    fn only_number_and_amount_together_are_sure() {
        let list = [
            invoice(1, "Müller, Anna", 8900),
            invoice(20, "Weiß, Tom", 8900),
            invoice(3, "Müller, Anna", 4000),
        ];
        let (fit, parts, _) = one(credit(8900, "Unbekannt", "2026-00001"), &list);
        assert_eq!((fit, parts), (Fit::Sure, vec![part("i1", 8900)]));

        // Another amount
        let (fit, parts, note) = one(credit(5000, "Anna Mueller", "2026-00001"), &list);
        assert_eq!((fit, parts), (Fit::Check, vec![part("i1", 5000)]));
        assert!(note.starts_with("Teilzahlung"), "{note}");
        let (fit, _, note) = one(credit(9000, "Anna Mueller", "2026-00001"), &list);
        assert_eq!(fit, Fit::Check);
        assert!(note.starts_with("Zu viel"), "{note}");

        // Without a number: the name in the bank's spelling
        let (fit, parts, note) = one(credit(8900, "ANNA MUELLER", "Danke"), &list);
        assert_eq!((fit, parts), (Fit::Check, vec![part("i1", 8900)]));
        assert!(note.contains("Nummer fehlt"), "{note}");
        // … or in the reference, if someone else pays
        let (_, parts, _) = one(credit(8900, "Kasse", "Behandlung Tom Weiss"), &list);
        assert_eq!(parts, [part("i20", 8900)]);
        // Short number: sure only with the name
        let (fit, parts, _) = one(credit(8900, "Weiss, Tom", "RG 2026-20"), &list);
        assert_eq!((fit, parts), (Fit::Sure, vec![part("i20", 8900)]));
        let (fit, parts, _) = one(credit(8900, "Unbekannt", "RG 2026-20"), &list);
        assert_eq!((fit, parts), (Fit::Nothing, vec![]));

        // A number from another program is not one of last year's.
        let (fit, parts, note) = one(credit(8900, "Anna Müller", "Rg. 2025-00001"), &list);
        assert_eq!((fit, parts), (Fit::Check, vec![part("i1", 8900)]));
        assert!(note.contains("gibt es hier"), "{note}");

        // Only the amount, or only the name
        assert_eq!(one(credit(8900, "Finanzamt", ""), &list).0, Fit::Nothing);
        let (fit, parts, note) = one(credit(100, "Anna Müller", ""), &list);
        assert_eq!((fit, parts), (Fit::Check, vec![]));
        assert!(note.contains("Betrag nicht"), "{note}");
    }

    #[test]
    fn one_payment_for_several_invoices() {
        let mut list = [
            invoice(1, "Müller, Anna", 8900),
            invoice(2, "Weiß, Tom", 8900),
            invoice(3, "Müller, Anna", 4000),
        ];
        list[2].patient_id = list[0].patient_id;
        let both = vec![part("i1", 8900), part("i3", 4000)];
        let (fit, parts, _) = one(credit(12900, "", "2026-00001 + 2026-00003"), &list);
        assert_eq!((fit, parts), (Fit::Sure, both.clone()));
        let (fit, parts, note) = one(credit(12000, "", "2026-00001, 2026-00003"), &list);
        assert_eq!((fit, parts), (Fit::Check, vec![]));
        assert!(note.contains("Summe"), "{note}");
        // All open ones of a patient, without numbers
        let (fit, parts, _) = one(credit(12900, "Anna Mueller", "Behandlungen"), &list);
        assert_eq!((fit, parts), (Fit::Check, both));
    }

    #[test]
    fn a_second_payment_is_not_sure() {
        let list = [invoice(1, "Müller, Anna", 8900)];
        let pay = || credit(8900, "Anna Mueller", "2026-00001");
        let e = propose(vec![pay(), pay()], &list, &[]);
        assert_eq!((e[0].fit, e[1].fit), (Fit::Sure, Fit::Check));
        assert!(e[1].note.contains("schon bezahlt"), "{}", e[1].note);

        let mut gone = invoice(1, "Müller, Anna", 8900);
        gone.cancelled_by = Some(n(2026, 2));
        let (fit, _, note) = one(pay(), &[gone]);
        assert_eq!(fit, Fit::Check);
        assert!(note.contains("storniert"), "{note}");
    }

    /// An instalment was entered by hand; the rest happens to be as much.
    #[test]
    fn a_payment_entered_by_hand_is_not_booked_again() {
        let mut half = invoice(1, "Müller, Anna", 16000);
        half.paid = Cents(8000);
        let by_hand = |id: &str, day| HandPayment {
            invoice_id: id.into(),
            day,
            amount: Cents(8000),
        };
        let look = |c: Credit, list: &[Invoice], h: HandPayment| {
            let mut e = propose(vec![c], list, &[h]);
            (e[0].fit, std::mem::take(&mut e[0].note))
        };
        let list = [half, invoice(20, "Müller, Anna", 8000)];
        let named = || credit(8000, "Anna Mueller", "Rechnung 2026-00001 Rate 1");
        for day in [DAY, date(2026, 12, 14), date(2026, 12, 28)] {
            let (fit, note) = look(named(), &list, by_hand("i1", day));
            assert_eq!(fit, Fit::Check, "{day}");
            assert!(note.contains("von Hand erfasst: 80,00 €"), "{note}");
            assert!(note.contains("auf 2026-00001"), "{note}");
        }
        // Another month, or an invoice the payer does not mean.
        assert_eq!(
            look(named(), &list, by_hand("i1", date(2026, 11, 21))).0,
            Fit::Sure
        );
        assert_eq!(look(named(), &list, by_hand("i20", DAY)).0, Fit::Sure);

        // Without a number, and nothing is open any more.
        let mut paid = invoice(2, "Weiß, Tom", 8000);
        paid.paid = Cents(8000);
        let c = credit(8000, "Tom Weiss", "Danke");
        let (fit, note) = look(c, &[paid], by_hand("i2", DAY));
        assert_eq!(fit, Fit::Check);
        assert!(note.ends_with("auf 2026-00002."), "{note}");
    }

    /// „Behandlung 2026/12“ from Anna is not Ben's twelfth invoice.
    #[test]
    fn a_month_is_not_an_invoice_number() {
        let list = [
            invoice(12, "Müller, Ben", 8000),
            invoice(30, "Müller, Anna", 8000),
        ];
        let c = || credit(8000, "Mueller", "Behandlung 2026/12");
        let (fit, _, note) = one(c(), &list);
        assert_eq!(fit, Fit::Check);
        assert!(note.contains("Monat"), "{note}");
        let (fit, _, _) = one(c(), &list[..1]);
        assert_eq!(fit, Fit::Check, "also if only one fits");
        let (fit, _, _) = one(credit(8000, "Mueller", "Rechnung 00012"), &list);
        assert_eq!(fit, Fit::Sure);
    }

    /// Paid in cash and marked as settled, then transferred as well.
    #[test]
    fn a_settled_invoice_is_not_sure() {
        for (closing, word) in [
            (Closing::Settled, "erledigt"),
            (Closing::Waived("Kulanz".into()), "erlassen"),
        ] {
            let mut i = invoice(1, "Müller, Anna", 8900);
            i.closing = Some(closing);
            let (fit, _, note) = one(credit(8900, "", "2026-00001"), std::slice::from_ref(&i));
            assert_eq!(fit, Fit::Check);
            assert!(note.contains(word), "{note}");
            let two = [i, invoice(2, "Müller, Anna", 1000)];
            let (fit, _, note) = one(credit(9900, "", "2026-00001, 2026-00002"), &two);
            assert_eq!(fit, Fit::Check);
            assert!(note.contains("nicht alle offen"), "{note}");
        }
    }

    #[test]
    fn costs_of_a_reminder_may_be_included() {
        let mut i = invoice(1, "Müller, Anna", 8900);
        i.charges = Cents(250);
        for amount in [8900, 9150] {
            let (fit, parts, _) = one(credit(amount, "", "2026-00001"), &[i.clone()]);
            assert_eq!((fit, parts), (Fit::Sure, vec![part("i1", amount)]));
        }
    }

    #[test]
    fn the_reference_kept_is_short() {
        assert_eq!(reference(&credit(1, "A", "b")), "A: b");
        assert_eq!(reference(&credit(1, "", "b")), "b");
        assert_eq!(reference(&credit(1, "A", "")), "A");
        let long = reference(&credit(1, "Ä", &"ö".repeat(500)));
        assert_eq!(long.chars().count(), MAX_REFERENCE + 1);
    }
}
