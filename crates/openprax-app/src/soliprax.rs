//! Patients from an export of `SoliPrax` (P3-20, `docs/import/soliprax.md`).
//!
//! `Patientendaten.xls` has a row of headings, then the names of the columns,
//! one row per patient and a last row with their number. Columns are found by
//! name. What has no field in openPrax goes into the notes, so that nothing is
//! lost without being said.

use std::collections::HashMap;

use jiff::civil::Date;
use openprax_domain::patient::{InsuranceKind, MasterData, Sex, search_key};

use crate::csv_import::{MappedRow, parse_date};

/// Columns that together tell the file from any other list of people.
const TYPICAL: &[&str] = &[
    "Name",
    "Vorname",
    "Geburtstag",
    "letzte Behandlung",
    "R.-Name",
];
/// Columns that are taken over, or that follow from the birthday.
const USED: &[&str] = &[
    "Zustand",
    "letzte Behandlung",
    "Anrede",
    "Name",
    "Vorname",
    "Geburtstag",
    "Monat",
    "Alter",
    "Abrechnungsart",
    "Versicherung",
    "Beruf",
    "Cave",
    "Straße",
    "Ort",
    "Tel. privat",
    "Tel. geschäftlich",
    "Fax",
    "Mobil",
    "Mobil (Rech.-Empf.)",
    "Email",
    "EMail (Rech.-Empf.)",
    "R.-Anrede",
    "R.-Name",
    "R.-Vorname",
    "R.-Strasse",
    "R.-PLZ/Ort",
    "Verwandt",
    "Hausarzt",
    "Kontakt",
    "Datenschutzerklärung",
    "Einverständnis",
    "OnlineRechnung",
];

/// What the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patients {
    pub people: Vec<MappedRow>,
    /// How many patients the last row of the file says there are.
    pub stated: Option<usize>,
    /// Columns with values that are not taken over.
    pub left_out: Vec<String>,
}

/// Reads the rows of `Patientendaten.xls`. `None` if they are something else.
#[must_use]
pub fn read_patients(rows: &[Vec<String>], today: Date) -> Option<Patients> {
    let (at, columns) = rows.iter().take(10).enumerate().find_map(|(i, row)| {
        let mut columns = HashMap::new();
        for (c, name) in row.iter().enumerate() {
            columns.entry(search_key(name)).or_insert(c);
        }
        TYPICAL
            .iter()
            .all(|t| columns.contains_key(&search_key(t)))
            .then_some((i, columns))
    })?;
    let below = &rows[at + 1..];
    let filled = |r: &[String]| r.iter().filter(|v| !v.is_empty()).count();
    let total = |r: &[String]| match filled(r) {
        1 => r.first()?.parse::<usize>().ok(),
        _ => None,
    };
    let used: Vec<String> = USED.iter().map(|u| search_key(u)).collect();
    let left_out = rows[at]
        .iter()
        .enumerate()
        .filter(|(c, name)| {
            !name.is_empty()
                && !used.contains(&search_key(name))
                && below
                    .iter()
                    .any(|r| r.get(*c).is_some_and(|v| !v.is_empty()))
        })
        .map(|(_, name)| name.clone())
        .collect();
    let people = below
        .iter()
        .enumerate()
        .filter(|(_, r)| filled(r) > 0 && total(r).is_none())
        .map(|(i, row)| {
            let cell = |name: &str| {
                let value = columns.get(&search_key(name)).and_then(|c| row.get(*c));
                value.map_or("", |v| v.trim())
            };
            person(at + i + 2, &cell, today)
        })
        .collect();
    Some(Patients {
        people,
        stated: below
            .iter()
            .rev()
            .find(|r| filled(r) > 0)
            .and_then(|r| total(r)),
        left_out,
    })
}

/// Collects „Beruf: Lehrerin“.
#[derive(Default)]
struct Notes(Vec<String>);

impl Notes {
    fn add(&mut self, label: &str, value: &str) {
        if !value.is_empty() {
            self.0.push(format!("{label}: {value}"));
        }
    }
}

