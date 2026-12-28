//! CSV import of patient master data (P2-23, spec 7.1 data migration).
//!
//! Reads exports of other programs and spreadsheets: UTF-8 (with or without
//! BOM) or Windows-1252, separated by `;`, `,` or tab. Columns are mapped to
//! fields by the user; [`guess_mapping`] proposes a mapping from the headers.

use jiff::civil::Date;
use openprax_domain::patient::{InsuranceKind, MasterData, Sex, search_key};
use openprax_domain::search::parse_german_date;

/// What a CSV column is imported as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Ignore,
    Surname,
    GivenNames,
    /// "Nachname, Vorname" in one column.
    FullName,
    BirthDate,
    Sex,
    Street,
    Postcode,
    City,
    Country,
    Phone,
    Email,
    InsuranceKind,
    Insurer,
    Warnings,
    Notes,
}

impl Target {
    pub const ALL: [Target; 16] = [
        Target::Ignore,
        Target::Surname,
        Target::GivenNames,
        Target::FullName,
        Target::BirthDate,
        Target::Sex,
        Target::Street,
        Target::Postcode,
        Target::City,
        Target::Country,
        Target::Phone,
        Target::Email,
        Target::InsuranceKind,
        Target::Insurer,
        Target::Warnings,
        Target::Notes,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Target::Ignore => "– nicht übernehmen –",
            Target::Surname => "Nachname",
            Target::GivenNames => "Vorname(n)",
            Target::FullName => "Name (Nachname, Vorname)",
            Target::BirthDate => "Geburtsdatum",
            Target::Sex => "Geschlecht",
            Target::Street => "Straße",
            Target::Postcode => "PLZ",
            Target::City => "Ort",
            Target::Country => "Land",
            Target::Phone => "Telefon",
            Target::Email => "E-Mail",
            Target::InsuranceKind => "Versicherungsart",
            Target::Insurer => "Versicherung",
            Target::Warnings => "Warnhinweise (Allergien)",
            Target::Notes => "Notiz",
        }
    }

    /// Folded header words that suggest this target.
    const fn hints(self) -> &'static [&'static str] {
        match self {
            Target::Ignore => &[],
            Target::Surname => &["nachname", "familienname", "surname", "last name", "name"],
            Target::GivenNames => &["vorname", "vornamen", "given", "first name"],
            Target::FullName => &["patient", "vollstandiger name", "name vorname"],
            Target::BirthDate => &["geburtsdatum", "geb datum", "gebdatum", "geboren", "birth"],
            Target::Sex => &["geschlecht", "sex", "gender"],
            Target::Street => &["strasse", "str", "anschrift", "adresse", "street"],
            Target::Postcode => &["plz", "postleitzahl", "zip"],
            Target::City => &["ort", "wohnort", "stadt", "city"],
            Target::Country => &["land", "country"],
            Target::Phone => &["telefon", "tel", "handy", "mobil", "phone"],
            Target::Email => &["e mail", "email", "mail"],
            Target::InsuranceKind => &["versicherungsart", "versichertenstatus", "status"],
            Target::Insurer => &["versicherung", "krankenkasse", "kasse", "versicherer"],
            Target::Warnings => &[
                "allergien",
                "allergie",
                "warnhinweis",
                "unvertraglichkeiten",
            ],
            Target::Notes => &["notiz", "bemerkung", "anmerkung", "notes"],
        }
    }
}

/// A parsed CSV file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Where each row stands in the file, for messages. Empty rows are left
    /// out of `rows`, but people count them.
    pub lines: Vec<usize>,
    /// "UTF-8" or "Windows-1252", for the user to check.
    pub encoding: &'static str,
    pub delimiter: char,
}

/// Windows-1252 bytes 0x80..=0x9F; the rest of the range is Latin-1.
const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// The Windows-1252 byte of a character; `?` if it has none.
pub(crate) fn cp1252_byte(c: char) -> u8 {
    if let Some(i) = CP1252_HIGH.iter().position(|&h| h == c) {
        return 0x80 + u8::try_from(i).expect("32 entries");
    }
    u8::try_from(u32::from(c)).unwrap_or(b'?')
}

