//! P4-04 to P4-13: services, invoices, payments, reminders (ADR-011).

use std::fs;

use jiff::ToSpan;
use jiff::civil::{Date, date};
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::billing::{
    FeeItem, InvoiceNumber, InvoiceState, MAX_AMOUNT, PaymentWay, VatKind,
};
use openprax_domain::patient::MasterData;
use openprax_domain::retention::RetentionState;
use openprax_domain::{Cents, PatientId, Role, UserId};
use openprax_store::fee_lists::FeeList;
use openprax_store::invoices::{
    BankBooking, Closing, Invoice, InvoiceFilter, InvoiceKind, InvoiceLine, NewInvoice, NewPayment,
    NewReminder, Rendered, Unbilled,
};
use openprax_store::retention::today;
use openprax_store::services::{PerformedData, ServiceData};
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use rusqlite::params;
use tempfile::TempDir;

const NEEDLE: &str = "Quittenkernöl";

struct Fx {
    _tmp: TempDir,
    dir: DataDir,
    store: Store,
    user: UserId,
    patient: PatientId,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let key = MasterKey::generate();
    let mut store = Store::create(&dir, &key, &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    let patient = store
        .create_patient(user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    Fx {
        _tmp: tmp,
        dir,
        store,
        user,
        patient,
    }
}

fn service(title: &str, fee: i64, vat: VatKind) -> PerformedData {
    PerformedData {
        day: today(),
        service_id: None,
        number: "21.1".into(),
        title: title.into(),
        by_analogy: false,
        quantity: 1,
        fee: Cents(fee),
        vat,
    }
}

fn number(no: u32) -> InvoiceNumber {
    InvoiceNumber {
        year: today().year(),
        no,
    }
}

fn pdf(n: InvoiceNumber) -> Rendered {
    Rendered {
        content: format!("{{\"number\":\"{n}\",\"text\":\"{NEEDLE}\"}}"),
        pdf: format!("%PDF {n} {NEEDLE}").into_bytes(),
    }
}

impl Fx {
    fn continue_at(&mut self, no: u32) -> Result<(), StoreError> {
        self.store
            .set_next_invoice_number(self.user, number(no), "Wechsel des Programms")
    }

    fn record(&mut self, services: &[PerformedData]) -> Vec<String> {
        self.store
            .record_services(self.user, self.patient, services)
            .unwrap()
    }

    fn line(&self, id: &str) -> InvoiceLine {
        let p = self.store.performed_service(id).unwrap().unwrap();
        InvoiceLine {
            performed_id: p.id,
            day: p.data.day,
            number: p.data.number,
            title: p.data.title,
            by_analogy: p.data.by_analogy,
            quantity: p.data.quantity,
            fee: p.data.fee,
            vat: p.data.vat,
            percent: p.data.vat.percent(p.data.day),
        }
    }

    fn new_invoice(&self, ids: &[String]) -> NewInvoice {
        NewInvoice {
            patient: self.patient,
            issued_on: today(),
            due_on: today().checked_add(14.days()).unwrap(),
            recipient: "Max Muster".into(),
            lines: ids.iter().map(|id| self.line(id)).collect(),
        }
    }

    fn issue(&mut self, ids: &[String]) -> Result<Invoice, StoreError> {
        let new = self.new_invoice(ids);
        self.store.issue_invoice(self.user, &new, |n, _| Ok(pdf(n)))
    }

    /// An invoice over one service with this fee.
    fn invoice(&mut self, fee: i64) -> Invoice {
        let ids = self.record(&[service("Akupunktur", fee, VatKind::Healing)]);
        self.issue(&ids).unwrap()
    }

    fn cancel(&mut self, id: &str) -> Result<Invoice, StoreError> {
        self.store
            .cancel_invoice(self.user, id, today(), |n, _, _, _| Ok(pdf(n)))
    }

    fn pay(&mut self, id: &str, amount: i64) -> Result<String, StoreError> {
        self.store.add_payment(
            self.user,
            id,
            &NewPayment {
                day: today(),
                amount: Cents(amount),
                way: PaymentWay::Transfer,
                reference: "Rechnung".into(),
                bank_key: String::new(),
            },
        )
    }

    fn get(&self, id: &str) -> Invoice {
        self.store.invoice(id).unwrap().unwrap()
    }

    fn assert_chain(&self) {
        let r = self.store.verify_chain(None).unwrap();
        assert!(r.is_ok(), "{:?}", r.problems);
    }

    fn count(&self, table: &str) -> i64 {
        self.store
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }
}

#[test]
fn an_issued_invoice_is_complete_and_frozen() {
    let mut fx = setup();
    let ids = fx.record(&[
        service("Akupunktur", 2600, VatKind::Healing),
        PerformedData {
            quantity: 2,
            ..service("Tee", 1070, VatKind::Reduced)
        },
    ]);
    fx.store
        .save_invoice_draft(fx.user, fx.patient, "{}")
        .unwrap();
    let i = fx.issue(&ids).unwrap();
    assert_eq!(i.number, number(1));
    assert_eq!(
        (i.net, i.tax, i.gross),
        (Cents(4600), Cents(140), Cents(4740))
    );
    assert_eq!(i.state(today()), InvoiceState::Open);
    assert_eq!(i.open(), Cents(4740));
    assert_eq!(i.patient_name, "Muster, Max");
    assert_eq!(fx.store.invoice_draft(fx.patient).unwrap(), None);
    assert_eq!(
        fx.store.get_blob(&i.pdf).unwrap(),
        pdf(number(1)).pdf,
        "stored as it was printed"
    );

    // Later changes to the patient do not reach it.
    let before = (
        fx.store.invoice_content(&i.id).unwrap(),
        fx.store.invoice_lines(&i.id).unwrap(),
    );
    let mut data = MasterData::new("Anders", "Max", date(1970, 1, 1));
    data.city = "Neustadt".into();
    fx.store
        .update_patient(fx.user, fx.patient, &data, "Heirat")
        .unwrap();
    let after = (
        fx.store.invoice_content(&i.id).unwrap(),
        fx.store.invoice_lines(&i.id).unwrap(),
    );
    assert_eq!(before, after);
    assert_eq!(fx.get(&i.id).recipient, "Max Muster");
    fx.assert_chain();
}

/// ADR-011: a failure while issuing uses up no number and leaves nothing.
#[test]
fn req_gobd_2_a_failed_invoice_uses_no_number() {
    let mut fx = setup();
    let ids = fx.record(&[service("Akupunktur", 2600, VatKind::Healing)]);
    fx.store
        .save_invoice_draft(fx.user, fx.patient, "{\"a\":1}")
        .unwrap();
    let new = fx.new_invoice(&ids);
    let failed = fx.store.issue_invoice(fx.user, &new, |n, _| {
        assert_eq!(n, number(1));
        Err(StoreError::Invalid("kein PDF".into()))
    });
    assert!(failed.is_err());
    assert_eq!((fx.count("invoice"), fx.count("blob")), (0, 0));
    assert!(fx.store.invoice_draft(fx.patient).unwrap().is_some());
    assert_eq!(fx.issue(&ids).unwrap().number, number(1));
    fx.assert_chain();
}

#[test]
fn req_gobd_1_cancelling_mirrors_the_invoice_and_frees_the_services() {
    let mut fx = setup();
    let ids = fx.record(&[
        service("Akupunktur", 2600, VatKind::Healing),
        PerformedData {
            quantity: 3,
            ..service("Tee", 333, VatKind::Standard)
        },
    ]);
    let i = fx.issue(&ids).unwrap();
    let c = fx.cancel(&i.id).unwrap();
    assert_eq!(c.number, number(2), "same series");
    assert_eq!(c.kind, InvoiceKind::Cancellation);
    assert_eq!(c.cancels, Some(i.number));
    assert_eq!(
        (c.net.0, c.tax.0, c.gross.0),
        (-i.net.0, -i.tax.0, -i.gross.0)
    );
    let original = fx.get(&i.id);
    assert_eq!(original.cancelled_by, Some(c.number));
    assert_eq!(original.state(today()), InvoiceState::Cancelled);
    assert_eq!(original.gross, i.gross, "unchanged");

    assert!(fx.cancel(&i.id).is_err(), "only once");
    assert!(fx.cancel(&c.id).is_err(), "not a cancellation");

    // The services can be corrected and billed again.
    let p = fx.store.performed_service(&ids[0]).unwrap().unwrap();
    assert_eq!(p.invoice, None);
    let changed = PerformedData {
        fee: Cents(2300),
        ..p.data
    };
    fx.store
        .change_performed_service(fx.user, &ids[0], &changed, false)
        .unwrap();
    let again = fx.issue(&ids).unwrap();
    assert_eq!(again.number, number(3));
    assert_eq!(again.gross, Cents(2300 + 999));
    fx.assert_chain();
}

#[test]
fn a_service_is_billed_once_and_locked_meanwhile() {
    let mut fx = setup();
    let ids = fx.record(&[
        service("Akupunktur", 2600, VatKind::Healing),
        service("Beratung", 2000, VatKind::Healing),
    ]);
    let preview = fx.new_invoice(&ids[1..]);
    let i = fx.issue(&ids[..1]).unwrap();
    let p = fx.store.performed_service(&ids[0]).unwrap().unwrap();
    assert_eq!(p.invoice, Some(i.number));
    let e = fx.issue(&ids).unwrap_err().to_string();
    assert!(e.contains(&i.number.to_string()), "{e}");
    for withdrawn in [false, true] {
        let changed = PerformedData {
            quantity: 2,
            ..p.data.clone()
        };
        assert!(
            fx.store
                .change_performed_service(fx.user, &ids[0], &changed, withdrawn)
                .is_err()
        );
    }

    // Changed after the preview: not billed with the old fee.
    let b = fx.store.performed_service(&ids[1]).unwrap().unwrap();
    let dearer = PerformedData {
        fee: Cents(2500),
        ..b.data
    };
    fx.store
        .change_performed_service(fx.user, &ids[1], &dearer, false)
        .unwrap();
    assert!(
        fx.store
            .issue_invoice(fx.user, &preview, |n, _| Ok(pdf(n)))
            .is_err()
    );
    // Taken back: not billed at all.
    fx.store
        .change_performed_service(fx.user, &ids[1], &dearer, true)
        .unwrap();
    assert!(fx.issue(&ids[1..]).is_err());

    // Not on the invoice of somebody else.
    let other = fx
        .store
        .create_patient(fx.user, &MasterData::new("Fremd", "Eva", date(1980, 1, 1)))
        .unwrap()
        .id;
    let theirs = fx
        .store
        .record_services(fx.user, other, &[service("Massage", 600, VatKind::Healing)])
        .unwrap();
    assert!(fx.issue(&theirs).is_err());
    assert_eq!(fx.count("invoice"), 1);
    fx.assert_chain();
}

#[test]
fn a_small_business_bills_goods_without_tax() {
    let mut fx = setup();
    let ids = fx.record(&[service("Tee", 1190, VatKind::Standard)]);
    let mut new = fx.new_invoice(&ids);
    new.lines[0].vat = VatKind::SmallBusiness;
    new.lines[0].percent = 0;
    let i = fx
        .store
        .issue_invoice(fx.user, &new, |n, _| Ok(pdf(n)))
        .unwrap();
    assert_eq!((i.tax, i.gross), (Cents::ZERO, Cents(1190)));
    // A healing treatment does not become a taxable one that way.
    let ids = fx.record(&[service("Akupunktur", 2600, VatKind::Healing)]);
    let mut new = fx.new_invoice(&ids);
    new.lines[0].vat = VatKind::SmallBusiness;
    assert!(
        fx.store
            .issue_invoice(fx.user, &new, |n, _| Ok(pdf(n)))
            .is_err()
    );
}

/// What the program refuses, the database refuses too.
#[test]
#[allow(clippy::too_many_lines)]
fn the_database_enforces_the_rules_itself() {
    let mut fx = setup();
    let i = fx.invoice(2600);
    let paid = fx.pay(&i.id, 1000).unwrap();
    let conn = fx.store.conn();
    let user = fx.user.to_string();
    let payment = |way: &str, amount: i64, reverses: Option<&str>| {
        conn.execute(
            "INSERT INTO payment VALUES ('x', ?1, '2026-01-01', ?2, ?3, '', '', ?4, 'x', ?5)",
            params![i.id, amount, way, reverses, user],
        )
    };
    // REQ-KASSE-1
    for way in ["cash", "bar", "Bar", ""] {
        assert!(payment(way, 100, None).is_err(), "{way}");
    }
    assert!(payment("transfer", 0, None).is_err(), "no amount");
    assert!(
        payment("transfer", -900, Some(&paid)).is_err(),
        "not mirrored"
    );
    assert!(payment("card", -1000, Some(&paid)).is_err(), "other way");

    let invoice = |no: u32, kind: &str, cancels: Option<&str>, gross: i64, day: &str| {
        conn.execute(
            "INSERT INTO invoice SELECT 'y', patient_id, year, ?2, ?3, ?4, coalesce(?6, issued_on), \
             due_on, recipient, ?5, 0, ?5, content, pdf_sha256, created_at, author_id \
             FROM invoice WHERE id = ?1",
            params![i.id, no, kind, cancels, gross, (!day.is_empty()).then_some(day)],
        )
    };
    // REQ-GOBD-2
    assert!(invoice(1, "invoice", None, 100, "").is_err(), "used");
    assert!(invoice(3, "invoice", None, 100, "").is_err(), "gap");
    assert!(
        invoice(2, "invoice", None, 100, "2019-01-01").is_err(),
        "year"
    );
    assert!(invoice(2, "invoice", Some(&i.id), 100, "").is_err());
    assert!(invoice(2, "cancellation", None, -2600, "").is_err());
    assert!(invoice(2, "cancellation", Some(&i.id), -2500, "").is_err());

    // The same service on a second invoice.
    let line = "INSERT INTO invoice_line SELECT 'y', position, performed_id, day, number, title, \
                by_analogy, quantity, fee, amount, vat, ?1 FROM invoice_line";
    invoice(2, "invoice", None, 2600, "").unwrap();
    assert!(conn.execute(line, [0]).is_err(), "billed twice");
    conn.execute("DROP TRIGGER invoice_line_once", []).unwrap();
    assert!(conn.execute(line, [19]).is_err(), "tax on an exempt line");

    for table in [
        "service",
        "service_version",
        "performed_service",
        "performed_service_version",
        "invoice",
        "invoice_line",
        "payment",
        "invoice_series",
    ] {
        let col = match table {
            "service_version" => "title",
            "performed_service_version" | "invoice_line" => "fee",
            "invoice_series" => "first_no",
            _ => "created_at",
        };
        if fx.count(table) > 0 {
            for sql in [
                format!("UPDATE {table} SET {col} = {col}"),
                format!("DELETE FROM {table}"),
            ] {
                assert!(conn.execute(&sql, []).is_err(), "{sql}");
            }
        }
    }
}

#[test]
fn a_changed_invoice_line_is_noticed() {
    let mut fx = setup();
    let i = fx.invoice(2600);
    fx.assert_chain();
    let conn = fx.store.conn();
    conn.execute("DROP TRIGGER invoice_line_no_update", [])
        .unwrap();
    conn.execute(
        "UPDATE invoice_line SET fee = 100, amount = 100 WHERE invoice_id = ?1",
        [&i.id],
    )
    .unwrap();
    assert!(!fx.store.verify_chain(None).unwrap().is_ok());
}

#[test]
fn numbers_may_go_on_later_but_never_back() {
    let mut fx = setup();
    let year = today().year();
    fx.continue_at(118).unwrap();
    assert_eq!(fx.store.next_invoice_number(year).unwrap(), number(118));
    assert!(fx.continue_at(117).is_err(), "no way back");
    assert_eq!(fx.invoice(100).number, number(118));
    assert_eq!(fx.invoice(100).number, number(119));
    assert!(fx.continue_at(119).is_err(), "used already");

    // A restored backup lacks invoices that were sent: go on behind them.
    fx.continue_at(140).unwrap();
    assert_eq!(fx.invoice(100).number, number(140));
    assert_eq!(fx.invoice(100).number, number(141));
    assert!(
        fx.store
            .set_next_invoice_number(fx.user, number(200), " ")
            .is_err(),
        "a gap needs a reason"
    );
    assert_eq!(fx.count("invoice_series"), 2);
    // Another year has its own series.
    let next = InvoiceNumber {
        year: year + 1,
        no: 1,
    };
    assert_eq!(fx.store.next_invoice_number(year + 1).unwrap(), next);
    fx.assert_chain();
}

#[test]
fn dates_and_numbers_rise_together() {
    let mut fx = setup();
    fx.invoice(100);
    let ids = fx.record(&[service("Akupunktur", 2600, VatKind::Healing)]);
    for day in [today().yesterday().unwrap(), today().tomorrow().unwrap()] {
        let mut new = fx.new_invoice(&ids);
        new.issued_on = day;
        assert!(
            fx.store
                .issue_invoice(fx.user, &new, |n, _| Ok(pdf(n)))
                .is_err(),
            "{day}"
        );
    }
}

/// The clock was wrong once. The invoice stays as it is, but it must not
/// stand in the way of all others until 2031.
#[test]
fn an_invoice_from_the_future_does_not_block_the_next_ones() {
    let mut fx = setup();
    let future = fx.invoice(100);
    let conn = fx.store.conn();
    conn.execute("DROP TRIGGER invoice_no_update", []).unwrap();
    let year = today().year() + 5;
    conn.execute(
        "UPDATE invoice SET year = ?1, issued_on = ?2, due_on = ?2",
        params![year, date(year, 3, 1).to_string()],
    )
    .unwrap();
    let ids = fx.record(&[service("Akupunktur", 2600, VatKind::Healing)]);
    let new = fx.new_invoice(&ids);
    let e = fx
        .store
        .issue_invoice(fx.user, &new, |n, _| Ok(pdf(n)))
        .unwrap_err()
        .to_string();
    assert!(e.contains("fortsetzen"), "{e}");
    assert!(fx.cancel(&future.id).is_err());

    fx.continue_at(1).unwrap();
    assert_eq!(fx.invoice(100).number, number(1));
    assert_eq!(fx.cancel(&future.id).unwrap().number, number(2));
    assert_eq!(fx.invoice(100).number, number(3));
}

/// A date in the future on the line would be printed on the invoice.
#[test]
fn a_service_cannot_be_billed_before_it_was_given() {
    let mut fx = setup();
    let ids = fx.record(&[service("Akupunktur", 2600, VatKind::Healing)]);
    let mut new = fx.new_invoice(&ids);
    new.issued_on = today().yesterday().unwrap();
    let e = fx
        .store
        .issue_invoice(fx.user, &new, |n, _| Ok(pdf(n)))
        .unwrap_err()
        .to_string();
    assert!(e.contains("Rechnungsdatum"), "{e}");
}

/// A file handed to the tax adviser lacks what was entered for its period
/// afterwards. The reversal carries the day of the payment.
#[test]
fn late_payments_are_found() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    let first = fx.pay(&id, 2000).unwrap();
    let exported = jiff::Timestamp::now();
    let late = |fx: &Fx| -> Vec<i64> {
        fx.store
            .payments_entered_after(today(), today(), exported)
            .unwrap()
            .iter()
            .map(|p| p.amount.0)
            .collect()
    };
    assert_eq!(late(&fx), [0_i64; 0]);
    fx.store.reverse_payment(fx.user, &first).unwrap();
    fx.pay(&id, 3000).unwrap();
    assert_eq!(late(&fx), [-2000, 3000]);
}

/// A reversal takes back what the reversed row booked, and what was paid
/// later counts as if both had never been there.
#[test]
fn a_reversal_mirrors_the_position_of_its_payment() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    fx.pay(&id, 1000).unwrap();
    let wrong = fx.pay(&id, 2000).unwrap();
    fx.pay(&id, 1500).unwrap();
    fx.store.reverse_payment(fx.user, &wrong).unwrap();
    fx.pay(&id, 500).unwrap();
    let rows: Vec<(i64, i64)> = fx
        .store
        .ledger(today(), today())
        .unwrap()
        .payments
        .iter()
        .map(|p| (p.paid_before.0, p.amount.0))
        .collect();
    assert_eq!(
        rows,
        [
            (0, 1000),
            (1000, 2000),
            (1000, 1500),
            (1000, -2000),
            (2500, 500)
        ]
    );
}

