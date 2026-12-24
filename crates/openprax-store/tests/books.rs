//! Receipts, bookings and assets through the store (P7-07, P7-08, P7-16).

use std::fs;

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::accounting::ReceiptKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{Role, UserId};
use openprax_store::receipts::{Added, NewReceipt, Receipt, ReceiptFilter, ReceiptState};
use openprax_store::retention::today;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
    dir: DataDir,
    store: Store,
    user: UserId,
}

fn setup() -> Fx {
    let tmp = TempDir::new().unwrap();
    let dir = DataDir::new(tmp.path().join("p"));
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
        .unwrap()
        .with_kdf(KdfParams::insecure_for_tests());
    let user = store
        .create_user(None, "erika", "Erika", Role::Inhaber, "ein-langes-passwort")
        .unwrap()
        .id;
    Fx {
        _tmp: tmp,
        dir,
        store,
        user,
    }
}

const BILL: &[u8] = b"%PDF-1.7 Rechnung";

fn file<'a>(name: &'a str, data: &'a [u8]) -> NewReceipt<'a> {
    NewReceipt {
        kind: ReceiptKind::File,
        received_on: today(),
        name,
        data,
    }
}

impl Fx {
    fn receipt(&mut self, name: &str, data: &[u8]) -> Receipt {
        match self
            .store
            .add_receipt(self.user, &file(name, data))
            .unwrap()
        {
            Added::New(r) => r,
            Added::Known(r) => panic!("known: {r:?}"),
        }
    }

