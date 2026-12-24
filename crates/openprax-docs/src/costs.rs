//! Information on costs with an agreement on the fees (§ 630c Abs. 3 BGB) and
//! the price list for the practice (§ 12 `PAngV`), P4-17.

use serde::Serialize;

use crate::DocError;
use crate::invoice::{LetterHead, letter};

/// A service with its price. All amounts are pre-formatted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PriceRow {
    pub number: String,
    pub title: String,
    pub by_analogy: bool,
    /// "26,00 €"
    pub fee: String,
    /// How often it is expected; not printed on a price list.
    pub quantity: u32,
    pub amount: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CostDoc {
    pub practice: LetterHead,
    pub title: String,
    pub date: String,
    /// Lines of the address window.
    pub recipient: Vec<String>,
    /// "Anna Müller, geboren am 12.03.1980"
    pub patient: String,
    pub rows: Vec<PriceRow>,
    pub total: String,
    pub vat_note: String,
    /// Below the line for the signature.
    pub signer: String,
    pub draft: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PriceListDoc {
    pub practice: LetterHead,
    pub title: String,
    pub date: String,
    pub rows: Vec<PriceRow>,
    pub vat_note: String,
    pub draft: bool,
}

pub fn cost_pdf(doc: &CostDoc) -> Result<Vec<u8>, DocError> {
    letter(include_str!("../templates/kosteninformation.typ"), doc, "")
}

pub fn price_list_pdf(doc: &PriceListDoc) -> Result<Vec<u8>, DocError> {
    letter(include_str!("../templates/preisliste.typ"), doc, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::invoice::tests::practice;

    fn rows(n: u32) -> Vec<PriceRow> {
        (1..=n)
            .map(|i| PriceRow {
                number: format!("{i}.1"),
                title: "Akupunktur einschließlich Pulsdiagnose <#strong[*x*]>".into(),
                by_analogy: i == 2,
                fee: "26,00 €".into(),
                quantity: 6,
                amount: "156,00 €".into(),
            })
            .collect()
    }

    #[test]
    fn both_documents_render_with_few_and_many_rows() {
        for n in [1, 80] {
            let cost = CostDoc {
                practice: practice(),
                title: "Kosteninformation und Honorarvereinbarung".into(),
                date: "24.12.2026".into(),
                recipient: vec!["Anna Müller".into(), "Rosenweg 12".into()],
                patient: "Anna Müller, geboren am 12.03.1980".into(),
                rows: rows(n),
                total: "156,00 €".into(),
                vat_note: "Auf Heilbehandlungen fällt keine Umsatzsteuer an.".into(),
                signer: "Unterschrift Patientin oder Patient".into(),
                draft: false,
            };
            let list = PriceListDoc {
                practice: practice(),
                title: "Preisliste".into(),
                date: "24.12.2026".into(),
                rows: rows(n),
                vat_note: String::new(),
                draft: false,
            };
            for (name, pdf) in [
                ("kosten", cost_pdf(&cost).unwrap()),
                ("preisliste", price_list_pdf(&list).unwrap()),
            ] {
                assert!(pdf.starts_with(b"%PDF"));
                if let Ok(dir) = std::env::var("OPENPRAX_DOCS_OUT") {
                    std::fs::write(format!("{dir}/{name}-{n}.pdf"), pdf).unwrap();
                }
            }
        }
    }
}
