//! Eigenbeleg (P7-07): an expense for which there is no bill.

use serde::Serialize;

use crate::{DocError, Field, PracticeHeader, world};

#[derive(Debug, Clone, Default, Serialize)]
pub struct OwnReceiptDoc {
    pub practice: PracticeHeader,
    /// "B2026-0017"
    pub number: String,
    pub fields: Vec<Field>,
    pub author: String,
    /// "24.12.2026, 10:15 Uhr"
    pub created: String,
}

pub fn own_receipt_pdf(doc: &OwnReceiptDoc) -> Result<Vec<u8>, DocError> {
    let template = include_str!("../templates/eigenbeleg.typ");
    world::render(template, &serde_json::to_vec(doc)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_receipt_renders() {
        let field = |label: &str, value: &str| Field {
            label: label.into(),
            value: value.into(),
        };
        let doc = OwnReceiptDoc {
            practice: PracticeHeader {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Musterfrau".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
            },
            number: "B2026-0017".into(),
            fields: vec![
                // Markup and code must print literally (T73).
                field("Empfänger", "#panic(\"x\") *Parkhaus* $a$"),
                field("Betrag", "4,50 €"),
                field("Grund", &"Der Automat gab keine Quittung aus. ".repeat(12)),
            ],
            author: "Erika Musterfrau".into(),
            created: "24.12.2026, 10:20 Uhr".into(),
        };
        let pdf = own_receipt_pdf(&doc).unwrap();
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("eigenbeleg.pdf"), &pdf).unwrap();
        }
        let page = crate::preview::render_pdf_page(&pdf, 0, 600).unwrap();
        assert_eq!(page.page_count, 1);
        let text = crate::page_text::pages(&pdf)[0].text();
        for expected in [
            "Eigenbeleg B2026-0017",
            "#panic(\"x\") *Parkhaus* $a$",
            "4,50 €",
        ] {
            assert!(text.contains(expected), "{expected}: {text}");
        }
    }
}