#[test]
fn payments_and_their_reversal() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    let first = fx.pay(&id, 2000).unwrap();
    assert_eq!(fx.get(&id).state(today()), InvoiceState::PartlyPaid);
    assert_eq!(fx.get(&id).open(), Cents(3000));
    fx.pay(&id, 3000).unwrap();
    assert_eq!(fx.get(&id).state(today()), InvoiceState::Paid);

    fx.store.reverse_payment(fx.user, &first).unwrap();
    assert_eq!(fx.get(&id).open(), Cents(2000));
    assert!(
        fx.store.reverse_payment(fx.user, &first).is_err(),
        "only once"
    );
    let all = fx.store.payments(&id).unwrap();
    assert_eq!(all.len(), 3, "nothing disappears");
    assert!(all[0].reversed && all[2].reverses.as_deref() == Some(first.as_str()));
    assert!(fx.store.reverse_payment(fx.user, &all[2].id).is_err());

    // Paid too much, and the rest sent back.
    fx.pay(&id, 2500).unwrap();
    assert_eq!(fx.get(&id).open(), Cents(-500));
    assert!(fx.pay(&id, -5600).is_err(), "more than arrived");
    fx.pay(&id, -500).unwrap();
    assert_eq!(fx.get(&id).open(), Cents::ZERO);
    assert!(fx.pay(&id, 0).is_err());
    fx.assert_chain();
}

