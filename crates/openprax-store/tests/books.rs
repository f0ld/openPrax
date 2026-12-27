//! Receipts, bookings and assets through the store (P7-07, P7-08, P7-16).

use std::fs;

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::accounting::{
    AssetKind, Category, ReceiptKind, Rule, Side, VatRegime, YearItemKind,
};
use openprax_domain::assets::{AssetData, DisposalKind};
use openprax_domain::booking::{
    BankEntryRef, BookingData, BookingWay, Entertainment, LineData, Recurrence,
};
use openprax_domain::depreciation::{Method, Opening};
use openprax_domain::patient::MasterData;
use openprax_domain::tax_year::{SmallAssets, YearAnswers};
use openprax_domain::year_items::{Basis, CashMonth, YearItemData};
use openprax_domain::{Cents, Role, UserId};
use openprax_store::assets::{AssetLink, StoredAsset};
use openprax_store::audit::{self, Op};
use openprax_store::bookings::{BookedAsset, NewBooking, StoredBooking};
use openprax_store::receipts::{Added, NewReceipt, Receipt, ReceiptFilter, ReceiptState};
use openprax_store::retention::today;
use openprax_store::year_close::Frozen;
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

// --- Assets (P7-16) ----------------------------------------------------------

/// A couch for 1,200.00 € bought on 15 April 2026, for ten years.
fn couch(method: Method) -> AssetData {
    AssetData {
        name: "Behandlungsliege".into(),
        note: String::new(),
        kind: AssetKind::Other,
        electric: false,
        acquired_on: date(2026, 4, 15),
        cost: Cents(120_000),
        net: Cents(120_000),
        pieces: 1,
        method,
        opening: None,
    }
}

const LINEAR: Method = Method::Linear { months: 120 };
const DECLINING: Method = Method::Declining {
    months: 120,
    rate: 3000,
    linear_from: None,
};

fn regular(a: &StoredAsset, year: i16) -> i64 {
    a.schedule().unwrap().unwrap().year(year).unwrap().regular.0
}

impl Fx {
    /// Written here, because locking is a ticket of its own (P7-21).
    fn lock(&mut self, no: i64, until: &str) {
        let user = self.user;
        self.store
            .write(Some(user), |tx| {
                tx.execute(
                    "INSERT INTO period_lock VALUES (?1, ?2, 'Test', 'now', ?3)",
                    (no, until, user.to_string()),
                )?;
                audit::record_row(tx, Some(user), "period_lock", &no.to_string(), Op::Insert)
            })
            .unwrap();
    }

    fn answer(&mut self, change: impl FnOnce(&mut YearAnswers)) -> Result<(), StoreError> {
        let mut a = self.store.year_answers(2026).unwrap();
        change(&mut a);
        self.store.save_year_answers(self.user, 2026, &a)
    }
}

/// REQ-ACC-12, through the database.
#[test]
fn req_acc_12_depreciation_is_computed_from_what_is_stored() {
    let mut fx = setup();
    let linear = fx.store.add_asset(fx.user, &couch(LINEAR)).unwrap();
    let declining = fx.store.add_asset(fx.user, &couch(DECLINING)).unwrap();
    let list = fx.store.assets(false).unwrap();
    assert_eq!(list, [linear, declining]);
    assert_eq!(
        (regular(&list[0], 2026), regular(&list[0], 2027)),
        (9_000, 12_000)
    );
    assert_eq!(
        (regular(&list[1], 2026), regular(&list[1], 2027)),
        (27_000, 27_900)
    );
    fx.assert_chain();
}

/// Every field and every method comes back as it was saved.
#[test]
fn assets_are_stored_completely() {
    let mut fx = setup();
    fx.answer(|a| a.small_assets = Some(SmallAssets::Pool))
        .unwrap();
    let car = AssetData {
        kind: AssetKind::Car,
        electric: true,
        method: Method::ElectricCar,
        note: "Fahrgestellnummer 1".into(),
        ..couch(LINEAR)
    };
    let old = AssetData {
        acquired_on: date(2024, 5, 1),
        method: Method::Declining {
            months: 120,
            rate: 2000,
            linear_from: Some(2027),
        },
        opening: Some(Opening {
            year: 2026,
            value: Cents(70_000),
            special: Cents(10_000),
        }),
        ..couch(LINEAR)
    };
    let pool = AssetData {
        kind: AssetKind::Pool,
        method: Method::Pool,
        net: Cents(60_000),
        ..couch(LINEAR)
    };
    let low_value = AssetData {
        kind: AssetKind::LowValue,
        method: Method::AtOnce,
        net: Cents(100_000),
        pieces: 4,
        ..couch(LINEAR)
    };
    let software = AssetData {
        kind: AssetKind::Intangible,
        ..couch(Method::AtOnce)
    };
    for data in [car, old, pool, low_value, software, couch(Method::Never)] {
        let added = fx.store.add_asset(fx.user, &data).unwrap();
        assert_eq!(added.data, data);
        assert_eq!(fx.store.asset(&added.id).unwrap(), added);
    }
    fx.assert_chain();
}

#[test]
fn an_asset_without_a_figure_is_not_saved() {
    let mut fx = setup();
    let before = fx.state();
    for (change, because) in [
        (
            (|a| a.method = Method::Linear { months: 6 }) as fn(&mut AssetData),
            "Nutzungsdauer",
        ),
        (|a| a.name.clear(), "Bezeichnung"),
        (|a| a.acquired_on = date(2020, 1, 1), "vor 2025"),
        (
            |a| {
                a.kind = AssetKind::Pool;
                a.method = Method::Pool;
                a.net = Cents(50_000);
            },
            "kein Sammelposten gewählt",
        ),
    ] {
        let mut data = couch(LINEAR);
        change(&mut data);
        refused(fx.store.add_asset(fx.user, &data), because);
    }
    assert_eq!(fx.state(), before);
}

