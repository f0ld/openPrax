//! P6-04 to P6-06: products, prescriptions and recommendations (ADR-013).

use std::fs;

use jiff::ToSpan;
use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::billing::VatKind;
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::prescription::{Paper, SheetDraft, SheetItem, SheetKind};
use openprax_domain::product::{ProductData, SalePrice, Supply};
use openprax_domain::{Cents, PatientId, Role, UserId};
use openprax_store::invoices::Rendered;
use openprax_store::prescriptions::{NewSheet, Sheet};
use openprax_store::products::Product;
use openprax_store::retention::today;
use openprax_store::services::PerformedData;
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};
use rusqlite::params;
use rusqlite::types::ValueRef;
use tempfile::TempDir;

/// A word nothing else contains, to look for what is left of a sheet.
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
    let mut store = Store::create(&dir, &MasterKey::generate(), &PracticeInfo::default())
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

// --- Schema (P6-04) ----------------------------------------------------------

const SHEET: &str = "INSERT INTO prescription (id, patient_id, kind, issued_on, paper, note, \
     entry_id, repeats_id, content, pdf_sha256, created_at, author_id) \
     VALUES (?1, ?2, 'prescription', '2026-12-24', 'a5', '', ?3, ?4, '{}', ?5, 'now', ?6)";