#[test]
fn a_bank_entry_is_known_until_it_is_undone() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    let p = NewPayment {
        day: today(),
        amount: Cents(5000),
        way: PaymentWay::Transfer,
        reference: String::new(),
        bank_key: "konto/1".into(),
    };
    let payment = fx.store.add_payment(fx.user, &id, &p).unwrap();
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/1").unwrap(),
        Cents(5000)
    );
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/2").unwrap(),
        Cents::ZERO
    );
    assert_eq!(fx.store.booked_of_bank_entry("").unwrap(), Cents::ZERO);
    fx.store.reverse_payment(fx.user, &payment).unwrap();
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/1").unwrap(),
        Cents::ZERO
    );
}

fn from_bank(amount: i64) -> NewPayment {
    NewPayment {
        day: today(),
        amount: Cents(amount),
        way: PaymentWay::Transfer,
        reference: String::new(),
        bank_key: "konto/1".into(),
    }
}

/// One transfer for two invoices, and one of the two parts taken back: the
/// rest of the entry can be booked again, but no more than that.
#[test]
fn a_part_of_a_bank_entry_can_be_booked_again() {
    let mut fx = setup();
    let (a, b) = (fx.invoice(6000).id, fx.invoice(4000).id);
    let booking = |booked: i64, parts: &[(&String, i64)]| BankBooking {
        key: "konto/1".into(),
        booked: Cents(booked),
        parts: parts
            .iter()
            .map(|(id, amount)| ((*id).clone(), from_bank(*amount)))
            .collect(),
    };
    let both = booking(0, &[(&a, 6000), (&b, 4000)]);
    fx.store
        .add_payments(fx.user, std::slice::from_ref(&both))
        .unwrap();
    assert!(fx.store.add_payments(fx.user, &[both]).is_err(), "twice");
    let part = fx.store.payments(&a).unwrap()[0].id.clone();
    fx.store.reverse_payment(fx.user, &part).unwrap();
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/1").unwrap(),
        Cents(4000)
    );
    let rest = booking(4000, &[(&a, 6000)]);
    fx.store
        .add_payments(fx.user, std::slice::from_ref(&rest))
        .unwrap();
    assert!(fx.store.add_payments(fx.user, &[rest]).is_err());
    assert_eq!(fx.get(&a).open(), Cents::ZERO);
    assert!(
        fx.store.hand_payments(today(), today()).unwrap().is_empty(),
        "all from the bank"
    );
}

