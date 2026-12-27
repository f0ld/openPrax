//! Appointments on paper (P5-18): the list of a day for the practice, and a
//! slip for the patient.

use serde::Serialize;

use crate::{DocError, PracticeHeader, world};

/// The appointments of one day.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DayListDoc {
    pub practice: String,
    /// "Dienstag, 15. Juni 2027"
    pub day: String,
    /// A holiday, or empty.
    pub note: String,
    pub people: Vec<DayListPerson>,
    /// "15.06.2027, 07:40 Uhr"
    pub printed: String,
}

/// A practitioner and who comes to them.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DayListPerson {
    pub name: String,
    /// "abwesend", or empty.
    pub note: String,
    pub rows: Vec<DayListRow>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DayListRow {
    /// "10:00 bis 11:00"
    pub time: String,
    pub name: String,
    pub kind: String,
    pub room: String,
    /// Birth date and phone, only on request.
    pub details: String,
}

pub fn day_list_pdf(doc: &DayListDoc) -> Result<Vec<u8>, DocError> {
    let template = include_str!("../templates/tagesliste.typ");
    world::render(template, &serde_json::to_vec(doc)?)
}

/// What fits on the slip.
pub const SLIP_ROWS: usize = 6;

/// The next appointments of one patient, without what they are for: the slip
/// is carried around.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SlipDoc {
    pub practice: PracticeHeader,
    pub phone: String,
    pub name: String,
    /// At most [`SLIP_ROWS`].
    pub rows: Vec<SlipRow>,
    /// Appointments after these.
    pub more: usize,
    /// "15.06.2027"
    pub printed: String,
    /// Whoever prints it does not see the appointments with others.
    pub partial: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SlipRow {
    /// "Dienstag, 15. Juni 2027"
    pub day: String,
    /// "10:00 Uhr"
    pub time: String,
    pub person: String,
}

pub fn slip_pdf(doc: &SlipDoc) -> Result<Vec<u8>, DocError> {
    let template = include_str!("../templates/terminzettel.typ");
    world::render(template, &serde_json::to_vec(doc)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, pdf: &[u8]) -> u32 {
        assert!(pdf.starts_with(b"%PDF-"));
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(std::path::Path::new(&dir).join(name), pdf).unwrap();
        }
        let page = crate::preview::render_pdf_page(pdf, 0, 600).unwrap();
        u32::try_from(page.page_count).unwrap()
    }

    #[test]
    fn the_day_list_renders() {
        let row = |i: usize| DayListRow {
            time: format!("{:02}:00 bis {:02}:45", 8 + i, 8 + i),
            // Markup and code must print literally (T49).
            name: "#panic(\"x\"), *Anna*".into(),
            kind: "Folgetermin mit einem recht langen Namen".into(),
            room: "Raum 1".into(),
            details: "geb. 01.02.1970 · 030 1234".into(),
        };
        let mut doc = DayListDoc {
            practice: "Naturheilpraxis Sonnenblume".into(),
            day: "Freitag, 7. Mai 2027".into(),
            note: String::new(),
            people: vec![
                DayListPerson {
                    name: "Erika Musterfrau".into(),
                    note: String::new(),
                    rows: (0..10).map(row).collect(),
                },
                DayListPerson {
                    name: "Jonas Beispiel".into(),
                    note: "abwesend".into(),
                    rows: Vec::new(),
                },
            ],
            printed: "07.05.2027, 07:40 Uhr".into(),
        };
        let pdf = day_list_pdf(&doc).unwrap();
        assert_eq!(check("tagesliste.pdf", &pdf), 1);
        let page = &crate::page_text::pages(&pdf)[0].text();
        for text in [
            "Enthält Gesundheitsdaten. Nach Gebrauch vernichten.",
            "#panic(\"x\"), *Anna*",
            "Keine Termine.",
        ] {
            assert!(page.contains(text), "{text} in {page}");
        }
        doc.people[0].rows = (0..60).map(|i| row(i % 12)).collect();
        assert!(check("tagesliste-lang.pdf", &day_list_pdf(&doc).unwrap()) > 1);
    }

    #[test]
    fn a_full_slip_fits_its_corner() {
        let row = SlipRow {
            day: "Donnerstag, 23. September 2027".into(),
            time: "10:00 Uhr".into(),
            person: "Dr. Maximiliane Musterfrau-Beispiel".into(),
        };
        let doc = SlipDoc {
            practice: PracticeHeader {
                name: "Naturheilpraxis am Sonnenblumenweg".into(),
                owner: String::new(),
                address: "Sonnenblumenweg 114, 12345 Musterstadt".into(),
            },
            phone: "030 123456-78".into(),
            name: "#panic(\"x\") Anna-Katharina Müller-Lüdenscheidt".into(),
            rows: vec![row; SLIP_ROWS],
            more: 3,
            printed: "07.05.2027".into(),
            partial: true,
        };
        assert_eq!(check("terminzettel.pdf", &slip_pdf(&doc).unwrap()), 1);
    }
}
