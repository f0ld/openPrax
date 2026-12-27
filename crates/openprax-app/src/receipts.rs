//! Receipts of the practice (P7-07, REQ-ACC-1 to REQ-ACC-4).
//!
//! Who records expenses sees the receipts, except those of bookings that are
//! only for the Inhaber, such as wages (assumption A-52).

use std::path::Path;

use jiff::civil::Date;
use openprax_catalogs::euer;
use openprax_docs::own_receipt::{OwnReceiptDoc, own_receipt_pdf};
use openprax_docs::{Field, PracticeHeader};
use openprax_domain::accounting::{ReceiptKind, is_overdue};
use openprax_domain::{Cents, Permission};
use openprax_store::StoreError;
use openprax_store::receipts::{Added, NewReceipt, Receipt, ReceiptFilter, ReceiptState};
use openprax_store::retention::today;

use crate::billing::write_new;
use crate::calendar::invalid;
use crate::einvoice::{EInvoice, is_einvoice, read_einvoice};
use crate::{AppError, Session};

pub(crate) const HIDDEN: &str = "Nur für den Inhaber sichtbar";

/// An expense for which there is no bill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnReceipt {
    pub day: Date,
    pub party: String,
    pub text: String,
    pub amount: Cents,
    /// Why there is no bill.
    pub reason: String,
}

/// For the tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReceiptCounts {
    pub open: usize,
    /// Of these, waiting for more than ten days (REQ-ACC-4).
    pub overdue: usize,
}

/// Whether one of the categories is only for the Inhaber. A category this
/// version does not know is hidden as well.
pub(crate) fn owner_only<'a>(categories: impl IntoIterator<Item = &'a String>) -> bool {
    categories
        .into_iter()
        .any(|key| euer::category(key).is_none_or(|c| c.owner_only))
}

impl Session {
    fn is_hidden(&self, r: &Receipt) -> bool {
        self.require(Permission::Accounting).is_err() && owner_only(&r.categories)
    }

    fn masked(&self, mut r: Receipt) -> Receipt {
        if self.is_hidden(&r) {
            HIDDEN.clone_into(&mut r.name);
            if let ReceiptState::Discarded { reason, .. } = &mut r.state {
                HIDDEN.clone_into(reason);
            }
        }
        r
    }

    /// Refuses a receipt that this person must not open, and so not put aside
    /// or bring back either.
    fn reachable_receipt(&self, id: &str) -> Result<(), AppError> {
        self.require(Permission::RecordExpenses)?;
        let receipt = self.store.receipt(id)?.ok_or(AppError::NotFound)?;
        if self.is_hidden(&receipt) {
            return Err(AppError::Forbidden);
        }
        Ok(())
    }

    /// Oldest first. What is only for the Inhaber has no name for others.
    pub fn receipts(&self, filter: ReceiptFilter) -> Result<Vec<Receipt>, AppError> {
        self.require(Permission::RecordExpenses)?;
        let list = self.store.receipts(filter)?;
        Ok(list.into_iter().map(|r| self.masked(r)).collect())
    }

    pub fn receipt_counts(&self, today: Date) -> Result<ReceiptCounts, AppError> {
        let open = self.receipts(ReceiptFilter::Open)?;
        Ok(ReceiptCounts {
            open: open.len(),
            overdue: open
                .iter()
                .filter(|r| is_overdue(r.received_on, today))
                .count(),
        })
    }

    pub fn receipt_years(&self) -> Result<Vec<i16>, AppError> {
        self.require(Permission::RecordExpenses)?;
        Ok(self.store.receipt_years()?)
    }

    /// Keeps a file unchanged, an e-invoice also if it cannot be read.
    /// `scanned` says that it is the picture of a paper. A file that is there
    /// already is only pointed out.
    pub fn add_receipt(
        &mut self,
        name: &str,
        data: &[u8],
        scanned: bool,
        received_on: Date,
    ) -> Result<Added, AppError> {
        self.require(Permission::RecordExpenses)?;
        let file = NewReceipt {
            kind: if is_einvoice(data) {
                ReceiptKind::EInvoice
            } else if scanned {
                ReceiptKind::Scan
            } else {
                ReceiptKind::File
            },
            received_on,
            name,
            data,
        };
        let me = self.me();
        Ok(match self.store.add_receipt(me, &file)? {
            Added::New(r) => Added::New(r),
            Added::Known(r) => Added::Known(self.masked(r)),
        })
    }

