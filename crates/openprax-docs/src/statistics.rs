//! The statistics on paper (P7-25). What may be printed is decided by the
//! caller; here are only texts.

use serde::Serialize;

use crate::{DocError, PracticeHeader, world};

#[derive(Debug, Clone, Default, Serialize)]
pub struct StatDoc {
    pub practice: PracticeHeader,
    pub year: String,
    /// The year beside it.
    pub before: String,
    /// What must be said about the whole. In boxes above the tables.
    pub notes: Vec<String>,
    pub tables: Vec<StatTable>,
    pub version: String,
    pub author: String,
    /// "24.12.2026, 10:15 Uhr"
    pub created: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StatTable {
    pub title: String,
    pub notes: Vec<String>,
    /// The first column names the row.
    pub header: Vec<String>,
    pub rows: Vec<StatRow>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StatRow {
    pub cells: Vec<String>,
    pub sum: bool,
}

pub fn statistics_pdf(doc: &StatDoc) -> Result<Vec<u8>, DocError> {
    let template = include_str!("../templates/auswertung.typ");
    world::render(template, &serde_json::to_vec(doc)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_render() {
        let row = |i: usize| StatRow {
            // Markup and code must print literally (T73).
            cells: vec![
                format!("#panic(\"x\") *Leistung* $a$ {i}"),
                "unter 5 Personen".into(),
                "–".into(),
                "12".into(),
                "1.234,50 €".into(),
            ],
            sum: i.is_multiple_of(10),
        };
        let doc = StatDoc {
            practice: PracticeHeader {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Musterfrau".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
            },
            year: "2026".into(),
            before: "2025".into(),
            notes: vec!["Ein *Hinweis*. ".repeat(8)],
            tables: vec![StatTable {
                title: "Leistungen".into(),
                notes: vec!["Nach den Rechnungen des Jahres.".into()],
                header: ["Leistung", "Anzahl 2025", "Betrag 2025", "Anzahl", "Betrag"]
                    .map(str::to_owned)
                    .into(),
                rows: (1..=80).map(row).collect(),
            }],
            version: "0.1.0".into(),
            author: "Erika Musterfrau".into(),
            created: "24.12.2026, 10:20 Uhr".into(),
        };
        let pdf = statistics_pdf(&doc).unwrap();
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("auswertung.pdf"), &pdf).unwrap();
        }
        let pages = crate::page_text::pages(&pdf);
        assert!(pages.len() > 1);
        let text: String = pages.iter().map(crate::page_text::PageText::text).collect();
        for expected in [
            "#panic(\"x\") *Leistung* $a$ 80",
            "unter 5 Personen",
            "1.234,50 €",
        ] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
    }
}