/// „Bezahlt −50 €“ would make the next reminder ask for twice the amount.
#[test]
fn a_payment_that_was_sent_back_cannot_be_undone() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    fx.pay(&id, 5000).unwrap();
    fx.pay(&id, -5000).unwrap();
    let rows = fx.store.payments(&id).unwrap();
    let e = fx
        .store
        .reverse_payment(fx.user, &rows[0].id)
        .unwrap_err()
        .to_string();
    assert!(e.contains("zuerst die Rückzahlung"), "{e}");
    let other = fx.invoice(5000).id;
    for row in &rows {
        assert!(
            fx.store.move_payment(fx.user, &row.id, &other).is_err(),
            "neither the payment nor what went back"
        );
    }
    assert_eq!(fx.get(&other).paid, Cents::ZERO);
    // In the right order it works.
    fx.store.reverse_payment(fx.user, &rows[1].id).unwrap();
    fx.store.reverse_payment(fx.user, &rows[0].id).unwrap();
    assert_eq!(fx.get(&id).open(), Cents(5000));
    fx.assert_chain();
}

/// The sum of two such payments would overflow and make every list of
/// invoices unreadable, for good.
#[test]
fn absurd_payments_are_refused() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    assert!(fx.pay(&id, i64::MAX).is_err());
    assert!(fx.pay(&id, i64::MIN).is_err());
    assert!(fx.pay(&id, MAX_AMOUNT.0 + 1).is_err());
    fx.pay(&id, MAX_AMOUNT.0).unwrap();
    fx.pay(&id, MAX_AMOUNT.0).unwrap();
    assert_eq!(fx.get(&id).paid.0, 2 * MAX_AMOUNT.0);
}

