//! Invoices and cancellations as PDF (P4-08, P4-10; REQ-INV-1 to REQ-INV-3).
//!
//! The document holds every printed text. It is stored with the invoice, so
//! what was printed can be read later without the PDF.

use serde::{Deserialize, Serialize};

use crate::{DocError, world};

/// The practice as printed on letters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LetterHead {
    pub name: String,
    pub owner: String,
    /// "Heilpraktikerin"
    pub profession: String,
    /// "Lindenstraße 1, 12345 Musterstadt"
    pub address: String,
    pub phone: String,
    pub email: String,
    pub tax_number: String,
    /// In groups of four; empty prints no bank details.
    pub iban: String,
    pub bic: String,
    pub bank: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceRow {
    /// "23.12.2026"
    pub day: String,
    pub number: String,
    pub title: String,
    pub by_analogy: bool,
    pub quantity: u32,
    /// "26,00 €"
    pub fee: String,
    /// "19 %" or "frei"; printed only if the invoice mixes rates.
    pub vat: String,
    pub amount: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SumRow {
    pub label: String,
    pub amount: String,
}

/// Everything printed on an invoice. All texts are pre-formatted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)] // what a later version adds is missing in older invoices
pub struct InvoiceDoc {
    pub practice: LetterHead,
    /// "Rechnung 2026-00042"
    pub title: String,
    /// "2026-00042"; on a preview a note that it follows.
    pub number: String,
    pub date: String,
    /// "01.12.2026 bis 20.12.2026"
    pub period: String,
    /// Lines of the address window.
    pub recipient: Vec<String>,
    /// "Anna Müller, geboren am 12.03.1980"
    pub patient: String,
    pub diagnoses: Vec<String>,
    pub intro: String,
    pub lines: Vec<InvoiceRow>,
    /// Codes of the kinds and rates of VAT that occur.
    pub groups: Vec<String>,
    /// Net and tax per rate; empty if everything is exempt.
    pub sums: Vec<SumRow>,
    pub total_label: String,
    pub total: String,
    /// Reasons for the exemption.
    pub notes: Vec<String>,
    /// Empty if nothing is to be paid.
    pub pay_text: String,
    /// The notice of § 286 Abs. 3 BGB.
    pub default_notice: String,
    pub closing: String,
    /// "Rechnung 2026-00042 vom 23.12.2026"; only on a cancellation.
    pub cancels: String,
    /// Text of the QR code for the transfer; empty prints none.
    pub payment_code: String,
    /// A preview, marked across the page.
    pub draft: bool,
}

/// A QR code as a vector image, with the empty border the standard asks for.
/// Empty if there is no text or it is too long.
fn qr_svg(text: &str) -> String {
    use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
    use std::fmt::Write;

    if text.is_empty() {
        return String::new();
    }
    // Level M and at most version 13, as banking apps expect.
    let Ok(code) = QrCode::encode_segments_advanced(
        &[QrSegment::make_bytes(text.as_bytes())],
        QrCodeEcc::Medium,
        Version::MIN,
        Version::new(13),
        None,
        false,
    ) else {
        return String::new();
    };
    let size = code.size() + 8;
    let mut path = String::new();
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                let _ = write!(path, "M{},{}h1v1h-1z", x + 4, y + 4);
            }
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\">\
         <rect width=\"100%\" height=\"100%\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    )
}

#[derive(Serialize)]
struct WithCode<'a, T> {
    #[serde(flatten)]
    doc: &'a T,
    qr: String,
}

const FRAME: &str = include_str!("../templates/_brief.typ");

/// Renders a letter; `code` is the text of the payment code.
pub(crate) fn letter<T: Serialize>(
    template: &str,
    doc: &T,
    code: &str,
) -> Result<Vec<u8>, DocError> {
    let data = serde_json::to_vec(&WithCode {
        doc,
        qr: qr_svg(code),
    })?;
    world::render(&format!("{FRAME}\n{template}"), &data)
}

/// Renders an invoice or cancellation as PDF.
pub fn invoice_pdf(doc: &InvoiceDoc) -> Result<Vec<u8>, DocError> {
    letter(
        include_str!("../templates/rechnung.typ"),
        doc,
        &doc.payment_code,
    )
}