    /// Writes an Eigenbeleg and keeps it like any other receipt.
    pub fn create_own_receipt(&mut self, own: &OwnReceipt) -> Result<Receipt, AppError> {
        self.require(Permission::RecordExpenses)?;
        for (value, message) in [
            (&own.party, "Bitte angeben, an wen gezahlt wurde."),
            (&own.text, "Bitte angeben, wofür gezahlt wurde."),
            (
                &own.reason,
                "Bitte angeben, warum es keine Rechnung oder Quittung gibt.",
            ),
        ] {
            if value.trim().is_empty() {
                return Err(invalid(message));
            }
        }
        if own.amount <= Cents::ZERO {
            return Err(invalid("Bitte den Betrag angeben."));
        }
        if own.day > today() {
            return Err(invalid("Das Datum der Ausgabe liegt in der Zukunft."));
        }
        let practice = self.practice()?;
        let field = |label: &str, value: &str| Field {
            label: label.into(),
            value: value.trim().into(),
        };
        let mut doc = OwnReceiptDoc {
            practice: PracticeHeader {
                name: practice.name,
                owner: practice.owner,
                address: practice.address.replace('\n', ", "),
            },
            number: String::new(),
            fields: vec![
                field("Gezahlt an", &own.party),
                field("Wofür", &own.text),
                field(
                    "Datum der Ausgabe",
                    &own.day.strftime("%d.%m.%Y").to_string(),
                ),
                field("Betrag", &own.amount.to_string()),
                field("Grund für den Eigenbeleg", &own.reason),
            ],
            author: self.user().display_name.clone(),
            created: jiff::Zoned::now()
                .strftime("%d.%m.%Y, %H:%M Uhr")
                .to_string(),
        };
        let me = self.me();
        Ok(self.store.create_receipt(me, "Eigenbeleg.pdf", |number| {
            doc.number = number.to_string();
            own_receipt_pdf(&doc).map_err(|e| StoreError::Invalid(e.to_string()))
        })?)
    }

    /// The file for the preview. Not logged, like the lists of the module:
    /// a receipt says nothing about a patient as a rule.
    pub fn open_receipt(&self, id: &str) -> Result<(Receipt, Vec<u8>), AppError> {
        self.reachable_receipt(id)?;
        Ok(self.store.receipt_data(id)?)
    }

    /// What an e-invoice says, read again from the file. `None` if the receipt
    /// is something else.
    pub fn receipt_einvoice(&self, id: &str) -> Result<Option<EInvoice>, AppError> {
        let (receipt, data) = self.open_receipt(id)?;
        if receipt.kind != ReceiptKind::EInvoice {
            return Ok(None);
        }
        Ok(Some(read_einvoice(&data)?))
    }

    /// Writes a receipt decrypted to `dest`; the interface confirms first. It
    /// is logged before the file exists.
    pub fn export_receipt(&mut self, id: &str, dest: &Path) -> Result<(), AppError> {
        let (receipt, data) = self.open_receipt(id)?;
        if dest.exists() {
            return Err(invalid(format!("{} existiert bereits", dest.display())));
        }
        let me = self.me();
        self.store
            .log_access(me, None, &format!("receipt_export: {}", receipt.number))?;
        write_new(dest, &data)
    }

    /// Puts a receipt aside that needs no booking (REQ-ACC-2).
    pub fn discard_receipt(&mut self, id: &str, reason: &str) -> Result<(), AppError> {
        self.reachable_receipt(id)?;
        let me = self.me();
        Ok(self.store.discard_receipt(me, id, reason)?)
    }

    pub fn restore_receipt(&mut self, id: &str) -> Result<(), AppError> {
        self.reachable_receipt(id)?;
        let me = self.me();
        Ok(self.store.restore_receipt(me, id)?)
    }
}

#[cfg(test)]
mod tests {
    use crate::einvoice::Picture;
    use openprax_domain::Role;

    use super::*;
    use crate::billing::tests::{KDF, setup};

    const PASSWORD: &str = "ein-langes-passwort";
    const BILL: &[u8] = b"%PDF-1.7 Rechnung";

    fn own() -> OwnReceipt {
        OwnReceipt {
            day: today(),
            party: "Parkhaus Mitte".into(),
            text: "Parken bei einem Hausbesuch".into(),
            amount: Cents(450),
            reason: "Der Automat gab keine Quittung aus.".into(),
        }
    }

    #[test]
    fn receipts_need_their_right() {
        let (tmp, dir, mut s, _) = setup();
        let Added::New(r) = s.add_receipt("a.pdf", BILL, false, today()).unwrap() else {
            panic!("new");
        };
        for role in [Role::Therapeut, Role::Empfang, Role::Abrechnung] {
            s.create_user(role.as_str(), role.as_str(), role, PASSWORD)
                .unwrap();
        }
        drop(s);
        for (login, allowed) in [
            ("erika", true),
            ("Abrechnung", true),
            ("Therapeut", false),
            ("Empfang", false),
        ] {
            let mut s = crate::Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
            let check = |what: &str, r: Result<(), AppError>| {
                let forbidden = matches!(r, Err(AppError::Forbidden));
                assert_eq!(!forbidden, allowed, "{login}: {what}: {r:?}");
            };
            check("list", s.receipts(ReceiptFilter::Open).map(drop));
            check("counts", s.receipt_counts(today()).map(drop));
            check("years", s.receipt_years().map(drop));
            check("add", s.add_receipt("a.pdf", BILL, true, today()).map(drop));
            check("own", s.create_own_receipt(&own()).map(drop));
            check("open", s.open_receipt(&r.id).map(drop));
            check("invoice", s.receipt_einvoice(&r.id).map(drop));
            let dest = tmp.path().join(format!("{login}.pdf"));
            check("export", s.export_receipt(&r.id, &dest));
            assert_eq!(dest.exists(), allowed);
            check("discard", s.discard_receipt(&r.id, "doppelt"));
            check("restore", s.restore_receipt(&r.id));
        }
    }