    fn count(&self, table: &str) -> i64 {
        self.store
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    /// The number of rows of every table.
    fn state(&self) -> Vec<(String, i64)> {
        let tables: Vec<String> = self
            .store
            .conn()
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        tables
            .into_iter()
            .map(|t| {
                let n = self.count(&format!("\"{t}\""));
                (t, n)
            })
            .collect()
    }

    /// Whatever step fails, nothing of `action` is left.
    fn fails_at_every_step<T>(
        &mut self,
        steps: &[&str],
        mut action: impl FnMut(&mut Self) -> Result<T, StoreError>,
    ) {
        let before = self.state();
        for step in steps {
            self.store
                .conn()
                .execute_batch(&format!(
                    "CREATE TEMP TRIGGER fail AFTER INSERT ON main.{step} \
                     BEGIN SELECT RAISE(ABORT, 'injected'); END;"
                ))
                .unwrap();
            let e = action(self).err().expect(step).to_string();
            assert!(e.contains("injected"), "{step}: {e}");
            self.store
                .conn()
                .execute_batch("DROP TRIGGER temp.fail;")
                .unwrap();
            assert_eq!(self.state(), before, "{step}");
        }
    }

    fn assert_chain(&self) {
        let report = self.store.verify_chain(None).unwrap();
        assert!(report.is_ok(), "{report:?}");
    }
}

#[track_caller]
fn refused<T: std::fmt::Debug>(done: Result<T, StoreError>, because: &str) {
    let e = done.unwrap_err().to_string();
    assert!(e.contains(because), "{e}");
}

#[test]
fn req_acc_1_receipts_are_kept_unchanged_with_numbers() {
    let mut fx = setup();
    let year = today().year();
    let a = fx.receipt("C:\\Belege\\miete.pdf", BILL);
    assert_eq!(a.number.to_string(), format!("B{year}-0001"));
    assert_eq!(
        (a.name.as_str(), a.mime.as_str()),
        ("miete.pdf", "application/pdf")
    );
    assert_eq!((a.state.clone(), a.size), (ReceiptState::New, 17));
    assert_eq!(a.added_by, "Erika");
    let b = fx.receipt("strom.xml", b"<?xml version=\"1.0\"?><a/>");
    assert_eq!((b.number.no, b.mime.as_str()), (2, "text/xml"));
    assert_eq!(
        fx.store.receipt_data(&a.id).unwrap(),
        (a.clone(), BILL.to_vec())
    );

    // The same file under another name.
    let again = fx
        .store
        .add_receipt(fx.user, &file("kopie.pdf", BILL))
        .unwrap();
    assert_eq!(again, Added::Known(a.clone()));
    assert_eq!((fx.count("receipt"), fx.count("blob")), (2, 2));

    assert_eq!(
        fx.store.receipts(ReceiptFilter::Year(year)).unwrap(),
        [a.clone(), b.clone()]
    );
    assert_eq!(
        fx.store.receipts(ReceiptFilter::Year(year - 1)).unwrap(),
        []
    );
    assert_eq!(fx.store.receipts(ReceiptFilter::Open).unwrap(), [a, b]);
    assert_eq!(fx.store.receipt_years().unwrap(), [year]);
    fx.assert_chain();
}

#[test]
fn what_is_no_receipt() {
    let mut fx = setup();
    let before = fx.state();
    let mut add = |f: &NewReceipt<'_>| fx.store.add_receipt(fx.user, f);
    refused(add(&file("leer.pdf", b"")), "leer");
    refused(add(&file("a.exe", b"MZ\0\0")), "Diese Art von Datei");
    let tomorrow = NewReceipt {
        received_on: today().tomorrow().unwrap(),
        ..file("a.pdf", BILL)
    };
    refused(add(&tomorrow), "in der Zukunft");
    assert_eq!(fx.state(), before);
    assert!(fx.store.receipt("gibt-es-nicht").unwrap().is_none());
    refused(fx.store.receipt_data("gibt-es-nicht"), "nicht gefunden");
}

/// REQ-ACC-2: findable with name, time and reason.
#[test]
fn req_acc_2_putting_a_receipt_aside() {
    let mut fx = setup();
    let r = fx.receipt("privat.pdf", BILL);
    refused(fx.store.discard_receipt(fx.user, &r.id, "  "), "warum");
    refused(
        fx.store.restore_receipt(fx.user, &r.id),
        "nicht aussortiert",
    );
    fx.store
        .discard_receipt(fx.user, &r.id, " privat bezahlt ")
        .unwrap();
    refused(
        fx.store.discard_receipt(fx.user, &r.id, "doppelt"),
        "schon aussortiert",
    );
    assert_eq!(fx.store.receipts(ReceiptFilter::Open).unwrap(), []);
    let found = fx
        .store
        .receipts(ReceiptFilter::Year(r.number.year))
        .unwrap();
    assert_eq!(found[0].name, "privat.pdf");
    let ReceiptState::Discarded { reason, at, by } = &found[0].state else {
        panic!("{found:?}");
    };
    assert_eq!((reason.as_str(), by.as_str()), ("privat bezahlt", "Erika"));
    assert!(at.parse::<jiff::Timestamp>().is_ok());
    // Adding the file again says so instead of bringing it back.
    let again = fx.store.add_receipt(fx.user, &file("x.pdf", BILL)).unwrap();
    assert_eq!(again, Added::Known(found[0].clone()));

    fx.store.restore_receipt(fx.user, &r.id).unwrap();
    assert_eq!(fx.store.receipt(&r.id).unwrap(), Some(r.clone()));
    refused(
        fx.store.discard_receipt(fx.user, "x", "y"),
        "nicht gefunden",
    );
    fx.assert_chain();
}

#[test]
fn an_own_receipt_carries_its_number() {
    let mut fx = setup();
    fx.receipt("a.pdf", BILL);
    let own = fx
        .store
        .create_receipt(fx.user, "Eigenbeleg.pdf", |n| {
            Ok(format!("%PDF-1.7 {n}").into_bytes())
        })
        .unwrap();
    assert_eq!((own.kind, own.number.no), (ReceiptKind::Own, 2));
    let (_, data) = fx.store.receipt_data(&own.id).unwrap();
    assert_eq!(data, format!("%PDF-1.7 {}", own.number).into_bytes());

    let before = fx.state();
    let failed = fx.store.create_receipt(fx.user, "Eigenbeleg.pdf", |_| {
        Err(StoreError::Invalid("kein Papier".into()))
    });
    refused(failed, "kein Papier");
    assert_eq!(fx.state(), before);
}

#[test]
fn a_failure_leaves_no_half_receipt() {
    let mut fx = setup();
    let old = fx.receipt("a.pdf", BILL);
    let new = |fx: &mut Fx| fx.store.add_receipt(fx.user, &file("b.pdf", b"%PDF-1.4 b"));
    fx.fails_at_every_step(&["blob", "receipt", "audit_event"], new);
    fx.fails_at_every_step(&["receipt_closing", "audit_event"], |fx| {
        fx.store.discard_receipt(fx.user, &old.id, "doppelt")
    });
    // The disk is full, or the folder is gone.
    let before = fx.state();
    let folder = fx.dir.attachments();
    let aside = folder.with_extension("aside");
    fs::rename(&folder, &aside).unwrap();
    fs::write(&folder, "in the way").unwrap();
    assert!(new(&mut fx).is_err());
    assert_eq!(fx.state(), before);
    fs::remove_file(&folder).unwrap();
    fs::rename(&aside, &folder).unwrap();
    new(&mut fx).unwrap();
    fx.assert_chain();
}

/// T74: a file can be a receipt and an attachment at the same time. Deleting
/// the record of the patient must not take it away from the accounting.
#[test]
fn deleting_a_patient_does_not_touch_receipts() {
    let mut fx = setup();
    let patient = fx
        .store
        .create_patient(fx.user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    let bill = fx.receipt("labor.pdf", BILL);
    for (name, data) in [("labor.pdf", BILL), ("befund.pdf", b"%PDF-1.4 Befund")] {
        fx.store
            .add_attachment(fx.user, patient, None, name, data)
            .unwrap();
    }
    assert_eq!(fx.count("blob"), 2);
    fx.store
        .conn()
        .execute_batch(
            "DROP TRIGGER attachment_no_update; \
             UPDATE attachment SET imported_at = '2012-05-31T10:00:00Z';",
        )
        .unwrap();
    fx.store
        .set_treatment_end(fx.user, patient, Some(date(2012, 5, 31)))
        .unwrap();
    fx.store.purge_patient(fx.user, patient, today()).unwrap();
    assert_eq!((fx.count("attachment"), fx.count("receipt")), (0, 1));
    assert_eq!(fx.count("blob"), 1, "the file of the attachment is gone");
    assert_eq!(fx.store.receipt_data(&bill.id).unwrap().1, BILL);
}

/// The list of open receipts among many.
#[test]
fn reading_uses_the_indexes() {
    let fx = setup();
    let mut stmt = fx
        .store
        .conn()
        .prepare(
            "EXPLAIN QUERY PLAN SELECT 1 FROM receipt r WHERE NOT EXISTS \
             (SELECT 1 FROM booking_receipt l WHERE l.receipt_id = r.id \
              AND NOT EXISTS (SELECT 1 FROM booking x WHERE x.reverses_id = l.booking_id))",
        )
        .unwrap();
    let plan: Vec<String> = stmt
        .query_map([], |r| r.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // One walk over the receipts, everything else is looked up.
    let scans = plan.iter().filter(|p| p.starts_with("SCAN")).count();
    assert_eq!(scans, 1, "{plan:?}");
}