impl Fx {
    /// One row in every table of the module, written past the program.
    fn raw_rows(&mut self) -> String {
        let entry = self.entry(self.patient);
        let pdf = self.store.put_blob(Some(self.user), b"%PDF").unwrap();
        let user = self.user.to_string();
        let conn = self.store.conn();
        conn.execute("INSERT INTO product VALUES ('p1', 'now', ?1)", [&user])
            .unwrap();
        self.raw_product("p1", 1, "01234562", "free", Some(100), Some("reduced"))
            .unwrap();
        conn.execute(
            SHEET,
            params![
                "s1",
                self.patient.to_string(),
                entry,
                None::<&str>,
                pdf.as_str(),
                user
            ],
        )
        .unwrap();
        self.raw_item("s1", 1, Some("p1"), Some(1), Some(1))
            .unwrap();
        conn.execute(
            "INSERT INTO prescription_withdrawal VALUES ('s1', 'verwechselt', 'now', ?1)",
            [&user],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO performed_service VALUES ('l1', ?1, 'now', ?2)",
            [self.patient.to_string(), user.clone()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO performed_product VALUES ('l1', 'p1', 1, '12A34', 'now', ?1)",
            [&user],
        )
        .unwrap();
        pdf.as_str().to_owned()
    }

    fn entry(&mut self, patient: PatientId) -> String {
        self.store
            .add_entry(self.user, patient, EntryKind::Medikation, "Rezept", None)
            .unwrap()
            .id
            .to_string()
    }

    fn raw_product(
        &self,
        id: &str,
        version: i64,
        pzn: &str,
        supply: &str,
        price: Option<i64>,
        vat: Option<&str>,
    ) -> rusqlite::Result<usize> {
        self.store.conn().execute(
            "INSERT INTO product_version VALUES (?1, ?2, 'Mittel A', ?3, '', '', '', ?4, '', ?5, \
             ?6, 1, 'now', ?7)",
            params![id, version, pzn, supply, price, vat, self.user.to_string()],
        )
    }

    fn raw_item(
        &self,
        sheet: &str,
        position: i64,
        product: Option<&str>,
        version: Option<i64>,
        quantity: Option<i64>,
    ) -> rusqlite::Result<usize> {
        self.store.conn().execute(
            "INSERT INTO prescription_item VALUES (?1, ?2, ?3, ?4, 'Mittel A', '', '', '', '', \
             '', ?5, '', 'free')",
            params![sheet, position, product, version, quantity],
        )
    }
}

const TABLES: [(&str, &str); 6] = [
    ("product", "id"),
    ("product_version", "product_id"),
    ("prescription", "id"),
    ("prescription_item", "prescription_id"),
    ("prescription_withdrawal", "prescription_id"),
    ("performed_product", "performed_id"),
];

#[test]
fn nothing_can_be_changed_or_deleted() {
    let mut fx = setup();
    fx.raw_rows();
    let conn = fx.store.conn();
    for (table, key) in TABLES {
        for sql in [
            format!("UPDATE {table} SET {key} = {key}"),
            format!("DELETE FROM {table}"),
        ] {
            let e = conn.execute(&sql, []).unwrap_err().to_string();
            assert!(e.contains(&format!("{table} is append-only")), "{sql}: {e}");
        }
    }
    // Somebody else's deletion opens nothing here.
    conn.execute("INSERT INTO purge_guard VALUES ('somebody')", [])
        .unwrap();
    for (table, _) in TABLES {
        assert!(conn.execute(&format!("DELETE FROM {table}"), []).is_err());
    }
    // While this record is deleted, only its own rows may go.
    conn.execute(
        "INSERT INTO purge_guard VALUES (?1)",
        [fx.patient.to_string()],
    )
    .unwrap();
    for table in [
        "prescription_withdrawal",
        "prescription_item",
        "prescription",
        "performed_product",
    ] {
        assert_eq!(
            conn.execute(&format!("DELETE FROM {table}"), []).unwrap(),
            1,
            "{table}"
        );
    }
    for table in ["product_version", "product"] {
        assert!(conn.execute(&format!("DELETE FROM {table}"), []).is_err());
    }
}

#[test]
fn a_sheet_belongs_to_one_patient_and_one_entry() {
    let mut fx = setup();
    let pdf = fx.raw_rows();
    let other = fx
        .store
        .create_patient(
            fx.user,
            &MasterData::new("Beispiel", "Eva", date(1980, 1, 1)),
        )
        .unwrap()
        .id;
    let (own, foreign) = (fx.entry(fx.patient), fx.entry(other));
    let user = fx.user.to_string();
    let conn = fx.store.conn();
    let taken: String = conn
        .query_row("SELECT entry_id FROM prescription", [], |r| r.get(0))
        .unwrap();
    let add = |id: &str, patient: PatientId, entry: &str, repeats: Option<&str>| {
        conn.execute(
            SHEET,
            params![id, patient.to_string(), entry, repeats, pdf, user],
        )
    };
    let e = add("s2", fx.patient, &foreign, None).unwrap_err();
    assert!(e.to_string().contains("another patient"));
    let e = add("s2", other, &foreign, Some("s1")).unwrap_err();
    assert!(e.to_string().contains("another patient"));
    assert!(add("s2", fx.patient, &taken, None).is_err());
    add("s2", fx.patient, &own, Some("s1")).unwrap();
}

#[test]
fn req_rx_15_the_database_refuses_what_a_practice_may_not_sell() {
    let mut fx = setup();
    fx.raw_rows();
    for supply in ["unknown", "pharmacy", "rx"] {
        assert!(
            fx.raw_product("p1", 2, "", supply, Some(100), Some("standard"))
                .is_err(),
            "{supply}"
        );
        // Without a price they are fine.
        let version = 10 + i64::try_from(supply.len()).unwrap();
        fx.raw_product("p1", version, "", supply, None, None)
            .unwrap();
    }
    for (price, vat) in [
        (Some(100), Some("healing")),
        (Some(100), Some("small_business")),
        (Some(100), None),
        (None, Some("reduced")),
        (Some(-1), Some("reduced")),
    ] {
        assert!(
            fx.raw_product("p1", 2, "", "free", price, vat).is_err(),
            "{price:?} {vat:?}"
        );
    }
    fx.raw_product("p1", 2, "", "no_medicine", Some(0), Some("standard"))
        .unwrap();
}

#[test]
fn the_database_checks_numbers_and_codes() {
    let mut fx = setup();
    fx.raw_rows();
    for pzn in ["1234562", "0123456a", "012345623"] {
        assert!(
            fx.raw_product("p1", 2, pzn, "free", None, None).is_err(),
            "{pzn}"
        );
    }
    assert!(fx.raw_product("p1", 2, "", "harmless", None, None).is_err());
    assert!(fx.raw_product("p9", 1, "", "free", None, None).is_err());
    for quantity in [0, 100] {
        assert!(fx.raw_item("s1", 2, None, None, Some(quantity)).is_err());
    }
    // A product without its version, or a version that does not exist.
    assert!(fx.raw_item("s1", 2, Some("p1"), None, Some(1)).is_err());
    assert!(fx.raw_item("s1", 2, Some("p1"), Some(7), Some(1)).is_err());
    fx.raw_item("s1", 2, None, None, None).unwrap();
}

/// A file goes when the last document that uses it is deleted, and not before.
/// A kind of document missing in `blob_use` would lose its files.
#[test]
fn every_file_in_use_is_known_as_used() {
    let fx = setup();
    let conn = fx.store.conn();
    let view: String = conn
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'view' AND name = 'blob_use'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let users: Vec<(String, String)> = conn
        .prepare(
            "SELECT t.name, f.\"from\" FROM sqlite_schema t, pragma_foreign_key_list(t.name) f \
             WHERE t.type = 'table' AND f.\"table\" = 'blob'",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(users.contains(&("prescription".into(), "pdf_sha256".into())));
    assert!(users.len() >= 4, "{users:?}");
    for (table, column) in &users {
        assert!(column.ends_with("sha256"), "{table}.{column}");
        let part = format!("SELECT {column} FROM {table}");
        assert!(
            view.split("UNION ALL")
                .any(|p| p.trim().trim_end_matches(';').ends_with(&part)),
            "{table}.{column} is missing in blob_use"
        );
    }
    // Every hash of a file refers to the table of files.
    let unbound: Vec<String> = conn
        .prepare(
            "SELECT t.name || '.' || c.name FROM sqlite_schema t, pragma_table_info(t.name) c \
             WHERE t.type = 'table' AND c.name GLOB '*sha256' AND t.name NOT IN ('blob') \
             AND NOT EXISTS (SELECT 1 FROM pragma_foreign_key_list(t.name) f \
                             WHERE f.\"table\" = 'blob' AND f.\"from\" = c.name)",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // The hash of an imported file, which is not kept.
    assert_eq!(unbound, ["import_run.file_sha256"]);
}

#[test]
fn a_file_of_a_sheet_cannot_be_deleted() {
    let mut fx = setup();
    let pdf = fx.raw_rows();
    let conn = fx.store.conn();
    conn.execute("INSERT INTO purge_guard VALUES ('somebody')", [])
        .unwrap();
    let e = conn
        .execute("DELETE FROM blob WHERE sha256 = ?1", [&pdf])
        .unwrap_err();
    assert!(e.to_string().contains("blob is append-only"), "{e}");
}

// --- Products (P6-05) --------------------------------------------------------

fn drops(name: &str) -> ProductData {
    ProductData {
        name: name.into(),
        form: "Tropfen".into(),
        package: "50 ml".into(),
        supply: Supply::Pharmacy,
        instructions: "3 x täglich 20 Tropfen".into(),
        active: true,
        ..ProductData::default()
    }
}

fn price(cents: i64) -> SalePrice {
    SalePrice {
        amount: Cents(cents),
        vat: VatKind::Reduced,
    }
}

impl Fx {
    fn product(&mut self, data: &ProductData) -> Product {
        self.store.save_product(self.user, None, data).unwrap()
    }

    fn change(&mut self, p: &Product, change: impl FnOnce(&mut ProductData)) -> Product {
        let mut data = p.data.clone();
        change(&mut data);
        self.store
            .save_product(self.user, Some(&p.id), &data)
            .unwrap()
    }

    fn count(&self, table: &str) -> i64 {
        self.store
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn assert_chain(&self) {
        let report = self.store.verify_chain(None).unwrap();
        assert!(report.is_ok(), "{report:?}");
    }
}

fn names(products: &[Product]) -> Vec<&str> {
    products.iter().map(|p| p.data.name.as_str()).collect()
}

#[test]
fn req_rx_1_products_are_versioned_and_never_deleted() {
    let mut fx = setup();
    assert_eq!(fx.store.products(true).unwrap(), [], "none are shipped");
    let p = fx.product(&drops("Mittel A"));
    assert_eq!((p.version, p.price), (1, None));
    let same = fx.change(&p, |d| d.name = " Mittel A ".into());
    assert_eq!((same.version, fx.count("product_version")), (1, 1));

    let new = fx.change(&p, |d| {
        d.name = "Mittel A neu".into();
        d.pzn = "1234562".into();
        d.instructions = "nur abends".into();
    });
    assert_eq!((new.version, new.data.pzn.as_str()), (2, "01234562"));
    let off = fx.change(&new, |d| d.active = false);
    assert_eq!(fx.store.products(false).unwrap(), []);
    assert_eq!(fx.store.products(true).unwrap(), std::slice::from_ref(&off));

    let history = fx.store.product_history(&p.id).unwrap();
    assert_eq!(
        history
            .iter()
            .map(|v| v.product.clone())
            .collect::<Vec<_>>(),
        [off, new, p]
    );
    assert_eq!(history[0].author_name, "Erika");
    fx.assert_chain();
}

#[test]
fn req_rx_5_req_rx_18_products_are_found_by_words_and_sorted_by_name() {
    let mut fx = setup();
    let mut add = |name: &str, maker: &str, pzn: &str| {
        fx.product(&ProductData {
            maker: maker.into(),
            pzn: pzn.into(),
            ..drops(name)
        })
    };
    add("Zinksalbe", "Beispiel GmbH", "");
    add("Übungsmittel", "Muster AG", "");
    add("arnika Muster", "Beispiel GmbH", "01234562");
    let find = |q: &str| {
        let found = fx.store.search_products(q, 10).unwrap();
        names(&found).join(", ")
    };
    assert_eq!(find(""), "arnika Muster, Übungsmittel, Zinksalbe");
    // Both a name and a maker match, and the name comes first all the same.
    assert_eq!(find("muster"), "arnika Muster, Übungsmittel");
    assert_eq!(find("BEISPIEL sal"), "Zinksalbe");
    assert_eq!(find("ubung"), "Übungsmittel");
    assert_eq!(find("tropfen 50 ml zink"), "Zinksalbe");
    assert_eq!(find("0123"), "arnika Muster");
    assert_eq!(find("1234562"), "arnika Muster");
    assert_eq!(find("4562"), "");
    assert_eq!(fx.store.search_products("", 2).unwrap().len(), 2);
}

#[test]
fn enter_takes_the_product_that_is_meant() {
    let mut fx = setup();
    for (name, maker) in [
        ("Beispielwurzel", "Musterfirma"),
        ("Komplex Musterkraut", "Firma B"),
        ("Musterkraut N", "Firma B"),
        ("Vielmusterkraut", "Firma B"),
        ("Zinksalbe", "Firma B"),
    ] {
        fx.product(&ProductData {
            maker: maker.into(),
            ..drops(name)
        });
    }
    let find = |q: &str, limit| names(&fx.store.search_products(q, limit).unwrap()).join(", ");
    assert_eq!(
        find("mus", 10),
        "Musterkraut N, Komplex Musterkraut, Vielmusterkraut, Beispielwurzel"
    );
    // Sorted before the rest is cut off.
    assert_eq!(find("mus", 1), "Musterkraut N");
    assert_eq!(find("n muster", 1), "Musterkraut N");
}

#[test]
fn a_product_is_not_listed_twice() {
    let mut fx = setup();
    let first = fx.product(&ProductData {
        pzn: "01234562".into(),
        ..drops("Mittel A")
    });
    let mut again = |data: &ProductData| fx.store.save_product(fx.user, None, data);
    let e = again(&ProductData {
        pzn: "1234562".into(),
        ..drops("Anders")
    })
    .unwrap_err();
    assert!(e.to_string().contains("Mittel A"), "{e}");
    assert!(again(&drops("Mittel A")).is_err());
    // Another package is another product, and so is one that is switched off.
    again(&ProductData {
        package: "100 ml".into(),
        ..drops("Mittel A")
    })
    .unwrap();
    let off = again(&ProductData {
        active: false,
        ..drops("Mittel A")
    })
    .unwrap();
    // Switching it on again would make two.
    let on = drops("Mittel A");
    assert!(fx.store.save_product(fx.user, Some(&off.id), &on).is_err());
    fx.change(&first, |d| d.instructions = "neu".into());
    assert!(fx.store.save_product(fx.user, Some("nichts"), &on).is_err());
}

#[test]
fn req_rx_15_the_price_is_a_call_of_its_own() {
    let mut fx = setup();
    let p = fx.product(&drops("Mittel A"));
    let e = fx
        .store
        .set_product_price(fx.user, &p.id, Some(price(1_290)))
        .unwrap_err();
    assert!(e.to_string().contains("§ 43 AMG"), "{e}");
    let p = fx.change(&p, |d| d.supply = Supply::NoMedicine);
    let p = fx
        .store
        .set_product_price(fx.user, &p.id, Some(price(1_290)))
        .unwrap();
    assert_eq!((p.version, p.price), (3, Some(price(1_290))));
    let healing = SalePrice {
        amount: Cents(1),
        vat: VatKind::Healing,
    };
    assert!(
        fx.store
            .set_product_price(fx.user, &p.id, Some(healing))
            .is_err()
    );
    // The same price again is no change; another text keeps the price.
    let same = fx
        .store
        .set_product_price(fx.user, &p.id, Some(price(1_290)))
        .unwrap();
    assert_eq!(same.version, 3);
    let p = fx.change(&p, |d| d.instructions = "neu".into());
    assert_eq!(p.price, Some(price(1_290)));
    // Marking it as prescription-only always works; the price goes with it.
    let p = fx.change(&p, |d| d.supply = Supply::Rx);
    assert_eq!(p.price, None);
    assert_eq!(fx.store.product(&p.id).unwrap().unwrap(), p);
    fx.assert_chain();
}

// --- Sheets (P6-06) ----------------------------------------------------------

fn item(p: &Product) -> SheetItem {
    SheetItem::from_product(&p.id, p.version, &p.data)
}

fn free_text(name: &str) -> SheetItem {
    SheetItem {
        name: name.into(),
        quantity: Some(1),
        ..SheetItem::default()
    }
}

/// What the program prints is of no interest here, only that it is kept.
fn page(draft: &SheetDraft) -> Rendered {
    let content = serde_json::to_string(draft).unwrap();
    Rendered {
        pdf: format!("%PDF {content}").into_bytes(),
        content,
    }
}

impl Fx {
    fn sheet_of(&self, items: Vec<SheetItem>) -> NewSheet {
        NewSheet {
            patient: self.patient,
            issued_on: today(),
            draft: SheetDraft {
                items,
                ..SheetDraft::default()
            },
        }
    }

    fn issue(&mut self, new: &NewSheet) -> Result<Sheet, StoreError> {
        self.store
            .issue_sheet(self.user, new, |draft| Ok(page(draft)))
    }

    /// The number of rows of every table, and the newest audit event.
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

    fn entry_bodies(&self, s: &Sheet) -> Vec<String> {
        self.store
            .entry_history(s.entry_id)
            .unwrap()
            .into_iter()
            .map(|v| v.body)
            .collect()
    }
}

#[test]
fn req_rx_11_a_sheet_is_stored_with_its_items_and_an_entry() {
    let mut fx = setup();
    let p = fx.product(&drops(NEEDLE));
    let mut new = fx.sheet_of(vec![item(&p), free_text("Kamillentee")]);
    new.draft.items[0].quantity = Some(2);
    new.draft.paper = Paper::A6;
    new.draft.note = "Kühl lagern".into();
    fx.store
        .save_sheet_draft(fx.user, fx.patient, &new.draft)
        .unwrap();
    assert_eq!(
        fx.store.sheet_draft(fx.patient).unwrap().as_ref(),
        Some(&new.draft)
    );

    let s = fx.issue(&new).unwrap();
    assert_eq!(fx.store.sheet_draft(fx.patient).unwrap(), None);
    assert_eq!(s.items, new.draft.items);
    assert_eq!((s.kind, s.paper), (SheetKind::Prescription, Paper::A6));
    assert_eq!((s.issued_on, s.note.as_str()), (today(), "Kühl lagern"));
    assert_eq!((s.author_name.as_str(), &s.withdrawn), ("Erika", &None));
    assert_eq!(
        fx.store.sheets(fx.patient, None).unwrap(),
        std::slice::from_ref(&s)
    );
    assert_eq!(fx.store.get_blob(&s.pdf).unwrap(), page(&new.draft).pdf);

    let entry = fx.store.entry(s.entry_id).unwrap().unwrap();
    assert_eq!(entry.kind, EntryKind::Medikation);
    for part in [
        "Privatrezept vom",
        NEEDLE,
        "Anzahl 2",
        "20 Tropfen",
        "Kamillentee",
    ] {
        assert!(entry.body.contains(part), "{part}: {}", entry.body);
    }
    let hits = fx.store.fulltext_search(NEEDLE, 10).unwrap();
    assert_eq!(hits.len(), 1);
    fx.assert_chain();
}

#[test]
fn req_rx_4_the_store_refuses_a_prescription_only_item() {
    let mut fx = setup();
    let p = fx.product(&ProductData {
        supply: Supply::Rx,
        ..drops("Mittel A")
    });
    let mut new = fx.sheet_of(vec![item(&p)]);
    let before = fx.state();
    let e = fx.issue(&new).unwrap_err();
    assert!(e.to_string().contains("§ 48 AMG"), "{e}");
    assert_eq!(fx.state(), before);
    // A status that was talked down is not what the list says.
    new.draft.items[0].supply = Supply::Free;
    assert!(matches!(fx.issue(&new), Err(StoreError::PreviewOutdated)));
    new.draft.items[0].supply = Supply::Rx;
    new.draft.kind = SheetKind::Recommendation;
    fx.issue(&new).unwrap();
}

/// Threat T53.
#[test]
fn req_rx_7_nothing_is_issued_that_differs_from_the_preview() {
    let mut fx = setup();
    let p = fx.product(&drops("Mittel A"));
    let shown = fx.sheet_of(vec![item(&p)]);
    fx.change(&p, |d| d.package = "100 ml".into());
    let outdated = |r| matches!(r, Err(StoreError::PreviewOutdated));
    assert!(outdated(fx.issue(&shown)));

    let p = fx.store.product(&p.id).unwrap().unwrap();
    let mut new = fx.sheet_of(vec![item(&p)]);
    // Another day, for example after midnight or with a changed clock.
    for days in [-1, 1] {
        new.issued_on = today().checked_add(days.days()).unwrap();
        assert!(outdated(fx.issue(&new)));
    }
    new.issued_on = today();
    // Somebody edited what the list says.
    new.draft.items[0].name = "Mittel B".into();
    assert!(outdated(fx.issue(&new)));
    let off = fx.change(&p, |d| d.active = false);
    assert!(outdated(fx.issue(&fx.sheet_of(vec![item(&off)]))));
    let mut unknown = item(&off);
    unknown.product.as_mut().unwrap().id = "nichts".into();
    assert!(outdated(fx.issue(&fx.sheet_of(vec![unknown]))));
    assert_eq!(fx.count("prescription"), 0);
    assert_eq!(fx.count("entry"), 0);
}

#[test]
fn req_rx_7_a_failure_at_any_step_leaves_nothing_behind() {
    let mut fx = setup();
    let p = fx.product(&drops("Mittel A"));
    let new = fx.sheet_of(vec![item(&p), free_text("Tee")]);
    fx.store
        .save_sheet_draft(fx.user, fx.patient, &new.draft)
        .unwrap();
    let before = fx.state();

    let failed = fx.store.issue_sheet(fx.user, &new, |_| {
        Err(StoreError::Invalid("kein Papier".into()))
    });
    assert!(failed.is_err());
    assert_eq!(fx.state(), before);

    for (when, table) in [
        ("BEFORE INSERT", "blob"),
        ("BEFORE INSERT", "entry"),
        ("BEFORE INSERT", "entry_version"),
        ("BEFORE UPDATE", "patient_current"),
        ("BEFORE INSERT", "prescription"),
        ("BEFORE INSERT", "prescription_item"),
        ("BEFORE DELETE", "prescription_draft"),
        ("AFTER INSERT", "audit_event"),
    ] {
        // The audit event of the sheet is the last one that is written.
        let only = if table == "audit_event" {
            "WHEN NEW.tbl = 'prescription'"
        } else {
            ""
        };
        fx.store
            .conn()
            .execute_batch(&format!(
                "CREATE TEMP TRIGGER fail {when} ON main.{table} {only} \
                 BEGIN SELECT RAISE(ABORT, 'injected'); END;"
            ))
            .unwrap();
        let e = fx.issue(&new).unwrap_err().to_string();
        assert!(e.contains("injected"), "{table}: {e}");
        fx.store
            .conn()
            .execute_batch("DROP TRIGGER temp.fail;")
            .unwrap();
        assert_eq!(fx.state(), before, "{table}");
    }

    // The disk is full, or the folder is gone.
    let folder = fx.dir.attachments();
    let aside = folder.with_extension("aside");
    fs::rename(&folder, &aside).unwrap();
    fs::write(&folder, "in the way").unwrap();
    assert!(fx.issue(&new).is_err());
    assert_eq!(fx.state(), before);
    fs::remove_file(&folder).unwrap();
    fs::rename(&aside, &folder).unwrap();

    fx.assert_chain();
    fx.issue(&new).unwrap();
    fx.assert_chain();
}

#[test]
fn req_rx_1_an_issued_sheet_never_changes() {
    let mut fx = setup();
    let p = fx.product(&drops("Mittel A"));
    let s = fx.issue(&fx.sheet_of(vec![item(&p)])).unwrap();
    let pdf = fx.store.get_blob(&s.pdf).unwrap();
    let content = fx.store.sheet_content(&s.id).unwrap();
    fx.change(&p, |d| {
        d.name = "Anders".into();
        d.pzn = "01234562".into();
        d.instructions = "nie".into();
        d.active = false;
    });
    let mut data = fx.store.patient(fx.patient).unwrap().unwrap().data;
    data.surname = "Neu".into();
    fx.store
        .update_patient(fx.user, fx.patient, &data, "Heirat")
        .unwrap();
    assert_eq!(fx.store.sheet(&s.id).unwrap().unwrap(), s);
    assert_eq!(fx.store.get_blob(&s.pdf).unwrap(), pdf);
    assert_eq!(fx.store.sheet_content(&s.id).unwrap(), content);
}

#[test]
fn req_rx_9_a_sheet_names_the_one_it_was_taken_from() {
    let mut fx = setup();
    let first = fx.issue(&fx.sheet_of(vec![free_text("Tee")])).unwrap();
    let mut again = fx.sheet_of(first.items.clone());
    again.draft.repeats = Some(first.id.clone());
    let second = fx.issue(&again).unwrap();
    assert_eq!(second.repeats.as_ref(), Some(&first.id));
    // Same day, same patient, same content: one file, two sheets.
    let ids = |list: Vec<Sheet>| list.into_iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(
        ids(fx.store.sheets(fx.patient, None).unwrap()),
        [second.id.clone(), first.id.clone()]
    );
    assert_eq!(
        ids(fx.store.sheets(fx.patient, Some(1)).unwrap()),
        std::slice::from_ref(&second.id)
    );

    // Threat T54: never with a sheet of somebody else.
    let other = fx
        .store
        .create_patient(
            fx.user,
            &MasterData::new("Beispiel", "Eva", date(1980, 1, 1)),
        )
        .unwrap()
        .id;
    let foreign = NewSheet {
        patient: other,
        ..again
    };
    let before = fx.state();
    assert!(fx.issue(&foreign).is_err());
    assert_eq!(fx.state(), before);
}

#[test]
fn req_rx_11_a_withdrawn_sheet_stays_readable() {
    let mut fx = setup();
    let s = fx.issue(&fx.sheet_of(vec![free_text(NEEDLE)])).unwrap();
    let first = fx.entry_bodies(&s);
    fx.store
        .correct_entry(fx.user, s.entry_id, "von Hand ergänzt", "")
        .unwrap();
    for reason in ["", " \n ", &"x".repeat(501)] {
        assert!(fx.store.withdraw_sheet(fx.user, &s.id, reason).is_err());
    }
    assert!(fx.store.withdraw_sheet(fx.user, "nichts", "x").is_err());

    // Half a withdrawal is none.
    let before = fx.state();
    fx.store
        .conn()
        .execute_batch(
            "CREATE TEMP TRIGGER fail BEFORE INSERT ON main.entry_version \
             BEGIN SELECT RAISE(ABORT, 'injected'); END;",
        )
        .unwrap();
    assert!(fx.store.withdraw_sheet(fx.user, &s.id, "x").is_err());
    fx.store
        .conn()
        .execute_batch("DROP TRIGGER temp.fail;")
        .unwrap();
    assert_eq!(fx.state(), before);

    let w = fx
        .store
        .withdraw_sheet(fx.user, &s.id, " falsches \n Mittel ")
        .unwrap();
    let withdrawal = w.withdrawn.clone().unwrap();
    assert_eq!(withdrawal.reason, "falsches Mittel");
    assert_eq!(withdrawal.author_name, "Erika");
    assert_eq!((w.items, w.pdf.clone()), (s.items.clone(), s.pdf.clone()));
    assert!(fx.store.get_blob(&w.pdf).is_ok());

    let bodies = fx.entry_bodies(&s);
    assert_eq!(bodies.len(), 3);
    assert_eq!(bodies[0], first[0]);
    assert!(bodies[2].starts_with("Zurückgezogen am "), "{}", bodies[2]);
    assert!(bodies[2].ends_with(": falsches Mittel\nvon Hand ergänzt"));
    assert!(fx.store.withdraw_sheet(fx.user, &s.id, "noch mal").is_err());
    fx.assert_chain();
}

#[test]
fn a_draft_is_one_per_patient_and_never_empty() {
    let mut fx = setup();
    let draft = |name: &str| SheetDraft {
        items: vec![free_text(name)],
        ..SheetDraft::default()
    };
    for name in ["Tee", "Salbe"] {
        fx.store
            .save_sheet_draft(fx.user, fx.patient, &draft(name))
            .unwrap();
    }
    assert_eq!(fx.count("prescription_draft"), 1);
    assert_eq!(
        fx.store.sheet_draft(fx.patient).unwrap(),
        Some(draft("Salbe"))
    );
    fx.store
        .save_sheet_draft(fx.user, fx.patient, &SheetDraft::default())
        .unwrap();
    assert_eq!(fx.count("prescription_draft"), 0);
    // Written by a later version, or damaged.
    fx.store
        .save_sheet_draft(fx.user, fx.patient, &draft("Tee"))
        .unwrap();
    fx.store
        .conn()
        .execute("UPDATE prescription_draft SET content = 'x'", [])
        .unwrap();
    assert_eq!(fx.store.sheet_draft(fx.patient).unwrap(), None);
}

#[test]
fn the_next_sheet_starts_with_the_format_of_the_last() {
    let mut fx = setup();
    assert_eq!(fx.store.last_sheet_format().unwrap(), None);
    let mut new = fx.sheet_of(vec![free_text("Tee")]);
    new.draft.paper = Paper::A6;
    new.draft.on_a4 = true;
    fx.issue(&new).unwrap();
    new.draft.kind = SheetKind::Recommendation;
    new.draft.on_a4 = false;
    fx.issue(&new).unwrap();
    assert_eq!(
        fx.store.last_sheet_format().unwrap(),
        Some((SheetKind::Recommendation, Paper::A6, false))
    );
}

/// Threat T50: what was issued cannot be changed in the database without the
/// audit log noticing it.
#[test]
fn a_changed_sheet_or_product_is_noticed() {
    let mut fx = setup();
    let p = fx.product(&drops("Mittel A"));
    let s = fx
        .issue(&fx.sheet_of(vec![item(&p), free_text("Tee")]))
        .unwrap();
    fx.store.withdraw_sheet(fx.user, &s.id, "Irrtum").unwrap();
    fx.assert_chain();
    for (table, change, back) in [
        (
            "prescription_item",
            "instructions = 'mehr' WHERE position = 2",
            "instructions = '' WHERE position = 2",
        ),
        (
            "prescription_item",
            "quantity = 9 WHERE position = 1",
            "quantity = 1 WHERE position = 1",
        ),
        ("prescription", "note = 'x'", "note = ''"),
        (
            "prescription_withdrawal",
            "reason = 'x'",
            "reason = 'Irrtum'",
        ),
        ("product_version", "supply = 'rx'", "supply = 'pharmacy'"),
    ] {
        let conn = fx.store.conn();
        conn.execute_batch(&format!("DROP TRIGGER IF EXISTS {table}_no_update"))
            .unwrap();
        conn.execute_batch(&format!("UPDATE {table} SET {change}"))
            .unwrap();
        let noticed = !fx.store.verify_chain(None).unwrap().is_ok();
        assert!(noticed, "{table}: {change}");
        fx.store
            .conn()
            .execute_batch(&format!("UPDATE {table} SET {back}"))
            .unwrap();
        fx.assert_chain();
    }
}

/// REQ-DS-4: everything of the patient goes, the list of the practice and the
/// files of others stay.
#[test]
fn req_rx_17_sheets_are_deleted_with_the_record() {
    let mut fx = setup();
    let other = fx
        .store
        .create_patient(
            fx.user,
            &MasterData::new("Beispiel", "Eva", date(1980, 1, 1)),
        )
        .unwrap()
        .id;
    let p = fx.product(&drops("Mittel A"));
    let first = fx
        .issue(&fx.sheet_of(vec![item(&p), free_text(NEEDLE)]))
        .unwrap();
    let mut again = fx.sheet_of(vec![free_text(NEEDLE)]);
    again.draft.repeats = Some(first.id.clone());
    let second = fx.issue(&again).unwrap();
    fx.store
        .withdraw_sheet(fx.user, &second.id, &format!("{NEEDLE} verwechselt"))
        .unwrap();
    fx.store
        .save_sheet_draft(fx.user, fx.patient, &again.draft)
        .unwrap();
    // The same page for somebody else is the same file.
    let shared = fx.issue(&fx.sheet_of(vec![free_text("Tee")])).unwrap();
    let mut foreign = fx.sheet_of(vec![free_text("Tee")]);
    foreign.patient = other;
    assert_eq!(fx.issue(&foreign).unwrap().pdf, shared.pdf);

    let sold = PerformedData {
        day: today(),
        service_id: None,
        number: String::new(),
        title: "Mittel A".into(),
        by_analogy: false,
        quantity: 1,
        fee: Cents(1_290),
        vat: VatKind::Reduced,
    };
    let sold = fx
        .store
        .record_services(fx.user, fx.patient, &[sold])
        .unwrap();
    fx.store
        .conn()
        .execute(
            "INSERT INTO performed_product VALUES (?1, ?2, 1, ?3, 'now', ?4)",
            params![sold[0], p.id, NEEDLE, fx.user.to_string()],
        )
        .unwrap();

    // The sheets are from today, so the record is kept for ten years more.
    let ended = Some(date(2012, 5, 31));
    let end = |fx: &mut Fx| {
        fx.store
            .set_treatment_end(fx.user, fx.patient, ended)
            .unwrap()
    };
    let until = end(&mut fx).retain_until;
    assert_eq!(until, today().checked_add(10.years()).ok());
    fx.store
        .conn()
        .execute_batch(
            "DROP TRIGGER entry_version_no_update; DROP TRIGGER entry_no_update; \
             UPDATE entry_version SET valid_from = '2012-05-31T10:00:00Z'; \
             UPDATE entry SET created_at = '2012-05-31T10:00:00Z'; \
             DROP TRIGGER performed_service_version_no_update; \
             UPDATE performed_service_version SET valid_from = '2012-05-31T10:00:00Z';",
        )
        .unwrap();
    end(&mut fx);
    fx.store
        .purge_patient(fx.user, fx.patient, today())
        .unwrap();

    let of = |table: &str| fx.count(table);
    for (table, left) in [
        ("prescription", 1),
        ("prescription_item", 1),
        ("prescription_withdrawal", 0),
        ("prescription_draft", 0),
        ("performed_product", 0),
        ("product", 1),
        ("blob", 1),
    ] {
        assert_eq!(of(table), left, "{table}");
    }
    assert!(fx.store.get_blob(&shared.pdf).is_ok());
    assert!(fx.store.get_blob(&first.pdf).is_err());
    assert_eq!(fx.store.fulltext_search(NEEDLE, 10).unwrap().len(), 0);
    assert_eq!(left_of(&fx.store, NEEDLE), Vec::<String>::new());
    let purged: i64 = fx
        .store
        .conn()
        .query_row(
            "SELECT count(*) FROM audit_event WHERE op = 'purge' AND tbl IN \
             ('prescription', 'prescription_withdrawal', 'performed_product')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(purged, 5);
}

/// Every table and column that contains `needle`.
fn left_of(store: &Store, needle: &str) -> Vec<String> {
    let conn = store.conn();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut found = Vec::new();
    for t in tables {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for i in 0..columns {
                let (ValueRef::Text(bytes) | ValueRef::Blob(bytes)) = r.get_ref(i).unwrap() else {
                    continue;
                };
                if String::from_utf8_lossy(bytes)
                    .to_lowercase()
                    .contains(&needle.to_lowercase())
                {
                    found.push(format!("{t}.{i}"));
                }
            }
        }
    }
    found
}
