//! Reads Microsoft Access databases (`.mdb`, `.accdb`) of other practice
//! programs (P3-20, ADR-007).
//!
//! Two uses: the import of a practice's own data, and a structure report that
//! describes an unknown database without showing any of its contents, so its
//! layout can be discussed without passing on patient data (legal review
//! L-20). Three rules hold for both:
//!
//! - The file is opened read-only.
//! - Only tables are read. Forms, reports, macros, queries and program code
//!   belong to the other program's vendor and are left alone (clean room).
//! - A password is asked for, never worked out or skipped. `jetdb` ignores
//!   the password of old `.mdb` files, so [`AccessDb::open`] checks it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use jetdb::{
    CatalogEntry, ColumnType, FileError, ObjectType, PageReader, TableDef, TableRows, Value,
    calculated_column_types_in, index_flags, index_type, read_catalog, read_relationships_in,
    read_table_def,
};
use jiff::civil::{DateTime, Time};
use openprax_domain::patient::search_key;

use crate::csv_import::CsvTable;

/// Largest number of rows [`AccessDb::small_table`] shows.
pub const SMALL_TABLE_ROWS: usize = 200;
/// [`AccessDb::code_values`] shows values found at least this often …
pub const MIN_OCCURRENCES: usize = 5;
/// … in columns with at most this many different values.
pub const MAX_CODES: usize = 50;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AccessError {
    #[error("Die Datei ist mit einem Kennwort geschützt.")]
    PasswordRequired,
    #[error("Das Kennwort der Access-Datei ist falsch.")]
    WrongPassword,
    #[error("Die Datei ist keine Access-Datenbank (.mdb, .accdb).")]
    NotAccess,
    #[error("Die Datei kann nicht gelesen werden: {0}")]
    Io(String),
    #[error("Die Access-Datei ist beschädigt oder wird nicht unterstützt: {0}")]
    Damaged(String),
    #[error("Tabelle „{0}“ nicht gefunden")]
    NoTable(String),
    #[error("Spalte „{0}“ nicht gefunden")]
    NoColumn(String),
    /// A request the report refuses because it could show patient data.
    #[error("{0}")]
    Refused(String),
}

impl From<FileError> for AccessError {
    fn from(e: FileError) -> Self {
        match e {
            FileError::PasswordRequired => Self::PasswordRequired,
            FileError::InvalidPassword => Self::WrongPassword,
            FileError::FileTooSmall { .. } | FileError::Format(_) => Self::NotAccess,
            FileError::Io(e) if e.kind() == ErrorKind::UnexpectedEof => {
                Self::Damaged("Dateiende erreicht".into())
            }
            FileError::Io(e) => Self::Io(e.to_string()),
            other => Self::Damaged(other.to_string()),
        }
    }
}

/// `jetdb` parses untrusted bytes; a bug in it must not take the program down.
fn guarded<T>(f: impl FnOnce() -> Result<T, AccessError>) -> Result<T, AccessError> {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err(AccessError::Damaged("interner Fehler beim Lesen".into())))
}

/// One field of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Empty,
    Bool(bool),
    Int(i64),
    /// Fixed-point number (currency, decimal) as written in the file.
    Decimal(String),
    Float(f64),
    Text(String),
    DateTime(DateTime),
    Bytes(Vec<u8>),
}