#[test]
fn assets_are_corrected_with_versions() {
    let mut fx = setup();
    let a = fx.store.add_asset(fx.user, &couch(LINEAR)).unwrap();
    assert_eq!(fx.store.change_asset(fx.user, &a.id, &a.data).unwrap(), a);
    assert_eq!(fx.count("asset_version"), 1, "nothing changed");
    let cheaper = AssetData {
        cost: Cents(60_000),
        net: Cents(60_000),
        ..a.data.clone()
    };
    let b = fx.store.change_asset(fx.user, &a.id, &cheaper).unwrap();
    assert_eq!((b.version, regular(&b, 2027)), (2, 6_000));
    let history = fx.store.asset_history(&a.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!((history[0].version, &history[1].data), (2, &a.data));
    assert_eq!(history[0].author_name, "Erika");

    refused(fx.store.void_asset(fx.user, &a.id, " "), "Grund");
    fx.store.void_asset(fx.user, &a.id, "doppelt").unwrap();
    assert_eq!(fx.store.assets(false).unwrap(), []);
    let all = fx.store.assets(true).unwrap();
    assert_eq!(all[0].void.as_deref(), Some("doppelt"));
    assert_eq!(all[0].schedule().unwrap(), None);
    let gone = "als Irrtum gekennzeichnet";
    refused(fx.store.change_asset(fx.user, &a.id, &cheaper), gone);
    refused(fx.store.void_asset(fx.user, &a.id, "x"), gone);
    refused(
        fx.store
            .dispose_asset(fx.user, &a.id, today(), DisposalKind::Sold, ""),
        gone,
    );
    refused(fx.store.asset("x"), "nicht gefunden");
    fx.assert_chain();
}

#[test]
fn special_depreciation_and_disposal() {
    let mut fx = setup();
    let id = fx.store.add_asset(fx.user, &couch(LINEAR)).unwrap().id;
    let user = fx.user;
    let add = |fx: &mut Fx, year, cents| {
        fx.store
            .add_special_depreciation(user, &id, year, Cents(cents))
    };
    refused(add(&mut fx, 2026, 48_001), "zu hoch");
    refused(add(&mut fx, 2026, 0), "Sonderabschreibung");
    refused(add(&mut fx, 2025, 100), "Sonderabschreibung");
    refused(add(&mut fx, today().year() + 1, 100), "noch nicht begonnen");
    add(&mut fx, 2026, 40_000).unwrap();
    refused(add(&mut fx, 2026, 8_001), "zu hoch");
    let a = fx.store.asset(&id).unwrap();
    let y = a.schedule().unwrap().unwrap().year(2026).unwrap();
    assert_eq!(
        (y.regular, y.special, y.closing),
        (Cents(9_000), Cents(40_000), Cents(71_000))
    );

    // Sold too early for it: first one, then the other.
    let sell = |fx: &mut Fx, day| {
        fx.store
            .dispose_asset(user, &id, day, DisposalKind::Sold, " an Praxis B ")
    };
    refused(sell(&mut fx, date(2026, 8, 1)), "Steuerberatung");
    fx.store
        .undo_special_depreciation(user, &id, &a.specials[0].id)
        .unwrap();
    refused(
        fx.store
            .undo_special_depreciation(user, &id, &a.specials[0].id),
        "gibt es nicht mehr",
    );
    refused(sell(&mut fx, today().tomorrow().unwrap()), "Zukunft");
    refused(sell(&mut fx, date(2026, 4, 14)), "vor der Anschaffung");
    refused(fx.store.undo_disposal(user, &id), "noch in der Praxis");
    sell(&mut fx, date(2026, 8, 1)).unwrap();
    refused(sell(&mut fx, date(2026, 9, 1)), "schon abgegangen");
    let a = fx.store.asset(&id).unwrap();
    assert_eq!(a.disposal.as_ref().unwrap().note, "an Praxis B");
    let y = a.schedule().unwrap().unwrap().year(2026).unwrap();
    assert_eq!((y.regular, y.disposed), (Cents(4_000), Cents(116_000)));

    fx.store.undo_disposal(user, &id).unwrap();
    assert_eq!(fx.store.asset(&id).unwrap().disposal, None);
    let home = DisposalKind::Withdrawn {
        value: Cents(50_000),
    };
    let minus = DisposalKind::Withdrawn { value: Cents(-1) };
    refused(
        fx.store.dispose_asset(user, &id, today(), minus, ""),
        "negativ",
    );
    fx.store
        .dispose_asset(user, &id, today(), home, "")
        .unwrap();
    assert_eq!(fx.store.asset(&id).unwrap().disposal.unwrap().kind, home);
    fx.assert_chain();
}

/// REQ-ACC-18 for assets: what was locked keeps its figures.
#[test]
fn a_locked_year_keeps_the_depreciation_it_had() {
    let mut fx = setup();
    let id = fx.store.add_asset(fx.user, &couch(DECLINING)).unwrap().id;
    fx.lock(1, "2026-12-31");
    let user = fx.user;
    let locked = "2026 ist festgeschrieben";
    let change = |fx: &mut Fx, change: fn(&mut AssetData)| {
        let mut data = fx.store.asset(&id).unwrap().data;
        change(&mut data);
        fx.store.change_asset(user, &id, &data)
    };
    refused(
        change(&mut fx, |a| {
            (a.cost, a.net) = (Cents(100_000), Cents(100_000));
        }),
        locked,
    );
    refused(change(&mut fx, |a| a.kind = AssetKind::Office), locked);
    refused(change(&mut fx, |a| a.pieces = 2), locked);
    change(&mut fx, |a| a.name = "Liege, Raum 2".into()).unwrap();
    // The change to equal parts is a decision of a later year.
    let a = change(&mut fx, |a| {
        a.method = Method::Declining {
            months: 120,
            rate: 3000,
            linear_from: Some(2028),
        }
    })
    .unwrap();
    assert_eq!((regular(&a, 2026), regular(&a, 2027)), (27_000, 27_900));

    refused(fx.store.void_asset(user, &id, "Irrtum"), locked);
    refused(
        fx.store
            .add_special_depreciation(user, &id, 2026, Cents(100)),
        locked,
    );
    refused(
        fx.store
            .dispose_asset(user, &id, date(2026, 12, 1), DisposalKind::Scrapped, ""),
        locked,
    );
    refused(fx.store.add_asset(user, &couch(LINEAR)), locked);
    refused(
        fx.answer(|a| a.small_assets = Some(SmallAssets::AtOnce)),
        locked,
    );
    // Locked in the middle of a year: that year is still open.
    fx.lock(2, "2026-12-30");
    fx.store.add_asset(user, &couch(LINEAR)).unwrap();
    fx.assert_chain();
}

#[test]
fn answers_of_a_year_are_versioned_and_fit_the_assets() {
    let mut fx = setup();
    assert_eq!(fx.store.year_answers(2026).unwrap(), YearAnswers::default());
    fx.answer(|a| {
        a.vat_regime = Some(VatRegime::Regular);
        a.input_tax = Some(true);
        a.other.insert("home_office".into(), "no".into());
    })
    .unwrap();
    let a = fx.store.year_answers(2026).unwrap();
    assert!(a.deducts_input_tax());
    assert_eq!(a.other["home_office"], "no");
    assert_eq!(fx.store.year_answers(2025).unwrap(), YearAnswers::default());
    fx.answer(|_| {}).unwrap();
    assert_eq!(fx.count("tax_year_version"), 1, "nothing changed");
    // A small business never deducts, whatever was said before.
    fx.answer(|a| a.vat_regime = Some(VatRegime::SmallBusiness))
        .unwrap();
    assert_eq!(fx.store.year_answers(2026).unwrap().input_tax, Some(false));
    for year in [2024, today().year() + 2] {
        refused(
            fx.store
                .save_year_answers(fx.user, year, &YearAnswers::default()),
            "keine Angaben",
        );
    }

    // One choice for all small assets of a year.
    let middle = AssetData {
        net: Cents(50_000),
        ..couch(LINEAR)
    };
    let single = fx.store.add_asset(fx.user, &middle).unwrap();
    let choose = |fx: &mut Fx, c| fx.answer(|a| a.small_assets = Some(c));
    refused(choose(&mut fx, SmallAssets::Pool), "alle oder für keine");
    fx.store.void_asset(fx.user, &single.id, "falsch").unwrap();
    choose(&mut fx, SmallAssets::Pool).unwrap();
    let pool = AssetData {
        kind: AssetKind::Pool,
        method: Method::Pool,
        ..middle.clone()
    };
    fx.store.add_asset(fx.user, &pool).unwrap();
    refused(choose(&mut fx, SmallAssets::AtOnce), "im Sammelposten");
    refused(fx.store.add_asset(fx.user, &middle), "Sammelposten gewählt");
    fx.assert_chain();
}

#[test]
fn a_failure_leaves_no_half_asset() {
    let mut fx = setup();
    let user = fx.user;
    fx.fails_at_every_step(&["asset", "asset_version", "audit_event"], |fx| {
        fx.store.add_asset(user, &couch(LINEAR))
    });
    let id = fx.store.add_asset(user, &couch(LINEAR)).unwrap().id;
    fx.fails_at_every_step(&["asset_extra", "audit_event"], |fx| {
        fx.store
            .add_special_depreciation(user, &id, 2026, Cents(100))
    });
    fx.fails_at_every_step(&["asset_disposal", "audit_event"], |fx| {
        fx.store
            .dispose_asset(user, &id, today(), DisposalKind::Sold, "")
    });
    fx.fails_at_every_step(&["tax_year_version", "audit_event"], |fx| {
        fx.answer(|a| a.input_tax = Some(false))
    });
    fx.assert_chain();
}

// --- Bookings (P7-08) --------------------------------------------------------

/// The shipped categories are not known here.
fn category(key: &str) -> Option<&'static Category> {
    static ALL: std::sync::OnceLock<Vec<Category>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        [
            ("rent", Side::Expense, Rule::Plain),
            ("low_value", Side::Expense, Rule::LowValue),
            ("asset", Side::Expense, Rule::Asset),
            ("pool", Side::Expense, Rule::Pool),
            ("entertainment", Side::Expense, Rule::Entertainment),
            ("asset_sale", Side::Income, Rule::AssetSale),
        ]
        .map(|(key, side, rule)| Category {
            key: key.into(),
            label: key.into(),
            hint: String::new(),
            side,
            rule,
            vat: true,
            owner_only: false,
        })
        .into()
    })
    .iter()
    .find(|c| c.key == key)
}

