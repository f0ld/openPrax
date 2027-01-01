//! Reads e-invoices in the two syntaxes of EN 16931, which every business in
//! Germany must be able to receive: UBL 2.1 and UN/CEFACT CII (XRechnung,
//! ZUGFeRD from version 2, Factur-X). REQ-ACC-3.
//!
//! Only what a booking and a readable view need. The invoice is not checked
//! against the rules of the standard; that it adds up is checked, because its
//! amounts are proposed for a booking. What cannot be read for certain is an
//! error or named, never guessed.
//!
//! The files come from strangers: no DTD, no entities of their own, limits for
//! size, depth and number of elements (threat T63). Text is cut to length and
//! freed of invisible characters (T73).

use jiff::civil::Date;
use openprax_docs::pdf_files::embedded_xml;
use openprax_docs::pdf_text::pdf_lines;
use openprax_domain::Cents;
use openprax_domain::booking::{VAT_RATES, vat_fits};
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::camt::{amount, day};

const MAX_BYTES: usize = 50 * 1024 * 1024;
const MAX_DEPTH: usize = 40;
const MAX_ELEMENTS: usize = 1_000_000;
/// In characters. Attached files are passed over.
const MAX_TEXT: usize = 5_000;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EInvoiceError {
    #[error("Das ist keine E-Rechnung.")]
    NotEInvoice,
    #[error(
        "Das ist eine E-Rechnung im alten Format ZUGFeRD 1. openPrax kann sie aufbewahren, aber \
         nicht lesen."
    )]
    OldVersion,
    #[error("Die E-Rechnung lässt sich nicht lesen: {0}")]
    Damaged(String),
    #[error("Die E-Rechnung ist zu groß.")]
    TooLarge,
}

fn damaged(what: impl Into<String>) -> EInvoiceError {
    EInvoiceError::Damaged(what.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Ubl,
    Cii,
}

/// What kind of document it is, from the code of UNTDID 1001.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Invoice,
    /// The seller gives money back.
    CreditNote,
    /// Written by the customer („Gutschrift“, § 14 Abs. 2 UStG): for the
    /// seller it is income.
    SelfBilled,
    Other,
}

/// The tax of one rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxPart {
    /// Code of EN 16931, such as `S` for taxed and `E` for exempt.
    pub category: String,
    /// In hundredths of a percent.
    pub rate: u32,
    pub net: Cents,
    pub tax: Cents,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemLine {
    pub name: String,
    /// `None` if it is missing or no amount in cents.
    pub net: Option<Cents>,
}

/// A proposal for one line of a booking: positive if the practice pays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proposal {
    pub vat_percent: u8,
    pub gross: Cents,
    pub vat: Cents,
}

/// What the pages of a PDF say about the invoice inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picture {
    ShowsTotal,
    /// The total is something else, or the pages have no readable text.
    TotalNotFound,
}

/// Shown when it is [`Picture::TotalNotFound`] (REQ-ACC-3, T64).
pub const PICTURE_WARNING: &str = "Auf den Seiten der PDF-Datei steht der Gesamtbetrag der \
    E-Rechnung nicht. Es gelten die Daten der E-Rechnung. Bitte beides vergleichen und im Zweifel \
    beim Aussteller nachfragen.";

/// An invoice as its sender wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EInvoice {
    pub syntax: Syntax,
    pub kind: DocumentKind,
    pub number: String,
    pub issued_on: Date,
    pub due_on: Option<Date>,
    pub delivered_on: Option<Date>,
    pub seller: String,
    pub buyer: String,
    /// Code of ISO 4217. All amounts are in it.
    pub currency: String,
    pub net: Cents,
    pub vat: Cents,
    pub gross: Cents,
    /// Paid in advance.
    pub prepaid: Cents,
    /// Still to be paid.
    pub payable: Cents,
    pub taxes: Vec<TaxPart>,
    pub lines: Vec<ItemLine>,
    pub iban: String,
    /// What to write in the transfer.
    pub payment_reference: String,
    pub notes: String,
    /// `None` if the file is no PDF.
    pub picture: Option<Picture>,
}

impl EInvoice {
    /// The lines of a booking, one for each rate.
    ///
    /// # Errors
    ///
    /// Says why the amounts have to be entered by hand.
    pub fn proposal(&self) -> Result<Vec<Proposal>, String> {
        let no = |message: &str| Err(message.to_owned());
        if self.currency != "EUR" {
            return Err(format!(
                "Die Rechnung ist in {}. Gebucht wird, was in Euro abgebucht wurde.",
                self.currency
            ));
        }
        let sign = match self.kind {
            DocumentKind::Invoice => 1,
            // Which way a negative credit note goes is not certain.
            DocumentKind::CreditNote if self.gross > Cents::ZERO => -1,
            DocumentKind::SelfBilled => {
                return no(
                    "Diese Abrechnung hat der Kunde geschrieben. Für den Verkäufer ist sie \
                           eine Einnahme.",
                );
            }
            _ => return no("Bei dieser Art von Dokument bitte die Beträge selbst eintragen."),
        };
        let sum = |of: fn(&TaxPart) -> Cents| {
            self.taxes
                .iter()
                .try_fold(Cents::ZERO, |s, t| s.checked_add(of(t)))
        };
        if self.taxes.is_empty() {
            return no("Der Rechnung fehlt die Aufteilung nach Steuersätzen.");
        }
        if self.net.checked_add(self.vat) != Some(self.gross)
            || sum(|t| t.net) != Some(self.net)
            || sum(|t| t.tax) != Some(self.vat)
        {
            return no(
                "Die Summen dieser Rechnung passen nicht zusammen. Bitte beim Aussteller \
                       nachfragen.",
            );
        }
        if self.prepaid != Cents::ZERO || self.payable != self.gross {
            return no(
                "Zu zahlen ist ein anderer Betrag als die Summe der Rechnung, zum Beispiel \
                       wegen einer Anzahlung.",
            );
        }
        let mut parts: Vec<Proposal> = Vec::new();
        for t in &self.taxes {
            match t.category.as_str() {
                "S" | "Z" | "E" | "O" => {}
                "AE" | "K" => {
                    return no(
                        "Bei dieser Rechnung schuldet die Praxis die Umsatzsteuer (§ 13b, \
                               § 1a UStG). Das berechnet openPrax nicht. Bitte mit der \
                               Steuerberatung klären.",
                    );
                }
                _ => return no("Diese Rechnung enthält eine Steuer, die openPrax nicht kennt."),
            }
            let rate = VAT_RATES
                .into_iter()
                .find(|p| u32::from(*p) * 100 == t.rate);
            let gross = t.net + t.tax;
            let Some(vat_percent) = rate.filter(|p| vat_fits(gross, *p, t.tax)) else {
                return no(
                    "Ein Steuersatz dieser Rechnung ist in Deutschland nicht üblich oder \
                           passt nicht zum Betrag. Ausländische Steuer lässt sich nicht als \
                           Vorsteuer abziehen.",
                );
            };
            let part = Proposal {
                vat_percent,
                gross: Cents(gross.0 * sign),
                vat: Cents(t.tax.0 * sign),
            };
            match parts.iter_mut().find(|p| p.vat_percent == vat_percent) {
                Some(p) => {
                    p.gross = p.gross + part.gross;
                    p.vat = p.vat + part.vat;
                }
                None => parts.push(part),
            }
        }
        parts.retain(|p| p.gross != Cents::ZERO);
        if parts.is_empty() {
            return no("Auf dieser Rechnung ist nichts zu zahlen.");
        }
        Ok(parts)
    }
}