impl Cell {
    /// `None` for a kind of value this version does not know.
    fn from_value(v: Value) -> Option<Self> {
        Some(match v {
            Value::Null => Self::Empty,
            Value::Bool(b) => Self::Bool(b),
            Value::Byte(n) => Self::Int(n.into()),
            Value::Int(n) => Self::Int(n.into()),
            Value::Long(n) => Self::Int(n.into()),
            Value::BigInt(n) => Self::Int(n),
            Value::Float(n) => Self::Float(n.into()),
            Value::Double(n) => Self::Float(n),
            Value::Text(s) if s.trim().is_empty() => Self::Empty,
            Value::Text(s) | Value::Guid(s) => Self::Text(s),
            Value::Binary(b) if b.is_empty() => Self::Empty,
            Value::Binary(b) => Self::Bytes(b),
            Value::Money(s) | Value::Numeric(s) => Self::Decimal(s),
            Value::Timestamp(t) => date_time(t).map_or(Self::Empty, Self::DateTime),
            Value::DateTimeExtended(s) => s
                .replacen(' ', "T", 1)
                .parse()
                .map_or(Self::Text(s), Self::DateTime),
            _ => return None,
        })
    }

    /// Text as the CSV import expects it: dates as `TT.MM.JJJJ`. Binary data
    /// has no text.
    #[must_use]
    pub fn to_text(&self) -> String {
        match self {
            Self::Empty | Self::Bytes(_) => String::new(),
            Self::Bool(b) => if *b { "ja" } else { "nein" }.into(),
            Self::Int(n) => n.to_string(),
            Self::Decimal(s) => s.replace('.', ","),
            Self::Float(n) => n.to_string().replace('.', ","),
            Self::Text(s) => s.trim().to_owned(),
            Self::DateTime(t) if t.time() == Time::midnight() => t.strftime("%d.%m.%Y").to_string(),
            Self::DateTime(t) => t.strftime("%d.%m.%Y %H:%M").to_string(),
        }
    }

    /// For counting different values and comparing keys, without keeping them.
    fn key(&self) -> Option<u64> {
        let mut h = DefaultHasher::new();
        match self {
            Self::Int(n) => n.hash(&mut h),
            Self::Text(s) => s.trim().to_lowercase().hash(&mut h),
            Self::Bool(b) => b.hash(&mut h),
            Self::Decimal(s) => s.hash(&mut h),
            Self::Float(n) => n.to_bits().hash(&mut h),
            Self::DateTime(t) => t.hash(&mut h),
            Self::Empty | Self::Bytes(_) => return None,
        }
        Some(h.finish())
    }
}

/// Access counts days from 1899-12-30; `None` outside the years it allows.
fn date_time(ts: f64) -> Option<DateTime> {
    if !(-657_434.0..2_958_466.0).contains(&ts) {
        return None;
    }
    let (y, mo, d, h, mi, s) = jetdb::timestamp::timestamp_to_parts(ts);
    DateTime::new(
        y.try_into().ok()?,
        mo.try_into().ok()?,
        d.try_into().ok()?,
        h.try_into().ok()?,
        mi.try_into().ok()?,
        s.try_into().ok()?,
        0,
    )
    .ok()
}

/// A table with all its rows.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessTable {
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
    /// Rows the reader could not decode. Must be shown to the user: they are
    /// missing from the import.
    pub skipped: usize,
}

/// An open Access database.
pub struct AccessDb {
    reader: PageReader,
    catalog: Vec<CatalogEntry>,
}

impl fmt::Debug for AccessDb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessDb").finish_non_exhaustive()
    }
}

impl AccessDb {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Self, AccessError> {
        guarded(|| Self::start(PageReader::open_with_password(path, password)?, password))
    }

    /// Like [`open`](Self::open), for a file already in memory (fuzzing).
    pub fn from_bytes(bytes: Vec<u8>, password: Option<&str>) -> Result<Self, AccessError> {
        guarded(|| {
            let source = std::io::Cursor::new(bytes);
            Self::start(
                PageReader::open_reader_with_password(source, password)?,
                password,
            )
        })
    }

    fn start(mut reader: PageReader, password: Option<&str>) -> Result<Self, AccessError> {
        if !reader.header().version.is_accdb() {
            check_mdb_password(&mut reader, password)?;
        }
        let catalog = read_catalog(&mut reader)?;
        Ok(Self { reader, catalog })
    }

