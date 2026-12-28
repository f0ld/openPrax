//! Everything stored about someone who has appointments but no record (P5-22,
//! Art. 15 DSGVO). A patient gets the export of the record instead.

use serde::Serialize;

use crate::{DocError, Field, PracticeHeader, world};

#[derive(Debug, Clone, Default, Serialize)]
pub struct ContactDoc {
    pub practice: PracticeHeader,
    pub name: String,
    pub phone: String,
    /// "24.12.2026, 10:15 Uhr"
    pub changed: String,
    pub changed_by: String,
    pub delete_after_months: u8,
    pub appointments: Vec<ContactAppointment>,
    pub printed: String,
}

/// An appointment with all its versions, oldest first; the last one counts.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ContactAppointment {
    pub versions: Vec<Vec<Field>>,
}

pub fn contact_pdf(doc: &ContactDoc) -> Result<Vec<u8>, DocError> {
    let template = include_str!("../templates/terminauskunft.typ");
    world::render(template, &serde_json::to_vec(doc)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sheet_renders() {
        let field = |label: &str, value: &str| Field {
            label: label.into(),
            value: value.into(),
        };
        let version = |note| {
            vec![
                field("Tag", "15.06.2027"),
                field("Uhrzeit", "10:00 bis 11:00"),
                field("Notiz", note),
            ]
        };
        let doc = ContactDoc {
            practice: PracticeHeader {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Musterfrau".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
            },
            // Markup and code must print literally (T49).
            name: "#panic(\"x\") *Neumann*".into(),
            phone: String::new(),
            changed: "24.12.2026, 10:15 Uhr".into(),
            changed_by: "Erika Musterfrau".into(),
            delete_after_months: 3,
            appointments: vec![
                ContactAppointment {
                    versions: vec![version("–"), version("bringt $Befunde$ mit [x]")],
                },
                ContactAppointment {
                    versions: vec![version("–")],
                },
            ],
            printed: "24.12.2026, 10:20 Uhr".into(),
        };
        let pdf = contact_pdf(&doc).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            let file = std::path::Path::new(&dir).join("terminauskunft.pdf");
            std::fs::write(file, &pdf).unwrap();
        }
        let page = crate::preview::render_pdf_page(&pdf, 0, 600).unwrap();
        assert_eq!(page.page_count, 1);
    }
}
