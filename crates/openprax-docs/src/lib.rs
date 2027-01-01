//! PDF rendering of records, invoices and letters from Typst templates
//! (P2-21; spec 5.1 `openprax-docs`).
//!
//! Templates are compiled in-process with Typst. The data goes in as a JSON
//! file the template reads with `json(...)`, never as Typst source, so text
//! typed by users cannot change the template. The fonts (Libertinus Serif,
//! `DejaVu Sans Mono`) are compiled in; nothing is read from the system, so a
//! PDF looks the same on every machine.

pub mod appointments;
pub mod compliance;
pub mod contact;
pub mod costs;
pub mod invoice;
pub mod own_receipt;
#[cfg(test)]
mod page_text;
pub mod pdf_files;
pub mod pdf_text;
pub mod prescription;
pub mod preview;
pub mod statistics;
mod world;
pub mod year;

use serde::Serialize;

pub use world::DocError;

/// Practice letterhead.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PracticeHeader {
    pub name: String,
    pub owner: String,
    pub address: String,
}

/// One labelled line of master data, e.g. ("Telefon", "0761 123456").
#[derive(Debug, Clone, Serialize)]
pub struct Field {
    pub label: String,
    pub value: String,
}

/// One Karteikarte entry, already formatted.
#[derive(Debug, Clone, Serialize)]
pub struct EntryLine {
    /// e.g. "06.11.2026 11:14"
    pub date: String,
    /// e.g. "Anamnese"
    pub kind: String,
    pub author: String,
    pub body: String,
    /// e.g. "geändert am 07.11.2026 (Version 2)", or empty.
    pub note: String,
}

/// A service done for the patient.
#[derive(Debug, Clone, Serialize)]
pub struct ServiceLine {
    /// "06.11.2026"
    pub day: String,
    /// Number in a list of fees, or empty.
    pub number: String,
    pub title: String,
    pub quantity: u32,
    pub amount: String,
    /// "2026-00042", or empty.
    pub invoice: String,
}

/// An invoice or its cancellation.
#[derive(Debug, Clone, Serialize)]
pub struct InvoiceLine {
    pub number: String,
    pub date: String,
    pub recipient: String,
    pub amount: String,
    /// Empty on a cancellation.
    pub paid: String,
    /// "Bezahlt", "Storno zu 2026-00042"
    pub state: String,
}

/// A prescription or recommendation.
#[derive(Debug, Clone, Serialize)]
pub struct SheetLine {
    /// "06.11.2026"
    pub day: String,
    /// "Privatrezept"
    pub kind: String,
    /// "2 x Mittel A, Tropfen, 50 ml; Salbe"
    pub items: String,
    /// "Zurückgezogen am 07.11.2026: falsches Mittel", or empty.
    pub state: String,
}

/// Everything printed on a Karteikarte PDF. All texts are pre-formatted.
#[derive(Debug, Clone, Serialize)]
pub struct CardDoc {
    pub practice: PracticeHeader,
    /// "Müller, Anna Maria"
    pub patient_name: String,
    /// "geb. 12.03.1980 · Nr. 1 · Privat versichert"
    pub patient_facts: String,
    pub warnings: String,
    pub master: Vec<Field>,
    /// "In Behandlung", "Abgeschlossen am …"
    pub status: String,
    pub consents: Vec<String>,
    pub entries: Vec<EntryLine>,
    /// Empty lists print nothing.
    pub sheets: Vec<SheetLine>,
    pub services: Vec<ServiceLine>,
    pub invoices: Vec<InvoiceLine>,
    /// "Gedruckt am 06.11.2026, 11:30 Uhr von Erika Musterfrau"
    pub printed: String,
    /// Audit chain head in hex, printed as an anchor outside the database
    /// (P3-29). Empty prints nothing.
    pub chain_head: String,
    /// "06.11.2026, 11:30 Uhr"
    pub chain_head_at: String,
}

/// The Notfallschlüssel sheet printed during setup (spec 7.1 screen 1).
#[derive(Debug, Clone, Serialize)]
pub struct RecoveryDoc {
    pub practice: String,
    /// Grouped key, e.g. "ABCD-EFGH-…"
    pub key: String,
    /// "Erstellt am 06.11.2026"
    pub created: String,
}

const CARD: &str = include_str!("../templates/karteikarte.typ");
const RECOVERY: &str = include_str!("../templates/notfallschluessel.typ");

/// Renders a Karteikarte as PDF.
pub fn card_pdf(doc: &CardDoc) -> Result<Vec<u8>, DocError> {
    world::render(CARD, &serde_json::to_vec(doc)?)
}