/// The character of a Windows-1252 byte.
pub(crate) const fn cp1252_char(b: u8) -> char {
    match b {
        0x80..=0x9F => CP1252_HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

fn decode(bytes: &[u8]) -> (String, &'static str) {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_owned(), "UTF-8"),
        Err(_) => (
            bytes.iter().map(|&b| cp1252_char(b)).collect(),
            "Windows-1252",
        ),
    }
}

/// Reads a CSV file. The first row holds the column names.
pub fn read_table(bytes: &[u8]) -> Result<CsvTable, String> {
    let (text, encoding) = decode(bytes);
    let first = text.lines().next().unwrap_or_default();
    let delimiter = [';', '\t', ',']
        .into_iter()
        .max_by_key(|d| first.matches(*d).count())
        .filter(|d| first.contains(*d))
        .unwrap_or(';');
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(u8::try_from(delimiter).expect("ASCII delimiter"))
        .flexible(true)
        .has_headers(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| format!("Kopfzeile nicht lesbar: {e}"))?
        .iter()
        .map(|h| h.trim().to_owned())
        .collect();
    if headers.iter().all(String::is_empty) {
        return Err("Die Datei ist leer oder hat keine Kopfzeile.".into());
    }
    let (mut rows, mut lines) = (Vec::new(), Vec::new());
    for (i, record) in reader.records().enumerate() {
        let record = record.map_err(|e| format!("Zeile {}: {e}", i + 2))?;
        let row: Vec<String> = record.iter().map(|v| v.trim().to_owned()).collect();
        if row.iter().any(|v| !v.is_empty()) {
            rows.push(row);
            lines.push(i + 2);
        }
    }
    Ok(CsvTable {
        headers,
        rows,
        lines,
        encoding,
        delimiter,
    })
}

/// Proposes a target per column from its header; each target at most once.
#[must_use]
pub fn guess_mapping(headers: &[String]) -> Vec<Target> {
    let mut used = Vec::new();
    headers
        .iter()
        .map(|h| {
            let key = search_key(&h.replace(['-', '_', '.', '/'], " "));
            // Exact matches first, then prefixes ("Telefon privat").
            let found = Target::ALL
                .into_iter()
                .filter(|t| !used.contains(t))
                .find(|t| t.hints().contains(&key.as_str()))
                .or_else(|| {
                    Target::ALL
                        .into_iter()
                        .filter(|t| !used.contains(t))
                        .find(|t| {
                            t.hints()
                                .iter()
                                .any(|hint| key.starts_with(&format!("{hint} ")) && hint.len() > 3)
                        })
                })
                .unwrap_or(Target::Ignore);
            if found != Target::Ignore {
                used.push(found);
            }
            found
        })
        .collect()
}

/// Birth dates as found in exports: `12.03.1980`, `1980-03-12`.
pub(crate) fn parse_date(s: &str) -> Option<Date> {
    parse_german_date(s).or_else(|| s.parse::<Date>().ok())
}

fn parse_sex(s: &str) -> Result<Sex, String> {
    Ok(match search_key(s).as_str() {
        "" => Sex::Unbekannt,
        "w" | "weiblich" | "f" | "female" | "frau" => Sex::Weiblich,
        "m" | "mannlich" | "male" | "herr" => Sex::Maennlich,
        "d" | "divers" => Sex::Divers,
        "x" | "ohne angabe" => Sex::OhneAngabe,
        _ => return Err(format!("Geschlecht „{s}“ unbekannt")),
    })
}

fn parse_insurance(s: &str) -> InsuranceKind {
    match search_key(s).as_str() {
        "privat" | "pkv" | "privatversichert" | "privat versichert" | "p" => InsuranceKind::Privat,
        "beihilfe" => InsuranceKind::Beihilfe,
        "gkv" | "gesetzlich" | "gkv zusatz" | "gkv + zusatz" => InsuranceKind::GkvZusatz,
        "selbstzahler" | "sz" | "" => InsuranceKind::Selbstzahler,
        _ => InsuranceKind::Andere,
    }
}

fn parse_country(s: &str) -> String {
    match search_key(s).as_str() {
        "" | "de" | "d" | "deutschland" | "germany" => "DE".into(),
        "at" | "a" | "osterreich" | "austria" => "AT".into(),
        "ch" | "schweiz" | "switzerland" => "CH".into(),
        _ if s.len() == 2 => s.to_uppercase(),
        _ => s.to_owned(),
    }
}

/// One CSV row after mapping: the master data or why it cannot be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MappedRow {
    /// Line number in the file, from 1.
    pub line: usize,
    pub data: Result<MasterData, String>,
    /// What the user should check before or after the import.
    pub hint: Option<String>,
}

impl MappedRow {
    pub(crate) fn problem(line: usize, message: &str) -> Self {
        Self {
            line,
            data: Err(message.to_owned()),
            hint: None,
        }
    }
}

/// Applies `mapping` to every row and validates the result.
#[must_use]
pub fn map_rows(table: &CsvTable, mapping: &[Target], today: Date) -> Vec<MappedRow> {
    table
        .rows
        .iter()
        .zip(&table.lines)
        .map(|(row, line)| MappedRow {
            line: *line,
            data: map_row(row, mapping, today),
            hint: None,
        })
        .collect()
}