fn line(key: &str, cents: i64) -> LineData {
    let answers = YearAnswers::default();
    LineData::new(category(key).unwrap(), Cents(cents), 0, 0, &answers)
}

fn booking(key: &str, cents: i64) -> BookingData {
    BookingData {
        day: date(2026, 5, 4),
        recurrence: None,
        party: "Vermieter GmbH".into(),
        text: "Mai".into(),
        way: BookingWay::Transfer,
        bank: None,
        lines: vec![line(key, cents)],
    }
}

fn bank(cents: i64) -> BankEntryRef {
    BankEntryRef {
        key: "konto/1".into(),
        amount: Cents(cents),
        name: "VERMIETER GMBH".into(),
        reference: "Miete 05/26".into(),
    }
}

impl Fx {
    fn book(&mut self, data: &BookingData) -> Result<StoredBooking, StoreError> {
        self.book_with(data, &[], &[])
    }

    fn book_with(
        &mut self,
        data: &BookingData,
        receipts: &[String],
        assets: &[(usize, BookedAsset)],
    ) -> Result<StoredBooking, StoreError> {
        let new = NewBooking {
            data,
            receipts,
            assets,
            draft: None,
        };
        self.store.add_booking(self.user, &new, category)
    }

    fn undo(&mut self, id: &str) -> Result<StoredBooking, StoreError> {
        self.store
            .reverse_booking(self.user, id, "Tippfehler", false)
    }
}

/// REQ-ACC-5.
#[test]
fn req_acc_5_a_mistake_is_undone_by_a_second_booking() {
    let mut fx = setup();
    let mut data = booking("rent", 50_000);
    data.lines.push(LineData::new(
        category("rent").unwrap(),
        Cents(11_900),
        19,
        30,
        &YearAnswers::default(),
    ));
    let a = fx.book(&data).unwrap();
    assert_eq!(
        (a.number.to_string(), a.gross),
        ("2026/0001".into(), Cents(61_900))
    );
    assert_eq!(
        (a.data.clone(), a.author_name.as_str()),
        (data.clone(), "Erika")
    );
    refused(
        fx.store.reverse_booking(fx.user, &a.id, " ", false),
        "Grund",
    );
    let undo = fx.undo(&a.id).unwrap();
    assert_eq!((undo.number.no, undo.reverses), (2, Some(a.number)));
    assert_eq!(
        (undo.data.day, undo.data.text.as_str()),
        (a.data.day, "Tippfehler")
    );
    refused(fx.undo(&a.id), "schon zurückgenommen");
    refused(fx.undo(&undo.id), "schon zurückgenommen");
    refused(fx.undo("x"), "nicht gefunden");

    let all = fx.store.year_bookings(2026).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].reversed_by, Some(undo.number));
    let sum = |of: fn(&LineData) -> Cents| {
        let lines = all.iter().flat_map(|b| &b.data.lines);
        lines.fold(Cents::ZERO, |s, l| s + of(l))
    };
    for of in [
        (|l| l.gross) as fn(&LineData) -> Cents,
        |l| l.vat,
        |l| l.vat_apart,
        |l| l.private,
    ] {
        assert_eq!(sum(of), Cents::ZERO);
    }
    assert_eq!(fx.store.booking_years().unwrap(), [2026]);
    assert_eq!(fx.store.year_bookings(2025).unwrap(), []);
    fx.assert_chain();
}

#[test]
fn a_booking_is_stored_completely() {
    let mut fx = setup();
    fx.answer(|a| {
        a.vat_regime = Some(VatRegime::Regular);
        a.input_tax = Some(true);
    })
    .unwrap();
    let answers = fx.store.year_answers(2026).unwrap();
    let receipt = fx.receipt("essen.pdf", BILL);
    let mut meal = LineData::new(
        category("entertainment").unwrap(),
        Cents(11_900),
        19,
        0,
        &answers,
    );
    meal.text = "Abendessen".into();
    meal.details.entertainment = Some(Entertainment {
        participants: "A. Beispiel".into(),
        occasion: "Vertretung".into(),
        restaurant: true,
        place: String::new(),
        day: Some(date(2026, 5, 2)),
    });
    let data = BookingData {
        way: BookingWay::DirectDebit,
        bank: Some(bank(11_900)),
        lines: vec![meal],
        ..booking("rent", 1)
    };
    let b = fx
        .book_with(&data, std::slice::from_ref(&receipt.id), &[])
        .unwrap();
    assert_eq!(b.data, data);
    assert_eq!(b.receipts, [(receipt.id, receipt.number)]);
    assert_eq!(fx.store.booking(&b.id).unwrap(), b);
    assert_eq!(fx.store.year_bookings(2026).unwrap(), [b]);
    fx.assert_chain();
}

/// REQ-ACC-9: the number belongs to the year it counts in.
#[test]
fn req_acc_9_a_recurring_payment_counts_in_its_year() {
    let mut fx = setup();
    let rent = |day, due_on, belongs_to| BookingData {
        day,
        recurrence: Some(Recurrence { due_on, belongs_to }),
        ..booking("rent", 100)
    };
    let early = rent(date(2025, 12, 30), date(2026, 1, 1), 2026);
    let b = fx.book(&early).unwrap();
    assert_eq!(b.number.to_string(), "2026/0001");
    assert_eq!(b.data, early);
    let in_time = rent(date(2026, 1, 11), date(2026, 1, 5), 2025);
    let b = fx.book(&in_time).unwrap();
    assert_eq!(b.number.to_string(), "2026/0002");
    // What was entered is not kept, but gives the same year again.
    assert_eq!(b.data.recurrence.unwrap().belongs_to, 2026);
    let undo = fx.undo(&b.id).unwrap();
    assert_eq!(undo.data.recurrence, b.data.recurrence);
    fx.assert_chain();
}

