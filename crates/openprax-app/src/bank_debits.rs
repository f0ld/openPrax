//! What went out on a bank statement, ready to be booked as an expense
//! (P7-15).
//!
//! A mixed account shows private life. So a debit is stored only when somebody
//! books it, and everything here is a question to the database, not a rule
//! that is remembered (A-52). Nothing is booked without a click.

use std::cmp::Reverse;

use jiff::ToSpan;
use openprax_domain::accounting::{ReceiptKind, ReceiptNumber};
use openprax_domain::booking::{BankEntryRef, BookingNumber};
use openprax_domain::patient::search_key;
use openprax_domain::{Cents, Permission};
use openprax_store::bookings::StoredBooking;
use openprax_store::receipts::ReceiptFilter;
use openprax_store::retention::today;

use crate::camt::{Credit, Debit, PaidOut};
use crate::einvoice::{DocumentKind, EInvoice};
use crate::{AppError, Session};

/// So long before the payment a bill may have been written if only the amount
/// is the same.
const BILL_DAYS: i32 = 30;
/// Somebody who entered the payment by hand may be some days off.
const HAND_DAYS: i32 = 7;
/// Bills that are opened to look for the amount, the newest first.
const MAX_BILLS: usize = 200;
/// Words of a name that say nothing about who it is.
const COMMON: [&str; 14] = [
    "gmbh",
    "mbh",
    "gesellschaft",
    "firma",
    "deutschland",
    "germany",
    "international",
    "service",
    "services",
    "praxis",
    "stadt",
    "bank",
    "sagt",
    "danke",
];

/// One payment that is not booked yet, with what may help to book it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankDebit {
    pub debit: Debit,
    /// A bill that waits for its booking and seems to belong to it.
    pub receipt: Option<(String, ReceiptNumber)>,
    /// The last booking for this name: its category is the proposal.
    pub like: Option<StoredBooking>,
    /// A booking of this amount around this day that somebody entered without
    /// the statement. It may be the same payment.
    pub maybe_booked: Option<BookingNumber>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BankDebits {
    pub entries: Vec<BankDebit>,
    /// Booked before and left out.
    pub booked: usize,
    /// Dated in the future.
    pub later: usize,
    /// Not in euros, or without a day.
    pub left_out: usize,
    pub repeated: usize,
}

impl Debit {
    /// What the booking keeps of the entry.
    #[must_use]
    pub fn entry_ref(&self) -> BankEntryRef {
        BankEntryRef {
            key: self.key.clone(),
            amount: self.amount,
            name: self.payee.clone(),
            reference: self.reference.clone(),
        }
    }
}

impl Credit {
    /// For money that is not for an invoice: other income, or an expense that
    /// comes back. `None` if a part of it is booked on an invoice, because a
    /// booking takes the whole.
    #[must_use]
    pub fn entry_ref(&self) -> Option<BankEntryRef> {
        (self.booked == Cents::ZERO).then(|| BankEntryRef {
            key: self.key.clone(),
            amount: Cents(-self.amount.0),
            name: self.payer.clone(),
            reference: self.reference.clone(),
        })
    }
}

/// Whether two names share a word that names somebody.
fn same_name(a: &str, b: &str) -> bool {
    let words = |s: &str| -> Vec<String> {
        search_key(s)
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 3 && !COMMON.contains(w))
            .map(str::to_owned)
            .collect()
    };
    let b = words(b);
    words(a).iter().any(|w| b.contains(w))
}

/// Whether the number of the bill stands in the text of the payment. Banks
/// break lines anywhere, so only letters and digits count.
fn names_number(reference: &str, number: &str) -> bool {
    let plain = |s: &str| -> String {
        let letters = s.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect()
    };
    let number = plain(number);
    number.len() > 3 && plain(reference).contains(&number)
}