/// Renders the Notfallschlüssel sheet as PDF.
pub fn recovery_pdf(doc: &RecoveryDoc) -> Result<Vec<u8>, DocError> {
    world::render(RECOVERY, &serde_json::to_vec(doc)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CardDoc {
        CardDoc {
            practice: PracticeHeader {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Musterfrau".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
            },
            patient_name: "Müller, Anna Maria".into(),
            patient_facts: "geb. 12.03.1980 · Nr. 1 · Privat versichert".into(),
            warnings: "Allergie: Pflaster, Nickel".into(),
            master: vec![Field {
                label: "Telefon".into(),
                value: "0761 123456".into(),
            }],
            status: "In Behandlung".into(),
            consents: vec!["Datenschutzhinweis erhalten, erteilt am 06.11.2026".into()],
            entries: vec![
                EntryLine {
                    date: "06.11.2026 11:14".into(),
                    kind: "Anamnese".into(),
                    author: "Erika Musterfrau".into(),
                    // Markup and code must print literally.
                    body: "Seit drei Wochen *müde* #panic(\"x\") $x$ [link]\nzweite Zeile".into(),
                    note: String::new(),
                },
                EntryLine {
                    date: "06.11.2026 11:15".into(),
                    kind: "Befund".into(),
                    author: "Erika Musterfrau".into(),
                    body: "RR 130/80 mmHg".into(),
                    note: "geändert am 06.11.2026 (Version 2)".into(),
                },
            ],
            sheets: vec![SheetLine {
                day: "06.11.2026".into(),
                kind: "Privatrezept".into(),
                items: "2 x Mittel #strong[A], Tropfen, 50 ml; Salbe".into(),
                state: "Zurückgezogen am 07.11.2026: falsches Mittel".into(),
            }],
            services: vec![ServiceLine {
                day: "06.11.2026".into(),
                number: "5".into(),
                title: "Eingehende #strong[Beratung] (analog berechnet)".into(),
                quantity: 2,
                amount: "52,00 €".into(),
                invoice: "2026-00042".into(),
            }],
            invoices: vec![
                InvoiceLine {
                    number: "2026-00042".into(),
                    date: "06.11.2026".into(),
                    recipient: "Anna Maria Müller".into(),
                    amount: "52,00 €".into(),
                    paid: "0,00 €".into(),
                    state: "Storniert".into(),
                },
                InvoiceLine {
                    number: "2026-00043".into(),
                    date: "07.11.2026".into(),
                    recipient: "Anna Maria Müller".into(),
                    amount: "-52,00 €".into(),
                    paid: String::new(),
                    state: "Storno zu 2026-00042".into(),
                },
            ],
            printed: "Gedruckt am 06.11.2026 von Erika Musterfrau".into(),
            chain_head: "78349658a3302d9c4900702b9a652408d8583f636ab5cb3638e123e976622882".into(),
            chain_head_at: "06.11.2026, 11:30 Uhr".into(),
        }
    }

    #[test]
    fn card_renders_to_pdf() {
        let pdf = card_pdf(&sample()).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        // For a look at the result: OPENPRAX_DOCS_OUT=/some/dir cargo test
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(std::path::Path::new(&dir).join("karteikarte.pdf"), &pdf).unwrap();
        }
        assert!(pdf.len() > 1000);
    }

    #[test]
    fn own_card_pdf_previews() {
        let pdf = card_pdf(&sample()).unwrap();
        let page = preview::render_pdf_page(&pdf, 0, 1000).unwrap();
        assert_eq!(page.page_count, 1);
        assert_eq!(page.height, 1000);
        // Text was drawn: not every pixel is white.
        assert!(page.rgba.chunks(4).any(|p| p[0] < 128));
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            let img = image_dump(&page);
            std::fs::write(
                std::path::Path::new(&dir).join("karteikarte-preview.ppm"),
                img,
            )
            .unwrap();
        }
    }

    /// A PPM image of a preview, for looking at it during development.
    fn image_dump(page: &preview::PageImage) -> Vec<u8> {
        let mut out = format!("P6 {} {} 255\n", page.width, page.height).into_bytes();
        for p in page.rgba.chunks(4) {
            out.extend_from_slice(&p[..3]);
        }
        out
    }

    #[test]
    fn many_entries_flow_over_pages() {
        let mut doc = sample();
        let e = doc.entries[0].clone();
        doc.entries = vec![e; 300];
        let pdf = card_pdf(&doc).unwrap();
        let pages = pdf
            .windows(10)
            .filter(|w| w == b"/Type /Page" || w.starts_with(b"/Type/Page"))
            .count();
        assert!(pages > 3, "{pages}");
    }

    #[test]
    fn recovery_sheet_renders() {
        let pdf = recovery_pdf(&RecoveryDoc {
            practice: "Naturheilpraxis Sonnenblume".into(),
            key: "ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789".into(),
            created: "Erstellt am 06.11.2026".into(),
        })
        .unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(
                std::path::Path::new(&dir).join("notfallschluessel.pdf"),
                &pdf,
            )
            .unwrap();
        }
    }
}
