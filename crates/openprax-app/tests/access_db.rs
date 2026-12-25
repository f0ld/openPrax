//! Reading Access databases (P3-20). The fixtures were written by Jackcess,
//! an independent implementation of the format (see `fixtures/access`); their
//! structure and data are invented.

use openprax_app::access_db::{AccessDb, AccessError, Cell};
use openprax_app::csv_import::{Target, guess_mapping, map_rows};

const MDB: &[u8] = include_bytes!("fixtures/access/praxis-2000.mdb");
const ACCDB: &[u8] = include_bytes!("fixtures/access/praxis-2010.accdb");
/// The same database, encrypted the way Access 2010 and later does it.
const LOCKED_ACCDB: &[u8] = include_bytes!("fixtures/access/praxis-2010-kennwort.accdb");

fn open(bytes: &[u8]) -> AccessDb {
    AccessDb::from_bytes(bytes.to_vec(), None).unwrap()
}

#[test]
fn reads_tables_of_both_formats() {
    for (bytes, format) in [
        (MDB, "Access 2000–2003 (.mdb)"),
        (ACCDB, "Access 2010 (.accdb)"),
    ] {
        let mut db = open(bytes);
        assert_eq!(db.format(), format);
        assert_eq!(
            db.tables(),
            ["Arten", "Patienten", "Kartei", "Dokumente", "Leer"]
        );
        let p = db.read_table("patienten").unwrap();
        assert_eq!((p.rows.len(), p.skipped), (24, 0));
        assert_eq!(
            p.rows[0].iter().map(Cell::to_text).collect::<Vec<_>>(),
            [
                "1",
                "Müller",
                "Çelik",
                "01.01.1895",
                "1",
                "01067",
                "Köln",
                "nein",
                "0,5500",
                "",
                "Allergie: Penicillin\r\nRückruf erbeten – abends",
            ]
        );
        assert_eq!(p.rows[5][1].to_text(), "Šimek");
        assert_eq!(p.rows[7][3], Cell::Empty);

        let k = db.read_table("Kartei").unwrap();
        // 61 written, the first one deleted again.
        assert_eq!((k.rows.len(), k.skipped), (60, 0));
        assert_eq!(k.rows[0][0], Cell::Int(2));
        assert_eq!(k.rows[0][2].to_text(), "02.02.2019 09:15");
        let long = k.rows.last().unwrap()[4].to_text();
        assert_eq!(long.len(), "Lange Anamnese. ".len() * 900 - 1);

        let d = db.read_table("Dokumente").unwrap();
        assert_eq!(
            d.rows[2][3],
            Cell::Bytes(b"%PDF-1.4 synthetisch 2".to_vec())
        );
        assert!(db.read_table("Leer").unwrap().rows.is_empty());
        assert_eq!(
            db.read_table("Rechnungen"),
            Err(AccessError::NoTable("Rechnungen".into()))
        );
        assert!(db.read_table("MSysObjects").is_err());
    }
}

/// The report is meant to be passed on: nothing out of a field may be in it.
#[test]
fn structure_report_describes_the_database_without_contents() {
    for bytes in [MDB, ACCDB] {
        let mut db = open(bytes);
        let report = db.structure().unwrap().to_string();
        for expected in [
            "## Patienten (24 Datensätze)",
            "| PatNr | Ganzzahl, Zähler | Primärschlüssel | 24 | 24 |",
            "| Fax | Text (30) |  | 0 | 0 |",
            "Datum: 23",
            "RTF: 29, Text: 31",
            "Datum TT.MM.JJJJ: 60",
            "PDF: 6",
            "- Kartei.PatNr → Patienten.PatNr",
            "- Dokumente.PatNr → Patienten.PatNr (wahrscheinlich)",
            "- Kartei.ArtNr → Arten.ArtNr (wahrscheinlich)",
        ] {
            assert!(report.contains(expected), "{expected} missing in\n{report}");
        }
        for table in db.tables() {
            for value in db.read_table(&table).unwrap().rows.iter().flatten() {
                let value = match value {
                    Cell::Text(s) => s.clone(),
                    Cell::DateTime(_) | Cell::Decimal(_) => value.to_text(),
                    _ => continue,
                };
                assert!(!report.contains(&value), "„{value}“ is in the report");
            }
        }
    }
}

#[test]
fn values_are_shown_only_where_they_cannot_point_to_a_person() {
    let mut db = open(MDB);
    let sex = db.code_values("Patienten", "Geschlecht").unwrap();
    assert_eq!(sex.values, [("1".into(), 12), ("2".into(), 12)]);
    // Every surname occurs once here, every first name four times.
    for column in ["Nachname", "Vorname"] {
        let v = db.code_values("Patienten", column).unwrap();
        assert!(v.values.is_empty() && v.hidden > 0, "{column}: {v:?}");
    }
    assert!(matches!(
        db.code_values("Kartei", "KNr"),
        Err(AccessError::Refused(_))
    ));
    assert_eq!(db.small_table("Arten").unwrap().rows.len(), 6);
    for table in ["Patienten", "Kartei", "Dokumente"] {
        assert!(matches!(
            db.small_table(table),
            Err(AccessError::Refused(_))
        ));
    }
}