fn map_row(row: &[String], mapping: &[Target], today: Date) -> Result<MasterData, String> {
    let mut d = MasterData::new("", "", Date::constant(1900, 1, 1));
    d.country = "DE".into();
    let mut birth = None;
    let mut problems = Vec::new();
    for (value, target) in row.iter().zip(mapping) {
        let v = value.trim();
        match target {
            Target::Ignore => {}
            Target::Surname => v.clone_into(&mut d.surname),
            Target::GivenNames => v.clone_into(&mut d.given_names),
            Target::FullName => match v.split_once(',') {
                Some((s, g)) => {
                    s.trim().clone_into(&mut d.surname);
                    g.trim().clone_into(&mut d.given_names);
                }
                None => problems.push(format!("Name „{v}“ nicht im Format „Nachname, Vorname“")),
            },
            Target::BirthDate => match parse_date(v) {
                Some(date) => birth = Some(date),
                None => problems.push(format!(
                    "Geburtsdatum „{v}“ nicht lesbar (TT.MM.JJJJ oder JJJJ-MM-TT)"
                )),
            },
            Target::Sex => match parse_sex(v) {
                Ok(s) => d.sex = s,
                Err(e) => problems.push(e),
            },
            Target::Street => v.clone_into(&mut d.street),
            Target::Postcode => v.clone_into(&mut d.postcode),
            Target::City => v.clone_into(&mut d.city),
            Target::Country => d.country = parse_country(v),
            Target::Phone => v.clone_into(&mut d.phone),
            Target::Email => v.clone_into(&mut d.email),
            Target::InsuranceKind => d.insurance_kind = parse_insurance(v),
            Target::Insurer => v.clone_into(&mut d.insurer),
            Target::Warnings => v.clone_into(&mut d.warnings),
            Target::Notes => v.clone_into(&mut d.notes),
        }
    }
    match birth {
        Some(b) => d.birth_date = Some(b),
        None if !mapping.contains(&Target::BirthDate) => {
            problems.push("Keine Spalte für das Geburtsdatum gewählt".into());
        }
        None => {}
    }
    if problems.is_empty()
        && let Err(errors) = d.validate(today)
    {
        problems.extend(errors.into_iter().map(|e| e.message));
    }
    if problems.is_empty() {
        Ok(d)
    } else {
        Err(problems.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    const TODAY: Date = Date::constant(2026, 11, 6);

    #[test]
    fn reads_excel_style_windows_1252_with_semicolons() {
        let bytes = b"Nachname;Vorname;Geb.-Datum;Stra\xdfe;PLZ;Ort\r\nM\xfcller;J\xfcrgen;01.02.1950;Hauptstra\xdfe 1;79098;Freiburg\r\n;;;;;\r\n";
        let t = read_table(bytes).unwrap();
        assert_eq!(t.encoding, "Windows-1252");
        assert_eq!(t.delimiter, ';');
        assert_eq!(t.headers[3], "Straße");
        assert_eq!(t.rows.len(), 1, "empty lines are skipped");
        assert_eq!(t.rows[0][0], "Müller");
    }

    #[test]
    fn reads_utf8_with_bom_commas_and_quotes() {
        let t = read_table("\u{feff}Name,Geburtsdatum\n\"Weiß, Anna\",1980-03-12\n".as_bytes())
            .unwrap();
        assert_eq!((t.encoding, t.delimiter), ("UTF-8", ','));
        assert_eq!(t.rows[0][0], "Weiß, Anna");
    }

    #[test]
    fn mapping_is_guessed_from_headers() {
        let h: Vec<String> = [
            "Name",
            "Vorname",
            "Geb.-Datum",
            "Straße",
            "PLZ",
            "Ort",
            "Telefon privat",
            "E-Mail",
            "Krankenkasse",
            "Kundennummer",
        ]
        .map(str::to_owned)
        .into();
        assert_eq!(
            guess_mapping(&h),
            [
                Target::Surname,
                Target::GivenNames,
                Target::BirthDate,
                Target::Street,
                Target::Postcode,
                Target::City,
                Target::Phone,
                Target::Email,
                Target::Insurer,
                Target::Ignore
            ]
        );
    }

    #[test]
    fn rows_are_mapped_and_checked() {
        let t = read_table(
            "Name;Geburtsdatum;Geschlecht;Versicherung\n\
             Weiß, Anna;12.03.1980;w;PKV\n\
             Ohne Komma;12.03.1980;w;\n\
             Klein, Karl;31.02.1980;m;\n\
             Zukunft, Zoe;01.01.2030;;\n"
                .as_bytes(),
        )
        .unwrap();
        let mapping = [
            Target::FullName,
            Target::BirthDate,
            Target::Sex,
            Target::InsuranceKind,
        ];
        let rows = map_rows(&t, &mapping, TODAY);
        let anna = rows[0].data.as_ref().unwrap();
        assert_eq!(
            (anna.surname.as_str(), anna.given_names.as_str()),
            ("Weiß", "Anna")
        );
        assert_eq!(anna.birth_date, Some(date(1980, 3, 12)));
        assert_eq!(
            (anna.sex, anna.insurance_kind),
            (Sex::Weiblich, InsuranceKind::Privat)
        );
        assert_eq!(rows[1].line, 3);
        assert!(
            rows[1]
                .data
                .as_ref()
                .unwrap_err()
                .contains("Nachname, Vorname")
        );
        assert!(rows[2].data.as_ref().unwrap_err().contains("31.02.1980"));
        assert!(rows[3].data.is_err(), "birth date in the future");
    }

    #[test]
    fn missing_birth_date_column_is_explained() {
        let t = read_table(b"Nachname;Vorname\nMuster;Max\n").unwrap();
        let rows = map_rows(&t, &[Target::Surname, Target::GivenNames], TODAY);
        assert!(rows[0].data.as_ref().unwrap_err().contains("Geburtsdatum"));
    }
}