    /// E.g. "Access 2000–2003 (.mdb)".
    #[must_use]
    pub fn format(&self) -> &'static str {
        use jetdb::JetVersion as V;
        match self.reader.header().version {
            V::Jet3 => "Access 97 (.mdb)",
            V::Jet4 => "Access 2000–2003 (.mdb)",
            V::Ace12 => "Access 2007 (.accdb)",
            V::Ace14 => "Access 2010 (.accdb)",
            V::Ace15 => "Access 2013 (.accdb)",
            V::Ace16 => "Access 2016 (.accdb)",
            V::Ace17 => "Access 2019 (.accdb)",
            _ => "Access (.accdb)",
        }
    }

    fn table_entries(&self) -> impl Iterator<Item = &CatalogEntry> {
        self.catalog.iter().filter(|e| {
            e.object_type == ObjectType::Table && !e.is_system() && !is_internal(&e.name)
        })
    }

    /// Names of the tables with data in this file.
    #[must_use]
    pub fn tables(&self) -> Vec<String> {
        self.table_entries().map(|e| e.name.clone()).collect()
    }

    /// Names of tables whose data is in another file or server.
    #[must_use]
    pub fn linked_tables(&self) -> Vec<String> {
        self.catalog
            .iter()
            .filter(|e| {
                matches!(
                    e.object_type,
                    ObjectType::LinkedTable | ObjectType::LinkedOdbcTable
                )
            })
            .map(|e| e.name.clone())
            .collect()
    }

    fn definition(&mut self, name: &str) -> Result<TableDef, AccessError> {
        let (name, page) = self
            .table_entries()
            .find(|e| e.name.eq_ignore_ascii_case(name))
            .map(|e| (e.name.clone(), e.table_page))
            .ok_or_else(|| AccessError::NoTable(name.to_owned()))?;
        Ok(read_table_def(&mut self.reader, &name, page)?)
    }

    /// The column names of a table.
    pub fn columns(&mut self, name: &str) -> Result<Vec<String>, AccessError> {
        guarded(|| {
            let def = self.definition(name)?;
            Ok(def.columns.into_iter().map(|c| c.name).collect())
        })
    }

    /// Calls `f` with every row, one at a time; returns the number of rows
    /// that could not be decoded.
    fn each_row(
        &mut self,
        def: &TableDef,
        mut f: impl FnMut(Vec<Cell>),
    ) -> Result<usize, AccessError> {
        let calculated: HashMap<String, ColumnType> =
            calculated_column_types_in(&self.catalog, def);
        let mut rows = TableRows::new(def, &calculated);
        let mut unknown = 0;
        while let Some(row) = rows.next_row(&mut self.reader)? {
            match row.values.into_iter().map(Cell::from_value).collect() {
                Some(row) => f(row),
                None => unknown += 1,
            }
        }
        Ok(rows.skipped_rows() + unknown)
    }

    /// Reads a whole table.
    pub fn read_table(&mut self, name: &str) -> Result<AccessTable, AccessError> {
        guarded(|| {
            let def = self.definition(name)?;
            let mut rows = Vec::new();
            let skipped = self.each_row(&def, |r| rows.push(r))?;
            Ok(AccessTable {
                columns: def.columns.iter().map(|c| c.name.clone()).collect(),
                name: def.name,
                rows,
                skipped,
            })
        })
    }

    /// The table in the form the import of patient master data takes (P2-23).
    /// Refuses a table with unreadable rows: they would go missing unnoticed.
    pub fn as_csv_table(&mut self, name: &str) -> Result<CsvTable, AccessError> {
        let table = self.read_table(name)?;
        if table.skipped > 0 {
            return Err(AccessError::Damaged(format!(
                "{} Datensätze der Tabelle „{}“ sind nicht lesbar",
                table.skipped, table.name
            )));
        }
        let rows: Vec<Vec<String>> = table
            .rows
            .iter()
            .map(|r| r.iter().map(Cell::to_text).collect::<Vec<_>>())
            .filter(|r| r.iter().any(|v| !v.is_empty()))
            .collect();
        Ok(CsvTable {
            headers: table.columns,
            lines: (2..).take(rows.len()).collect(),
            rows,
            encoding: self.format(),
            delimiter: ';',
        })
    }

    /// Describes the database without any of its contents.
    pub fn structure(&mut self) -> Result<Structure, AccessError> {
        let mut tables = Vec::new();
        for name in self.tables() {
            tables.push(guarded(|| self.scan(&name)).unwrap_or_else(|e| Scan {
                info: TableInfo {
                    name: name.clone(),
                    error: Some(e.to_string()),
                    ..TableInfo::default()
                },
                keys: Vec::new(),
            }));
        }
        let relations = guarded(|| Ok(read_relationships_in(&mut self.reader, &self.catalog)?))
            .unwrap_or_default()
            .into_iter()
            .filter(|r| !is_internal(&r.from_table) && !is_internal(&r.to_table))
            .map(|r| Relation {
                from: r.from_table,
                to: r.to_table,
                columns: r
                    .columns
                    .into_iter()
                    .map(|c| (c.from_column, c.to_column))
                    .collect(),
            })
            .collect::<Vec<_>>();
        let guesses = guess_references(&tables, &relations);
        let count = |t: ObjectType| self.catalog.iter().filter(|e| e.object_type == t).count();
        Ok(Structure {
            format: self.format(),
            linked: self.linked_tables(),
            has_program_parts: count(ObjectType::Form)
                + count(ObjectType::Report)
                + count(ObjectType::Module)
                > 0,
            tables: tables.into_iter().map(|t| t.info).collect(),
            relations,
            guesses,
        })
    }

    fn scan(&mut self, name: &str) -> Result<Scan, AccessError> {
        let def = self.definition(name)?;
        let mut columns: Vec<ColumnInfo> = def
            .columns
            .iter()
            .map(|c| {
                let single = |kind: fn(&jetdb::IndexDef) -> bool| {
                    def.indexes.iter().any(|i| {
                        kind(i) && i.columns.len() == 1 && i.columns[0].col_num == c.col_num
                    })
                };
                ColumnInfo {
                    name: c.name.clone(),
                    kind: kind_label(c.col_type),
                    size: (c.col_type == ColumnType::Text).then(|| def.shown_size(c)),
                    primary: def.indexes.iter().any(|i| {
                        i.index_type == index_type::PRIMARY
                            && i.columns.iter().any(|x| x.col_num == c.col_num)
                    }),
                    unique: single(|i| {
                        i.index_type == index_type::PRIMARY || i.flags & index_flags::UNIQUE != 0
                    }),
                    auto_number: c.is_auto_number(),
                    ..ColumnInfo::default()
                }
            })
            .collect();
        let mut keys: Vec<HashSet<u64>> = vec![HashSet::new(); columns.len()];
        let mut rows = 0;
        let skipped = self.each_row(&def, |row| {
            rows += 1;
            for ((cell, info), seen) in row.iter().zip(&mut columns).zip(&mut keys) {
                info.add(cell);
                // 0 stands for "none" in many programs.
                if *cell != Cell::Int(0) {
                    seen.extend(cell.key());
                }
            }
        })?;
        for (info, seen) in columns.iter_mut().zip(&keys) {
            info.distinct = seen.len();
        }
        Ok(Scan {
            info: TableInfo {
                name: def.name,
                rows,
                skipped,
                columns,
                error: None,
            },
            keys,
        })
    }

    /// The values of a column of codes (e.g. 1 = weiblich) with their number.
    /// Refuses columns with many different values and leaves out rare values,
    /// because those can point to a person.
    pub fn code_values(&mut self, table: &str, column: &str) -> Result<CodeValues, AccessError> {
        guarded(|| {
            let def = self.definition(table)?;
            let at = def
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(column))
                .ok_or_else(|| AccessError::NoColumn(format!("{table}.{column}")))?;
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            let skipped = self.each_row(&def, |row| {
                if counts.len() <= MAX_CODES {
                    *counts.entry(row[at].to_text()).or_default() += 1;
                }
            })?;
            if counts.len() > MAX_CODES {
                return Err(AccessError::Refused(format!(
                    "„{table}.{column}“ hat mehr als {MAX_CODES} verschiedene Werte und ist \
                     wahrscheinlich keine Schlüsselspalte. Die Werte werden nicht angezeigt."
                )));
            }
            let all = counts.len();
            counts.retain(|_, n| *n >= MIN_OCCURRENCES);
            Ok(CodeValues {
                hidden: all - counts.len(),
                skipped,
                values: counts.into_iter().collect(),
            })
        })
    }

    /// A small lookup table (e.g. the kinds of record entries) in full.
    /// Refuses tables that could hold records about people: long ones and
    /// those with dates, long texts or files.
    pub fn small_table(&mut self, name: &str) -> Result<AccessTable, AccessError> {
        let def = guarded(|| self.definition(name))?;
        let risky = def.columns.iter().find(|c| {
            matches!(
                c.col_type,
                ColumnType::Timestamp
                    | ColumnType::DateTimeExtended
                    | ColumnType::Memo
                    | ColumnType::Ole
                    | ColumnType::Binary
                    | ColumnType::ComplexType
            )
        });
        if let Some(c) = risky {
            return Err(AccessError::Refused(format!(
                "Die Tabelle „{}“ hat mit „{}“ eine Datums-, Langtext- oder Dateispalte und \
                 könnte Patientendaten enthalten. Sie wird nicht angezeigt.",
                def.name, c.name
            )));
        }
        let table = self.read_table(name)?;
        if table.rows.len() > SMALL_TABLE_ROWS {
            return Err(AccessError::Refused(format!(
                "Die Tabelle „{}“ hat mehr als {SMALL_TABLE_ROWS} Zeilen und wird nicht angezeigt.",
                table.name
            )));
        }
        Ok(table)
    }
}

