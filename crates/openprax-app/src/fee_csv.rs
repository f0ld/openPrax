//! Import of a fee list the practice owns, for example the `GebüH`, as CSV
//! (P4-03, REQ-CAT-2). openPrax ships only lists that are free of rights.

use openprax_domain::Cents;
use openprax_domain::billing::FeeItem;
use openprax_domain::patient::search_key;
use openprax_store::SERVICE_LIMITS;

use crate::csv_import::read_table;

/// No fee list is longer; a wrong file is noticed.
const MAX_ROWS: usize = 5_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Number,
    Text,
    Heading,
    Note,
    Min,
    Max,
}

/// „Betrag von“, „Preis bis“, „min.“: which end of the range a column has.
const LOW: [&str; 5] = ["von", "min", "minimum", "mindestens", "ab"];
const HIGH: [&str; 4] = ["bis", "max", "maximum", "hochstens"];
/// Words beside them that say it is about money.
const MONEY: [&str; 8] = [
    "betrag", "euro", "eur", "€", "preis", "satz", "gebuhr", "honorar",
];

/// Words that begin the header of a column. „Betrag“ alone is the upper end.
const HINTS: [(Column, &[&str]); 6] = [
    (Column::Min, &["mindest"]),
    (
        Column::Max,
        &[
            "betrag",
            "hochst",
            "euro",
            "eur",
            "preis",
            "satz",
            "gebuhr eur",
        ],
    ),
    (
        Column::Number,
        &["nr", "nummer", "ziffer", "gebuh", "gebuhrennummer", "pos"],
    ),
    (
        Column::Text,
        &["leistung", "text", "bezeichnung", "beschreibung"],
    ),
    (Column::Heading, &["gruppe", "uberschrift", "abschnitt"]),
    (Column::Note, &["hinweis", "bemerkung", "anmerkung"]),
];

fn column(header: &str) -> Option<Column> {
    let key = search_key(&header.replace(['-', '_', '.', '/', '(', ')'], " "));
    let words: Vec<&str> = key.split(' ').filter(|w| !w.is_empty()).collect();
    let end = |ends: &[&str]| {
        words.iter().any(|w| ends.contains(w))
            && words.iter().all(|w| ends.contains(w) || MONEY.contains(w))
    };
    if end(&LOW) {
        return Some(Column::Min);
    }
    if end(&HIGH) {
        return Some(Column::Max);
    }
    HINTS
        .iter()
        .find(|(_, words)| {
            words
                .iter()
                .any(|w| key == *w || key.starts_with(&format!("{w} ")))
        })
        .or_else(|| {
            HINTS
                .iter()
                .find(|(_, words)| words.iter().any(|w| w.len() > 4 && key.starts_with(w)))
        })
        .map(|(c, _)| *c)
}