/// Its day is locked: the way that is left is named, and it works.
#[test]
fn a_payment_of_a_locked_year_does_not_move() {
    let mut fx = setup();
    let year = today().year() - 1;
    let wrong = fx.invoice(5000).id;
    let pay = |day, amount| NewPayment {
        day,
        amount: Cents(amount),
        way: PaymentWay::Transfer,
        reference: String::new(),
        bank_key: String::new(),
    };
    let old = pay(date(year, 12, 20), 5000);
    let payment = fx.store.add_payment(fx.user, &wrong, &old).unwrap();
    fx.store.lock_books(fx.user, date(year, 12, 31)).unwrap();
    fx.cancel(&wrong).unwrap();
    let right = fx.invoice(5000).id;
    let e = fx
        .store
        .move_payment(fx.user, &payment, &right)
        .unwrap_err();
    assert!(e.to_string().contains("Rückzahlung"), "{e}");
    for (invoice, amount) in [(&wrong, -5000), (&right, 5000)] {
        let p = pay(today(), amount);
        fx.store.add_payment(fx.user, invoice, &p).unwrap();
        assert_eq!(fx.get(invoice).open(), Cents::ZERO);
    }
}

/// After a cancellation the money goes to the corrected invoice.
#[test]
fn a_payment_moves_to_another_invoice() {
    let mut fx = setup();
    let wrong = fx.invoice(5000).id;
    let p = NewPayment {
        day: today(),
        amount: Cents(5000),
        way: PaymentWay::Card,
        reference: "Beleg 7".into(),
        bank_key: "konto/1".into(),
    };
    let payment = fx.store.add_payment(fx.user, &wrong, &p).unwrap();
    fx.cancel(&wrong).unwrap();
    assert_eq!(fx.get(&wrong).open(), Cents(-5000));
    let right = fx.invoice(4000).id;
    assert!(
        fx.store.move_payment(fx.user, &payment, &wrong).is_err(),
        "same invoice"
    );
    assert_eq!(fx.store.payments(&wrong).unwrap().len(), 1, "undone again");

    fx.store.move_payment(fx.user, &payment, &right).unwrap();
    assert_eq!(fx.get(&wrong).open(), Cents::ZERO);
    assert_eq!(fx.get(&right).open(), Cents(-1000));
    let moved = &fx.store.payments(&right).unwrap()[0];
    assert_eq!(
        (moved.day, moved.way, moved.reference.as_str()),
        (p.day, p.way, "Beleg 7")
    );
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/1").unwrap(),
        Cents(5000)
    );

    let other = fx
        .store
        .create_patient(fx.user, &MasterData::new("Fremd", "Eva", date(1980, 1, 1)))
        .unwrap()
        .id;
    let ids = fx
        .store
        .record_services(fx.user, other, &[service("Massage", 600, VatKind::Healing)])
        .unwrap();
    let mut new = fx.new_invoice(&ids);
    new.patient = other;
    let theirs = fx
        .store
        .issue_invoice(fx.user, &new, |n, _| Ok(pdf(n)))
        .unwrap();
    let moved = moved.id.clone();
    assert!(fx.store.move_payment(fx.user, &moved, &theirs.id).is_err());
    fx.assert_chain();
}

#[test]
fn closing_takes_an_invoice_off_the_list() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    fx.store
        .set_closing(fx.user, &id, Some(&Closing::Settled))
        .unwrap();
    assert_eq!(fx.get(&id).state(today()), InvoiceState::Closed);
    assert_eq!(fx.get(&id).paid, Cents::ZERO, "no payment is made up");
    assert!(
        fx.store
            .set_closing(fx.user, &id, Some(&Closing::Settled))
            .is_err()
    );
    fx.store.set_closing(fx.user, &id, None).unwrap();
    assert_eq!(fx.get(&id).state(today()), InvoiceState::Open);
    assert!(
        fx.store
            .set_closing(fx.user, &id, Some(&Closing::Waived(" ".into())))
            .is_err(),
        "needs a reason"
    );
    let waived = Closing::Waived("Härtefall".into());
    fx.store.set_closing(fx.user, &id, Some(&waived)).unwrap();
    assert_eq!(fx.get(&id).closing, Some(waived));
    fx.assert_chain();
}