/// Access' own tables, and leftovers of deleted objects.
fn is_internal(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("msys") || n.starts_with("usys") || n.starts_with('~') || n.starts_with("f_")
}

/// Checks the database password of an `.mdb` file (Access 97 to 2003). The
/// data is not encrypted with it, so a reader that skipped this check would
/// open the file all the same.
///
/// The password lies in the file header, from Access 2000 on combined with
/// the creation date; page 0 comes from `jetdb` with the header made readable.
fn check_mdb_password(reader: &mut PageReader, given: Option<&str>) -> Result<(), AccessError> {
    const PASSWORD: usize = 0x42;
    const CREATED: usize = 0x72;
    let jet3 = reader.header().version.is_jet3();
    let page = reader.read_page_copy(0)?;
    let len = if jet3 { 20 } else { 40 };
    let mut stored = page[PASSWORD..PASSWORD + len].to_vec();
    if !jet3 {
        let created = f64::from_le_bytes(page[CREATED..CREATED + 8].try_into().expect("8 bytes"));
        #[allow(clippy::cast_possible_truncation)]
        let mask = (created as i32).to_le_bytes();
        for (b, m) in stored.iter_mut().zip(mask.iter().cycle()) {
            *b ^= m;
        }
    }
    if stored.iter().all(|&b| b == 0) {
        return Ok(());
    }
    let given = given
        .filter(|p| !p.is_empty())
        .ok_or(AccessError::PasswordRequired)?;
    let mut expected: Vec<u8> = if jet3 {
        given.chars().map(crate::csv_import::cp1252_byte).collect()
    } else {
        given.encode_utf16().flat_map(u16::to_le_bytes).collect()
    };
    expected.resize(expected.len().max(len), 0);
    if expected == stored {
        Ok(())
    } else {
        Err(AccessError::WrongPassword)
    }
}

