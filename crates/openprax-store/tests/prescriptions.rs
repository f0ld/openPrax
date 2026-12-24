//! P6-04 to P6-06: products, prescriptions and recommendations (ADR-013).

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::entry::EntryKind;
use openprax_domain::patient::MasterData;
use openprax_domain::{PatientId, Role, UserId};
use openprax_store::{DataDir, PracticeInfo, Store};
use rusqlite::params;
use tempfile::TempDir;

struct Fx {
    _tmp: TempDir,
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