#[test]
fn reminders_rise_and_move_the_date() {
    let mut fx = setup();
    let id = fx.invoice(5000).id;
    let due = today().checked_add(30.days()).unwrap();
    let remind = |fx: &mut Fx, fee| {
        let new = NewReminder {
            issued_on: today(),
            due_on: due,
            fee: Cents(fee),
            interest: Cents::ZERO,
        };
        fx.store.add_reminder(fx.user, &id, &new, |i, level| {
            Ok(Rendered {
                content: format!("{{\"level\":{level}}}"),
                pdf: format!("Mahnung {level} {} {NEEDLE}", i.number).into_bytes(),
            })
        })
    };
    assert!(remind(&mut fx, 100).is_err(), "the first one is free");
    assert_eq!(remind(&mut fx, 0).unwrap(), 1);
    assert_eq!(fx.get(&id).due(), due);
    assert_eq!(remind(&mut fx, 100).unwrap(), 2);
    assert_eq!(remind(&mut fx, 100).unwrap(), 3);
    assert!(remind(&mut fx, 100).is_err(), "no fourth");
    assert_eq!(fx.get(&id).reminder, Some((3, due)));
    assert_eq!(fx.store.reminders(&id).unwrap().len(), 3);

    // Paid with the costs: nothing to return. More than that is too much.
    assert_eq!(fx.get(&id).charges, Cents(200));
    assert_eq!(fx.get(&id).open(), Cents(5000), "costs are kept apart");
    let open = |fx: &Fx| {
        let filter = InvoiceFilter {
            only_open: true,
            ..Default::default()
        };
        fx.store.invoices(&filter).unwrap().len()
    };
    fx.pay(&id, 5200).unwrap();
    assert_eq!((fx.get(&id).open(), open(&fx)), (Cents::ZERO, 0));
    fx.pay(&id, 100).unwrap();
    assert_eq!((fx.get(&id).open(), open(&fx)), (Cents(-100), 1));

    let paid = fx.invoice(100).id;
    fx.pay(&paid, 100).unwrap();
    let new = NewReminder {
        issued_on: today(),
        due_on: due,
        fee: Cents::ZERO,
        interest: Cents::ZERO,
    };
    assert!(
        fx.store
            .add_reminder(fx.user, &paid, &new, |i, _| Ok(pdf(i.number)))
            .is_err()
    );
    fx.assert_chain();
}

/// The SQL behind the list of open invoices and the rule in the domain agree.
#[test]
fn the_open_list_matches_the_state() {
    let mut fx = setup();
    for step in 0..9 {
        let id = fx.invoice(1000).id;
        match step {
            1 => drop(fx.pay(&id, 400).unwrap()),
            2 => drop(fx.pay(&id, 1000).unwrap()),
            3 => drop(fx.pay(&id, 1200).unwrap()),
            4 => drop(fx.cancel(&id).unwrap()),
            5 => {
                fx.pay(&id, 1000).unwrap();
                fx.cancel(&id).unwrap();
            }
            6 => fx
                .store
                .set_closing(fx.user, &id, Some(&Closing::Settled))
                .unwrap(),
            7 => {
                let s = Some(&Closing::Settled);
                fx.store.set_closing(fx.user, &id, s).unwrap();
                fx.store.set_closing(fx.user, &id, None).unwrap();
            }
            _ => {}
        }
    }
    let list = |only_open| {
        let filter = InvoiceFilter {
            only_open,
            ..Default::default()
        };
        fx.store.invoices(&filter).unwrap()
    };
    let expected: Vec<_> = list(false)
        .into_iter()
        .filter(|i| i.is_open(today()) || i.open() < Cents::ZERO)
        .map(|i| i.number)
        .collect();
    let open: Vec<_> = list(true).into_iter().map(|i| i.number).collect();
    assert_eq!(open, expected);
    assert_eq!(open.len(), 6);
    let two = InvoiceFilter {
        limit: 2,
        year: Some(today().year()),
        patient: Some(fx.patient),
        ..Default::default()
    };
    let newest = fx.store.invoices(&two).unwrap();
    assert_eq!(newest.len(), 2);
    assert!(newest[0].number > newest[1].number);
    assert_eq!(
        fx.store
            .invoice_by_number(number(4))
            .unwrap()
            .unwrap()
            .open(),
        Cents(-200)
    );
}

#[test]
fn unbilled_services_are_listed_per_patient() {
    let mut fx = setup();
    let ids = fx.record(&[
        service("Akupunktur", 2600, VatKind::Healing),
        PerformedData {
            quantity: 2,
            ..service("Beratung", 1000, VatKind::Healing)
        },
        service("Irrtum", 9900, VatKind::Healing),
    ]);
    let wrong = fx.store.performed_service(&ids[2]).unwrap().unwrap();
    fx.store
        .change_performed_service(fx.user, &ids[2], &wrong.data, true)
        .unwrap();
    let list = fx.store.unbilled().unwrap();
    assert_eq!(
        list,
        [Unbilled {
            patient_id: fx.patient,
            patient_name: "Muster, Max".into(),
            services: 2,
            sum: Cents(4600),
            oldest: today(),
        }]
    );
    let first = fx.issue(&ids[..2]).unwrap();
    assert_eq!(fx.store.unbilled().unwrap(), []);
    // Cancelled: to bill again, together with what came later.
    fx.cancel(&first.id).unwrap();
    assert_eq!(fx.store.unbilled().unwrap(), list);
    let later = fx.record(&[service("Injektion", 700, VatKind::Healing)]);
    let again = fx.store.unbilled().unwrap();
    assert_eq!((again[0].services, again[0].sum), (3, Cents(5300)));
    fx.issue(&[ids[0].clone(), later[0].clone()]).unwrap();
    let rest = fx.store.unbilled().unwrap();
    assert_eq!((rest[0].services, rest[0].sum), (1, Cents(2000)));
}