/// How well a bill fits a payment, better is greater; `None` if it does not.
fn fit(debit: &Debit, bill: &EInvoice) -> Option<(u8, Reverse<i32>)> {
    let asks_money = bill.kind == DocumentKind::Invoice && bill.currency == "EUR";
    if !asks_money || bill.payable != debit.amount {
        return None;
    }
    let days = (debit.day - bill.issued_on).get_days();
    let reason = if [&bill.number, &bill.payment_reference]
        .iter()
        .any(|n| names_number(&debit.reference, n))
    {
        3
    } else if same_name(&debit.payee, &bill.seller) {
        2
    } else if (0..=BILL_DAYS).contains(&days) {
        1
    } else {
        return None;
    };
    Some((reason, Reverse(days.abs())))
}

/// For each payment the index of its bill. A bill is proposed once, and not at
/// all if another one fits as well.
fn match_bills(debits: &[&Debit], bills: &[&EInvoice]) -> Vec<Option<usize>> {
    let best: Vec<_> = debits
        .iter()
        .map(|d| {
            let mut fits: Vec<_> = bills
                .iter()
                .enumerate()
                .filter_map(|(i, b)| Some((fit(d, b)?, i)))
                .collect();
            fits.sort_by_key(|(how, _)| Reverse(*how));
            match fits.as_slice() {
                [(a, _), (b, _), ..] if a == b => None,
                [first, ..] => Some(*first),
                [] => None,
            }
        })
        .collect();
    best.iter()
        .enumerate()
        .map(|(at, mine)| {
            let (how, bill) = (*mine)?;
            let better = best.iter().enumerate().any(|(other, theirs)| {
                other != at && theirs.is_some_and(|(h, b)| b == bill && h >= how)
            });
            (!better).then_some(bill)
        })
        .collect()
}

impl Session {
    /// What can be said about the payments that went out. Nothing for those
    /// who do not enter expenses: they only learn how many there are.
    pub(crate) fn bank_debits(&self, paid_out: PaidOut) -> Result<Option<BankDebits>, AppError> {
        if !self.user().role.allows(Permission::RecordExpenses) {
            return Ok(None);
        }
        let mut found = BankDebits {
            left_out: paid_out.left_out,
            repeated: paid_out.repeated,
            ..BankDebits::default()
        };
        let mut open = Vec::new();
        for debit in paid_out.entries {
            if self.store.booked_of_bank_entry(&debit.key)? != Cents::ZERO {
                found.booked += 1;
            } else if debit.day > today() {
                found.later += 1;
            } else {
                open.push(debit);
            }
        }
        let bills = if open.is_empty() {
            Vec::new()
        } else {
            self.waiting_bills()?
        };
        let receipts = match_bills(
            &open.iter().collect::<Vec<_>>(),
            &bills.iter().map(|(_, _, bill)| bill).collect::<Vec<_>>(),
        );
        for (debit, receipt) in open.into_iter().zip(receipts) {
            let like = if debit.payee.trim().is_empty() {
                None
            } else {
                self.last_booking_with(&debit.payee)?
            };
            let more = HAND_DAYS.days();
            let maybe_booked = self.store.booking_without_statement(
                debit.amount,
                debit.day.saturating_sub(more),
                debit.day.saturating_add(more),
            )?;
            found.entries.push(BankDebit {
                receipt: receipt.map(|i| (bills[i].0.clone(), bills[i].1)),
                debit,
                like,
                maybe_booked,
            });
        }
        Ok(Some(found))
    }