/// REQ-ACC-6.
#[test]
fn an_entry_of_a_statement_is_booked_once() {
    let mut fx = setup();
    let data = BookingData {
        bank: Some(bank(50_000)),
        ..booking("rent", 50_000)
    };
    let a = fx.book(&data).unwrap();
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/1").unwrap(),
        Cents(-50_000)
    );
    refused(fx.book(&data), "schon gebucht");
    fx.undo(&a.id).unwrap();
    assert_eq!(
        fx.store.booked_of_bank_entry("konto/1").unwrap(),
        Cents::ZERO
    );
    fx.book(&data).unwrap();
    fx.assert_chain();
}

#[test]
fn receipts_follow_their_bookings() {
    let mut fx = setup();
    let id = fx.receipt("miete.pdf", BILL).id;
    let data = booking("rent", 50_000);
    let ids = std::slice::from_ref(&id);
    fx.store.discard_receipt(fx.user, &id, "doppelt").unwrap();
    refused(fx.book_with(&data, ids, &[]), "aussortiert");
    fx.store.restore_receipt(fx.user, &id).unwrap();
    // Named twice by mistake, it still belongs to the booking once.
    let b = fx.book_with(&data, &[id.clone(), id.clone()], &[]).unwrap();
    assert_eq!(b.receipts.len(), 1);
    let state = |fx: &Fx| fx.store.receipt(&id).unwrap().unwrap().state;
    assert_eq!(state(&fx), ReceiptState::Booked);
    assert_eq!(fx.store.receipts(ReceiptFilter::Open).unwrap(), []);
    refused(
        fx.store.discard_receipt(fx.user, &id, "x"),
        "zu einer Buchung",
    );
    fx.undo(&b.id).unwrap();
    assert_eq!(state(&fx), ReceiptState::New);
    refused(
        fx.book_with(&data, &["x".into()], &[]),
        "Beleg nicht gefunden",
    );
    // Without a receipt a restaurant bill cannot be booked, with one it can.
    let mut meal = booking("entertainment", 5_000);
    meal.lines[0].details.entertainment = Some(Entertainment {
        participants: "A".into(),
        occasion: "B".into(),
        restaurant: true,
        ..Entertainment::default()
    });
    refused(fx.book(&meal), "Zeile 1: Zu einer Bewirtung");
    fx.book_with(&meal, ids, &[]).unwrap();
    fx.assert_chain();
}

#[test]
fn a_purchase_belongs_to_its_asset() {
    let mut fx = setup();
    let buy = booking("asset", 120_000);
    let new = |data: AssetData| [(0, BookedAsset::New(data))];
    refused(fx.book(&buy), "Bitte die Anlage angeben");
    let twice = [new(couch(LINEAR)), new(couch(LINEAR))].concat();
    refused(fx.book_with(&buy, &[], &twice), "Bitte die Anlage angeben");
    let cheap = AssetData {
        cost: Cents(119_999),
        net: Cents(100_000),
        ..couch(LINEAR)
    };
    refused(fx.book_with(&buy, &[], &new(cheap)), "niedriger");
    refused(
        fx.book_with(&booking("rent", 100), &[], &new(couch(LINEAR))),
        "keine Anlage",
    );
    refused(
        fx.book_with(&buy, &[], &[(1, BookedAsset::New(couch(LINEAR)))]),
        "zu keiner Zeile",
    );
    refused(
        fx.book_with(&booking("asset", -120_000), &[], &new(couch(LINEAR))),
        "schon gibt",
    );
    let short = couch(Method::Linear { months: 6 });
    refused(fx.book_with(&buy, &[], &new(short)), "Nutzungsdauer");
    assert_eq!((fx.count("booking"), fx.count("asset")), (0, 0));

    // Paid in two parts.
    let half = booking("asset", 60_000);
    let a = fx.book_with(&half, &[], &new(couch(LINEAR))).unwrap();
    let id = a.assets[0].1.clone();
    let known = [(0, BookedAsset::Known(id.clone()))];
    let b = fx.book_with(&half, &[], &known).unwrap();
    assert_eq!(fx.store.asset(&id).unwrap().paid, Cents(120_000));
    fx.store
        .dispose_asset(fx.user, &id, today(), DisposalKind::Sold, "")
        .unwrap();
    let c = fx
        .book_with(&booking("asset_sale", -30_000), &[], &known)
        .unwrap();
    // Something written off at once has no asset to name.
    fx.book(&booking("asset_sale", -1_000)).unwrap();
    let payments = fx.store.asset_payments(&id).unwrap();
    let seen: Vec<_> = payments
        .iter()
        .map(|p| (p.number, p.link, p.amount.0))
        .collect();
    assert_eq!(
        seen,
        [
            (a.number, AssetLink::Purchase, 60_000),
            (b.number, AssetLink::Purchase, 60_000),
            (c.number, AssetLink::Sale, -30_000)
        ]
    );
    refused(fx.store.void_asset(fx.user, &id, "x"), "zuerst die Buchung");
    fx.undo(&b.id).unwrap();
    assert_eq!(fx.store.asset(&id).unwrap().paid, Cents(60_000));
    fx.assert_chain();
}

#[test]
fn undoing_a_purchase_keeps_or_voids_the_asset() {
    let mut fx = setup();
    let buy = booking("asset", 120_000);
    let book = |fx: &mut Fx, asset| fx.book_with(&buy, &[], &[(0, asset)]).unwrap();
    let a = book(&mut fx, BookedAsset::New(couch(LINEAR)));
    let id = a.assets[0].1.clone();
    assert!(!fx.store.asset_awaits_booking(&id).unwrap());
    fx.undo(&a.id).unwrap();
    assert!(fx.store.asset_awaits_booking(&id).unwrap());
    let b = book(&mut fx, BookedAsset::Known(id.clone()));
    fx.store
        .reverse_booking(fx.user, &b.id, "Kauf rückgängig", true)
        .unwrap();
    let gone = fx.store.asset(&id).unwrap();
    assert_eq!(gone.void.as_deref(), Some("Kauf rückgängig"));
    refused(
        fx.book_with(&buy, &[], &[(0, BookedAsset::Known(id))]),
        "als Irrtum gekennzeichnet",
    );
    // Never booked is something else than booked and undone.
    let loose = fx.store.add_asset(fx.user, &couch(LINEAR)).unwrap().id;
    assert!(!fx.store.asset_awaits_booking(&loose).unwrap());

    // What was sold was there, whatever becomes of the booking of the sale.
    let known = |lines: std::ops::Range<usize>| -> Vec<_> {
        lines
            .map(|i| (i, BookedAsset::Known(loose.clone())))
            .collect()
    };
    let sale = booking("asset_sale", -10_000);
    let sold = fx.book_with(&sale, &[], &known(0..1)).unwrap();
    let undo = |fx: &mut Fx, id: &str| fx.store.reverse_booking(fx.user, id, "Irrtum", true);
    undo(&mut fx, &sold.id).unwrap();
    assert_eq!(fx.store.asset(&loose).unwrap().void, None);
    // Two lines for the same asset take it out once.
    let mut twice = booking("asset", 60_000);
    twice.lines.push(line("asset", 60_000));
    let bought = fx.book_with(&twice, &[], &known(0..2)).unwrap();
    undo(&mut fx, &bought.id).unwrap();
    assert!(fx.store.asset(&loose).unwrap().void.is_some());
    fx.assert_chain();
}