#[test]
fn price_list_keeps_earlier_versions() {
    let mut fx = setup();
    let data = |number: &str, title: &str, fee| ServiceData {
        number: number.into(),
        title: title.into(),
        fee: Cents(fee),
        vat: VatKind::Healing,
        active: true,
    };
    let a = fx
        .store
        .save_service(fx.user, None, &data("21.1", " Akupunktur ", 2300))
        .unwrap();
    assert_eq!(a.data.title, "Akupunktur");
    fx.store
        .save_service(fx.user, None, &data("5", "Beratung", 900))
        .unwrap();
    fx.store
        .save_service(fx.user, None, &data("", "Raucherentwöhnung", 9000))
        .unwrap();
    let list = |all| -> Vec<String> {
        let list = fx.store.services(all).unwrap();
        list.into_iter().map(|s| s.data.title).collect()
    };
    assert_eq!(list(false), ["Beratung", "Akupunktur", "Raucherentwöhnung"]);

    let user = fx.user;
    let save = |fx: &mut Fx, id: Option<&str>, d: &ServiceData| fx.store.save_service(user, id, d);
    assert!(save(&mut fx, None, &data("21.1", "Akupunktur", 1)).is_err());
    for wrong in [
        data("1", " ", 1),
        data("1", "X", -1),
        data("1", "X", 1_000_001),
    ] {
        assert!(save(&mut fx, None, &wrong).is_err(), "{wrong:?}");
    }
    save(&mut fx, Some(&a.id), &data("21.1", "Akupunktur", 2600)).unwrap();
    save(&mut fx, Some(&a.id), &data("21.1", "Akupunktur", 2600)).unwrap();
    assert_eq!(
        fx.count("service_version"),
        4,
        "no version without a change"
    );
    let gone = ServiceData {
        active: false,
        ..data("21.1", "Akupunktur", 2600)
    };
    save(&mut fx, Some(&a.id), &gone).unwrap();
    assert_eq!(fx.store.services(false).unwrap().len(), 2);
    assert_eq!(fx.store.services(true).unwrap().len(), 3);
    fx.assert_chain();
}

fn fee_item(number: &str, max: Option<i64>) -> FeeItem {
    FeeItem {
        number: number.into(),
        heading: String::new(),
        text: format!("Text {number}"),
        note: String::new(),
        min: Some(Cents(100)),
        max: max.map(Cents),
    }
}

#[test]
fn fee_lists_have_names_and_are_replaced_as_a_whole() {
    let mut fx = setup();
    let item = |n: &str| fee_item(n, None);
    let user = fx.user;
    let zeta = fx
        .store
        .add_fee_list(user, "  Zeta Kasse ", &[item("2"), item("1")])
        .unwrap();
    let aemter = fx
        .store
        .add_fee_list(user, "Ämter", &[item("E1"), item("AKU-30")])
        .unwrap();
    let names = |fx: &Fx| -> Vec<String> {
        let lists = fx.store.fee_lists().unwrap();
        lists.into_iter().map(|l| l.name).collect()
    };
    assert_eq!(names(&fx), ["Ämter", "Zeta Kasse"]);
    // In the order of the file.
    assert_eq!(
        fx.store.fee_list_items(&zeta).unwrap(),
        [item("2"), item("1")]
    );

    // No two names that look the same, and none that is taken otherwise.
    for name in [
        "zeta  kasse",
        "ZETA KASSE",
        "",
        "  ",
        "Preisliste",
        "Beihilfe des Bundes",
        "a\tb",
        &"x".repeat(81),
    ] {
        assert!(
            fx.store.add_fee_list(user, name, &[item("3")]).is_err(),
            "{name:?}"
        );
    }
    assert!(
        fx.store
            .rename_fee_list(user, &aemter, "Zeta kasse")
            .is_err()
    );
    assert_eq!(fx.store.fee_lists().unwrap().len(), 2);
    assert_eq!(
        fx.store.fee_list_named("ZETA   KASSE").unwrap().unwrap().id,
        zeta
    );

    fx.store.rename_fee_list(user, &zeta, "zeta kasse").unwrap();
    fx.store
        .rename_fee_list(user, &aemter, &"y".repeat(80))
        .unwrap();
    assert_eq!(names(&fx), [&*"y".repeat(80), "zeta kasse"]);

    let before = fx.store.fee_lists().unwrap()[1].imported_at.clone();
    fx.store
        .replace_fee_list(user, &zeta, &[item("3")])
        .unwrap();
    assert_eq!(fx.store.fee_list_items(&zeta).unwrap(), [item("3")]);
    let after = &fx.store.fee_lists().unwrap()[1];
    assert_eq!((after.items, after.name.as_str()), (1, "zeta kasse"));
    assert!(after.imported_at >= before);
    assert_eq!(
        fx.store.fee_list_items(&aemter).unwrap().len(),
        2,
        "untouched"
    );

    fx.store.delete_fee_list(user, &zeta).unwrap();
    assert_eq!(fx.store.fee_lists().unwrap().len(), 1);
    assert!(fx.store.fee_list_items(&zeta).is_err());
    assert!(
        fx.store
            .replace_fee_list(user, &zeta, &[item("3")])
            .is_err()
    );
    assert!(fx.store.delete_fee_list(user, &zeta).is_err());
    fx.assert_chain();
}