fn kind_label(t: ColumnType) -> &'static str {
    match t {
        ColumnType::Boolean => "Ja/Nein",
        ColumnType::Byte | ColumnType::Int | ColumnType::Long | ColumnType::BigInt => "Ganzzahl",
        ColumnType::Money => "Währung",
        ColumnType::Float | ColumnType::Double => "Gleitkommazahl",
        ColumnType::Numeric => "Dezimalzahl",
        ColumnType::Timestamp | ColumnType::DateTimeExtended => "Datum/Uhrzeit",
        ColumnType::Text => "Text",
        ColumnType::Memo => "Langtext",
        ColumnType::Ole => "OLE-Objekt",
        ColumnType::Binary => "Binär",
        ColumnType::Guid => "GUID",
        ColumnType::ComplexType => "Anlage/Mehrfachwert",
        _ => "unbekannt",
    }
}

/// The form of a value, not the value.
fn shape(cell: &Cell) -> Option<&'static str> {
    Some(match cell {
        Cell::Text(s) => text_shape(s.trim()),
        Cell::DateTime(t) if t.date() == jiff::civil::date(1899, 12, 30) => "nur Uhrzeit",
        Cell::DateTime(t) if t.time() == Time::midnight() => "Datum",
        Cell::DateTime(_) => "Datum mit Uhrzeit",
        Cell::Bytes(b) => binary_shape(b),
        _ => return None,
    })
}

