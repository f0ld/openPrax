//! Schema v17 past the program (P7-06, ADR-014): what the database refuses by
//! itself, and that invoices and payments are as before.

use jiff::civil::date;
use openprax_crypto::{KdfParams, MasterKey};
use openprax_domain::billing::{PaymentWay, VatKind};
use openprax_domain::patient::MasterData;
use openprax_domain::{Cents, PatientId, Role, UserId};
use openprax_store::invoices::{InvoiceLine, NewInvoice, NewPayment, Rendered};
use openprax_store::retention::today;
use openprax_store::services::PerformedData;
use openprax_store::{DataDir, PracticeInfo, Store};
use rusqlite::{Connection, params};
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

/// A row of `booking`; the rest has usual values.
#[derive(Clone, Copy)]
struct Row<'a> {
    id: &'a str,
    no: i64,
    year: i64,
    day: &'a str,
    due: Option<&'a str>,
    gross: i64,
    way: &'a str,
    key: &'a str,
    reverses: Option<&'a str>,
}

const ROW: Row<'static> = Row {
    id: "b1",
    no: 1,
    year: 2026,
    day: "2026-06-01",
    due: None,
    gross: 5000,
    way: "transfer",
    key: "",
    reverses: None,
};

type Done = rusqlite::Result<usize>;

impl Fx {
    fn conn(&self) -> &Connection {
        self.store.conn()
    }

    fn sql(&self, sql: &str) -> Done {
        self.conn()
            .execute(&sql.replace("$USER", &format!("'{}'", self.user)), [])
    }

    fn booking(&self, r: &Row<'_>) -> Done {
        self.conn().execute(
            "INSERT INTO booking VALUES (?1, ?2, ?3, ?4, ?5, 'Stadtwerke', '', ?6, ?7, ?8, '', '', \
             ?9, 'now', ?10)",
            params![
                r.id,
                r.year,
                r.no,
                r.day,
                r.due,
                r.gross,
                r.way,
                r.key,
                r.reverses,
                self.user.to_string()
            ],
        )
    }

    /// `gross, vat, vat_apart, private`
    fn line(&self, booking: &str, line: i64, amounts: [i64; 4]) -> Done {
        let [gross, vat, apart, private] = amounts;
        self.conn().execute(
            "INSERT INTO booking_line VALUES (?1, ?2, 'telecom', '', 1, ?3, 19, ?4, ?5, ?6, '{}')",
            params![booking, line, gross, vat, apart, private],
        )
    }

    fn lock(&self, no: i64, until: &str, reason: &str) -> Done {
        self.sql(&format!(
            "INSERT INTO period_lock VALUES ({no}, '{until}', '{reason}', 'now', $USER)"
        ))
    }

    fn asset(&self, version: i64, change: &str) -> Done {
        self.sql(&format!(
            "INSERT INTO asset_version (asset_id, version, name, note, kind, electric, acquired_on, \
             cost, net, pieces, method, months, rate, linear_from, opening_year, opening_value, \
             opening_special, void, reason, valid_from, author_id) \
             SELECT asset_id, {version}, name, note, kind, electric, acquired_on, cost, net, pieces, method, \
             months, rate, linear_from, opening_year, opening_value, opening_special, void, reason, \
             'now', $USER FROM (SELECT 'a1' AS asset_id, 'Liege' AS name, '' AS note, \
             'other' AS kind, 0 AS electric, '2026-04-15' AS acquired_on, 120000 AS cost, 100840 AS net, 1 AS pieces, \
             'declining' AS method, 120 AS months, 3000 AS rate, NULL AS linear_from, \
             NULL AS opening_year, NULL AS opening_value, NULL AS opening_special, 0 AS void, \
             '' AS reason) {change}"
        ))
    }

    /// The same with other values: `"name = 'x'"`.
    fn changed_asset(&self, version: i64, set: &str) -> Done {
        let (column, value) = set.split_once(" = ").unwrap();
        self.conn().execute_batch(
            "CREATE TEMP TABLE next AS SELECT * FROM asset_version ORDER BY version DESC LIMIT 1",
        )?;
        let done = self
            .sql(&format!(
                "UPDATE next SET {column} = {value}, version = {version}"
            ))
            .and_then(|_| self.sql("INSERT INTO asset_version SELECT * FROM next"));
        self.conn().execute_batch("DROP TABLE next")?;
        done
    }