/// Whether the file calls itself an e-invoice or has one inside, readable or
/// not.
#[must_use]
pub fn is_einvoice(bytes: &[u8]) -> bool {
    let read = if is_pdf(bytes) {
        inside_pdf(bytes)
    } else {
        read_xml(bytes)
    };
    !matches!(read, Err(EInvoiceError::NotEInvoice))
}

/// Reads an XML file, or the one inside a PDF (ZUGFeRD, Factur-X). There the
/// XML is the invoice and the pages are a picture of it (BMF, question 12a of
/// the FAQ); whether they show its total is in [`EInvoice::picture`].
pub fn read_einvoice(bytes: &[u8]) -> Result<EInvoice, EInvoiceError> {
    if !is_pdf(bytes) {
        return read_xml(bytes);
    }
    let mut invoice = inside_pdf(bytes)?;
    // Pages that cannot be read show nothing.
    let shown = pdf_lines(bytes).is_ok_and(|lines| {
        let mut lines = lines.iter().map(|l| l.text.as_str());
        lines.any(|text| shows(text, invoice.gross))
    });
    invoice.picture = Some(if shown {
        Picture::ShowsTotal
    } else {
        Picture::TotalNotFound
    });
    Ok(invoice)
}

fn is_pdf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"%PDF-")
}

/// The names that the standards prescribe for the file.
const EMBEDDED_NAMES: [&str; 3] = ["factur-x.xml", "zugferd-invoice.xml", "xrechnung.xml"];

fn inside_pdf(bytes: &[u8]) -> Result<EInvoice, EInvoiceError> {
    // A PDF that cannot be opened is kept as what it is: a file.
    let files = embedded_xml(bytes, MAX_BYTES).map_err(|_| EInvoiceError::NotEInvoice)?;
    let mut named = None;
    let mut others = Vec::new();
    for file in files {
        let standard = EMBEDDED_NAMES.contains(&file.name.to_lowercase().as_str());
        let read = match &file.data {
            Some(xml) => read_xml(xml),
            None if standard => Err(damaged("Die Daten in der PDF-Datei sind beschädigt.")),
            None => continue,
        };
        match read {
            Err(EInvoiceError::NotEInvoice) => {}
            read if standard && named.is_none() => named = Some(read),
            read if standard => {
                if named.as_ref() != Some(&read) {
                    return Err(damaged("In der PDF-Datei stecken mehrere Rechnungen."));
                }
            }
            read => others.push(read),
        }
    }
    if let Some(read) = named {
        return read;
    }
    others.dedup();
    match others.len() {
        0 => Err(EInvoiceError::NotEInvoice),
        1 => others.remove(0),
        _ => Err(damaged("In der PDF-Datei stecken mehrere Rechnungen.")),
    }
}

/// Whether a line of a page contains the amount, as people write it.
fn shows(line: &str, amount: Cents) -> bool {
    let abs = amount.0.unsigned_abs();
    let (euros, cents) = ((abs / 100).to_string(), format!("{:02}", abs % 100));
    let grouped = |separator: &str| {
        let mut out = String::new();
        for (i, digit) in euros.chars().enumerate() {
            if i > 0 && (euros.len() - i).is_multiple_of(3) {
                out.push_str(separator);
            }
            out.push(digit);
        }
        out
    };
    let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    ["", ".", ",", " ", "\u{a0}", "\u{202f}", "'", "\u{2019}"]
        .iter()
        .flat_map(|group| [",", "."].map(|point| (group, point)))
        .filter(|(group, point)| **group != *point)
        .any(|(group, point)| {
            let wanted = format!("{}{point}{cents}", grouped(group));
            line.match_indices(&wanted).any(|(at, _)| {
                // Not the end or the beginning of a longer number.
                let mut before = line[..at].chars().rev();
                let previous = before.next();
                let continued = matches!(previous, Some('.' | ',' | '\'' | '\u{2019}'))
                    && is_digit(before.next());
                let after = line[at + wanted.len()..].chars().next();
                !(is_digit(previous) || continued || is_digit(after))
            })
        })
}

/// The amounts and texts found so far.
#[derive(Default)]
struct Found {
    /// By the name of the document in UBL.
    is_credit_note: bool,
    type_code: Option<String>,
    number: Option<String>,
    issued_on: Option<Date>,
    due_on: Option<Date>,
    delivered_on: Option<Date>,
    seller: Option<String>,
    /// Used if there is no other.
    trade_name: Option<String>,
    buyer: Option<String>,
    currency: Option<String>,
    net: Option<Cents>,
    /// With the currency: a second one is in that of the tax office.
    vat: Vec<(Option<String>, Cents)>,
    gross: Option<Cents>,
    prepaid: Option<Cents>,
    payable: Option<Cents>,
    taxes: Vec<FoundTax>,
    lines: Vec<ItemLine>,
    iban: Option<String>,
    payment_reference: Option<String>,
    notes: String,
    /// Of all amounts but `vat`.
    currencies: Vec<String>,
}

#[derive(Default)]
struct FoundTax {
    category: Option<String>,
    rate: Option<u32>,
    net: Option<Cents>,
    tax: Option<Cents>,
    /// Version 4 of XRechnung repeats the parts in the currency of the tax
    /// office.
    currency: Option<String>,
}

impl FoundTax {
    fn amount(&mut self, v: &Value<'_>) -> Result<Cents, EInvoiceError> {
        if let Some(c) = v.attribute {
            once(&mut self.currency, c.to_owned())?;
        }
        v.cents()
    }
}