fn text_shape(s: &str) -> &'static str {
    let lower = s.get(..200).unwrap_or(s).to_ascii_lowercase();
    if lower.starts_with("{\\rtf") {
        return "RTF";
    }
    if lower.starts_with('<') && lower.contains('>') {
        return "HTML/XML";
    }
    if s.contains('\n') || s.contains('\r') {
        return "mehrzeiliger Text";
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return "nur Ziffern";
    }
    if openprax_domain::search::parse_german_date(s).is_some() {
        return "Datum TT.MM.JJJJ";
    }
    if s.parse::<jiff::civil::Date>().is_ok() {
        return "Datum JJJJ-MM-TT";
    }
    let path = s.starts_with("\\\\") || s.get(1..3) == Some(":\\");
    let extension = s.rsplit_once('.').is_some_and(|(_, e)| {
        (3..=4).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    match (path, extension) {
        (true, _) => "Dateipfad",
        (false, true) if !s.contains(". ") => "Dateiname o. Ä.",
        _ => "Text",
    }
}

fn binary_shape(b: &[u8]) -> &'static str {
    match b {
        [b'%', b'P', b'D', b'F', ..] => "PDF",
        [0xFF, 0xD8, 0xFF, ..] => "JPEG",
        [0x89, b'P', b'N', b'G', ..] => "PNG",
        [b'I', b'I', 0x2A, 0, ..] | [b'M', b'M', 0, 0x2A, ..] => "TIFF",
        [b'B', b'M', ..] => "BMP",
        [b'P', b'K', 3, 4, ..] => "ZIP/Office",
        [0xD0, 0xCF, 0x11, 0xE0, ..] => "altes Office-Dokument",
        [0x15, 0x1C, ..] => "in Access eingebettetes Objekt",
        [b'{', b'\\', b'r', b't', b'f', ..] => "RTF",
        _ => "andere Binärdaten",
    }
}

struct Scan {
    info: TableInfo,
    /// Per column, hashes of the different values.
    keys: Vec<HashSet<u64>>,
}