fn person<'a>(line: usize, cell: &impl Fn(&str) -> &'a str, today: Date) -> MappedRow {
    let mut notes = Notes::default();
    let mut hints: Vec<&str> = Vec::new();
    let mut d = MasterData::new(cell("Name"), cell("Vorname"), None::<Date>);

    // „Frau“, „Herrn“, perhaps with a title.
    let (first, title) = cell("Anrede")
        .split_once(' ')
        .unwrap_or((cell("Anrede"), ""));
    match first.to_lowercase().as_str() {
        "frau" => d.sex = Sex::Weiblich,
        "herr" | "herrn" => d.sex = Sex::Maennlich,
        _ => notes.add("Anrede", first),
    }
    notes.add("Titel", title);

    d.birth_date = parse_date(cell("Geburtstag"));
    if d.birth_date.is_none() && !cell("Geburtstag").is_empty() {
        notes.add("Geburtstag", cell("Geburtstag"));
        hints.push("Geburtsdatum nicht lesbar, steht in der Notiz");
    }

    cell("Straße").clone_into(&mut d.street);
    if let Some((country, postcode, city)) = place(cell("Ort")).or_else(|| invoice_town(cell)) {
        country.clone_into(&mut d.country);
        postcode.clone_into(&mut d.postcode);
        city.clone_into(&mut d.city);
    } else {
        cell("Ort").clone_into(&mut d.city);
        if !d.city.is_empty() {
            hints.push("bitte PLZ und Ort prüfen");
        }
    }

    // openPrax has one number; the others stay readable.
    for label in ["Mobil", "Tel. privat", "Tel. geschäftlich"] {
        if d.phone.is_empty() {
            cell(label).clone_into(&mut d.phone);
        } else {
            notes.add(label, cell(label));
        }
    }
    notes.add("Fax", cell("Fax"));
    cell("Email").clone_into(&mut d.email);

    cell("Cave").clone_into(&mut d.warnings);
    if search_key(cell("Versicherung")) != "unbekannt" {
        cell("Versicherung").clone_into(&mut d.insurer);
    }
    let billing = search_key(cell("Abrechnungsart"));
    if billing.starts_with("pkv") {
        d.insurance_kind = InsuranceKind::Privat;
    } else if billing.starts_with("beihilfe") {
        d.insurance_kind = InsuranceKind::Beihilfe;
    }

    for label in ["Beruf", "Verwandt", "Hausarzt", "Kontakt"] {
        notes.add(label, cell(label));
    }
    recipient(cell, &mut notes);
    if search_key(cell("Zustand")) != "aktiv" {
        notes.add("Zustand", cell("Zustand"));
    }
    for label in [
        "Abrechnungsart",
        "letzte Behandlung",
        "Datenschutzerklärung",
        "Einverständnis",
        "OnlineRechnung",
    ] {
        notes.add(label, cell(label));
    }

    let mut d = d.normalized();
    // A number like „0761 1234 abends“ must not keep the patient out.
    for error in d.validate(today).err().into_iter().flatten() {
        let (label, value) = match error.field {
            "phone" => ("Telefon", std::mem::take(&mut d.phone)),
            "email" => ("E-Mail", std::mem::take(&mut d.email)),
            "birth_date" => {
                let date = d.birth_date.take();
                (
                    "Geburtstag",
                    date.map(|d| d.to_string()).unwrap_or_default(),
                )
            }
            _ => continue,
        };
        notes.add(label, &value);
        hints.push("Angabe nicht lesbar, steht in der Notiz");
    }
    hints.dedup();
    if !notes.0.is_empty() {
        d.notes = format!("Aus SoliPrax – {}", notes.0.join(" · "));
    }
    match d.validate(today) {
        Ok(()) => MappedRow {
            line,
            data: Ok(d),
            hint: (!hints.is_empty()).then(|| hints.join(", ")),
        },
        Err(errors) => {
            let messages: Vec<String> = errors.into_iter().map(|e| e.message).collect();
            MappedRow::problem(line, &messages.join(" "))
        }
    }
}

/// The same town with its postcode in the invoice address of the patient.
fn invoice_town<'a>(cell: &impl Fn(&str) -> &'a str) -> Option<(&'static str, &'a str, &'a str)> {
    place(cell("R.-PLZ/Ort"))
        .filter(|(_, _, city)| search_key(city) == search_key(cell("Ort")) && !city.is_empty())
}

