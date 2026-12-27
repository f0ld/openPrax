//! The figures of a year for the Anlage EÜR on paper (P7-20, P7-21).

use serde::Serialize;

use crate::{DocError, PracticeHeader, world};

#[derive(Debug, Clone, Default, Serialize)]
pub struct YearDoc {
    pub practice: PracticeHeader,
    pub tax_number: String,
    pub year: String,
    /// "Abschluss Nr. 1" or that nothing is final yet.
    pub state: String,
    /// What must be said about the figures. In boxes above them.
    pub notes: Vec<String>,
    pub findings: Vec<String>,
    pub sections: Vec<YearSection>,
    /// Where the form was published, or empty.
    pub source: String,
    pub version: String,
    pub author: String,
    /// "24.12.2026, 10:15 Uhr"
    pub created: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct YearSection {
    pub title: String,
    pub rows: Vec<YearRow>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct YearRow {
    /// Empty if the form of the year is not known.
    pub no: String,
    pub kz: String,
    pub label: String,
    pub value: String,
    pub sum: bool,
}

pub fn year_pdf(doc: &YearDoc) -> Result<Vec<u8>, DocError> {
    let template = include_str!("../templates/jahr.typ");
    world::render(template, &serde_json::to_vec(doc)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_renders() {
        let row = |i: usize| YearRow {
            no: i.to_string(),
            kz: (100 + i).to_string(),
            // Markup and code must print literally (T73).
            label: format!("#panic(\"x\") *Zeile* $a$ {i}"),
            value: "1.234,50 €".into(),
            sum: i.is_multiple_of(10),
        };
        let doc = YearDoc {
            practice: PracticeHeader {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Musterfrau".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
            },
            tax_number: "12/345/67890".into(),
            year: "2026".into(),
            state: "Abschluss Nr. 1".into(),
            notes: vec!["Vorschau: *bitte* prüfen lassen. ".repeat(8)],
            findings: vec!["Ein Beleg ist noch nicht gebucht.".into()],
            sections: vec![
                YearSection {
                    title: "Einnahmen".into(),
                    rows: (1..=12).map(row).collect(),
                },
                YearSection {
                    title: "Ausgaben".into(),
                    rows: (13..=60).map(row).collect(),
                },
            ],
            source: "https://www.example.org/anlage-euer.pdf".into(),
            version: "0.1.0".into(),
            author: "Erika Musterfrau".into(),
            created: "24.12.2026, 10:20 Uhr".into(),
        };
        let pdf = year_pdf(&doc).unwrap();
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("jahr.pdf"), &pdf).unwrap();
        }
        let pages = crate::page_text::pages(&pdf);
        assert!(pages.len() > 1);
        for page in &pages {
            assert!(page.text().contains("nicht geprüft"), "on every page");
        }
        let text: String = pages.iter().map(crate::page_text::PageText::text).collect();
        for expected in [
            "#panic(\"x\") *Zeile* $a$ 60",
            "1.234,50 €",
            "Abschluss Nr. 1",
        ] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
    }
}