#[test]
fn the_list_of_a_patient_is_proposed_until_it_is_deleted() {
    let mut fx = setup();
    let user = fx.user;
    let other = fx
        .store
        .create_patient(user, &MasterData::new("Andere", "Toni", date(1970, 1, 2)))
        .unwrap()
        .id;
    let mut add = |name: &str| {
        let id = fx.store.add_fee_list(user, name, &[fee_item("1", None)]);
        FeeList::Imported(id.unwrap())
    };
    let (north, south) = (add("Kasse Nord"), add("Kasse Süd"));
    let name = |fx: &Fx, id| {
        let export = fx.store.patient_export(id, "Erika").unwrap().unwrap();
        export.patient.fee_list
    };
    assert_eq!(fx.store.proposed_fee_list(fx.patient).unwrap(), None);
    assert_eq!(name(&fx, fx.patient), None);
    for (list, called) in [
        (Some(&north), Some("Kasse Nord")),
        (Some(&FeeList::Beihilfe), Some("Beihilfe des Bundes")),
        (None, None),
        (Some(&south), Some("Kasse Süd")),
    ] {
        fx.store.remember_fee_list(fx.patient, list).unwrap();
        let found = fx.store.proposed_fee_list(fx.patient).unwrap();
        assert_eq!(found.as_ref(), list);
        assert_eq!(name(&fx, fx.patient).as_deref(), called);
    }
    assert_eq!(fx.store.proposed_fee_list(other).unwrap(), None);
    fx.store.remember_fee_list(other, Some(&north)).unwrap();

    // Read in anew or renamed it is still the same list.
    let FeeList::Imported(id) = &south else {
        unreachable!()
    };
    fx.store
        .replace_fee_list(user, id, &[fee_item("2", None)])
        .unwrap();
    fx.store.rename_fee_list(user, id, "Kasse West").unwrap();
    assert_eq!(name(&fx, fx.patient).as_deref(), Some("Kasse West"));

    // Deleted, it is the price list again, for its patients only.
    fx.store.delete_fee_list(user, id).unwrap();
    assert_eq!(fx.store.proposed_fee_list(fx.patient).unwrap(), None);
    assert_eq!(fx.store.proposed_fee_list(other).unwrap(), Some(north));
    // Deleted at another computer in the meantime: no error, nothing kept.
    fx.store.remember_fee_list(other, Some(&south)).unwrap();
    assert_eq!(fx.store.proposed_fee_list(other).unwrap(), None);
    fx.assert_chain();
}

#[test]
fn the_highest_amount_of_a_number_is_told_per_list() {
    let mut fx = setup();
    let user = fx.user;
    let mut none = fee_item("4", None);
    none.min = None;
    for (name, items) in [
        (
            "B",
            vec![fee_item("4", Some(900)), fee_item("4", Some(1500))],
        ),
        ("A", vec![fee_item("4", None)]),
        ("C", vec![fee_item("5", Some(700))]),
        ("D", vec![none]),
    ] {
        fx.store.add_fee_list(user, name, &items).unwrap();
    }
    let found: Vec<(String, i64)> = fx
        .store
        .fee_list_maxima("4")
        .unwrap()
        .into_iter()
        .map(|m| (m.name, m.max.0))
        .collect();
    assert_eq!(found, [("A".into(), 100), ("B".into(), 1500)]);
}

/// REQ-GOBD-3: a record waits for the last of its documents.
#[test]
fn invoices_keep_a_record_from_being_deleted() {
    let mut fx = setup();
    let i = fx.invoice(5000);
    fx.pay(&i.id, 1000).unwrap();
    fx.cancel(&i.id).unwrap();
    let new = NewReminder {
        issued_on: today(),
        due_on: today(),
        fee: Cents::ZERO,
        interest: Cents::ZERO,
    };
    let other = fx.invoice(700).id;
    fx.store
        .add_reminder(fx.user, &other, &new, |_, _| {
            Ok(Rendered {
                content: "{}".into(),
                pdf: format!("Mahnung {NEEDLE}").into_bytes(),
            })
        })
        .unwrap();
    let p = fx.pay(&other, 700).unwrap();
    fx.store.reverse_payment(fx.user, &p).unwrap();
    fx.store
        .set_closing(fx.user, &other, Some(&Closing::Settled))
        .unwrap();
    fx.store
        .save_invoice_draft(fx.user, fx.patient, NEEDLE)
        .unwrap();

    // The services were recorded today, so the record is kept for ten years.
    let ended = Some(date(2012, 5, 31));
    let r = fx
        .store
        .set_treatment_end(fx.user, fx.patient, ended)
        .unwrap();
    assert_eq!(r.retain_until, today().checked_add(10.years()).ok());

    // Treatment ended long ago, the invoices are from this year.
    fx.store
        .conn()
        .execute_batch(
            "DROP TRIGGER performed_service_version_no_update; \
             UPDATE performed_service_version SET valid_from = '2012-05-31T10:00:00Z';",
        )
        .unwrap();
    let r = fx
        .store
        .set_treatment_end(fx.user, fx.patient, ended)
        .unwrap();
    let until = date(today().year() + 8, 12, 31);
    assert_eq!(r.retain_until, Some(until));
    assert!(fx.store.purge_patient(fx.user, fx.patient, until).is_err());

    let files = |dir: &std::path::Path| -> usize {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| fs::read_dir(e.unwrap().path()).unwrap().count())
            .sum()
    };
    assert_eq!(
        files(&fx.dir.attachments()),
        4,
        "three documents, a reminder"
    );
    let after = until.tomorrow().unwrap();
    assert_eq!(r.state(after), RetentionState::Loeschbar);
    fx.store.purge_patient(fx.user, fx.patient, after).unwrap();
    for table in [
        "invoice",
        "invoice_line",
        "invoice_draft",
        "payment",
        "invoice_closing",
        "dunning",
        "performed_service",
        "performed_service_version",
        "blob",
    ] {
        assert_eq!(fx.count(table), 0, "{table}");
    }
    assert_eq!(files(&fx.dir.attachments()), 0);
    fx.assert_chain();

    // Nothing readable is left in the database either.
    let copy = fx.dir.root().join("klartext.db");
    fx.store
        .conn()
        .execute_batch(&format!(
            "ATTACH DATABASE '{}' AS plain KEY ''; SELECT sqlcipher_export('plain'); \
             DETACH DATABASE plain;",
            copy.display()
        ))
        .unwrap();
    let bytes = fs::read(&copy).unwrap();
    let needle = NEEDLE.as_bytes();
    assert!(!bytes.windows(needle.len()).any(|w| w == needle));
}

#[test]
fn a_document_from_2016_is_kept_eight_years() {
    let fx = setup();
    let rules = fx.store.retention_rules().unwrap();
    let until = |day: Date| {
        openprax_domain::retention::applicable_rule(
            &rules,
            openprax_domain::retention::RecordClass::BookingRecord,
            day,
        )
        .unwrap()
        .retain_until(day)
    };
    assert_eq!(until(date(2016, 3, 1)), date(2024, 12, 31));
    assert_eq!(until(date(2026, 3, 1)), date(2034, 12, 31));
}