/// A patient table goes through the mapping of the CSV import (P2-23).
#[test]
fn patient_table_fits_the_csv_import() {
    let mut db = open(ACCDB);
    let table = db.as_csv_table("Patienten").unwrap();
    let mut mapping = guess_mapping(&table.headers);
    let at = |h: &str| table.headers.iter().position(|x| x == h).unwrap();
    assert_eq!(mapping[at("Nachname")], Target::Surname);
    assert_eq!(mapping[at("GebDatum")], Target::BirthDate);
    assert_eq!(mapping[at("PLZ")], Target::Postcode);
    // This program's codes for the sex are not known yet.
    mapping[at("Geschlecht")] = Target::Ignore;
    let rows = map_rows(&table, &mapping, jiff::civil::date(2026, 12, 23));
    assert_eq!(rows.iter().filter(|r| r.data.is_ok()).count(), 23);
    let first = rows[0].data.as_ref().unwrap();
    assert_eq!(
        (first.surname.as_str(), first.city.as_str()),
        ("Müller", "Köln")
    );
    assert_eq!(first.birth_date, Some(jiff::civil::date(1895, 1, 1)));
}

/// RC4 with the fixed, published key that hides the header of Jet files.
fn header_mask(page: &mut [u8]) {
    let key = [0xC7u8, 0xDA, 0x39, 0x6B];
    let mut s: Vec<u8> = (0..=255).collect();
    let mut j = 0usize;
    for i in 0..256 {
        j = (j + usize::from(s[i]) + usize::from(key[i % 4])) % 256;
        s.swap(i, j);
    }
    let (mut i, mut j) = (0usize, 0usize);
    for b in &mut page[0x18..0x18 + 128] {
        i = (i + 1) % 256;
        j = (j + usize::from(s[i])) % 256;
        s.swap(i, j);
        *b ^= s[(usize::from(s[i]) + usize::from(s[j])) % 256];
    }
}

/// Sets a database password the way Access 2000 stores it.
fn with_password(bytes: &[u8], password: &str) -> Vec<u8> {
    let mut out = bytes.to_vec();
    header_mask(&mut out);
    let created = f64::from_le_bytes(out[0x72..0x7A].try_into().unwrap());
    #[allow(clippy::cast_possible_truncation)]
    let mask = (created as i32).to_le_bytes();
    let mut field: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
    field.resize(40, 0);
    for (i, b) in field.iter().enumerate() {
        out[0x42 + i] = b ^ mask[i % 4];
    }
    header_mask(&mut out);
    out
}

#[test]
fn password_of_old_files_is_respected() {
    let locked = with_password(MDB, "Übung-1");
    if let Some(dir) = std::env::var_os("OPENPRAX_WRITE_LOCKED_MDB") {
        std::fs::write(dir, &locked).unwrap();
    }
    let open =
        |p: Option<&str>| AccessDb::from_bytes(locked.clone(), p).map(|db| db.tables().len());
    assert_eq!(open(None), Err(AccessError::PasswordRequired));
    assert_eq!(open(Some("")), Err(AccessError::PasswordRequired));
    assert_eq!(open(Some("übung-1")), Err(AccessError::WrongPassword));
    assert_eq!(open(Some("Übung-1")), Ok(5));
}

#[test]
fn other_and_damaged_files_are_refused_or_reported() {
    for bytes in [&b""[..], b"Nachname;Vorname", &[0u8; 8192], &MDB[..3000]] {
        assert_eq!(
            AccessDb::from_bytes(bytes.to_vec(), None).map(|_| ()),
            Err(AccessError::NotAccess)
        );
    }
    // Cut off in the middle: whatever still opens must report, not crash.
    for len in (4096..MDB.len()).step_by(4096) {
        if let Ok(mut db) = AccessDb::from_bytes(MDB[..len].to_vec(), None) {
            let _ = db.structure();
        }
    }
}

/// A small stand-in for the fuzz target, which needs nightly Rust: random
/// changes to a real file must neither crash nor hang the reader.
#[test]
fn damaged_bytes_do_not_crash_the_reader() {
    let mut x = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        usize::try_from(x % n as u64).unwrap()
    };
    let rounds = std::env::var("OPENPRAX_FUZZ_ROUNDS").map_or(150, |v| v.parse().unwrap());
    for round in 0..rounds {
        let mut bytes = if round % 2 == 0 { MDB } else { ACCDB }.to_vec();
        for _ in 0..=next(40) {
            let at = next(bytes.len());
            bytes[at] = u8::try_from(next(256)).unwrap();
        }
        if let Ok(mut db) = AccessDb::from_bytes(bytes, None) {
            let _ = db.structure();
        }
    }
}

#[test]
fn an_encrypted_accdb_needs_its_password() {
    let open = |password| AccessDb::from_bytes(LOCKED_ACCDB.to_vec(), password);
    assert_eq!(open(None).unwrap_err(), AccessError::PasswordRequired);
    for wrong in ["", "Übung-2", "übung-1"] {
        assert_eq!(open(Some(wrong)).unwrap_err(), AccessError::WrongPassword);
    }

    // With the right one it says the same as the file it was made from.
    let mut locked = open(Some("Übung-1")).unwrap();
    let mut plain = AccessDb::from_bytes(ACCDB.to_vec(), None).unwrap();
    assert_eq!(locked.tables(), plain.tables());
    for table in plain.tables() {
        assert_eq!(
            locked.read_table(&table).unwrap(),
            plain.read_table(&table).unwrap()
        );
    }
}