    /// The e-invoices without a booking. Of other files nobody knows the
    /// amount without reading them.
    fn waiting_bills(&self) -> Result<Vec<(String, ReceiptNumber, EInvoice)>, AppError> {
        let mut bills = Vec::new();
        let waiting = self.receipts(ReceiptFilter::Open)?;
        for r in waiting
            .iter()
            .rev()
            .filter(|r| r.kind == ReceiptKind::EInvoice)
            .take(MAX_BILLS)
        {
            // One that is hidden or damaged is no reason to refuse the rest.
            if let Ok(Some(bill)) = self.receipt_einvoice(&r.id) {
                bills.push((r.id.clone(), r.number, bill));
            }
        }
        Ok(bills)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{Date, date};

    use openprax_catalogs::euer;
    use openprax_domain::Role;
    use openprax_domain::booking::{BookingData, BookingWay, LineData};
    use openprax_domain::tax_year::YearAnswers;
    use openprax_store::bookings::NewBooking;

    use super::*;
    use crate::billing::tests::{KDF, setup};
    use crate::einvoice::read_einvoice;

    const PASSWORD: &str = "ein-langes-passwort";

    fn bill(number: &str, seller: &str, cents: i64, issued_on: Date) -> EInvoice {
        let file = include_bytes!("../tests/fixtures/einvoice/cii-invoice.xml");
        EInvoice {
            number: number.into(),
            seller: seller.into(),
            payable: Cents(cents),
            payment_reference: String::new(),
            issued_on,
            ..read_einvoice(file).unwrap()
        }
    }

    fn debit(payee: &str, reference: &str, cents: i64, day: Date) -> Debit {
        Debit {
            day,
            amount: Cents(cents),
            payee: payee.into(),
            reference: reference.into(),
            key: format!("{payee}{reference}{day}"),
        }
    }

    fn matched(debits: &[Debit], bills: &[EInvoice]) -> Vec<Option<usize>> {
        match_bills(
            &debits.iter().collect::<Vec<_>>(),
            &bills.iter().collect::<Vec<_>>(),
        )
    }

    const MAY: Date = date(2026, 5, 4);

    #[test]
    fn a_bill_fits_by_number_name_or_day_but_never_with_another_amount() {
        let b = bill("RE-2026/118", "Laborbedarf Beispiel GmbH", 5950, MAY);
        let on = |payee: &str, text: &str, cents: i64, day: Date| {
            fit(&debit(payee, text, cents, day), &b).map(|f| f.0)
        };
        let june = date(2026, 6, 20);
        assert_eq!(on("X", "RE 2026 118 Danke", 5950, june), Some(3));
        assert_eq!(on("LABORBEDARF BEISPIEL", "", 5950, june), Some(2));
        assert_eq!(on("X", "", 5950, date(2026, 5, 20)), Some(1));
        assert_eq!(on("X", "", 5950, june), None, "too late to guess");
        assert_eq!(on("X", "", 5950, date(2026, 5, 3)), None, "paid before");
        assert_eq!(on("Andere GmbH", "", 5950, june), None, "GmbH is no name");
        assert_eq!(on("Laborbedarf Beispiel", "RE-2026/118", 5951, MAY), None);

        let mut other = b.clone();
        other.currency = "USD".into();
        assert_eq!(fit(&debit("X", "RE-2026/118", 5950, MAY), &other), None);
        other.currency = "EUR".into();
        other.kind = DocumentKind::CreditNote;
        assert_eq!(fit(&debit("X", "RE-2026/118", 5950, MAY), &other), None);
    }

    /// The same amount every month: each payment gets its own bill.
    #[test]
    fn a_bill_is_proposed_once_and_only_if_it_is_clear() {
        let rent = |m: i8| {
            bill(
                &format!("M{m}"),
                "Vermietung Beispiel",
                80_000,
                date(2026, m, 1),
            )
        };
        let paid = |m: i8, d: i8| debit("Vermietung Beispiel", "Miete", 80_000, date(2026, m, d));
        assert_eq!(
            matched(&[paid(5, 3), paid(6, 3)], &[rent(5), rent(6)]),
            [Some(0), Some(1)]
        );
        // One bill, two payments: the nearer one, and the other gets none.
        assert_eq!(
            matched(&[paid(5, 3), paid(6, 3)], &[rent(6)]),
            [None, Some(0)]
        );
        // Two that fit equally well: nobody guesses.
        assert_eq!(matched(&[paid(5, 3)], &[rent(5), rent(5)]), [None]);
        assert_eq!(matched(&[paid(5, 3), paid(5, 3)], &[rent(5)]), [None, None]);
        assert!(matched(&[], &[rent(5)]).is_empty());
    }

    /// A payment is offered until it is booked, and again when that is undone.
    #[test]
    fn a_debit_is_booked_once_and_nothing_else_is_kept() {
        let (tmp, dir, mut s, _) = setup();
        s.create_user("abra", "Abra", Role::Abrechnung, PASSWORD)
            .unwrap();
        let file = tmp.path().join("auszug.xml");
        let xml = include_str!("../tests/fixtures/camt/camt053-v02.xml");
        std::fs::write(&file, xml).unwrap();
        let read = |s: &Session| s.read_bank_statement(&file).unwrap().paid_out.unwrap();

        let first = read(&s);
        assert_eq!((first.entries.len(), first.booked, first.later), (1, 0, 0));
        let rent = &first.entries[0];
        assert_eq!(rent.debit.payee, "Hausverwaltung Muster");
        assert_eq!(rent.debit.amount, Cents(65_000));
        assert_eq!((&rent.like, rent.maybe_booked), (&None, None));

        let data = |category: &str, bank: Option<BankEntryRef>| BookingData {
            day: rent.debit.day,
            recurrence: None,
            party: "Vermieter".into(),
            text: String::new(),
            way: BookingWay::Transfer,
            bank,
            lines: vec![LineData::new(
                euer::category(category).unwrap(),
                rent.debit.amount,
                0,
                0,
                &YearAnswers::default(),
            )],
        };
        let book = |s: &mut Session, data: &BookingData| {
            s.add_booking(&NewBooking {
                data,
                receipts: &[],
                assets: &[],
                draft: None,
            })
        };

        // Entered by hand some days before: pointed out, not left out.
        let mut by_hand = data("rent", None);
        by_hand.day = rent.debit.day - 3.days();
        let hand = book(&mut s, &by_hand).unwrap();
        let again = read(&s);
        assert_eq!(again.entries[0].maybe_booked, Some(hand.number));
        s.reverse_booking(&hand.id, "doppelt", false).unwrap();
        assert_eq!(read(&s).entries[0].maybe_booked, None);

        let bank = rent.debit.entry_ref();
        let booked = book(&mut s, &data("rent", Some(bank.clone()))).unwrap();
        assert_eq!((read(&s).entries.len(), read(&s).booked), (0, 1));
        assert!(book(&mut s, &data("rent", Some(bank.clone()))).is_err());

        // The next month: the proposal is the last booking of this name.
        std::fs::write(&file, xml.replace("Dezember", "November")).unwrap();
        let next = read(&s);
        assert_eq!(next.entries[0].like.as_ref().unwrap().id, booked.id);
        assert_eq!(next.entries[0].maybe_booked, None, "another payment");

        // Undone, it is there again.
        std::fs::write(&file, xml).unwrap();
        s.reverse_booking(&booked.id, "falsch", false).unwrap();
        assert_eq!(read(&s).entries.len(), 1);

        // What only the Inhaber sees is no proposal for others.
        book(&mut s, &data("staff", Some(bank))).unwrap();
        std::fs::write(&file, xml.replace("Dezember", "November")).unwrap();
        assert!(read(&s).entries[0].like.is_some());
        drop(s);
        let s = Session::unlock_with_kdf(&dir, "abra", PASSWORD, KDF).unwrap();
        assert_eq!(read(&s).entries[0].like, None);
    }

    #[test]
    fn money_that_came_in_is_negative_and_booked_as_a_whole() {
        let credit = Credit {
            day: MAY,
            amount: Cents(700),
            payer: "Werk Beispiel".into(),
            reference: "Gutschrift".into(),
            key: "k".into(),
            booked: Cents::ZERO,
        };
        assert_eq!(credit.entry_ref().unwrap().amount, Cents(-700));
        let partly = Credit {
            booked: Cents(100),
            ..credit
        };
        assert_eq!(partly.entry_ref(), None);
    }
}