/// Finds columns that look like references to another table's key: many
/// programs do not declare their relationships in the file.
fn guess_references(tables: &[Scan], declared: &[Relation]) -> Vec<Guess> {
    const MIN_DISTINCT: usize = 3;
    let mut found = Vec::new();
    for from in tables {
        for (column, values) in from.info.columns.iter().zip(&from.keys) {
            let known = declared.iter().any(|r| {
                r.from == from.info.name && r.columns.iter().any(|(f, _)| *f == column.name)
            });
            if known
                || values.len() < MIN_DISTINCT
                || !matches!(column.kind, "Ganzzahl" | "Text" | "GUID")
            {
                continue;
            }
            let mut hits: Vec<Guess> = Vec::new();
            for to in tables {
                for (target, keys) in to.info.columns.iter().zip(&to.keys) {
                    let itself = from.info.name == to.info.name && column.name == target.name;
                    if itself || !target.unique || target.kind != column.kind {
                        continue;
                    }
                    let matching = values.intersection(keys).count();
                    // A few orphans are normal without a declared relationship.
                    if matching * 100 < values.len() * 95 {
                        continue;
                    }
                    hits.push(Guess {
                        from: format!("{}.{}", from.info.name, column.name),
                        to: format!("{}.{}", to.info.name, target.name),
                        likely: similar(&column.name, &target.name, &to.info.name),
                        orphans: values.len() - matching,
                    });
                }
            }
            let any_likely = hits.iter().any(|h| h.likely);
            // Small numbers are part of every counter: without a matching
            // name, only wide columns say something, and keys never do.
            hits.retain(|h| h.likely || (!any_likely && !column.unique && values.len() >= 20));
            hits.truncate(3);
            found.append(&mut hits);
        }
    }
    found
}

/// `PatNr` and `PatNr`, `Patient_ID` and `Patienten.ID`.
fn similar(column: &str, key: &str, table: &str) -> bool {
    let fold = |s: &str| search_key(s).replace([' ', '_', '-'], "");
    let (column, key, table) = (fold(column), fold(key), fold(table));
    let stem = |s: &str| -> String {
        ["id", "nr", "nummer", "key", "ref"]
            .iter()
            .find_map(|end| s.strip_suffix(end))
            .unwrap_or(s)
            .to_owned()
    };
    let named_like_table = stem(&column).len() >= 3 && table.contains(&stem(&column));
    named_like_table || (column == key && !matches!(key.as_str(), "id" | "nr" | "nummer"))
}

/// A column in the structure report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub kind: &'static str,
    /// Longest text the column takes.
    pub size: Option<u16>,
    pub primary: bool,
    /// Has a unique index of its own.
    pub unique: bool,
    pub auto_number: bool,
    pub filled: usize,
    pub distinct: usize,
    /// Longest text (characters) or file (bytes) found.
    pub longest: usize,
    /// Forms of the values, e.g. "RTF", with their number.
    pub shapes: BTreeMap<&'static str, usize>,
}

impl ColumnInfo {
    fn add(&mut self, cell: &Cell) {
        if *cell == Cell::Empty {
            return;
        }
        self.filled += 1;
        match cell {
            Cell::Text(s) => self.longest = self.longest.max(s.chars().count()),
            Cell::Bytes(b) => self.longest = self.longest.max(b.len()),
            _ => {}
        }
        if let Some(s) = shape(cell) {
            *self.shapes.entry(s).or_default() += 1;
        }
    }
}

/// A table in the structure report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TableInfo {
    pub name: String,
    pub rows: usize,
    /// Rows that could not be decoded.
    pub skipped: usize,
    pub columns: Vec<ColumnInfo>,
    /// Why the table could not be read.
    pub error: Option<String>,
}

/// A relationship declared in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub from: String,
    pub to: String,
    pub columns: Vec<(String, String)>,
}

/// A column whose values look like references to another table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guess {
    pub from: String,
    pub to: String,
    /// The names fit as well.
    pub likely: bool,
    /// Different values without a counterpart.
    pub orphans: usize,
}

/// Values of a column of codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeValues {
    pub values: Vec<(String, usize)>,
    /// Number of values left out because they are rare.
    pub hidden: usize,
    pub skipped: usize,
}