/// Reads the list. Needs a column for the number, one for the text and one
/// for the amount; the names are recognised, order and extra columns do not
/// matter.
pub fn parse_fee_list(bytes: &[u8]) -> Result<Vec<FeeItem>, String> {
    let table = read_table(bytes)?;
    if table.rows.len() > MAX_ROWS {
        return Err(format!(
            "Die Datei hat mehr als {MAX_ROWS} Zeilen. Ist das eine Gebührenliste?"
        ));
    }
    let columns: Vec<Option<Column>> = table.headers.iter().map(|h| column(h)).collect();
    let at = |c: Column| columns.iter().position(|x| *x == Some(c));
    let missing: Vec<&str> = [
        ("Ziffer", at(Column::Number)),
        ("Leistung", at(Column::Text)),
        ("Betrag bis", at(Column::Max).or(at(Column::Min))),
    ]
    .into_iter()
    .filter_map(|(name, found)| found.is_none().then_some(name))
    .collect();
    if !missing.is_empty() {
        return Err(format!(
            "In der ersten Zeile fehlt die Spalte „{}“. Gebraucht werden: Ziffer, Leistung und \
             Betrag bis; möglich sind auch Betrag von, Gruppe und Hinweis.",
            missing.join("“ und „")
        ));
    }
    // Which of two prices is meant must not be guessed.
    for (c, what) in [
        (Column::Number, "Ziffer"),
        (Column::Min, "Betrag von"),
        (Column::Max, "Betrag bis"),
    ] {
        let same: Vec<&str> = table
            .headers
            .iter()
            .zip(&columns)
            .filter_map(|(h, x)| (*x == Some(c)).then_some(h.as_str()))
            .collect();
        if same.len() > 1 {
            return Err(format!(
                "Die Spalten „{}“ sehen alle nach „{what}“ aus. Bitte nur eine davon in der Datei \
                 lassen.",
                same.join("“ und „")
            ));
        }
    }
    let (max_number, max_title) = SERVICE_LIMITS;
    let mut items = Vec::with_capacity(table.rows.len());
    for (row, line) in table.rows.iter().zip(&table.lines) {
        let text = |c: Column| {
            at(c).and_then(|i| row.get(i)).map_or(String::new(), |s| {
                s.split_whitespace().collect::<Vec<_>>().join(" ")
            })
        };
        let amount = |c: Column| {
            let s = text(c);
            if s.is_empty() {
                return Ok(None);
            }
            Cents::parse_german(&s)
                .filter(|a| *a >= Cents::ZERO)
                .map(Some)
                .ok_or_else(|| format!("Zeile {line}: „{s}“ ist kein Betrag."))
        };
        let item = FeeItem {
            number: text(Column::Number),
            heading: text(Column::Heading),
            text: text(Column::Text),
            note: text(Column::Note),
            min: amount(Column::Min)?,
            max: amount(Column::Max)?,
        };
        if item.text.is_empty() {
            return Err(format!("Zeile {line}: Der Text der Leistung fehlt."));
        }
        // Otherwise it could not be recorded as a service later.
        if item.number.chars().count() > max_number {
            return Err(format!(
                "Zeile {line}: Die Ziffer „{}“ ist zu lang (höchstens {max_number} Zeichen).",
                item.number
            ));
        }
        if item.title().chars().count() > max_title {
            return Err(format!(
                "Zeile {line}: Der Text der Leistung ist zu lang (höchstens {max_title} Zeichen)."
            ));
        }
        if let (Some(min), Some(max)) = (item.min, item.max)
            && min > max
        {
            return Err(format!(
                "Zeile {line}: Der Betrag „von“ ist höher als „bis“."
            ));
        }
        items.push(item);
    }
    if items.is_empty() {
        return Err("Die Datei enthält keine Leistung.".into());
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_usual_forms() {
        for text in [
            "Ziffer;Leistung;Betrag von;Betrag bis\n1;Untersuchung;12,30;20,50\n2a;Anamnese;;80 €\n",
            "Nr.\tBezeichnung\tvon €\tbis €\n1\tUntersuchung\t12,30\t20,50\n2a\tAnamnese\t\t80\n",
            "Leistungstext,GebüH-Nr.,Min,Max,Zeit\nUntersuchung,1,12.30,20.50,x\nAnamnese,2a,,80.00,\n",
            "Ziffer;Leistung;Preis von;Preis bis\n1;Untersuchung;12,30;20,50\n2a;Anamnese;;80\n",
            "Ziffer;Leistung;Satz bis;Satz von\n1;Untersuchung;20,50;12,30\n2a;Anamnese;80;\n",
            "Ziffer;Leistung;Betrag (min.);Betrag (max.)\n1;Untersuchung;12,30;20,50\n2a;Anamnese;;80\n",
            "Ziffer;Leistung;Mindestsatz;Höchstsatz\n1;Untersuchung;12,30;20,50\n2a;Anamnese;;80\n",
        ] {
            let list = parse_fee_list(text.as_bytes()).unwrap_or_else(|e| panic!("{e}: {text}"));
            assert_eq!(list.len(), 2, "{text}");
            assert_eq!(
                (
                    list[0].number.as_str(),
                    list[0].text.as_str(),
                    list[0].min,
                    list[0].max
                ),
                ("1", "Untersuchung", Some(Cents(1230)), Some(Cents(2050))),
                "{text}"
            );
            assert_eq!(
                (list[1].min, list[1].max),
                (None, Some(Cents(8000))),
                "{text}"
            );
        }
        let one = parse_fee_list(b"Ziffer;Text;Preis\n1;A;5\n").unwrap();
        assert_eq!((one[0].min, one[0].max), (None, Some(Cents(500))));
    }

    #[test]
    fn says_what_is_wrong() {
        for (text, part) in [
            (
                "Name;Vorname\nA;B\n",
                "„Ziffer“ und „Leistung“ und „Betrag bis“",
            ),
            ("Ziffer;Leistung;Betrag\n1;A;viel\n", "Zeile 2: „viel“"),
            ("Ziffer;Leistung;Betrag\n1;A;-5\n", "Zeile 2"),
            ("Ziffer;Leistung;Betrag\n1;;5\n", "Text der Leistung"),
            ("Ziffer;Leistung;von;bis\n1;A;5;4\n", "höher"),
            ("Ziffer;Leistung;Betrag\n", "keine Leistung"),
            (
                "Ziffer;Leistung;Preis;Preis neu\n1;A;5;6\n",
                "„Preis“ und „Preis neu“",
            ),
            ("", "leer"),
        ] {
            let e = parse_fee_list(text.as_bytes()).unwrap_err();
            assert!(e.contains(part), "{text:?}: {e}");
        }
        let long = "Ziffer;Leistung;Betrag\n".to_owned() + &"1;A;5\n".repeat(MAX_ROWS + 1);
        assert!(parse_fee_list(long.as_bytes()).is_err());
    }
}