/// The value of an element without children.
struct Value<'a> {
    text: &'a str,
    /// `currencyID` of an amount or `format` of a date.
    attribute: Option<&'a str>,
}

/// Two different answers to the same question are no answer.
fn once<T: PartialEq>(slot: &mut Option<T>, value: T) -> Result<(), EInvoiceError> {
    match slot {
        Some(old) if *old != value => Err(damaged("Eine Angabe steht zweimal darin.")),
        _ => {
            *slot = Some(value);
            Ok(())
        }
    }
}

impl Value<'_> {
    fn text(&self) -> String {
        self.text.to_owned()
    }

    fn cents(&self) -> Result<Cents, EInvoiceError> {
        let (sign, digits) = match self.text.strip_prefix('-') {
            Some(digits) => (-1, digits),
            None => (1, self.text),
        };
        amount(digits)
            .map(|c| Cents(c.0 * sign))
            .ok_or_else(|| damaged(format!("„{}“ ist kein Betrag.", self.short())))
    }

    /// An amount in the currency of the invoice.
    fn money(&self, currencies: &mut Vec<String>) -> Result<Cents, EInvoiceError> {
        if let Some(c) = self.attribute
            && currencies.iter().all(|known| known != c)
        {
            currencies.push(c.to_owned());
        }
        self.cents()
    }

    /// `19` or `19.00` as 1900.
    fn rate(&self) -> Result<u32, EInvoiceError> {
        self.cents()
            .ok()
            .and_then(|c| u32::try_from(c.0).ok())
            .ok_or_else(|| damaged(format!("„{}“ ist kein Steuersatz.", self.short())))
    }

    /// `2026-12-24`, or `20261224` with the format 102.
    fn day(&self) -> Result<Date, EInvoiceError> {
        let compact = || {
            let all = self.text.len() == 8 && self.text.bytes().all(|b| b.is_ascii_digit());
            let known = matches!(self.attribute, None | Some("102"));
            (all && known).then(|| Date::strptime("%Y%m%d", self.text).ok())?
        };
        day(self.text)
            .or_else(compact)
            .ok_or_else(|| damaged(format!("„{}“ ist kein Datum.", self.short())))
    }

    fn short(&self) -> String {
        self.text.chars().take(30).collect()
    }
}