    #[test]
    fn exporting_is_logged_and_overwrites_nothing() {
        let (tmp, _dir, mut s, _) = setup();
        let Added::New(r) = s.add_receipt("a.pdf", BILL, true, today()).unwrap() else {
            panic!("new");
        };
        assert_eq!(r.kind, ReceiptKind::Scan);
        let dest = tmp.path().join("beleg.pdf");
        s.export_receipt(&r.id, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BILL, "the same bytes");
        let entry = format!("receipt_export: {}", r.number);
        let logged = |s: &Session| s.store.last_logged(&entry).unwrap();
        let first = logged(&s);
        assert!(first.is_some());
        let e = s.export_receipt(&r.id, &dest).unwrap_err();
        assert!(e.to_string().contains("existiert bereits"));
        assert_eq!(logged(&s), first);
        assert!(matches!(s.open_receipt("x"), Err(AppError::NotFound)));
    }

    /// REQ-ACC-3: the structured part is the bill, and it is kept even if it
    /// cannot be read.
    #[test]
    fn req_acc_3_an_e_invoice_is_kept_and_read_again() {
        let (_tmp, _dir, mut s, _) = setup();
        let xml = include_bytes!("../tests/fixtures/einvoice/cii-invoice.xml");
        let mut add = |name: &str, data: &[u8]| {
            let added = s.add_receipt(name, data, false, today()).unwrap();
            let Added::New(r) = added else { panic!("new") };
            r
        };
        let good = add("rechnung.xml", xml);
        let damaged = add("halb.xml", &xml[..xml.len() / 2]);
        let pdf = add("a.pdf", BILL);
        let kinds = [good.kind, damaged.kind, pdf.kind];
        let (file, e_invoice) = (ReceiptKind::File, ReceiptKind::EInvoice);
        assert_eq!(kinds, [e_invoice, e_invoice, file]);
        assert_eq!(s.open_receipt(&good.id).unwrap().1, xml, "the same bytes");
        let read = s.receipt_einvoice(&good.id).unwrap().unwrap();
        assert_eq!(read.seller, "Labor Beispiel GbR");
        let e = s.receipt_einvoice(&damaged.id).unwrap_err().to_string();
        assert!(e.contains("lässt sich nicht lesen"), "{e}");
        assert_eq!(s.receipt_einvoice(&pdf.id).unwrap(), None);

        // Inside a PDF (P7-13).
        let xml = std::str::from_utf8(xml).unwrap();
        let hybrid = crate::einvoice::tests::pdf("1,00 EUR", &[("factur-x.xml", xml)]);
        let added = s.add_receipt("r.pdf", &hybrid, true, today()).unwrap();
        let Added::New(r) = added else { panic!("new") };
        assert_eq!((r.kind, r.mime.as_str()), (e_invoice, "application/pdf"));
        let read = s.receipt_einvoice(&r.id).unwrap().unwrap();
        assert_eq!(read.picture, Some(Picture::TotalNotFound));
    }

    #[test]
    fn an_own_receipt_says_why() {
        let (_tmp, _dir, mut s, _) = setup();
        let wrong: [fn(&mut OwnReceipt); 6] = [
            |o| o.party = " ".into(),
            |o| o.text.clear(),
            |o| o.reason.clear(),
            |o| o.amount = Cents::ZERO,
            |o| o.amount = Cents(-1),
            |o| o.day = today().tomorrow().unwrap(),
        ];
        for change in wrong {
            let mut o = own();
            change(&mut o);
            assert!(s.create_own_receipt(&o).is_err(), "{o:?}");
        }
        let r = s.create_own_receipt(&own()).unwrap();
        assert_eq!(
            (r.kind, r.name.as_str()),
            (ReceiptKind::Own, "Eigenbeleg.pdf")
        );
        let (_, pdf) = s.open_receipt(&r.id).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }

    /// REQ-ACC-4.
    #[test]
    fn req_acc_4_receipts_wait_ten_days_at_most() {
        let (_tmp, _dir, mut s, _) = setup();
        s.add_receipt("a.pdf", BILL, false, today()).unwrap();
        let counts = |s: &Session, days: i64| {
            let day = today() + jiff::Span::new().days(days);
            let c = s.receipt_counts(day).unwrap();
            (c.open, c.overdue)
        };
        assert_eq!(counts(&s, 10), (1, 0));
        assert_eq!(counts(&s, 11), (1, 1));
        let id = s.receipts(ReceiptFilter::Open).unwrap()[0].id.clone();
        s.discard_receipt(&id, "privat").unwrap();
        assert_eq!(counts(&s, 11), (0, 0));
    }

    #[test]
    fn unknown_categories_are_hidden() {
        let of =
            |keys: &[&str]| owner_only(&keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>());
        assert!(!of(&[]));
        assert!(!of(&["rent"]));
        assert!(of(&["rent", "staff"]));
        assert!(of(&["from-a-later-version"]));
    }
}