/// What [`AccessDb::structure`] found. [`fmt::Display`] writes the German
/// report (Markdown).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    pub format: &'static str,
    pub tables: Vec<TableInfo>,
    pub linked: Vec<String>,
    pub relations: Vec<Relation>,
    pub guesses: Vec<Guess>,
    /// The file also holds forms, reports or program code.
    pub has_program_parts: bool,
}

/// Names go into Markdown tables.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}

impl fmt::Display for Structure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# Strukturbericht einer Access-Datenbank\n")?;
        writeln!(
            f,
            "Dieser Bericht enthält Namen von Tabellen und Spalten, Anzahlen und die Form \
             der Werte, aber keine Inhalte. Bitte vor der Weitergabe durchsehen: \
             Auch ein Tabellen- oder Spaltenname kann einen Personennamen enthalten.\n"
        )?;
        writeln!(f, "- Format: {}", self.format)?;
        writeln!(f, "- Tabellen: {}", self.tables.len())?;
        if self.has_program_parts {
            writeln!(
                f,
                "- Die Datei enthält auch Programmteile (Formulare, Berichte oder Module). \
                 Sie wurden nicht gelesen."
            )?;
        }
        if !self.linked.is_empty() {
            writeln!(
                f,
                "- **Verknüpfte Tabellen**, deren Daten in einer anderen Datei liegen: {}",
                self.linked.join(", ")
            )?;
        }
        for t in &self.tables {
            writeln!(f, "\n## {} ({} Datensätze)\n", t.name, t.rows)?;
            if let Some(e) = &t.error {
                writeln!(f, "**Nicht lesbar:** {e}")?;
                continue;
            }
            if t.skipped > 0 {
                writeln!(f, "**{} Datensätze sind nicht lesbar.**\n", t.skipped)?;
            }
            writeln!(
                f,
                "| Spalte | Typ | Schlüssel | gefüllt | verschieden | längster Wert | Form |\n\
                 | --- | --- | --- | --: | --: | --: | --- |"
            )?;
            for c in &t.columns {
                write_column(f, c)?;
            }
        }
        writeln!(f, "\n## Beziehungen\n")?;
        if self.relations.is_empty() {
            writeln!(f, "Keine in der Datei festgelegt.")?;
        }
        for r in &self.relations {
            for (from, to) in &r.columns {
                writeln!(f, "- {}.{from} → {}.{to}", r.from, r.to)?;
            }
        }
        if !self.guesses.is_empty() {
            writeln!(f, "\n## Vermutete Beziehungen (aus den Werten)\n")?;
            for g in &self.guesses {
                let how = if g.likely {
                    "wahrscheinlich"
                } else {
                    "möglich"
                };
                write!(f, "- {} → {} ({how}", g.from, g.to)?;
                if g.orphans > 0 {
                    write!(f, ", {} Werte ohne Gegenstück", g.orphans)?;
                }
                writeln!(f, ")")?;
            }
        }
        Ok(())
    }
}

fn write_column(f: &mut fmt::Formatter<'_>, c: &ColumnInfo) -> fmt::Result {
    let mut kind = c.kind.to_owned();
    if let Some(n) = c.size {
        write!(kind, " ({n})")?;
    }
    if c.auto_number {
        kind.push_str(", Zähler");
    }
    let key = if c.primary {
        "Primärschlüssel"
    } else if c.unique {
        "eindeutig"
    } else {
        ""
    };
    let shapes: Vec<String> = c.shapes.iter().map(|(s, n)| format!("{s}: {n}")).collect();
    writeln!(
        f,
        "| {} | {kind} | {key} | {} | {} | {} | {} |",
        cell(&c.name),
        c.filled,
        c.distinct,
        if c.longest > 0 {
            c.longest.to_string()
        } else {
            String::new()
        },
        shapes.join(", ")
    )
}