/// A payment reminder. All texts are pre-formatted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderDoc {
    pub practice: LetterHead,
    /// "Zahlungserinnerung zur Rechnung 2026-00042"
    pub title: String,
    pub date: String,
    pub recipient: Vec<String>,
    pub invoice_number: String,
    pub text: Vec<String>,
    /// Invoice amount, payments, costs, interest.
    pub sums: Vec<SumRow>,
    pub total_label: String,
    pub total: String,
    pub pay_text: String,
    pub after: Vec<String>,
    pub payment_code: String,
    pub draft: bool,
}

/// Renders a payment reminder as PDF.
pub fn reminder_pdf(doc: &ReminderDoc) -> Result<Vec<u8>, DocError> {
    letter(
        include_str!("../templates/mahnung.typ"),
        doc,
        &doc.payment_code,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn practice() -> LetterHead {
        LetterHead {
            name: "Naturheilpraxis Sonnenblume".into(),
            owner: "Erika Musterfrau".into(),
            profession: "Heilpraktikerin".into(),
            address: "Lindenstraße 1, 12345 Musterstadt".into(),
            phone: "0761 123456".into(),
            email: "praxis@example.org".into(),
            tax_number: "12/345/67890".into(),
            iban: "DE89 3704 0044 0532 0130 00".into(),
            bic: "COBADEFFXXX".into(),
            bank: "Musterbank".into(),
        }
    }

    const CODE: &str = "BCD\n002\n1\nSCT\n\nNaturheilpraxis Sonnenblume\nDE89370400440532013000\nEUR47.40\n\n\nRechnung 2026-00042";

    pub(crate) fn sample() -> InvoiceDoc {
        let row = |day: &str, number: &str, title: &str, fee: &str| InvoiceRow {
            day: day.into(),
            number: number.into(),
            title: title.into(),
            by_analogy: number == "21.1",
            quantity: 1,
            fee: fee.into(),
            vat: "frei".into(),
            amount: fee.into(),
        };
        InvoiceDoc {
            practice: practice(),
            title: "Rechnung 2026-00042".into(),
            number: "2026-00042".into(),
            date: "23.12.2026".into(),
            period: "01.12.2026 bis 20.12.2026".into(),
            recipient: vec![
                "Anna Maria Müller".into(),
                "Rosenweg 12 a".into(),
                "12345 Musterstadt".into(),
            ],
            patient: "Anna Maria Müller, geboren am 12.03.1980".into(),
            // Markup and code must print literally.
            diagnoses: vec!["M54.5 G Kreuzschmerz *#panic(\"x\")*".into()],
            intro: "Für meine Leistungen berechne ich Ihnen:".into(),
            lines: vec![
                row("01.12.2026", "4", "Eingehende Beratung", "18,50 €"),
                row("20.12.2026", "21.1", "Akupunktur einschließlich Pulsdiagnose", "28,90 €"),
            ],
            groups: vec!["healing".into()],
            sums: vec![],
            total_label: "Rechnungsbetrag".into(),
            total: "47,40 €".into(),
            notes: vec!["Umsatzsteuerfreie Heilbehandlung (§ 4 Nr. 14 Buchst. a UStG)".into()],
            pay_text: "Bitte überweisen Sie 47,40 € bis zum 06.01.2027 und geben Sie dabei „Rechnung 2026-00042“ an.".into(),
            default_notice: "Sie kommen in Verzug, wenn Sie nicht innerhalb von 30 Tagen nach Fälligkeit und Zugang dieser Rechnung zahlen (§ 286 Abs. 3 BGB).".into(),
            closing: "Vielen Dank für Ihr Vertrauen.\nErika Musterfrau".into(),
            cancels: String::new(),
            payment_code: CODE.into(),
            draft: false,
        }
    }

    /// Three kinds of VAT and enough lines for a second page.
    fn mixed() -> InvoiceDoc {
        let mut d = sample();
        let line = d.lines[0].clone();
        for i in 0..40 {
            d.lines.push(InvoiceRow {
                title: format!("Leistung {i} mit einem längeren Text, der in der Spalte umbricht"),
                vat: ["frei", "19 %", "7 %"][i % 3].into(),
                ..line.clone()
            });
        }
        d.groups = vec!["healing".into(), "standard".into(), "reduced".into()];
        d.sums = [
            ("Netto (19 %)", "100,00 €"),
            ("Umsatzsteuer 19 %", "19,00 €"),
        ]
        .map(|(label, amount)| SumRow {
            label: label.into(),
            amount: amount.into(),
        })
        .to_vec();
        d
    }

    fn cancellation() -> InvoiceDoc {
        InvoiceDoc {
            title: "Stornorechnung 2026-00043".into(),
            number: "2026-00043".into(),
            cancels: "Rechnung 2026-00042 vom 23.12.2026".into(),
            total: "-47,40 €".into(),
            pay_text: String::new(),
            payment_code: String::new(),
            intro: String::new(),
            closing: String::new(),
            ..sample()
        }
    }

    pub(crate) fn save(name: &str, pdf: &[u8]) {
        // For a look at the result: OPENPRAX_DOCS_OUT=/some/dir cargo test
        if let Some(dir) = std::env::var_os("OPENPRAX_DOCS_OUT") {
            std::fs::write(std::path::Path::new(&dir).join(name), pdf).unwrap();
        }
    }

    #[test]
    fn invoices_render() {
        let draft = InvoiceDoc {
            draft: true,
            number: "folgt".into(),
            title: "Rechnung (Entwurf)".into(),
            ..sample()
        };
        for (name, doc) in [
            ("Rechnung.pdf", sample()),
            ("Rechnung-gemischt.pdf", mixed()),
            ("Stornorechnung.pdf", cancellation()),
            ("Rechnung-Entwurf.pdf", draft),
            ("Rechnung-leer.pdf", InvoiceDoc::default()),
        ] {
            let pdf = invoice_pdf(&doc).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(pdf.starts_with(b"%PDF-"));
            save(name, &pdf);
        }
    }

    #[test]
    fn reminders_render() {
        let sum = |label: &str, amount: &str| SumRow {
            label: label.into(),
            amount: amount.into(),
        };
        let doc = ReminderDoc {
            practice: practice(),
            title: "Zahlungserinnerung zur Rechnung 2026-00042".into(),
            date: "10.02.2027".into(),
            recipient: sample().recipient,
            invoice_number: "2026-00042".into(),
            text: vec![
                "Guten Tag,".into(),
                "vielleicht ist es untergegangen …".into(),
            ],
            sums: vec![
                sum("Rechnung 2026-00042 vom 23.12.2026", "47,40 €"),
                sum("Bezahlt", "-20,00 €"),
            ],
            total_label: "Offener Betrag".into(),
            total: "27,40 €".into(),
            pay_text: "Bitte überweisen Sie 27,40 € bis zum 24.02.2027.".into(),
            after: vec!["Haben Sie schon gezahlt? Dann ist dieses Schreiben hinfällig.".into()],
            payment_code: CODE.into(),
            draft: false,
        };
        save("Zahlungserinnerung.pdf", &reminder_pdf(&doc).unwrap());
        reminder_pdf(&ReminderDoc::default()).unwrap();
    }

    /// Reads the code back from the finished page, as a banking app would.
    #[test]
    fn the_payment_code_can_be_read_from_the_page() {
        let read = |doc: &InvoiceDoc| {
            let page =
                crate::preview::render_pdf_page(&invoice_pdf(doc).unwrap(), 0, 1800).unwrap();
            let (w, h) = (page.width as usize, page.height as usize);
            let mut image = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
                page.rgba[(y * w + x) * 4]
            });
            image
                .detect_grids()
                .iter()
                .map(|g| g.decode().unwrap().1)
                .collect::<Vec<_>>()
        };
        assert_eq!(read(&sample()), [CODE]);
        assert_eq!(read(&cancellation()), [""; 0]);
    }

    #[test]
    fn no_code_for_a_text_that_does_not_fit() {
        assert_eq!(qr_svg(""), "");
        assert_eq!(qr_svg(&"x".repeat(400)), "");
        assert!(qr_svg(&"x".repeat(331)).starts_with("<svg"));
    }

    #[test]
    fn the_stored_document_can_be_read_again() {
        let doc = mixed();
        let json = serde_json::to_string(&doc).unwrap();
        assert_eq!(serde_json::from_str::<InvoiceDoc>(&json).unwrap(), doc);
    }
}