#[test]
fn the_pool_takes_only_what_belongs_there() {
    let mut fx = setup();
    fx.answer(|a| a.small_assets = Some(SmallAssets::Pool))
        .unwrap();
    let pool = AssetData {
        kind: AssetKind::Pool,
        method: Method::Pool,
        cost: Cents(50_000),
        net: Cents(50_000),
        ..couch(LINEAR)
    };
    let of = |data: &AssetData| [(0, BookedAsset::New(data.clone()))];
    refused(
        fx.book_with(&booking("asset", 50_000), &[], &of(&pool)),
        "Sammelposten",
    );
    refused(
        fx.book_with(&booking("pool", 50_000), &[], &of(&couch(LINEAR))),
        "Sammelposten",
    );
    fx.book_with(&booking("pool", 50_000), &[], &of(&pool))
        .unwrap();
}

/// § 6 Abs. 2a Satz 5 EStG: one choice for the whole year, also for what was
/// deducted at once already.
#[test]
fn the_pool_does_not_go_with_larger_low_value_assets() {
    let mut fx = setup();
    let choose = |fx: &mut Fx, c| fx.answer(|a| a.small_assets = Some(c));
    fx.book(&booking("low_value", 25_000)).unwrap();
    choose(&mut fx, SmallAssets::Pool).unwrap();
    choose(&mut fx, SmallAssets::AtOnce).unwrap();
    let larger = fx.book(&booking("low_value", 25_001)).unwrap();
    refused(choose(&mut fx, SmallAssets::Pool), "über 250 € gebucht");
    fx.undo(&larger.id).unwrap();
    choose(&mut fx, SmallAssets::Pool).unwrap();
}

/// REQ-ACC-18.
#[test]
fn a_locked_period_takes_no_booking() {
    let mut fx = setup();
    let a = fx.book(&booking("rent", 100)).unwrap();
    let rent = BookingData {
        day: date(2025, 12, 30),
        recurrence: Some(Recurrence {
            due_on: date(2026, 1, 1),
            belongs_to: 2026,
        }),
        ..booking("rent", 100)
    };
    fx.lock(1, "2025-12-31");
    refused(fx.book(&rent), "31.12.2025 festgeschrieben");
    fx.book(&booking("rent", 100)).unwrap();
    fx.lock(2, "2026-05-04");
    refused(fx.book(&booking("rent", 100)), "04.05.2026 festgeschrieben");
    refused(fx.undo(&a.id), "04.05.2026 festgeschrieben");
    fx.assert_chain();
}

#[test]
fn drafts_belong_to_their_author() {
    let mut fx = setup();
    let other = fx
        .store
        .create_user(
            Some(fx.user),
            "ben",
            "Ben",
            Role::Abrechnung,
            "ein-langes-passwort",
        )
        .unwrap()
        .id;
    let receipt = fx.receipt("miete.pdf", BILL).id;
    let user = fx.user;
    let id = fx
        .store
        .save_booking_draft(user, None, Some(&receipt), "{1}")
        .unwrap();
    let same = fx
        .store
        .save_booking_draft(user, Some(&id), None, "{2}")
        .unwrap();
    assert_eq!(same, id);
    let drafts = fx.store.booking_drafts(user).unwrap();
    assert_eq!((drafts.len(), drafts[0].content.as_str()), (1, "{2}"));
    assert_eq!(fx.store.booking_drafts(other).unwrap(), []);
    // Somebody else neither changes nor deletes it.
    let theirs = fx
        .store
        .save_booking_draft(other, Some(&id), None, "{3}")
        .unwrap();
    assert_ne!(theirs, id);
    fx.store.delete_booking_draft(other, &id).unwrap();
    assert_eq!(fx.store.booking_drafts(user).unwrap(), drafts);
    refused(
        fx.store.save_booking_draft(user, None, Some("x"), ""),
        "Beleg nicht gefunden",
    );
    // Booking uses it up.
    let new = NewBooking {
        data: &booking("rent", 100),
        receipts: &[],
        assets: &[],
        draft: Some(&id),
    };
    fx.store.add_booking(user, &new, category).unwrap();
    assert_eq!(fx.store.booking_drafts(user).unwrap(), []);
    assert_eq!(fx.store.booking_drafts(other).unwrap().len(), 1);
}

#[test]
fn proposals_come_from_the_last_booking() {
    let mut fx = setup();
    assert_eq!(fx.store.last_booking_with("Vermieter GmbH").unwrap(), None);
    let data = BookingData {
        bank: Some(bank(50_000)),
        party: "Hausverwaltung".into(),
        ..booking("rent", 50_000)
    };
    let a = fx.book(&data).unwrap();
    let b = fx.book(&booking("low_value", 200)).unwrap();
    let last = |fx: &Fx, name| fx.store.last_booking_with(name).unwrap().map(|b| b.id);
    assert_eq!(last(&fx, " VERMIETER GMBH "), Some(a.id));
    assert_eq!(last(&fx, "vermieter gmbh"), Some(b.id.clone()));
    assert_eq!(last(&fx, ""), None);
    fx.undo(&b.id).unwrap();
    assert_eq!(last(&fx, "vermieter gmbh"), None, "a mistake is no example");
}

#[test]
fn a_failure_leaves_no_half_booking() {
    let mut fx = setup();
    let receipt = [fx.receipt("liege.pdf", BILL).id];
    let asset = [(0, BookedAsset::New(couch(LINEAR)))];
    let buy = booking("asset", 120_000);
    let tables = ["booking", "booking_line", "audit_event"];
    let links = ["booking_receipt", "asset", "asset_version", "asset_booking"];
    fx.fails_at_every_step(&[&tables[..], &links[..]].concat(), |fx| {
        fx.book_with(&buy, &receipt, &asset)
    });
    let id = fx.book_with(&buy, &receipt, &asset).unwrap().id;
    let user = fx.user;
    fx.fails_at_every_step(&[&tables[..], &["asset_version"]].concat(), |fx| {
        fx.store.reverse_booking(user, &id, "x", true)
    });
    fx.assert_chain();
}