/// Who gets the invoice, if it is not the patient: often a parent.
fn recipient<'a>(cell: &impl Fn(&str) -> &'a str, notes: &mut Notes) {
    let same = |a: &str, b: &str| search_key(cell(a)) == search_key(cell(b));
    let mobile = cell("Mobil (Rech.-Empf.)");
    let email = cell("EMail (Rech.-Empf.)");
    let other_mobile = if same("Mobil", "Mobil (Rech.-Empf.)") {
        ""
    } else {
        mobile
    };
    let other_email = if same("Email", "EMail (Rech.-Empf.)") {
        ""
    } else {
        email
    };
    let same_person = same("Name", "R.-Name") && same("Vorname", "R.-Vorname");
    let same_address =
        same("Straße", "R.-Strasse") && (same("Ort", "R.-PLZ/Ort") || invoice_town(cell).is_some());
    let name = [cell("R.-Anrede"), cell("R.-Vorname"), cell("R.-Name")]
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if cell("R.-Name").is_empty() || (same_person && same_address) {
        notes.add("Mobil für Rechnungen", other_mobile);
        notes.add("E-Mail für Rechnungen", other_email);
        return;
    }
    let line = [
        name.as_str(),
        cell("R.-Strasse"),
        cell("R.-PLZ/Ort"),
        other_mobile,
        other_email,
    ];
    let line: Vec<&str> = line.into_iter().filter(|v| !v.is_empty()).collect();
    notes.add("Rechnung an", &line.join(", "));
}