    fn count(&self, table: &str) -> i64 {
        self.conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    /// One row in every table, written past the program.
    fn raw_rows(&mut self) {
        let me = Some(self.user);
        let bill = self.store.put_blob(me, b"%PDF bill").unwrap();
        let sheet = self.store.put_blob(me, b"%PDF sheet").unwrap();
        self.booking(&ROW).unwrap();
        self.line("b1", 1, [5000, 798, 0, 0]).unwrap();
        for sql in [
            format!("INSERT INTO receipt VALUES ('r1', 2026, 1, 'file', '2026-06-01', 'a.pdf', \
                     'application/pdf', '{}', 'now', $USER)", bill.as_str()),
            "INSERT INTO receipt_closing VALUES ('c1', 'r1', 'discarded', 'privat', 'now', $USER)".into(),
            "INSERT INTO receipt_closing VALUES ('c2', 'r1', 'restored', '', 'now', $USER)".into(),
            "INSERT INTO booking_receipt VALUES ('b1', 'r1', 'now', $USER)".into(),
            "INSERT INTO asset VALUES ('a1', 'now', $USER)".into(),
            "INSERT INTO asset_booking VALUES ('b1', 1, 'a1', 'purchase', 'now', $USER)".into(),
            "INSERT INTO asset_extra VALUES ('e1', 'a1', 2026, 'special', 100, NULL, 'now', $USER)".into(),
            "INSERT INTO asset_disposal VALUES ('d1', 'a1', '2026-08-01', 'sold', NULL, '', NULL, 'now', $USER)".into(),
            "INSERT INTO tax_year_version VALUES (2026, 1, 'regular', 1, 'at_once', '{}', 'now', $USER)".into(),
            "INSERT INTO year_item VALUES ('i1', 2026, 'meals', 2800, '{}', NULL, 'now', $USER)".into(),
        ] {
            self.sql(&sql).unwrap();
        }
        self.asset(1, "").unwrap();
        self.lock(1, "2026-12-31", "").unwrap();
        self.sql(&format!(
            "INSERT INTO year_close VALUES (2026, 1, '{{}}', '{0}', '{0}', 'now', $USER)",
            sheet.as_str()
        ))
        .unwrap();
        self.sql("INSERT INTO book_deletion VALUES (2015, 'now', $USER, '2026-12-31')")
            .unwrap();
    }
}

#[track_caller]
fn refused(done: Done, because: &str) {
    let e = done.unwrap_err().to_string();
    assert!(e.contains(because), "{e}");
}

/// In the order in which a year can be deleted.
const TABLES: [&str; 13] = [
    "asset_booking",
    "booking_receipt",
    "booking_line",
    "booking",
    "receipt_closing",
    "receipt",
    "asset_extra",
    "asset_disposal",
    "asset_version",
    "asset",
    "tax_year_version",
    "year_item",
    "year_close",
];

#[test]
fn req_acc_5_nothing_can_be_changed_or_deleted() {
    let mut fx = setup();
    fx.raw_rows();
    for table in TABLES.iter().chain(&["period_lock", "book_deletion"]) {
        for sql in [
            format!("UPDATE {table} SET author_id = author_id"),
            format!("DELETE FROM {table}"),
        ] {
            let sql = match *table {
                "booking_line" => sql.replace("author_id", "category"),
                "book_deletion" => sql.replace("author_id", "deleted_by"),
                _ => sql,
            };
            refused(fx.sql(&sql), &format!("{table} is append-only"));
        }
    }
    // The deletion of a patient or of another year opens nothing.
    fx.sql("INSERT INTO purge_guard VALUES ('somebody')")
        .unwrap();
    for table in TABLES {
        assert!(fx.sql(&format!("DELETE FROM {table}")).is_err(), "{table}");
    }
}

/// REQ-ACC-20.
#[test]
fn a_year_is_deleted_as_a_whole() {
    let mut fx = setup();
    fx.raw_rows();
    // Not locked, so not finished.
    refused(
        fx.sql("INSERT INTO book_purge_guard VALUES (2027)"),
        "the year is not locked",
    );
    fx.sql("INSERT INTO book_purge_guard VALUES (2025)")
        .unwrap();
    for table in [
        "booking",
        "booking_line",
        "year_item",
        "tax_year_version",
        "year_close",
    ] {
        assert!(fx.sql(&format!("DELETE FROM {table}")).is_err(), "{table}");
    }
    fx.sql("DELETE FROM book_purge_guard").unwrap();
    fx.sql("INSERT INTO book_purge_guard VALUES (2026)")
        .unwrap();
    // A booking keeps its receipt and its asset.
    refused(fx.sql("DELETE FROM receipt"), "FOREIGN KEY");
    refused(fx.sql("DELETE FROM asset"), "FOREIGN KEY");
    refused(fx.sql("DELETE FROM blob"), "blob is append-only");
    for table in TABLES {
        fx.sql(&format!("DELETE FROM {table}")).unwrap();
        assert_eq!(fx.count(table), 0, "{table}");
    }
    // The files are free now, with this guard alone.
    assert_eq!(fx.count("purge_guard"), 0);
    assert_eq!(fx.sql("DELETE FROM blob").unwrap(), 2);
    for table in ["period_lock", "book_deletion"] {
        refused(fx.sql(&format!("DELETE FROM {table}")), "append-only");
    }
}

/// REQ-ACC-7, REQ-KASSE-1.
#[test]
fn req_acc_7_there_is_no_cash() {
    let fx = setup();
    for way in ["cash", "bar", "", "other"] {
        refused(fx.booking(&Row { way, ..ROW }), "CHECK");
    }
    for (no, way) in (1..).zip(["transfer", "card", "direct_debit", "private"]) {
        let id = format!("b{no}");
        fx.booking(&Row {
            id: &id,
            no,
            way,
            ..ROW
        })
        .unwrap();
    }
}

#[test]
fn numbers_have_no_gaps() {
    let mut fx = setup();
    refused(
        fx.booking(&Row { no: 2, ..ROW }),
        "booking numbers have no gaps",
    );
    fx.booking(&ROW).unwrap();
    for no in [1, 3] {
        assert!(
            fx.booking(&Row {
                id: "b2",
                no,
                ..ROW
            })
            .is_err(),
            "{no}"
        );
    }
    // Every tax year counts for itself.
    let next = Row {
        id: "b2",
        year: 2027,
        day: "2027-02-01",
        ..ROW
    };
    fx.booking(&next).unwrap();
    fx.booking(&Row {
        id: "b3",
        no: 2,
        ..ROW
    })
    .unwrap();

    let blob = |fx: &mut Fx, data: &[u8]| {
        let sha = fx.store.put_blob(Some(fx.user), data).unwrap();
        sha.as_str().to_owned()
    };
    let hashes = [blob(&mut fx, b"1"), blob(&mut fx, b"2")];
    let receipt = |id: &str, no: i64, sha: &str| {
        fx.sql(&format!(
            "INSERT INTO receipt VALUES ('{id}', 2026, {no}, 'file', '2026-06-01', 'a', '', '{sha}', \
             'now', $USER)"
        ))
    };
    refused(receipt("r1", 2, &hashes[0]), "receipt numbers have no gaps");
    receipt("r1", 1, &hashes[0]).unwrap();
    refused(receipt("r2", 1, &hashes[1]), "receipt numbers have no gaps");
    refused(receipt("r2", 2, &hashes[0]), "UNIQUE");
    receipt("r2", 2, &hashes[1]).unwrap();
}

/// REQ-ACC-9: the year differs from the day only by the ten-day rule.
#[test]
fn req_acc_9_the_tax_year_fits_the_day() {
    let fx = setup();
    let ok = |day, due, year, way| {
        let done = fx.booking(&Row {
            year,
            day,
            due,
            way,
            ..ROW
        });
        if done.is_ok() {
            fx.conn().execute_batch("ROLLBACK").unwrap();
            fx.conn().execute_batch("BEGIN").unwrap();
        }
        done.is_ok()
    };
    fx.conn().execute_batch("BEGIN").unwrap();
    let (t, d) = ("transfer", "direct_debit");
    for (day, due, year, way) in [
        ("2027-01-05", None, 2027, t),
        ("2027-01-10", Some("2026-12-31"), 2026, t),
        ("2027-01-31", Some("2027-01-10"), 2026, d),
        ("2026-12-22", Some("2027-01-10"), 2027, t),
        ("2026-06-01", Some("2026-06-01"), 2026, t),
    ] {
        assert!(ok(day, due, year, way), "{day} {due:?} {year}");
    }
    for (day, due, year, way) in [
        ("2027-01-05", None, 2026, t),
        ("2027-01-11", Some("2027-01-10"), 2026, t),
        ("2027-02-01", Some("2027-01-10"), 2026, d),
        ("2027-01-05", Some("2027-01-11"), 2026, d),
        ("2027-01-05", Some("2026-12-21"), 2026, t),
        ("2026-12-21", Some("2027-01-01"), 2027, t),
        ("2026-12-28", Some("2026-01-05"), 2025, t),
        ("2026-06-01", Some("2026-06-01"), 2025, t),
        ("2026-06-01", None, 2020, t),
        ("2026-02-30", None, 2026, t),
        ("1.6.2026", None, 2026, t),
        ("2026-06-01", Some("gestern"), 2026, t),
    ] {
        assert!(!ok(day, due, year, way), "{day} {due:?} {year}");
    }
}

#[test]
fn amounts_of_a_line_fit_together() {
    let fx = setup();
    fx.booking(&ROW).unwrap();
    for amounts in [
        [0, 0, 0, 0],
        [1000, 1001, 0, 0],
        [1000, -160, 0, 0],
        [1000, 160, 161, 0],
        [1000, 160, -1, 0],
        [1000, 0, 0, 1001],
        [1000, 0, 0, -1],
        [1000, 160, 160, 841],
        [-1000, 160, 0, 0],
    ] {
        refused(fx.line("b1", 1, amounts), "CHECK");
    }
    fx.line("b1", 1, [1000, 160, 160, 840]).unwrap();
    fx.line("b1", 2, [-1000, -160, -160, -840]).unwrap();
}

#[test]
fn a_reversal_mirrors_its_booking() {
    let fx = setup();
    fx.booking(&ROW).unwrap();
    fx.line("b1", 1, [5000, 798, 0, 1500]).unwrap();
    let undo = Row {
        id: "b2",
        no: 2,
        gross: -5000,
        reverses: Some("b1"),
        ..ROW
    };
    for wrong in [
        Row {
            gross: 5000,
            ..undo
        },
        Row {
            gross: -4999,
            ..undo
        },
        Row {
            day: "2026-06-02",
            ..undo
        },
        Row {
            way: "card",
            ..undo
        },
        Row { key: "k", ..undo },
        Row {
            reverses: Some("b9"),
            ..undo
        },
        Row {
            due: Some("2026-06-01"),
            ..undo
        },
    ] {
        refused(fx.booking(&wrong), "a reversal mirrors one booking");
    }
    fx.booking(&undo).unwrap();
    refused(fx.line("b2", 1, [-5000, -798, 0, 0]), "a reversal mirrors");
    refused(
        fx.line("b2", 2, [-5000, -798, 0, -1500]),
        "a reversal mirrors",
    );
    fx.line("b2", 1, [-5000, -798, 0, -1500]).unwrap();
    // Once, and not the reversal itself.
    refused(
        fx.booking(&Row {
            id: "b3",
            no: 3,
            ..undo
        }),
        "UNIQUE",
    );
    let again = Row {
        id: "b3",
        no: 3,
        gross: 5000,
        reverses: Some("b2"),
        ..ROW
    };
    refused(fx.booking(&again), "a reversal mirrors one booking");
}

#[test]
fn a_booking_gets_no_lines_later() {
    let mut fx = setup();
    let user = fx.user;
    fx.booking(&ROW).unwrap();
    fx.line("b1", 1, [5000, 0, 0, 0]).unwrap();
    fx.store
        .write(Some(user), |tx| {
            openprax_store::audit::record_row(
                tx,
                Some(user),
                "booking",
                "b1",
                openprax_store::audit::Op::Insert,
            )
        })
        .unwrap();
    refused(fx.line("b1", 2, [100, 0, 0, 0]), "booking is append-only");
}

impl Fx {
    /// An invoice over 100.00 €.
    fn invoice(&mut self) -> String {
        let day = date(2026, 1, 5);
        let performed = PerformedData {
            day,
            service_id: None,
            number: String::new(),
            title: "Akupunktur".into(),
            by_analogy: false,
            quantity: 1,
            fee: Cents(10_000),
            vat: VatKind::Healing,
        };
        let id = self
            .store
            .record_services(self.user, self.patient, &[performed])
            .unwrap()
            .remove(0);
        let line = InvoiceLine {
            performed_id: id,
            day,
            number: String::new(),
            title: "Akupunktur".into(),
            by_analogy: false,
            quantity: 1,
            fee: Cents(10_000),
            vat: VatKind::Healing,
            percent: 0,
        };
        let new = NewInvoice {
            patient: self.patient,
            issued_on: today(),
            due_on: today(),
            recipient: "Max Muster".into(),
            lines: vec![line],
        };
        self.store
            .issue_invoice(self.user, &new, |_, _| {
                Ok(Rendered {
                    content: "{}".into(),
                    pdf: b"%PDF".to_vec(),
                })
            })
            .unwrap()
            .id
    }