/// Reading a year looks everything up and walks through nothing.
#[test]
fn bookings_are_read_by_index() {
    let fx = setup();
    for sql in [
        "SELECT o.no, r.no FROM booking b JOIN user u ON u.id = b.author_id \
         LEFT JOIN booking o ON o.id = b.reverses_id \
         LEFT JOIN booking r ON r.reverses_id = b.id WHERE b.tax_year = ?1 ORDER BY b.day, b.no",
        "SELECT l.gross FROM booking b JOIN booking_line l ON l.booking_id = b.id \
         WHERE b.tax_year = ?1 ORDER BY b.id, l.line",
        "SELECT l.receipt_id FROM booking b JOIN booking_receipt l ON l.booking_id = b.id \
         JOIN receipt r ON r.id = l.receipt_id WHERE b.tax_year = ?1 ORDER BY r.year, r.no",
        "SELECT a.asset_id FROM booking b JOIN asset_booking a ON a.booking_id = b.id \
         WHERE b.tax_year = ?1 ORDER BY a.line",
        "SELECT b.id FROM booking b WHERE b.bank_name = ?1 AND b.bank_name <> '' \
         AND +b.reverses_id IS NULL \
         AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id) \
         ORDER BY b.rowid DESC LIMIT 1",
        "SELECT b.id FROM booking b WHERE b.party = ?1 COLLATE NOCASE AND +b.reverses_id IS NULL \
         AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id) \
         ORDER BY b.rowid DESC LIMIT 1",
        "SELECT l.gross FROM asset_booking a JOIN booking b ON b.id = a.booking_id \
         JOIN booking_line l ON l.booking_id = a.booking_id AND l.line = a.line \
         WHERE a.asset_id = ?1 \
         AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id)",
        "SELECT id FROM booking_draft WHERE author_id = ?1 ORDER BY id",
    ] {
        let mut stmt = fx
            .store
            .conn()
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(["x"], |r| r.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            plan.iter().all(|p| !p.starts_with("SCAN")),
            "{sql}: {plan:?}"
        );
    }
}

// --- Yearly items (P7-18) ----------------------------------------------------

fn item(basis: Basis) -> YearItemData {
    YearItemData {
        basis,
        note: "Kurs in Musterstadt".into(),
    }
}

#[test]
fn yearly_items_are_computed_stored_and_undone() {
    let mut fx = setup();
    let trip = item(Basis::PrivateCar { kilometres: 310 });
    let a = fx.store.add_year_item(fx.user, 2026, &trip).unwrap();
    assert_eq!((a.amount, &a.data), (Cents(9_300), &trip));
    assert_eq!(a.kind(), YearItemKind::PrivateCar);
    let b = fx.store.add_year_item(fx.user, 2026, &trip).unwrap();
    assert_eq!(fx.store.year_items(2026).unwrap(), [a.clone(), b.clone()]);
    assert_eq!(fx.store.year_items(2025).unwrap(), []);
    fx.store.undo_year_item(fx.user, 2026, &a.id).unwrap();
    assert_eq!(fx.store.year_items(2026).unwrap(), [b]);
    refused(
        fx.store.undo_year_item(fx.user, 2026, &a.id),
        "gibt es nicht mehr",
    );
    let sum: i64 = fx
        .store
        .conn()
        .query_row("SELECT sum(amount) FROM year_item", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sum, 9_300, "both rows of the first are there");
    fx.assert_chain();
}

#[test]
fn a_day_at_home_counts_once() {
    let mut fx = setup();
    let months = |months: &[i8]| {
        item(Basis::HomeOfficeYear {
            months: months.iter().copied().collect(),
        })
    };
    let days = |days| item(Basis::HomeOfficeDays { days });
    let mut add = |data: &YearItemData| fx.store.add_year_item(fx.user, 2026, data);
    let all = add(&months(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])).unwrap();
    refused(add(&days(1)), "zählt nur einmal");
    refused(add(&months(&[1])), "schon eingetragen");
    fx.store.undo_year_item(fx.user, 2026, &all.id).unwrap();
    let mut add = |data: &YearItemData| fx.store.add_year_item(fx.user, 2026, data);
    // November and December have 61 days.
    add(&days(61)).unwrap();
    add(&months(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10])).unwrap();
    assert_eq!(fx.store.year_items(2026).unwrap().len(), 2);
}

#[test]
fn yearly_items_that_are_refused() {
    let mut fx = setup();
    let trip = item(Basis::PrivateCar { kilometres: 10 });
    let before = fx.state();
    for year in [2024, today().year() + 1] {
        refused(fx.store.add_year_item(fx.user, year, &trip), "führt Bücher");
    }
    let nothing = item(Basis::PrivateCar { kilometres: 0 });
    refused(fx.store.add_year_item(fx.user, 2026, &nothing), "angeben");
    assert_eq!(fx.state(), before);
    fx.fails_at_every_step(&["year_item", "audit_event"], |fx| {
        fx.store.add_year_item(fx.user, 2025, &trip)
    });
    let old = fx.store.add_year_item(fx.user, 2025, &trip).unwrap();
    fx.lock(1, "2025-12-31");
    refused(
        fx.store.add_year_item(fx.user, 2025, &trip),
        "festgeschrieben",
    );
    refused(
        fx.store.undo_year_item(fx.user, 2025, &old.id),
        "festgeschrieben",
    );
}

#[test]
fn a_month_of_cash_is_entered_when_it_is_over() {
    let mut fx = setup();
    let cash = |month| YearItemData {
        basis: Basis::Cash(CashMonth {
            month,
            healing: Cents(10_000),
            ..CashMonth::default()
        }),
        note: String::new(),
    };
    let now = today();
    let running = fx
        .store
        .add_year_item(fx.user, now.year(), &cash(now.month()));
    refused(running, "wenn der Monat vorbei ist");
    let last = now.first_of_month().yesterday().unwrap();
    let last = (last.year(), last.month());
    fx.store
        .add_year_item(fx.user, last.0, &cash(last.1))
        .unwrap();
    refused(
        fx.store.add_year_item(fx.user, last.0, &cash(last.1)),
        "Für diesen Monat",
    );
    let mut told = cash(1);
    told.note = "Anna Müller, 60 €".into();
    refused(
        fx.store.add_year_item(fx.user, 2025, &told),
        "gehört kein Text",
    );
    fx.assert_chain();
}

fn frozen(content: &str) -> Frozen {
    Frozen {
        content: content.into(),
        journal: format!("Journal {content}").into_bytes(),
        pdf: format!("%PDF {content}").into_bytes(),
    }
}

/// REQ-ACC-18: forward without a word, back only with a reason.
#[test]
fn a_lock_moves_forward_and_back_with_a_reason() {
    let mut fx = setup();
    let user = fx.user;
    refused(fx.store.lock_books(user, today()), "der vorbei ist");
    refused(
        fx.store.reopen_books(user, None, "x"),
        "nichts festgeschrieben",
    );
    fx.store.lock_books(user, date(2025, 6, 30)).unwrap();
    for day in [date(2025, 6, 30), date(2025, 1, 1)] {
        refused(fx.store.lock_books(user, day), "schon bis zum 30.06.2025");
    }
    fx.store.lock_books(user, date(2025, 9, 30)).unwrap();
    let back = Some(date(2025, 6, 30));
    refused(fx.store.reopen_books(user, back, " "), "den Grund");
    let long = "x".repeat(501);
    refused(fx.store.reopen_books(user, back, &long), "zu lang");
    let same = Some(date(2025, 9, 30));
    refused(fx.store.reopen_books(user, same, "x"), "vor dem 30.09.2025");
    fx.store.reopen_books(user, back, " Fehler ").unwrap();
    assert_eq!(fx.store.locked_until().unwrap(), back);
    fx.store.reopen_books(user, None, "alles").unwrap();
    assert_eq!(fx.store.locked_until().unwrap(), None);
    let locks = fx.store.period_locks().unwrap();
    let said: Vec<_> = locks.iter().map(|l| (l.until, l.reason.as_str())).collect();
    assert_eq!(
        said,
        [(None, "alles"), (back, "Fehler"), (same, ""), (back, "")]
    );
    fx.assert_chain();
}