/// Country, postcode and town: „12345 Musterstadt“, „A-1010 Wien“. `None`
/// for four digits without a country: Austria, Switzerland and others.
pub(crate) fn place(text: &str) -> Option<(&'static str, &str, &str)> {
    let (code, city) = text.split_once(' ')?;
    let (country, digits) = match code.split_once('-') {
        Some(("D" | "DE", digits)) => ("DE", digits),
        Some(("A" | "AT", digits)) => ("AT", digits),
        Some(("CH", digits)) => ("CH", digits),
        Some(_) => return None,
        None => ("DE", code),
    };
    let length = if country == "DE" { 5 } else { 4 };
    let fits = digits.len() == length && digits.bytes().all(|b| b.is_ascii_digit());
    fits.then_some((country, digits, city.trim()))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::excel::read_rows;

    /// Written by `make.py`; everybody in it is invented.
    const FILE: &[u8] = include_bytes!("../tests/fixtures/excel/patientendaten.xls");
    const TODAY: Date = Date::constant(2026, 12, 25);

    fn rows() -> Vec<Vec<String>> {
        read_rows(FILE.to_vec()).unwrap()
    }

    #[test]
    fn everything_with_a_field_gets_into_it() {
        let p = read_patients(&rows(), TODAY).unwrap();
        assert_eq!((p.people.len(), p.stated), (5, Some(5)));
        assert_eq!(
            p.left_out,
            ["Rechnungseingangstext", "Rechnungsausgangstext", "Kopien"]
        );

        assert_eq!((p.people[0].line, &p.people[0].hint), (3, &None));
        let d = p.people[0].data.as_ref().unwrap();
        assert_eq!(
            (d.surname.as_str(), d.given_names.as_str()),
            ("Müßig-Muster", "Erika")
        );
        assert_eq!(
            (d.birth_date, d.sex),
            (Some(date(1935, 3, 12)), Sex::Weiblich)
        );
        assert_eq!(
            (d.street.as_str(), d.postcode.as_str(), d.city.as_str()),
            ("Rosenweg 12a", "01234", "Musterstadt")
        );
        assert_eq!(
            (d.phone.as_str(), d.email.as_str()),
            ("0170-0000001", "erika@example.org")
        );
        assert_eq!(d.insurance_kind, InsuranceKind::Privat);
        assert_eq!(d.insurer, "Beispiel-Versicherung");
        // Allergies belong into the red banner, not among the notes.
        assert_eq!(d.warnings, "Allergie: Nickel");
        assert_eq!(
            d.notes,
            "Aus SoliPrax – Tel. privat: 01234-0001 · Tel. geschäftlich: 01234-0002 · \
             Beruf: Lehrerin · Abrechnungsart: PKV1 · letzte Behandlung: 07.05.2024 · \
             Datenschutzerklärung: Ja · Einverständnis: Ja"
        );
    }

    #[test]
    fn a_parent_who_gets_the_invoice_is_noted() {
        let p = read_patients(&rows(), TODAY).unwrap();
        let d = p.people[1].data.as_ref().unwrap();
        assert_eq!(
            (d.given_names.as_str(), d.sex),
            ("Max Otto", Sex::Maennlich)
        );
        assert_eq!(d.insurance_kind, InsuranceKind::Selbstzahler);
        assert!(d.notes.contains("Verwandt: Kind"), "{}", d.notes);
        assert!(
            d.notes.contains(
                "Rechnung an: Frau Berta Beispiel, Am Markt 3, 98765 Bad Beispiel, 0170-0000002"
            ),
            "{}",
            d.notes
        );
    }

    #[test]
    fn unreadable_values_do_not_keep_anybody_out() {
        let p = read_patients(&rows(), TODAY).unwrap();
        let kim = p.people[2].data.as_ref().unwrap();
        assert_eq!((kim.birth_date, kim.phone.as_str()), (None, ""));
        assert_eq!(
            (kim.postcode.as_str(), kim.city.as_str()),
            ("", "Nirgendwo")
        );
        for part in [
            "Telefon: 0123/45 abends",
            "Zustand: Barzahler",
            "Hausarzt: Dr. Beispiel",
        ] {
            assert!(kim.notes.contains(part), "{}", kim.notes);
        }
        assert_eq!(
            p.people[2].hint.as_deref(),
            Some("bitte PLZ und Ort prüfen, Angabe nicht lesbar, steht in der Notiz")
        );
        let karl = p.people[3].data.as_ref().unwrap();
        assert_eq!(
            (karl.country.as_str(), karl.postcode.as_str()),
            ("AT", "1010")
        );
        assert!(karl.notes.contains("Titel: Dr.") && karl.notes.contains("E-Mail: keine"));
        // The postcode is only in the invoice address, which is the same.
        let mut rows = rows();
        let column = |name: &str| rows[1].iter().position(|c| c == name).unwrap();
        let (own, invoice) = (column("Ort"), column("R.-PLZ/Ort"));
        rows[2][own] = "Musterstadt".into();
        assert_eq!(rows[2][invoice], "01234 Musterstadt");
        let same = read_patients(&rows, TODAY).unwrap();
        assert_eq!(same.people[0], p.people[0]);
        // Without a name there is nobody to create.
        assert_eq!(p.people[4].line, 7);
        assert!(p.people[4].data.as_ref().unwrap_err().contains("Nachnamen"));
    }

    #[test]
    fn columns_are_found_by_name_and_other_lists_are_refused() {
        let mut turned = rows();
        for row in &mut turned {
            row.reverse();
        }
        turned.pop();
        let p = read_patients(&turned, TODAY).unwrap();
        assert_eq!((p.people.len(), p.stated), (5, None));
        assert_eq!(p.people[0].data.as_ref().unwrap().surname, "Müßig-Muster");

        let list: Vec<Vec<String>> = [["Name", "Vorname", "Geburtstag"], ["Muster", "Erika", ""]]
            .map(|r| r.map(str::to_owned).to_vec())
            .to_vec();
        assert_eq!(read_patients(&list, TODAY), None);
        assert_eq!(read_patients(&[], TODAY), None);
    }

    #[test]
    fn a_birthday_that_cannot_be_is_noted_instead_of_stored() {
        for (text, noted) in [("31.02.1980", "31.02.1980"), ("01.01.2999", "2999-01-01")] {
            let mut rows = rows();
            rows[2][5] = text.into();
            let p = read_patients(&rows, TODAY).unwrap();
            let d = p.people[0].data.as_ref().unwrap();
            assert_eq!(d.birth_date, None);
            assert!(
                d.notes.contains(&format!("Geburtstag: {noted}")),
                "{}",
                d.notes
            );
            assert!(p.people[0].hint.is_some());
        }
    }
}