/// Characters that are not seen but change what is read, such as those that
/// turn the direction of the text.
fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// On one line and without invisible characters.
fn tidy(content: &str) -> String {
    let words: String = content
        .chars()
        .filter(|c| c.is_whitespace() || !is_invisible(*c))
        .collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn attribute(e: &BytesStart<'_>) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| matches!(a.key.as_ref(), "currencyID" | "format"))
        .and_then(|a| {
            a.normalized_value(XmlVersion::Implicit1_0)
                .ok()
                .map(Into::into)
        })
}

fn root(name: &str) -> Result<Syntax, EInvoiceError> {
    match name {
        "Invoice" | "CreditNote" => Ok(Syntax::Ubl),
        "CrossIndustryInvoice" => Ok(Syntax::Cii),
        "CrossIndustryDocument" => Err(EInvoiceError::OldVersion),
        _ => Err(EInvoiceError::NotEInvoice),
    }
}

fn read_xml(bytes: &[u8]) -> Result<EInvoice, EInvoiceError> {
    if bytes.len() > MAX_BYTES {
        return Err(EInvoiceError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| EInvoiceError::NotEInvoice)?;
    let mut reader = Reader::from_str(text.trim_start_matches('\u{feff}').trim_start());
    let mut path: Vec<String> = Vec::new();
    let mut content = String::new();
    let mut length = 0;
    let mut about: Option<String> = None;
    // Only an element without children has a value: „1<x/>00“ has none.
    let mut leaf = false;
    let mut syntax = None;
    let mut has_dtd = false;
    let mut elements = 0;
    let mut found = Found::default();
    loop {
        let event = reader.read_event().map_err(|e| {
            if syntax.is_some() {
                damaged(e.to_string())
            } else {
                EInvoiceError::NotEInvoice
            }
        })?;
        let mut push = |text: &str| {
            for c in text.chars().take(MAX_TEXT - length) {
                content.push(c);
                length += 1;
            }
        };
        elements += usize::from(matches!(event, Event::Start(_) | Event::Empty(_)));
        if elements > MAX_ELEMENTS {
            return Err(EInvoiceError::TooLarge);
        }
        match event {
            Event::DocType(_) => has_dtd = true,
            Event::Start(e) => {
                if path.len() >= MAX_DEPTH {
                    return Err(damaged("Sie ist zu tief verschachtelt."));
                }
                let name = e.local_name().as_ref().to_owned();
                if path.is_empty() {
                    if syntax.is_some() {
                        return Err(damaged("Sie enthält mehrere Dokumente."));
                    }
                    syntax = Some(root(&name)?);
                    found.is_credit_note = name == "CreditNote";
                    if has_dtd {
                        return Err(damaged("Sie enthält eine Dokumentdefinition (DTD)."));
                    }
                }
                path.push(name);
                open(&path, &mut found);
                about = attribute(&e);
                leaf = true;
                content.clear();
                length = 0;
            }
            Event::Empty(_) => leaf = false,
            Event::Text(t) => push(&t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => push(&t),
            Event::GeneralRef(r) => match r.as_ref() {
                "amp" => push("&"),
                "lt" => push("<"),
                "gt" => push(">"),
                "quot" => push("\""),
                "apos" => push("'"),
                _ => match r.resolve_char_ref() {
                    Ok(Some(c)) => push(c.encode_utf8(&mut [0; 4])),
                    _ => return Err(damaged("Sie enthält eine unbekannte Abkürzung (Entity).")),
                },
            },
            Event::End(_) => {
                let text = tidy(&content);
                if leaf && !text.is_empty() {
                    let inside: Vec<&str> = path.iter().skip(1).map(String::as_str).collect();
                    let value = Value {
                        text: &text,
                        attribute: about.as_deref(),
                    };
                    match syntax {
                        Some(Syntax::Ubl) => ubl(&mut found, &inside, &value)?,
                        _ => cii(&mut found, &inside, &value)?,
                    }
                }
                path.pop();
                leaf = false;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !path.is_empty() {
        return Err(damaged("Das Ende der Datei fehlt."));
    }
    finish(syntax.ok_or(EInvoiceError::NotEInvoice)?, found)
}

/// Begins what can occur several times.
fn open(path: &[String], found: &mut Found) {
    let inside: Vec<&str> = path.iter().skip(1).map(String::as_str).collect();
    match inside.as_slice() {
        ["TaxTotal", "TaxSubtotal"]
        | [
            "SupplyChainTradeTransaction",
            "ApplicableHeaderTradeSettlement",
            "ApplicableTradeTax",
        ] => found.taxes.push(FoundTax::default()),
        ["InvoiceLine" | "CreditNoteLine"]
        | [
            "SupplyChainTradeTransaction",
            "IncludedSupplyChainTradeLineItem",
        ] => found.lines.push(ItemLine {
            name: String::new(),
            net: None,
        }),
        _ => {}
    }
}

fn note(found: &mut Found, text: &str) {
    if !found.notes.is_empty() {
        found.notes.push('\n');
    }
    let left = MAX_TEXT.saturating_sub(found.notes.chars().count());
    found.notes.extend(text.chars().take(left));
}

/// Takes over a value of UBL; `path` starts below the root.
fn ubl(f: &mut Found, path: &[&str], v: &Value<'_>) -> Result<(), EInvoiceError> {
    match path {
        ["ID"] => once(&mut f.number, v.text()),
        ["IssueDate"] => once(&mut f.issued_on, v.day()?),
        ["DueDate"] | ["PaymentMeans", "PaymentDueDate"] => once(&mut f.due_on, v.day()?),
        ["InvoiceTypeCode" | "CreditNoteTypeCode"] => once(&mut f.type_code, v.text()),
        ["DocumentCurrencyCode"] => once(&mut f.currency, v.text()),
        ["Note"] => {
            note(f, v.text);
            Ok(())
        }
        [
            "AccountingSupplierParty",
            "Party",
            "PartyLegalEntity",
            "RegistrationName",
        ] => once(&mut f.seller, v.text()),
        ["AccountingSupplierParty", "Party", "PartyName", "Name"] => {
            once(&mut f.trade_name, v.text())
        }
        [
            "AccountingCustomerParty",
            "Party",
            "PartyLegalEntity",
            "RegistrationName",
        ] => once(&mut f.buyer, v.text()),
        ["Delivery", "ActualDeliveryDate"] => once(&mut f.delivered_on, v.day()?),
        // A bill can name several accounts: the first is shown.
        ["PaymentMeans", "PayeeFinancialAccount", "ID"] => {
            f.iban.get_or_insert_with(|| v.text());
            Ok(())
        }
        ["PaymentMeans", "PaymentID"] => {
            f.payment_reference.get_or_insert_with(|| v.text());
            Ok(())
        }
        ["TaxTotal", "TaxAmount"] => {
            f.vat.push((v.attribute.map(Into::into), v.cents()?));
            Ok(())
        }
        ["TaxTotal", "TaxSubtotal", rest @ ..] => ubl_tax(f, rest, v),
        ["LegalMonetaryTotal", field] => {
            let slot = match *field {
                "TaxExclusiveAmount" => &mut f.net,
                "TaxInclusiveAmount" => &mut f.gross,
                "PrepaidAmount" => &mut f.prepaid,
                "PayableAmount" => &mut f.payable,
                _ => return Ok(()),
            };
            once(slot, v.money(&mut f.currencies)?)
        }
        ["InvoiceLine" | "CreditNoteLine", rest @ ..] => {
            if let Some(line) = f.lines.last_mut() {
                match rest {
                    ["LineExtensionAmount"] => line.net = v.cents().ok(),
                    ["Item", "Name"] => line.name = v.text(),
                    _ => {}
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn ubl_tax(f: &mut Found, path: &[&str], v: &Value<'_>) -> Result<(), EInvoiceError> {
    let Some(tax) = f.taxes.last_mut() else {
        return Ok(());
    };
    match path {
        ["TaxableAmount"] => {
            let net = tax.amount(v)?;
            once(&mut tax.net, net)
        }
        ["TaxAmount"] => {
            let amount = tax.amount(v)?;
            once(&mut tax.tax, amount)
        }
        ["TaxCategory", "ID"] => once(&mut tax.category, v.text()),
        ["TaxCategory", "Percent"] => once(&mut tax.rate, v.rate()?),
        _ => Ok(()),
    }
}

/// Takes over a value of CII; `path` starts below the root.
fn cii(f: &mut Found, path: &[&str], v: &Value<'_>) -> Result<(), EInvoiceError> {
    match path {
        ["ExchangedDocument", rest @ ..] => match rest {
            ["ID"] => once(&mut f.number, v.text()),
            ["TypeCode"] => once(&mut f.type_code, v.text()),
            ["IssueDateTime", "DateTimeString"] => once(&mut f.issued_on, v.day()?),
            ["IncludedNote", "Content"] => {
                note(f, v.text);
                Ok(())
            }
            _ => Ok(()),
        },
        ["SupplyChainTradeTransaction", part, rest @ ..] => match (*part, rest) {
            ("IncludedSupplyChainTradeLineItem", rest) => {
                if let Some(line) = f.lines.last_mut() {
                    cii_line(line, rest, v);
                }
                Ok(())
            }
            ("ApplicableHeaderTradeAgreement", ["SellerTradeParty", "Name"]) => {
                once(&mut f.seller, v.text())
            }
            ("ApplicableHeaderTradeAgreement", ["BuyerTradeParty", "Name"]) => {
                once(&mut f.buyer, v.text())
            }
            (
                "ApplicableHeaderTradeDelivery",
                [
                    "ActualDeliverySupplyChainEvent",
                    "OccurrenceDateTime",
                    "DateTimeString",
                ],
            ) => once(&mut f.delivered_on, v.day()?),
            ("ApplicableHeaderTradeSettlement", rest) => cii_settlement(f, rest, v),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

fn cii_line(line: &mut ItemLine, path: &[&str], v: &Value<'_>) {
    match path {
        ["SpecifiedTradeProduct", "Name"] => line.name = v.text(),
        [
            "SpecifiedLineTradeSettlement",
            "SpecifiedTradeSettlementLineMonetarySummation",
            "LineTotalAmount",
        ] => line.net = v.cents().ok(),
        _ => {}
    }
}

fn cii_settlement(f: &mut Found, path: &[&str], v: &Value<'_>) -> Result<(), EInvoiceError> {
    match path {
        ["InvoiceCurrencyCode"] => once(&mut f.currency, v.text()),
        ["PaymentReference"] => once(&mut f.payment_reference, v.text()),
        [
            "SpecifiedTradeSettlementPaymentMeans",
            "PayeePartyCreditorFinancialAccount",
            "IBANID",
        ] => {
            f.iban.get_or_insert_with(|| v.text());
            Ok(())
        }
        [
            "SpecifiedTradePaymentTerms",
            "DueDateDateTime",
            "DateTimeString",
        ] => {
            // One for each instalment: the first is the next to pay.
            let day = v.day()?;
            f.due_on = Some(f.due_on.map_or(day, |d| d.min(day)));
            Ok(())
        }
        ["ApplicableTradeTax", field] => {
            let Some(tax) = f.taxes.last_mut() else {
                return Ok(());
            };
            match *field {
                "BasisAmount" => {
                    let net = tax.amount(v)?;
                    once(&mut tax.net, net)
                }
                "CalculatedAmount" => {
                    let amount = tax.amount(v)?;
                    once(&mut tax.tax, amount)
                }
                "CategoryCode" => once(&mut tax.category, v.text()),
                "RateApplicablePercent" => once(&mut tax.rate, v.rate()?),
                _ => Ok(()),
            }
        }
        ["SpecifiedTradeSettlementHeaderMonetarySummation", field] => {
            let slot = match *field {
                "TaxTotalAmount" => {
                    f.vat.push((v.attribute.map(Into::into), v.cents()?));
                    return Ok(());
                }
                "TaxBasisTotalAmount" => &mut f.net,
                "GrandTotalAmount" => &mut f.gross,
                "TotalPrepaidAmount" => &mut f.prepaid,
                "DuePayableAmount" => &mut f.payable,
                _ => return Ok(()),
            };
            once(slot, v.money(&mut f.currencies)?)
        }
        _ => Ok(()),
    }
}

/// Codes of UNTDID 1001 that EN 16931 allows. 751 is a help for bookkeeping in
/// ZUGFeRD and no invoice.
fn kind(code: &str) -> DocumentKind {
    match code {
        "326" | "380" | "384" | "386" | "393" | "394" | "395" | "623" | "780" | "875" | "876"
        | "877" => DocumentKind::Invoice,
        "81" | "83" | "381" | "396" | "532" => DocumentKind::CreditNote,
        "261" | "389" | "527" => DocumentKind::SelfBilled,
        _ => DocumentKind::Other,
    }
}

/// Everything that every invoice must say is there.
fn finish(syntax: Syntax, f: Found) -> Result<EInvoice, EInvoiceError> {
    let missing = |what: &str| damaged(format!("{what} fehlt."));
    let currency = f.currency.ok_or_else(|| missing("Die Währung"))?;
    if f.currencies.iter().any(|c| *c != currency) {
        return Err(damaged("Die Beträge haben verschiedene Währungen."));
    }
    let mut vat = None;
    for (of, cents) in f.vat {
        if of.is_none_or(|c| c == currency) {
            once(&mut vat, cents)?;
        }
    }
    let gross = f.gross.ok_or_else(|| missing("Der Gesamtbetrag"))?;
    let taxes = f
        .taxes
        .into_iter()
        .filter(|t| t.currency.as_ref().is_none_or(|c| *c == currency))
        .map(|t| {
            Ok(TaxPart {
                // Without VAT at all (code O) there is no rate.
                rate: t.rate.unwrap_or(0),
                category: t.category.ok_or_else(|| missing("Die Art einer Steuer"))?,
                net: t
                    .net
                    .ok_or_else(|| missing("Der Nettobetrag einer Steuer"))?,
                tax: t.tax.ok_or_else(|| missing("Der Betrag einer Steuer"))?,
            })
        })
        .collect::<Result<_, _>>()?;
    let kind = match (kind(f.type_code.as_deref().unwrap_or("")), f.is_credit_note) {
        // Named a credit note, but with the code of an invoice.
        (DocumentKind::Invoice, true) => DocumentKind::Other,
        (kind, _) => kind,
    };
    Ok(EInvoice {
        syntax,
        kind,
        number: f.number.ok_or_else(|| missing("Die Rechnungsnummer"))?,
        issued_on: f.issued_on.ok_or_else(|| missing("Das Rechnungsdatum"))?,
        due_on: f.due_on,
        delivered_on: f.delivered_on,
        seller: f
            .seller
            .or(f.trade_name)
            .ok_or_else(|| missing("Der Name des Ausstellers"))?,
        buyer: f.buyer.unwrap_or_default(),
        currency,
        net: f.net.ok_or_else(|| missing("Der Nettobetrag"))?,
        vat: vat.unwrap_or(Cents::ZERO),
        gross,
        prepaid: f.prepaid.unwrap_or(Cents::ZERO),
        payable: f.payable.unwrap_or(gross),
        taxes,
        lines: f.lines,
        iban: f.iban.unwrap_or_default(),
        payment_reference: f.payment_reference.unwrap_or_default(),
        notes: f.notes,
        picture: None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fmt::Write as _;

    use jiff::civil::date;

    use super::*;

    const UBL: &str = include_str!("../tests/fixtures/einvoice/ubl-invoice.xml");
    const CREDIT: &str = include_str!("../tests/fixtures/einvoice/ubl-credit-note.xml");
    const CII: &str = include_str!("../tests/fixtures/einvoice/cii-invoice.xml");

    fn read(xml: &str) -> Result<EInvoice, EInvoiceError> {
        read_einvoice(xml.as_bytes())
    }

    /// The same file with one place changed.
    #[track_caller]
    fn with(xml: &str, from: &str, to: &str) -> String {
        assert!(xml.contains(from), "{from}");
        xml.replacen(from, to, 1)
    }

    #[track_caller]
    fn is_damaged(xml: &str, because: &str) {
        match read(xml) {
            Err(EInvoiceError::Damaged(what)) => assert!(what.contains(because), "{what}"),
            other => panic!("{other:?}"),
        }
    }

    /// REQ-ACC-3: payee, date, amount and tax, from both syntaxes.
    #[test]
    fn req_acc_3_an_invoice_in_ubl() {
        let i = read(UBL).unwrap();
        assert_eq!((i.syntax, i.kind), (Syntax::Ubl, DocumentKind::Invoice));
        assert_eq!(i.number, "2026-4711");
        assert_eq!(i.seller, "Musterversand & Söhne GmbH");
        assert_eq!(i.buyer, "Erika Mustermann");
        assert_eq!(i.issued_on, date(2026, 5, 4));
        assert_eq!(i.due_on, Some(date(2026, 5, 18)));
        assert_eq!(i.delivered_on, Some(date(2026, 5, 2)));
        assert_eq!(
            (i.net, i.vat, i.gross),
            (Cents(12_000), Cents(2_040), Cents(14_040))
        );
        assert_eq!((i.prepaid, i.payable), (Cents::ZERO, Cents(14_040)));
        assert_eq!(i.iban, "DE02120300000000202051");
        assert_eq!(i.payment_reference, "RG 2026-4711");
        assert_eq!(i.notes, "Vielen Dank für Ihre Bestellung.");
        assert_eq!(i.lines.len(), 2);
        assert_eq!(
            i.lines[1],
            ItemLine {
                name: "Fachbuch".into(),
                net: Some(Cents(2_000))
            }
        );
        let part = |vat_percent, gross, vat| Proposal {
            vat_percent,
            gross: Cents(gross),
            vat: Cents(vat),
        };
        assert_eq!(
            i.proposal().unwrap(),
            [part(19, 11_900, 1_900), part(7, 2_140, 140)]
        );
    }

    #[test]
    fn req_acc_3_an_invoice_in_cii() {
        let i = read(CII).unwrap();
        assert_eq!((i.syntax, i.kind), (Syntax::Cii, DocumentKind::Invoice));
        assert_eq!(i.number, "L-2026/088");
        assert_eq!(
            (i.seller.as_str(), i.buyer.as_str()),
            ("Labor Beispiel GbR", "Erika Mustermann")
        );
        assert_eq!(i.issued_on, date(2026, 5, 6));
        assert_eq!(i.due_on, Some(date(2026, 5, 20)));
        assert_eq!(i.delivered_on, Some(date(2026, 4, 30)));
        assert_eq!(
            (i.net, i.vat, i.gross),
            (Cents(26_250), Cents(238), Cents(26_488))
        );
        assert_eq!(i.iban, "DE02120300000000202051");
        assert_eq!(
            (i.payment_reference.as_str(), i.notes.as_str()),
            ("L-2026/088", "Laborleistungen im April")
        );
        // The tax of a line is no part of the total.
        assert_eq!((i.lines.len(), i.taxes.len()), (2, 2));
        let p = i.proposal().unwrap();
        assert_eq!((p[0].vat_percent, p[0].gross), (0, Cents(25_000)));
        assert_eq!(
            (p[1].vat_percent, p[1].gross, p[1].vat),
            (19, Cents(1_488), Cents(238))
        );
    }

    #[test]
    fn a_credit_note_brings_money_back() {
        let i = read(CREDIT).unwrap();
        assert_eq!((i.kind, i.gross), (DocumentKind::CreditNote, Cents(1_190)));
        let p = i.proposal().unwrap();
        assert_eq!((p[0].gross, p[0].vat), (Cents(-1_190), Cents(-190)));
        // The name says one thing, the code another.
        let odd = with(CREDIT, ">381<", ">380<");
        assert!(read(&odd).unwrap().proposal().is_err());
        // Minus and credit note: which way?
        let minus = CREDIT
            .replace(">10.00<", ">-10.00<")
            .replace(">1.90<", ">-1.90<")
            .replace(">11.90<", ">-11.90<");
        assert!(read(&minus).unwrap().proposal().is_err());
        // As an invoice with a minus it is certain.
        let cii = with(CII, ">380<", ">384<")
            .replace(">250.00<", ">-250.00<")
            .replace(">12.50<", ">-12.50<")
            .replace(">2.38<", ">-2.38<")
            .replace(">262.50<", ">-262.50<")
            .replace(">264.88<", ">-264.88<");
        assert_eq!(
            read(&cii).unwrap().proposal().unwrap()[0].gross,
            Cents(-25_000)
        );
    }

    /// REQ-ACC-16: named, and no figure.
    #[test]
    fn what_is_not_certain_gives_no_proposal() {
        #[track_caller]
        fn no(xml: &str, because: &str) {
            let e = read(xml).unwrap().proposal().unwrap_err();
            assert!(e.contains(because), "{e}");
        }
        no(&UBL.replace("EUR", "CHF"), "in CHF");
        no(&with(UBL, ">380<", ">389<"), "der Kunde geschrieben");
        no(&with(CII, ">380<", ">751<"), "Art von Dokument");
        no(&with(UBL, ">19.00<", ">18.00<"), "passen nicht zusammen");
        no(
            &with(
                UBL,
                "TaxInclusiveAmount currencyID=\"EUR\">140.40",
                "TaxInclusiveAmount currencyID=\"EUR\">140.41",
            ),
            "passen nicht zusammen",
        );
        no(
            &with(
                UBL,
                "PayableAmount currencyID=\"EUR\">140.40",
                "PayableAmount currencyID=\"EUR\">100.40",
            ),
            "Anzahlung",
        );
        let prepaid =
            "<cbc:PrepaidAmount currencyID=\"EUR\">40.00</cbc:PrepaidAmount><cbc:PayableAmount";
        no(&with(UBL, "<cbc:PayableAmount", prepaid), "Anzahlung");
        no(
            &with(UBL, "<cbc:Percent>19<", "<cbc:Percent>20<"),
            "nicht üblich",
        );
        no(
            &with(UBL, "<cbc:Percent>19<", "<cbc:Percent>7<"),
            "nicht üblich",
        );
        no(&with(UBL, "<cbc:ID>S<", "<cbc:ID>AE<"), "§ 13b");
        no(&with(UBL, "<cbc:ID>S<", "<cbc:ID>L<"), "nicht kennt");
        let start = UBL.find("    <cac:TaxSubtotal>").unwrap();
        let end = UBL.find("  </cac:TaxTotal>").unwrap();
        no(&format!("{}{}", &UBL[..start], &UBL[end..]), "Aufteilung");
        let zero = UBL
            .replace(">100.00<", ">0.00<")
            .replace(">19.00<", ">0.00<")
            .replace(">20.00<", ">0<")
            .replace(">1.40<", ">0<")
            .replace(">20.40<", ">0<")
            .replace(">120.00<", ">0<")
            .replace(">140.40<", ">0<");
        no(&zero, "nichts zu zahlen");
    }

    /// BT-111: the tax once more in the currency of the tax office.
    #[test]
    fn a_second_currency_is_not_mixed_in() {
        let start = CREDIT.find("  <cac:TaxTotal>").unwrap();
        let end = CREDIT.find("  <cac:LegalMonetaryTotal>").unwrap();
        let again = CREDIT[start..end]
            .replace("EUR", "GBP")
            .replace("1.90", "1.60");
        let both = format!("{}{again}{}", &CREDIT[..end], &CREDIT[end..]);
        assert_eq!(read(&both).unwrap(), read(CREDIT).unwrap());
        let mixed = with(
            UBL,
            "TaxableAmount currencyID=\"EUR\"",
            "TaxableAmount currencyID=\"GBP\"",
        );
        is_damaged(&mixed, "zweimal");
        let total = with(
            UBL,
            "PayableAmount currencyID=\"EUR\"",
            "PayableAmount currencyID=\"GBP\"",
        );
        is_damaged(&total, "verschiedene Währungen");
    }

    #[test]
    fn what_is_missing_or_said_twice() {
        for (from, because) in [
            ("<cbc:ID>2026-4711</cbc:ID>", "Rechnungsnummer"),
            (
                "<cbc:IssueDate>2026-05-04</cbc:IssueDate>",
                "Rechnungsdatum",
            ),
            (
                "<cbc:DocumentCurrencyCode>EUR</cbc:DocumentCurrencyCode>",
                "Währung",
            ),
            (
                "<cbc:TaxInclusiveAmount currencyID=\"EUR\">140.40</cbc:TaxInclusiveAmount>",
                "Gesamtbetrag",
            ),
            (
                "<cbc:TaxExclusiveAmount currencyID=\"EUR\">120.00</cbc:TaxExclusiveAmount>",
                "Nettobetrag",
            ),
        ] {
            is_damaged(&with(UBL, from, ""), because);
            // An amount written in two ways is still the same.
            assert!(read(&with(UBL, from, &from.repeat(2))).is_ok(), "{from}");
        }
        let second = "<cbc:ID>2026-4711</cbc:ID><cbc:ID>2026-4712</cbc:ID>";
        is_damaged(&with(UBL, "<cbc:ID>2026-4711</cbc:ID>", second), "zweimal");
        for wrong in [
            "1,40",
            "1.405",
            "",
            "1e2",
            "--1",
            "1<b/>40",
            "99999999999999999999",
        ] {
            let xml = with(
                UBL,
                "<cbc:TaxAmount currencyID=\"EUR\">1.40<",
                &format!("<cbc:TaxAmount currencyID=\"EUR\">{wrong}<"),
            );
            assert!(read(&xml).is_err(), "{wrong}");
        }
        is_damaged(&with(UBL, "2026-05-04", "2026-02-30"), "kein Datum");
        is_damaged(&with(CII, "20260506", "20261306"), "kein Datum");
        is_damaged(
            &with(CII, "format=\"102\">20260506", "format=\"203\">20260506"),
            "kein Datum",
        );
        // A line without an amount in cents is shown without one.
        let i = read(&with(
            CII,
            "LineTotalAmount>250.00<",
            "LineTotalAmount>250.001<",
        ))
        .unwrap();
        assert_eq!(i.lines[0].net, None);
        // The trade name if there is no other.
        let i = read(&with(
            UBL,
            "<cbc:RegistrationName>Musterversand &amp; Söhne GmbH</cbc:RegistrationName>",
            "",
        ))
        .unwrap();
        assert_eq!(i.seller, "Musterversand");
    }

    #[test]
    fn what_is_no_e_invoice() {
        for other in [
            "",
            "Rechnung",
            "<html></html>",
            "<Invoice/>",
            "<a><Invoice></Invoice></a>",
            "%PDF-1.7",
        ] {
            assert_eq!(read(other), Err(EInvoiceError::NotEInvoice), "{other}");
            assert!(!is_einvoice(other.as_bytes()), "{other}");
        }
        assert!(!is_einvoice(b"\xff\xfe<\0"));
        assert!(!is_einvoice(b"<!DOCTYPE html><html></html>"));
        assert_eq!(
            read("<CrossIndustryDocument></CrossIndustryDocument>"),
            Err(EInvoiceError::OldVersion)
        );
        // Damaged, but still the bill (REQ-ACC-3: it is kept as such).
        assert!(is_einvoice(&UBL.as_bytes()[..UBL.len() / 2]));
        is_damaged(&UBL[..UBL.len() / 2], "");
        assert!(read(&format!("\u{feff}{UBL}")).is_ok());
    }

    /// Threat T63.
    #[test]
    fn hostile_files_are_refused() {
        let bomb = "<!DOCTYPE Invoice [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>\n<Invoice ";
        is_damaged(&with(UBL, "<Invoice ", bomb), "DTD");
        let file = "<!DOCTYPE Invoice [<!ENTITY x SYSTEM \"file:///etc/passwd\">]>\n<Invoice ";
        is_damaged(&with(UBL, "<Invoice ", file), "DTD");
        is_damaged(&with(UBL, "2026-4711", "&x;"), "Entity");
        let deep = format!("<Invoice>{}", "<a>".repeat(100_000));
        is_damaged(&deep, "verschachtelt");
        let wide = format!("<Invoice>{}</Invoice>", "<a/>".repeat(MAX_ELEMENTS + 1));
        assert_eq!(read(&wide), Err(EInvoiceError::TooLarge));
        assert_eq!(
            read_einvoice(&vec![b' '; MAX_BYTES + 1]),
            Err(EInvoiceError::TooLarge)
        );
        let two = format!("{UBL}{}", &UBL[UBL.find("<Invoice ").unwrap()..]);
        is_damaged(&two, "mehrere");
        // A number behind an attachment of 1 MB.
        let long = "A".repeat(1_000_000);
        let i = read(&with(UBL, "Vielen Dank", &long)).unwrap();
        assert_eq!(i.notes.chars().count(), MAX_TEXT);
    }

    /// Threat T73: a name must look like what it is.
    #[test]
    fn text_is_freed_of_what_nobody_sees() {
        let name = "Muster&#x202E;HbmG&#8203;&#10;versand&#x7;";
        let xml = with(UBL, "Musterversand &amp; Söhne GmbH", name);
        assert_eq!(read(&xml).unwrap().seller, "MusterHbmG versand");
        let cdata = with(UBL, "Musterversand &amp; Söhne GmbH", "<![CDATA[A & <B>]]>");
        assert_eq!(read(&cdata).unwrap().seller, "A & <B>");
    }

    /// A short version of the fuzz target: pieces of the samples in the wrong
    /// place neither panic nor give a proposal that is not the total.
    #[test]
    fn mixed_up_files_never_give_a_wrong_total() {
        let seeds = [UBL, CREDIT, CII].map(str::as_bytes);
        let mut state = 0x2026_1224_u64;
        let mut below = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % n as u64).unwrap()
        };
        let mut read = 0;
        for _ in 0..2_000 {
            let mut data = seeds[below(3)].to_vec();
            for _ in 0..=below(3) {
                let (from, at) = (below(data.len()), below(data.len()));
                let piece = data[from..(from + below(60)).min(data.len())].to_vec();
                match below(4) {
                    0 => data[at] = b"0123456789<>&;-. "[below(17)],
                    1 => drop(data.splice(at..at, piece)),
                    2 => drop(data.drain(at..(at + below(60)).min(data.len()))),
                    _ => {
                        let end = (at + piece.len()).min(data.len());
                        data.splice(at..end, piece);
                    }
                }
            }
            let Ok(i) = read_einvoice(&data) else {
                continue;
            };
            read += 1;
            if let Ok(lines) = i.proposal() {
                let sum: i64 = lines.iter().map(|l| l.gross.0).sum();
                assert_eq!(sum.abs(), i.gross.0.abs());
            }
        }
        assert!(read > 100, "only {read} were readable at all");
    }

    /// A PDF with one line of text and files inside, as invoices come.
    pub(crate) fn pdf(text: &str, files: &[(&str, &str)]) -> Vec<u8> {
        let stream = format!("BT /F 12 Tf 50 700 Td ({text}) Tj ET");
        let mut objects = vec![
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources \
             << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>"
                .to_owned(),
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
        ];
        // Listed twice, as the standard wants it.
        let (mut names, mut associated) = (String::new(), String::new());
        for (name, data) in files {
            let no = objects.len() + 2;
            objects.push(format!(
                "<< /Type /EmbeddedFile /Length {} >>\nstream\n{data}\nendstream",
                data.len()
            ));
            objects.push(format!(
                "<< /Type /Filespec /F ({name}) /EF << /F {no} 0 R >> >>"
            ));
            write!(names, "({name}) {} 0 R ", no + 1).unwrap();
            write!(associated, "{} 0 R ", no + 1).unwrap();
        }
        let catalog = format!(
            "<< /Type /Catalog /Pages 2 0 R /AF [{associated}] /Names \
             << /EmbeddedFiles << /Names [{names}] >> >> >>"
        );
        objects.insert(0, catalog);
        let mut out = "%PDF-1.7\n".to_owned();
        let mut table = String::new();
        for (i, object) in objects.iter().enumerate() {
            writeln!(table, "{:010} 00000 n ", out.len()).unwrap();
            write!(out, "{} 0 obj\n{object}\nendobj\n", i + 1).unwrap();
        }
        let (start, size) = (out.len(), objects.len() + 1);
        write!(
            out,
            "xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<< /Size {size} /Root 1 0 R \
             >>\nstartxref\n{start}\n%%EOF"
        )
        .unwrap();
        out.into_bytes()
    }

    fn total(xml: &str) -> String {
        let gross = read_einvoice(xml.as_bytes()).unwrap().gross;
        gross.to_string().replace(" €", "")
    }

    /// REQ-ACC-3: the XML counts, the pages are only compared.
    #[test]
    fn an_invoice_inside_a_pdf_is_read() {
        let plain = read_einvoice(CII.as_bytes()).unwrap();
        assert_eq!(plain.picture, None);
        let text = format!("Zu zahlen: {} EUR", total(CII));
        let file = pdf(&text, &[("factur-x.xml", CII)]);
        assert!(is_einvoice(&file));
        let read = read_einvoice(&file).unwrap();
        assert_eq!(read.picture, Some(Picture::ShowsTotal));
        let same = EInvoice {
            picture: None,
            ..read
        };
        assert_eq!(same, plain);

        let forged = pdf("Zu zahlen: 1,00 EUR", &[("factur-x.xml", CII)]);
        let read = read_einvoice(&forged).unwrap();
        assert_eq!(read.picture, Some(Picture::TotalNotFound));
        assert_eq!(read.proposal(), plain.proposal());
    }

    #[test]
    fn which_file_inside_a_pdf_counts() {
        let read = |files: &[(&str, &str)]| {
            let file = pdf("x", files);
            let read = read_einvoice(&file);
            let none = matches!(read, Err(EInvoiceError::NotEInvoice));
            assert_eq!(is_einvoice(&file), !none);
            read.map(|i| i.syntax)
        };
        assert_eq!(read(&[]), Err(EInvoiceError::NotEInvoice));
        let other = ("daten.xml", "<Bestellung/>");
        assert_eq!(read(&[other]), Err(EInvoiceError::NotEInvoice));
        assert_eq!(read(&[other, ("rechnung.xml", UBL)]), Ok(Syntax::Ubl));
        assert_eq!(read(&[("a.xml", UBL), ("b.xml", UBL)]), Ok(Syntax::Ubl));
        // The name of the standard decides.
        let named = ("ZUGFeRD-invoice.xml", CII);
        assert_eq!(read(&[("a.xml", UBL), named]), Ok(Syntax::Cii));
        assert_eq!(read(&[named, ("factur-x.xml", CII)]), Ok(Syntax::Cii));
        for two in [
            [named, ("xrechnung.xml", UBL)],
            [("a.xml", CII), ("b.xml", UBL)],
        ] {
            let e = read(&two).unwrap_err().to_string();
            assert!(e.contains("mehrere Rechnungen"), "{e}");
        }
        // Kept as an e-invoice, with the reason why it cannot be read.
        let broken = ("factur-x.xml", &CII[..CII.len() / 2]);
        assert!(matches!(read(&[broken]), Err(EInvoiceError::Damaged(_))));
        let locked = |name| {
            let file = pdf("x", &[(name, CII)]);
            let file = String::from_utf8(file).unwrap();
            let file = file.replace("/Type /EmbeddedFile", "/Filter /Crypt     ");
            read_einvoice(file.as_bytes()).unwrap_err()
        };
        assert!(matches!(locked("factur-x.xml"), EInvoiceError::Damaged(_)));
        assert_eq!(locked("a.xml"), EInvoiceError::NotEInvoice);
        assert!(!is_einvoice(b"%PDF-1.7 kaputt"));
    }

    #[test]
    fn a_total_is_found_as_people_write_it() {
        let amount = Cents(123_450);
        for line in [
            "1234,50",
            "Summe: 1.234,50 €",
            "EUR 1 234,50",
            "1,234.50 EUR",
            "1'234.50",
            "Gesamt 1.234,50.",
            "bis 5.6., 1.234,50",
        ] {
            assert!(shows(line, amount), "{line}");
            assert!(shows(line, Cents(-123_450)), "{line}");
        }
        for line in [
            "11.234,50",
            "1.234,500",
            "1.234,5",
            "12.34,50",
            "9.1.234,50",
            "",
        ] {
            assert!(!shows(line, amount), "{line}");
        }
        assert!(!shows("5.234,50", Cents(23_450)));
        assert!(shows("0,05", Cents(5)));
        assert!(shows("1.234.567,89", Cents(123_456_789)));
    }
}