#[test]
fn a_deleted_year_stays_locked() {
    let mut fx = setup();
    let user = fx.user;
    fx.store.lock_books(user, date(2025, 12, 31)).unwrap();
    fx.store
        .write(Some(user), |tx| {
            tx.execute(
                "INSERT INTO book_deletion VALUES (2025, 'now', ?1, '2035-12-31')",
                [user.to_string()],
            )?;
            audit::record_row(tx, Some(user), "book_deletion", "2025", Op::Insert)
        })
        .unwrap();
    for until in [None, Some(date(2025, 12, 30))] {
        refused(fx.store.reopen_books(user, until, "x"), "gelöscht");
    }
}

/// REQ-ACC-19.
#[test]
fn a_year_is_closed_as_a_whole_or_not_at_all() {
    let mut fx = setup();
    let user = fx.user;
    let year = today().year();
    refused(
        fx.store.close_year(user, year, |_| Ok(frozen("x"))),
        "das vorbei ist",
    );
    refused(
        fx.store.close_year(user, 2024, |_| Ok(frozen("x"))),
        "das vorbei ist",
    );
    let last = year - 1;
    fx.fails_at_every_step(
        &["period_lock", "blob", "year_close", "audit_event"],
        |fx| {
            let user = fx.user;
            fx.store.close_year(user, last, |_| Ok(frozen("a")))
        },
    );
    let render = |_| Err(StoreError::Invalid("kaputt".into()));
    refused(fx.store.close_year(user, last, render), "kaputt");
    assert_eq!(fx.store.locked_until().unwrap(), None);

    // A lock within the year is not enough.
    fx.store.lock_books(user, date(last, 6, 30)).unwrap();
    let first = fx
        .store
        .close_year(user, last, |n| Ok(frozen(&format!("Nr. {n}"))))
        .unwrap();
    assert_eq!((first.version, first.content.as_str()), (1, "Nr. 1"));
    assert_eq!(fx.store.get_blob(&first.pdf).unwrap(), b"%PDF Nr. 1");
    let end = Some(date(last, 12, 31));
    assert_eq!(fx.store.locked_until().unwrap(), end);
    // The lock is there already, also one that reaches further.
    let second = fx
        .store
        .close_year(user, last, |n| Ok(frozen(&format!("Nr. {n}"))))
        .unwrap();
    assert_eq!(fx.count("period_lock"), 2);
    assert_eq!(fx.store.closings(last).unwrap(), [second, first]);
    assert!(fx.store.verify_blobs().unwrap().is_empty());
    fx.assert_chain();
}

// --- Deleting a year (P7-23) -------------------------------------------------

/// A year that is over, with everything a year can have. Its files are also
/// used elsewhere: one by a patient, one by the year after. Returns the day
/// until which it must be kept.
fn old_year(fx: &mut Fx) -> jiff::civil::Date {
    let user = fx.user;
    let patient = fx
        .store
        .create_patient(user, &MasterData::new("Muster", "Max", date(1970, 1, 1)))
        .unwrap()
        .id;
    let labor = fx.receipt("labor.pdf", BILL).id;
    fx.store
        .add_attachment(user, patient, None, "labor.pdf", BILL)
        .unwrap();
    let both = fx.receipt("beide.pdf", b"%PDF-1.7 zwei Jahre").id;
    let old = NewReceipt {
        received_on: date(2025, 7, 1),
        ..file("werbung.pdf", b"%PDF-1.7 Werbung")
    };
    let Added::New(junk) = fx.store.add_receipt(user, &old).unwrap() else {
        panic!("new")
    };
    fx.store.discard_receipt(user, &junk.id, "Werbung").unwrap();

    let last_year = |key: &str, cents| BookingData {
        day: date(2025, 5, 4),
        ..booking(key, cents)
    };
    let receipts = [labor, both.clone()];
    fx.book_with(&last_year("rent", 50_000), &receipts, &[])
        .unwrap();
    let wrong = fx.book(&last_year("rent", 1)).unwrap();
    fx.undo(&wrong.id).unwrap();
    fx.book_with(&booking("rent", 60_000), &[both], &[])
        .unwrap();
    let item = YearItemData {
        basis: Basis::ByHand {
            kind: YearItemKind::Withdrawal,
            amount: Cents(5_000),
        },
        note: "geschätzt".into(),
    };
    let item = fx.store.add_year_item(user, 2025, &item).unwrap();
    fx.store.undo_year_item(user, 2025, &item.id).unwrap();
    let mut answers = fx.store.year_answers(2025).unwrap();
    answers.input_tax = Some(false);
    fx.store.save_year_answers(user, 2025, &answers).unwrap();
    date(today().year() + 10, 12, 31)
}

fn files_in(folder: &std::path::Path) -> usize {
    let entries = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
    entries
        .map(|p| if p.is_dir() { files_in(&p) } else { 1 })
        .sum()
}

fn day_after(day: jiff::civil::Date) -> jiff::civil::Date {
    day.tomorrow().unwrap()
}

/// REQ-ACC-20 and T74.
#[test]
fn req_acc_20_a_year_goes_as_a_whole_after_its_period() {
    let mut fx = setup();
    let user = fx.user;
    let until = old_year(&mut fx);
    let purge = |fx: &mut Fx, year, day| fx.store.purge_book_year(user, year, day);
    refused(
        purge(&mut fx, 2025, day_after(until)),
        "nicht festgeschrieben",
    );
    let open = fx.store.book_years().unwrap().remove(0);
    assert!(!open.may_delete(day_after(until)), "{open:?}");
    fx.store
        .close_year(user, 2025, |_| Ok(frozen("2025")))
        .unwrap();
    let years = fx.store.book_years().unwrap();
    assert_eq!((years[0].year, years[0].retain_until), (2025, Some(until)));
    assert!(years[0].kept_by.is_empty());
    assert!(!years[0].may_delete(until) && years[0].may_delete(day_after(until)));

    refused(purge(&mut fx, 2025, until), "nach Ablauf");
    refused(purge(&mut fx, 2024, day_after(until)), "keine Buchhaltung");
    fx.fails_at_every_step(
        &["book_purge_guard", "book_deletion", "audit_event"],
        |fx| purge(fx, 2025, day_after(until)),
    );
    assert_eq!(fx.count("booking"), 4, "nothing is gone");
    let files = files_in(&fx.dir.attachments());

    let report = purge(&mut fx, 2025, day_after(until)).unwrap();
    assert_eq!((report.bookings, report.receipts, report.assets), (3, 1, 0));
    for (table, left) in [
        ("booking", 1),
        ("booking_line", 1),
        ("booking_receipt", 1),
        // That of both years, and what was put aside: it belongs to the year in
        // which it was entered.
        ("receipt", 2),
        ("receipt_closing", 1),
        ("year_item", 0),
        ("tax_year_version", 0),
        ("year_close", 0),
        ("book_purge_guard", 0),
        ("period_lock", 1),
        // The bill is an attachment of the patient, too.
        ("blob", 3),
    ] {
        assert_eq!(fx.count(table), left, "{table}");
    }
    let left = files_in(&fx.dir.attachments());
    assert_eq!(left, files - 2, "journal and sheet of the closing");
    assert!(fx.store.verify_blobs().unwrap().is_empty());
    fx.assert_chain();
    let gone = fx.store.deleted_book_years().unwrap();
    assert_eq!((gone.len(), gone[0].year), (1, 2025));
    assert_eq!(
        (gone[0].retain_until, gone[0].deleted_by.as_str()),
        (until, "Erika")
    );
    let years = fx.store.book_years().unwrap();
    assert!(years.iter().all(|y| y.year != 2025), "{years:?}");
    refused(purge(&mut fx, 2025, day_after(until)), "keine Buchhaltung");

    let this = today().year();
    fx.lock(2, &format!("{this}-12-31"));
    purge(&mut fx, this, day_after(until)).unwrap();
    assert_eq!(fx.count("receipt_closing"), 0, "never booked");
    fx.assert_chain();
}

