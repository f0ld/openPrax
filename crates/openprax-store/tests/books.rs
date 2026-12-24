//! Receipts, bookings and assets through the store (P7-07, P7-08, P7-16).

use std::fs;

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::accounting::{AssetKind, ReceiptKind, VatRegime};
use openprax_domain::assets::{AssetData, DisposalKind};
use openprax_domain::depreciation::{Method, Opening};
use openprax_domain::patient::MasterData;
use openprax_domain::tax_year::{SmallAssets, YearAnswers};
use openprax_domain::{Cents, Role, UserId};
use openprax_store::assets::StoredAsset;
use openprax_store::audit::{self, Op};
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