    fn pay(
        &mut self,
        invoice: &str,
        day: jiff::civil::Date,
        bank_key: &str,
    ) -> Result<String, String> {
        let p = NewPayment {
            day,
            amount: Cents(1_000),
            way: PaymentWay::Transfer,
            reference: String::new(),
            bank_key: bank_key.into(),
        };
        self.store
            .add_payment(self.user, invoice, &p)
            .map_err(|e| e.to_string())
    }
}

/// REQ-ACC-6: an entry of the bank statement is one or the other.
#[test]
fn req_acc_6_a_bank_entry_counts_once() {
    let mut fx = setup();
    let invoice = fx.invoice();
    let day = date(2026, 6, 1);
    // One entry may pay several invoices, or one in parts.
    fx.pay(&invoice, day, "k1").unwrap();
    let last = fx.pay(&invoice, day, "k1").unwrap();
    let income = Row {
        gross: -1000,
        key: "k1",
        ..ROW
    };
    refused(fx.booking(&income), "the bank entry is already booked");

    fx.booking(&Row {
        key: "k2",
        ..income
    })
    .unwrap();
    let second = Row {
        id: "b2",
        no: 2,
        key: "k2",
        ..income
    };
    refused(fx.booking(&second), "the bank entry is already booked");
    let e = fx.pay(&invoice, day, "k2").unwrap_err();
    assert_eq!(
        e,
        "Der Eintrag über 10,00 € vom 01.06.2026 auf dem Kontoauszug ist schon in der \
         Buchhaltung gebucht."
    );
    // Past the program too.
    refused(
        fx.sql(&format!(
            "INSERT INTO payment VALUES ('p', '{invoice}', '2026-06-01', 100, 'transfer', '', 'k2', \
             NULL, 'now', $USER)"
        )),
        "the bank entry is already booked",
    );

    // Undone on one side, free for the other.
    let undo = Row {
        id: "b2",
        no: 2,
        gross: 1000,
        reverses: Some("b1"),
        ..ROW
    };
    fx.booking(&undo).unwrap();
    fx.pay(&invoice, day, "k2").unwrap();
    fx.store.reverse_payment(fx.user, &last).unwrap();
    let third = Row {
        id: "b3",
        no: 3,
        ..income
    };
    refused(fx.booking(&third), "the bank entry is already booked");
    // By hand, nothing is compared.
    fx.pay(&invoice, day, "").unwrap();
    fx.booking(&Row { key: "", ..third }).unwrap();
}

/// REQ-ACC-18, also past the program.
#[test]
fn req_acc_18_nothing_enters_a_locked_period() {
    let mut fx = setup();
    let invoice = fx.invoice();
    let old = fx.pay(&invoice, date(2025, 12, 31), "").unwrap();
    assert_eq!(fx.store.locked_until().unwrap(), None);
    fx.lock(1, "2025-12-31", "").unwrap();
    assert_eq!(fx.store.locked_until().unwrap(), Some(date(2025, 12, 31)));

    let e = fx.pay(&invoice, date(2025, 12, 31), "").unwrap_err();
    assert!(e.contains("bis zum 31.12.2025 festgeschrieben"), "{e}");
    let e = fx
        .store
        .reverse_payment(fx.user, &old)
        .unwrap_err()
        .to_string();
    assert!(e.contains("festgeschrieben"), "{e}");
    refused(
        fx.sql(&format!(
            "INSERT INTO payment VALUES ('p', '{invoice}', '2025-12-31', 100, 'transfer', '', '', \
             NULL, 'now', $USER)"
        )),
        "the period is locked",
    );
    fx.pay(&invoice, date(2026, 1, 1), "").unwrap();

    let row = Row {
        day: "2025-12-31",
        year: 2025,
        ..ROW
    };
    refused(fx.booking(&row), "the period is locked");
    // Counts in the locked year, or was paid in it.
    let late = Row {
        day: "2026-01-05",
        due: Some("2025-12-31"),
        ..row
    };
    refused(fx.booking(&late), "the period is locked");
    let early = Row {
        day: "2025-12-28",
        due: Some("2026-01-01"),
        year: 2026,
        ..ROW
    };
    refused(fx.booking(&early), "the period is locked");
    fx.booking(&Row {
        day: "2026-01-01",
        ..ROW
    })
    .unwrap();

    for sql in [
        "INSERT INTO asset_extra VALUES ('e', 'a1', 2025, 'special', 1, NULL, 'now', $USER)",
        "INSERT INTO asset_disposal VALUES ('d', 'a1', '2025-03-01', 'scrapped', NULL, '', NULL, 'now', $USER)",
        "INSERT INTO tax_year_version VALUES (2025, 1, NULL, NULL, NULL, '{}', 'now', $USER)",
        "INSERT INTO year_item VALUES ('i', 2025, 'meals', 1, '{}', NULL, 'now', $USER)",
    ] {
        refused(fx.sql(sql), "the period is locked");
    }

    // Opened again, with a reason.
    refused(fx.lock(2, "", ""), "reopening a period needs a reason");
    refused(
        fx.lock(2, "2024-12-31", ""),
        "reopening a period needs a reason",
    );
    refused(fx.lock(3, "2026-12-31", ""), "locks follow each other");
    refused(fx.lock(2, "Jahresende", ""), "CHECK");
    fx.lock(2, "", "Beleg vergessen").unwrap();
    assert_eq!(fx.store.locked_until().unwrap(), None);
    fx.pay(&invoice, date(2025, 12, 31), "").unwrap();
    fx.booking(&Row { id: "b2", ..row }).unwrap();
}

#[test]
fn an_asset_of_a_locked_year_keeps_its_numbers() {
    let fx = setup();
    fx.sql("INSERT INTO asset VALUES ('a1', 'now', $USER)")
        .unwrap();
    refused(fx.asset(2, ""), "versions follow each other");
    fx.asset(1, "").unwrap();
    fx.changed_asset(2, "cost = 119000").unwrap();
    fx.lock(1, "2027-12-31", "").unwrap();
    for change in [
        "cost = 120000",
        "net = 100",
        "pieces = 2",
        "months = 96",
        "method = 'linear'",
        "rate = 2000",
        "kind = 'office'",
        "electric = 1",
        // Also into a year that is still open.
        "acquired_on = '2028-01-01'",
        "linear_from = 2027",
        "void = 1",
    ] {
        let set = if change == "void = 1" {
            "reason = 'x', void = 1"
        } else {
            change
        };
        refused(fx.changed_asset(3, set), "the period is locked");
    }
    // Skipping a number does not get around the comparison.
    assert!(fx.changed_asset(4, "cost = 1").is_err());
    fx.changed_asset(3, "name = 'Liege, Raum 2'").unwrap();
    fx.changed_asset(4, "linear_from = 2028").unwrap();
    fx.changed_asset(5, "linear_from = 2030").unwrap();
    fx.changed_asset(6, "linear_from = NULL").unwrap();
    fx.changed_asset(7, "linear_from = 2028").unwrap();
    fx.lock(2, "2028-12-31", "").unwrap();
    for change in ["linear_from = 2029", "linear_from = NULL"] {
        refused(fx.changed_asset(8, change), "the period is locked");
    }
    // Something new in a locked year changes that year as well.
    fx.sql("INSERT INTO asset VALUES ('a2', 'now', $USER)")
        .unwrap();
    let new = |day: &str| {
        fx.sql(&format!(
            "INSERT INTO asset_version VALUES ('a2', 1, 'Regal', '', 'office', 0, '{day}', 1, 1, 1, \
             'linear', 60, NULL, NULL, NULL, NULL, NULL, 0, '', 'now', $USER)"
        ))
    };
    refused(new("2028-12-31"), "the period is locked");
    new("2029-01-01").unwrap();
}

#[test]
fn assets_go_once_and_reversals_mirror() {
    let fx = setup();
    fx.sql("INSERT INTO asset VALUES ('a1', 'now', $USER)")
        .unwrap();
    let gone = |id: &str, day: &str, kind: &str, value: &str, reverses: &str| {
        fx.sql(&format!(
            "INSERT INTO asset_disposal VALUES ('{id}', 'a1', '{day}', '{kind}', {value}, '', \
             {reverses}, 'now', $USER)"
        ))
    };
    refused(gone("d1", "2026-08-01", "sold", "100", "NULL"), "CHECK");
    refused(
        gone("d1", "2026-08-01", "withdrawn", "NULL", "NULL"),
        "CHECK",
    );
    refused(gone("d1", "2026-08-01", "lost", "NULL", "NULL"), "CHECK");
    gone("d1", "2026-08-01", "withdrawn", "100", "NULL").unwrap();
    refused(
        gone("d2", "2026-09-01", "sold", "NULL", "NULL"),
        "gone already",
    );
    refused(
        gone("d2", "2026-08-02", "withdrawn", "100", "'d1'"),
        "mirrors",
    );
    refused(
        gone("d2", "2026-08-01", "withdrawn", "99", "'d1'"),
        "mirrors",
    );
    gone("d2", "2026-08-01", "withdrawn", "100", "'d1'").unwrap();
    gone("d3", "2026-09-01", "sold", "NULL", "NULL").unwrap();

    let extra = |id: &str, amount: i64, reverses: &str| {
        fx.sql(&format!(
            "INSERT INTO asset_extra VALUES ('{id}', 'a1', 2026, 'special', {amount}, {reverses}, \
             'now', $USER)"
        ))
    };
    extra("e1", 500, "NULL").unwrap();
    refused(extra("e2", -499, "'e1'"), "mirrors");
    extra("e2", -500, "'e1'").unwrap();
    refused(extra("e3", 500, "'e2'"), "mirrors");

    let item = |id: &str, kind: &str, amount: i64, reverses: &str| {
        fx.sql(&format!(
            "INSERT INTO year_item VALUES ('{id}', 2026, '{kind}', {amount}, '{{}}', {reverses}, \
             'now', $USER)"
        ))
    };
    item("i1", "meals", 2800, "NULL").unwrap();
    refused(item("i2", "private_car", -2800, "'i1'"), "mirrors");
    item("i2", "meals", -2800, "'i1'").unwrap();
}

#[test]
fn only_a_locked_year_is_closed() {
    let mut fx = setup();
    let sha = fx.store.put_blob(Some(fx.user), b"x").unwrap();
    let close = |version: i64| {
        fx.sql(&format!(
            "INSERT INTO year_close VALUES (2026, {version}, '{{}}', '{0}', '{0}', 'now', $USER)",
            sha.as_str()
        ))
    };
    refused(close(1), "the year is not locked");
    fx.lock(1, "2026-12-30", "").unwrap();
    refused(close(1), "the year is not locked");
    fx.lock(2, "2026-12-31", "").unwrap();
    refused(close(2), "closings follow each other");
    close(1).unwrap();
    close(2).unwrap();
}

/// A small business has no input tax to deduct.
#[test]
fn answers_of_a_year_fit_together() {
    let fx = setup();
    let answer = |version: i64, regime: &str, input_tax: &str| {
        fx.sql(&format!(
            "INSERT INTO tax_year_version VALUES (2026, {version}, {regime}, {input_tax}, NULL, \
             '{{}}', 'now', $USER)"
        ))
    };
    refused(answer(1, "'small_business'", "1"), "CHECK");
    refused(answer(1, "'other'", "0"), "CHECK");
    answer(1, "NULL", "NULL").unwrap();
    answer(2, "'small_business'", "0").unwrap();
    answer(3, "'regular'", "1").unwrap();
}

/// What was put aside must be taken back before it is booked.
#[test]
fn a_discarded_receipt_is_not_booked() {
    let mut fx = setup();
    let sha = fx.store.put_blob(Some(fx.user), b"x").unwrap();
    fx.booking(&ROW).unwrap();
    fx.sql(&format!(
        "INSERT INTO receipt VALUES ('r1', 2026, 1, 'file', '2026-06-01', 'a', '', '{}', 'now', $USER)",
        sha.as_str()
    ))
    .unwrap();
    let closing = |id: &str, kind: &str, reason: &str| {
        fx.sql(&format!(
            "INSERT INTO receipt_closing VALUES ('{id}', 'r1', '{kind}', '{reason}', 'now', $USER)"
        ))
    };
    let link = || fx.sql("INSERT INTO booking_receipt VALUES ('b1', 'r1', 'now', $USER)");
    refused(closing("c1", "discarded", ""), "CHECK");
    closing("c1", "discarded", "privat").unwrap();
    refused(link(), "the receipt was put aside");
    closing("c2", "restored", "").unwrap();
    link().unwrap();
}

/// The queries of the triggers and lists do not read whole tables.
#[test]
fn the_rules_use_the_indexes() {
    let fx = setup();
    let plan = |sql: &str| -> Vec<String> {
        fx.conn()
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map([], |r| r.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    for (sql, expected) in [
        (
            "SELECT 1 FROM booking b WHERE b.bank_key = 'k' AND b.bank_key <> '' \
             AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id)",
            "booking_bank_key",
        ),
        (
            "SELECT 1 FROM payment p WHERE p.bank_key = 'k' AND p.bank_key <> '' \
             AND NOT EXISTS (SELECT 1 FROM payment r WHERE r.reverses_id = p.id)",
            "payment_bank_key",
        ),
        (
            "SELECT max(no) + 1 FROM booking WHERE tax_year = 2026",
            "tax_year=?",
        ),
        (
            "SELECT max(no) + 1 FROM receipt WHERE year = 2026",
            "year=?",
        ),
        (
            "SELECT locked_until FROM period_lock ORDER BY no DESC LIMIT 1",
            "SCAN period_lock",
        ),
        (
            "SELECT 1 FROM asset_disposal d WHERE d.asset_id = 'a' AND +d.reverses_id IS NULL",
            "asset_disposal_asset",
        ),
        (
            "SELECT 1 FROM audit_event WHERE tbl = 'booking' AND row_id = 'b'",
            "audit_event_row",
        ),
        (
            "SELECT 1 FROM blob_use WHERE sha256 = 'x'",
            "year_close_journal",
        ),
    ] {
        let plan = plan(sql);
        assert!(plan.iter().any(|p| p.contains(expected)), "{sql}: {plan:?}");
        assert!(
            !plan.iter().any(|p| p.starts_with("SCAN")) || expected.starts_with("SCAN"),
            "{sql}: {plan:?}"
        );
    }
}