/// The bill of a couch is needed until ten years after it was written off.
#[test]
fn req_acc_20_an_asset_keeps_its_year() {
    let mut fx = setup();
    let user = fx.user;
    let bought = AssetData {
        acquired_on: date(2025, 4, 15),
        ..couch(Method::Linear { months: 480 })
    };
    let data = BookingData {
        day: date(2025, 4, 20),
        ..booking("asset", 120_000)
    };
    let bill = fx.receipt("liege.pdf", BILL).id;
    fx.book_with(&data, &[bill], &[(0, BookedAsset::New(bought))])
        .unwrap();
    let id = fx.store.assets(false).unwrap()[0].id.clone();
    fx.store.lock_books(user, date(2025, 12, 31)).unwrap();
    let year = fx.store.book_years().unwrap().remove(0);
    // April 2025 to March 2065.
    assert_eq!(year.retain_until, Some(date(2075, 12, 31)));
    assert_eq!(year.kept_by, ["Behandlungsliege"]);
    refused(
        fx.store.purge_book_year(user, 2025, date(2075, 12, 31)),
        "nach Ablauf",
    );

    // In use it stays in the register, though the year may go.
    let copy = |fx: &Fx| fx.store.asset(&id).map(|a| a.disposal.is_some());
    let end = date(today().year() + 10, 12, 31);
    fx.store
        .dispose_asset(user, &id, today(), DisposalKind::Sold, "")
        .unwrap();
    assert!(copy(&fx).unwrap());
    let year = fx.store.book_years().unwrap().remove(0);
    assert_eq!((year.retain_until, year.kept_by.len()), (Some(end), 0));
    let report = fx
        .store
        .purge_book_year(user, 2025, day_after(end))
        .unwrap();
    assert_eq!((report.bookings, report.receipts, report.assets), (1, 1, 1));
    for table in [
        "asset",
        "asset_version",
        "asset_disposal",
        "asset_booking",
        "blob",
    ] {
        assert_eq!(fx.count(table), 0, "{table}");
    }
    fx.assert_chain();
}

/// An asset stays while it is in use, or while a year is left in which it
/// counted.
#[test]
fn assets_stay_as_long_as_somebody_needs_them() {
    let after = date(2090, 1, 1);
    for (sold, later_year) in [(false, false), (true, true)] {
        let mut fx = setup();
        let user = fx.user;
        let old = AssetData {
            acquired_on: date(2025, 4, 15),
            ..couch(Method::Linear { months: 24 })
        };
        let id = fx.store.add_asset(user, &old).unwrap().id;
        if sold {
            fx.store
                .dispose_asset(user, &id, date(2026, 2, 1), DisposalKind::Scrapped, "")
                .unwrap();
        }
        let day = date(2025, 5, 4);
        fx.book(&BookingData {
            day,
            ..booking("rent", 100)
        })
        .unwrap();
        if later_year {
            fx.book(&booking("rent", 100)).unwrap();
        }
        fx.lock(1, "2026-12-31");
        assert_eq!(
            fx.store.purge_book_year(user, 2025, after).unwrap().assets,
            0
        );
        assert_eq!(fx.count("asset"), 1);
        if later_year {
            assert_eq!(
                fx.store.purge_book_year(user, 2026, after).unwrap().assets,
                1
            );
            assert_eq!(fx.count("asset_disposal"), 0);
        }
        fx.assert_chain();
    }
}

/// Each reason to keep an asset counts on its own.
#[test]
fn every_reason_keeps_an_asset() {
    let mut fx = setup();
    let user = fx.user;
    let end = date(today().year() + 10, 12, 31);
    let old = |name: &str| AssetData {
        name: name.into(),
        acquired_on: date(2025, 4, 15),
        ..couch(Method::Linear { months: 24 })
    };
    // Entered by mistake today, though it was bought in 2025: the ten years
    // run from the entry.
    let void = fx.store.add_asset(user, &old("Irrtum")).unwrap().id;
    fx.store.void_asset(user, &void, "doppelt").unwrap();
    // Bought in one year, and paid in two.
    let pay = |year, asset| {
        let data = BookingData {
            day: date(year, 4, 20),
            ..booking("asset", 60_000)
        };
        (data, [(0, asset)])
    };
    let (data, asset) = pay(2025, BookedAsset::New(old("Liege")));
    fx.book_with(&data, &[], &asset).unwrap();
    let assets = fx.store.assets(false).unwrap();
    let id = assets[0].id.clone();
    let (data, asset) = pay(2026, BookedAsset::Known(id.clone()));
    fx.book_with(&data, &[], &asset).unwrap();
    // It counted in 2025 only, but a booking of 2026 still points to it.
    fx.store
        .dispose_asset(user, &id, date(2025, 12, 1), DisposalKind::Scrapped, "")
        .unwrap();
    fx.lock(1, "2026-12-31");

    let years = fx.store.book_years().unwrap();
    assert_eq!(years[0].retain_until, Some(end), "{years:?}");
    let first = fx
        .store
        .purge_book_year(user, 2025, day_after(end))
        .unwrap();
    assert_eq!(first.assets, 1, "only the mistake");
    assert_eq!(fx.store.assets(true).unwrap().len(), 1);
    let second = fx
        .store
        .purge_book_year(user, 2026, day_after(end))
        .unwrap();
    assert_eq!((second.assets, fx.count("asset")), (1, 0));
    fx.assert_chain();
}

/// The year is old enough, but the asset was marked as a mistake only today.
#[test]
fn a_late_correction_keeps_the_asset() {
    let mut fx = setup();
    let user = fx.user;
    let old = AssetData {
        acquired_on: date(2025, 4, 15),
        ..couch(LINEAR)
    };
    let id = fx.store.add_asset(user, &old).unwrap().id;
    fx.store.void_asset(user, &id, "doppelt").unwrap();
    fx.book(&BookingData {
        day: date(2025, 5, 4),
        ..booking("rent", 100)
    })
    .unwrap();
    fx.store
        .conn()
        .execute_batch(
            "DROP TRIGGER booking_no_update; \
             UPDATE booking SET created_at = '2025-05-04T10:00:00Z';",
        )
        .unwrap();
    fx.lock(1, "2025-12-31");
    let year = fx.store.book_years().unwrap().remove(0);
    assert_eq!(year.retain_until, Some(date(2035, 12, 31)));
    let report = fx.store.purge_book_year(user, 2025, date(2036, 1, 1));
    assert_eq!(report.unwrap().assets, 0);
    assert_eq!(fx.count("asset"), 1);
}
