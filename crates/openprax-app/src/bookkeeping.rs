//! Data for the tax adviser and for tax audits (P4-14 to P4-16): lists of
//! invoices and payments as CSV, a Buchungsstapel for DATEV, and the data for
//! an audit (Z3, REQ-GOBD-4).
//!
//! What a file reveals is kept small. No export holds diagnoses or the text of
//! a bank transfer. Names and the services given are a choice of the practice,
//! because a service tells something about the patient's health (A-20).

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::Date;
use openprax_domain::billing::{InvoiceNumber, Totals, VatKind};
use openprax_domain::{Cents, Permission};
use openprax_store::StoreError;
use openprax_store::bookings::StoredBooking;
use openprax_store::invoices::{Closing, InvoiceKind};
use openprax_store::ledger::{LatePayment, Ledger, LedgerInvoice, LedgerPayment, SeriesChange};
use openprax_store::retention::today;
use quick_xml::escape::escape;
use serde::{Deserialize, Serialize};

use crate::billing::{german, write_new};
use crate::{AppError, Session};

mod expenses;
pub use expenses::{INPUT_TAX, OUTPUT_TAX, expense_accounts};

/// Grammar of `index.xml`. The standard asks for it next to the file.
const DTD: &str = include_str!("../assets/gdpdu-01-03-2019.dtd");
const DTD_NAME: &str = "gdpdu-01-03-2019.dtd";
const DATEV_KEY: &str = "datev";
/// Which periods were exported, see [`Exported`].
const EXPORTS_KEY: &str = "ledger_exports";
const EXPENSES_KIND: &str = "datev_expenses";

pub(crate) type ById<'a> = HashMap<&'a str, &'a LedgerInvoice>;

pub(crate) const KINDS: [VatKind; 4] = [
    VatKind::Healing,
    VatKind::SmallBusiness,
    VatKind::Standard,
    VatKind::Reduced,
];

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Store(StoreError::Invalid(message.into()))
}

/// What to export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerExport {
    /// All invoices and cancellations issued in the period.
    Invoices { names: bool },
    /// All payments in the period, divided by kind of VAT.
    Payments { names: bool },
    /// Buchungsstapel in the DATEV format.
    Datev(DatevSettings),
    /// ZIP with tables and their description (Z3).
    Audit {
        names: bool,
        services: bool,
        /// Also bookings, receipts and assets.
        accounting: bool,
        /// And the files of the receipts.
        files: bool,
    },
}

impl LedgerExport {
    fn label(&self) -> &'static str {
        match self {
            LedgerExport::Invoices { .. } => "Rechnungsliste",
            LedgerExport::Payments { .. } => "Zahlungsliste",
            LedgerExport::Datev(_) => "Buchungsstapel für DATEV",
            LedgerExport::Audit { .. } => "Daten für die Betriebsprüfung",
        }
    }

    /// Exports of payments: what is entered for their period later is missing
    /// in them. Invoices always carry the date of the day they are issued.
    const fn payments_kind(&self) -> Option<&'static str> {
        match self {
            LedgerExport::Payments { .. } => Some("payments"),
            LedgerExport::Datev(_) => Some("datev"),
            LedgerExport::Invoices { .. } | LedgerExport::Audit { .. } => None,
        }
    }

    /// What to remember about the export, see [`Self::payments_kind`].
    fn kinds(&self) -> Vec<&'static str> {
        let expenses = matches!(self, LedgerExport::Datev(s) if s.expenses);
        let expenses = expenses.then_some(EXPENSES_KIND);
        self.payments_kind().into_iter().chain(expenses).collect()
    }

    /// The proposed name. DATEV recognises its files by the start of the name.
    #[must_use]
    pub fn file_name(&self, from: Date, to: Date) -> String {
        let (name, ending) = match self {
            LedgerExport::Invoices { .. } => ("Rechnungen", "csv"),
            LedgerExport::Payments { .. } => ("Zahlungen", "csv"),
            LedgerExport::Datev(_) => ("EXTF_Buchungsstapel", "csv"),
            LedgerExport::Audit { .. } => ("Betriebspruefung", "zip"),
        };
        format!("{name}_{from}_{to}.{ending}")
    }
}

/// What was written, and what the reader should know about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExportSummary {
    pub invoices: usize,
    pub payments: usize,
    pub bookings: usize,
    /// Marked „Erledigt“ although something is open, for example paid in cash.
    /// That money is in the cash book, not in the file.
    pub settled_without_payment: usize,
}

/// A period whose payments were exported, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Exported {
    kind: String,
    from: Date,
    to: Date,
    at: Timestamp,
}

impl Exported {
    fn covers(&self, day: Date) -> bool {
        self.from <= day && day <= self.to
    }
}

/// Adds an export and drops those it replaces.
fn remember(list: &mut Vec<Exported>, new: Exported) {
    list.retain(|e| e.kind != new.kind || e.from < new.from || e.to > new.to);
    list.push(new);
}

// --- DATEV settings ---------------------------------------------------------

/// Numbers the tax adviser gives, and the accounts to book on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatevSettings {
    /// Beraternummer; 0 if not known yet.
    pub consultant: u32,
    /// Mandantennummer; 0 if not known yet.
    pub client: u32,
    /// Book invoices as claims and payments against them. Otherwise only
    /// payments, as income of the day they arrived (§ 4 Abs. 3 `EStG`).
    pub with_claims: bool,
    pub bank: u32,
    pub claims: u32,
    pub healing: u32,
    pub small_business: u32,
    pub standard: u32,
    pub reduced: u32,
    /// Costs of reminders, interest and what was paid too much.
    pub other: u32,
    /// Also the bookings of the accounting.
    #[serde(default)]
    pub expenses: bool,
    /// Accounts for them by [key](expense_accounts). Empty at first: which
    /// numbers fit could not be verified (question 8.1 to the tax adviser).
    #[serde(default)]
    pub accounts: BTreeMap<String, u32>,
}

impl DatevSettings {
    /// Accounts of the chart SKR03. Only a proposal: the tax adviser decides.
    #[must_use]
    pub const fn skr03() -> Self {
        Self {
            consultant: 0,
            client: 0,
            with_claims: false,
            bank: 1200,
            claims: 1410,
            healing: 8100,
            small_business: 8195,
            standard: 8400,
            reduced: 8300,
            other: 2700,
            expenses: false,
            accounts: BTreeMap::new(),
        }
    }

    /// The same for SKR04.
    #[must_use]
    pub const fn skr04() -> Self {
        Self {
            consultant: 0,
            client: 0,
            with_claims: false,
            bank: 1800,
            claims: 1210,
            healing: 4100,
            small_business: 4185,
            standard: 4400,
            reduced: 4300,
            other: 4830,
            expenses: false,
            accounts: BTreeMap::new(),
        }
    }

    const fn revenue(&self, kind: VatKind) -> u32 {
        match kind {
            VatKind::Healing => self.healing,
            VatKind::SmallBusiness => self.small_business,
            VatKind::Standard => self.standard,
            VatKind::Reduced => self.reduced,
        }
    }

    /// Checks the numbers; returns how many digits the accounts have.
    fn check(&self) -> Result<usize, AppError> {
        if !(1001..=9_999_999).contains(&self.consultant) {
            return Err(invalid(
                "Bitte die Beraternummer angeben (4 bis 7 Ziffern). Sie steht auf Unterlagen der \
                 Steuerberatung.",
            ));
        }
        if !(1..=99_999).contains(&self.client) {
            return Err(invalid(
                "Bitte die Mandantennummer angeben (1 bis 5 Ziffern).",
            ));
        }
        let accounts = [
            self.bank,
            self.claims,
            self.healing,
            self.small_business,
            self.standard,
            self.reduced,
            self.other,
        ];
        let digits = |n: u32| n.to_string().len();
        let length = digits(self.bank);
        let more = self.accounts.values().filter(|_| self.expenses);
        let mut all = accounts.iter().chain(more);
        if !(4..=8).contains(&length) || all.any(|a| digits(*a) != length) {
            return Err(invalid(
                "Alle Konten müssen gleich viele Ziffern haben, mindestens 4 und höchstens 8.",
            ));
        }
        Ok(length)
    }
}

// --- Dividing payments ------------------------------------------------------

/// A payment by kind of VAT, and what exceeds the invoice.
#[derive(Debug, Default, PartialEq, Eq)]
struct Shares {
    kinds: Vec<(VatKind, Cents)>,
    excess: Cents,
}

/// How much of the first `paid` cents belongs to each kind. The parts always
/// add up to `paid`, and once everything is paid, to the parts of the invoice.
/// One kind is split off after the other: this way no part gets smaller when
/// more is paid, which rounding each part by itself would not ensure.
fn shares_of(paid: Cents, totals: &Totals) -> Shares {
    let mut weight = i128::from(totals.gross.0);
    let mut left = i128::from(paid.0).clamp(0, weight.max(0));
    let mut shares = Shares {
        kinds: Vec::new(),
        excess: Cents(paid.0 - i64::try_from(left).expect("not more than paid")),
    };
    for kind in KINDS {
        let part: i128 = totals
            .groups
            .iter()
            .filter(|g| g.kind == kind)
            .map(|g| i128::from(g.gross.0))
            .sum();
        if part == 0 || weight <= 0 {
            continue;
        }
        let share = (2 * left * part + weight) / (2 * weight);
        shares.kinds.push((
            kind,
            Cents(i64::try_from(share).expect("a part of the payment")),
        ));
        left -= share;
        weight -= part;
    }
    shares
}

/// Divides a payment that follows `before` cents already paid.
fn divide(before: Cents, amount: Cents, totals: &Totals) -> Shares {
    let (old, new) = (
        shares_of(before, totals),
        shares_of(before + amount, totals),
    );
    Shares {
        kinds: new
            .kinds
            .iter()
            .zip(&old.kinds)
            .map(|((kind, n), (_, o))| (*kind, *n - *o))
            .filter(|(_, share)| *share != Cents::ZERO)
            .collect(),
        excess: new.excess - old.excess,
    }
}

/// What a payment was for. One that undoes another takes back exactly what
/// that one was for.
fn shares(p: &LedgerPayment, totals: &Totals) -> Shares {
    if p.reverses.is_none() {
        return divide(p.paid_before, p.amount, totals);
    }
    let undone = divide(p.paid_before, Cents::ZERO - p.amount, totals);
    Shares {
        kinds: undone
            .kinds
            .iter()
            .map(|(kind, share)| (*kind, Cents::ZERO - *share))
            .collect(),
        excess: Cents::ZERO - undone.excess,
    }
}

/// A part of a payment with the tax in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaxedPart {
    pub kind: VatKind,
    pub gross: Cents,
    pub tax: Cents,
}

/// A payment by kind of VAT with the tax in each part, and what exceeds the
/// invoice. The tax is rounded for all that was paid so far: once everything is
/// paid, the payments contain exactly the tax of the invoice.
pub(crate) fn taxed_parts(p: &LedgerPayment, totals: &Totals) -> (Vec<TaxedPart>, Cents) {
    // One that undoes another has the opposite amounts of that one.
    let sign = if p.reverses.is_some() { -1 } else { 1 };
    let old = shares_of(p.paid_before, totals);
    let new = shares_of(p.paid_before + Cents(sign * p.amount.0), totals);
    let tax_in = |kind: VatKind, paid: Cents| {
        let (tax, gross) = totals
            .groups
            .iter()
            .filter(|g| g.kind == kind)
            .fold((0_i128, 0_i128), |(tax, gross), g| {
                (tax + i128::from(g.tax.0), gross + i128::from(g.gross.0))
            });
        let part = (2 * tax * i128::from(paid.0) + gross) / (2 * gross);
        i64::try_from(part).expect("a part of the payment")
    };
    let parts = new
        .kinds
        .iter()
        .zip(&old.kinds)
        .map(|(&(kind, n), &(_, o))| TaxedPart {
            kind,
            gross: Cents(sign * (n.0 - o.0)),
            tax: Cents(sign * (tax_in(kind, n) - tax_in(kind, o))),
        })
        .filter(|part| part.gross != Cents::ZERO)
        .collect();
    (parts, Cents(sign * (new.excess.0 - old.excess.0)))
}

// --- Lists for a spreadsheet ------------------------------------------------

/// `1234,50`, negative with a minus, without a separator for thousands.
pub(crate) fn decimal(c: Cents) -> String {
    let sign = if c.0 < 0 { "-" } else { "" };
    let abs = c.0.unsigned_abs();
    format!("{sign}{},{:02}", abs / 100, abs % 100)
}

/// A name must not be taken for a formula by the spreadsheet.
pub(crate) fn plain(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

/// CSV as German spreadsheets open it with a double click: UTF-8 with a mark,
/// semicolons, Windows line ends.
pub(crate) fn sheet(header: &[&str], rows: &[Vec<String>]) -> Result<Vec<u8>, AppError> {
    let mut out = csv::WriterBuilder::new()
        .delimiter(b';')
        .terminator(csv::Terminator::CRLF)
        .from_writer(b"\xef\xbb\xbf".to_vec());
    let failed = |e: csv::Error| invalid(e.to_string());
    out.write_record(header).map_err(failed)?;
    for row in rows {
        out.write_record(row).map_err(failed)?;
    }
    out.into_inner().map_err(|e| invalid(e.to_string()))
}

const fn kind_label(kind: InvoiceKind) -> &'static str {
    match kind {
        InvoiceKind::Invoice => "Rechnung",
        InvoiceKind::Cancellation => "Stornorechnung",
    }
}

fn number(n: Option<InvoiceNumber>) -> String {
    n.map(|n| n.to_string()).unwrap_or_default()
}

fn issued_in(l: &LedgerInvoice, from: Date, to: Date) -> bool {
    (from..=to).contains(&l.invoice.issued_on)
}

fn invoice_list(ledger: &Ledger, from: Date, to: Date, names: bool) -> Result<Vec<u8>, AppError> {
    let day = today();
    let mut header = vec!["Rechnungsnummer", "Art", "Datum", "Fällig am"];
    if names {
        header.push("Empfänger");
    }
    header.extend([
        "Storno zu",
        "Storniert mit",
        "Heilbehandlung (§ 4 Nr. 14 UStG)",
        "Kleinunternehmer (§ 19 UStG)",
        "Regelsteuersatz netto",
        "Regelsteuersatz USt",
        "Ermäßigter Satz netto",
        "Ermäßigter Satz USt",
        "Gesamt",
        "Bezahlt",
        "Offen",
        "Stand",
    ]);
    let rows: Vec<Vec<String>> = ledger
        .invoices
        .iter()
        .filter(|l| issued_in(l, from, to))
        .map(|l| {
            let i = &l.invoice;
            let sum = |kind: VatKind| {
                l.totals
                    .groups
                    .iter()
                    .filter(|g| g.kind == kind)
                    .fold((Cents::ZERO, Cents::ZERO), |(net, tax), g| {
                        (net + g.net, tax + g.tax)
                    })
            };
            let (standard, reduced) = (sum(VatKind::Standard), sum(VatKind::Reduced));
            let mut row = vec![
                i.number.to_string(),
                kind_label(i.kind).to_owned(),
                german(i.issued_on),
                german(i.due_on),
            ];
            if names {
                row.push(plain(&i.recipient));
            }
            row.extend([number(i.cancels), number(i.cancelled_by)]);
            row.extend(
                [
                    sum(VatKind::Healing).0,
                    sum(VatKind::SmallBusiness).0,
                    standard.0,
                    standard.1,
                    reduced.0,
                    reduced.1,
                    i.gross,
                    i.paid,
                    // Nothing is claimed any more once it is marked as done.
                    if i.is_open(day) {
                        i.open()
                    } else {
                        Cents::ZERO
                    },
                ]
                .map(decimal),
            );
            row.push(if i.kind == InvoiceKind::Cancellation {
                String::new()
            } else {
                i.state(day).label().to_owned()
            });
            row
        })
        .collect();
    sheet(&header, &rows)
}

fn payment_list(ledger: &Ledger, by_id: &ById<'_>, names: bool) -> Result<Vec<u8>, AppError> {
    let mut header = vec!["Tag", "Betrag", "Zahlungsweg", "Rechnungsnummer"];
    if names {
        header.push("Empfänger der Rechnung");
    }
    header.extend([
        "Heilbehandlung (§ 4 Nr. 14 UStG)",
        "Kleinunternehmer (§ 19 UStG)",
        "Regelsteuersatz brutto",
        "Ermäßigter Satz brutto",
        "Mahnkosten, Zinsen, Überzahlung",
        "Rücknahme einer Zahlung",
    ]);
    let rows: Vec<Vec<String>> = ledger
        .payments
        .iter()
        .map(|p| {
            let l = by_id[p.invoice_id.as_str()];
            let shares = shares(p, &l.totals);
            let mut row = vec![
                german(p.day),
                decimal(p.amount),
                p.way.label().to_owned(),
                l.invoice.number.to_string(),
            ];
            if names {
                row.push(plain(&l.invoice.recipient));
            }
            row.extend(KINDS.map(|kind| {
                let share = shares.kinds.iter().find(|(k, _)| *k == kind);
                decimal(share.map_or(Cents::ZERO, |(_, c)| *c))
            }));
            row.push(decimal(shares.excess));
            row.push(if p.reverses.is_some() { "ja" } else { "" }.to_owned());
            row
        })
        .collect();
    sheet(&header, &rows)
}

// --- DATEV ------------------------------------------------------------------

/// Columns of the Buchungsstapel, version 13 of the format. Only six are used.
fn datev_columns() -> Vec<String> {
    let mut c: Vec<String> = [
        "Umsatz (ohne Soll/Haben-Kz)",
        "Soll/Haben-Kennzeichen",
        "WKZ Umsatz",
        "Kurs",
        "Basis-Umsatz",
        "WKZ Basis-Umsatz",
        "Konto",
        "Gegenkonto (ohne BU-Schlüssel)",
        "BU-Schlüssel",
        "Belegdatum",
        "Belegfeld 1",
        "Belegfeld 2",
        "Skonto",
        "Buchungstext",
        "Postensperre",
        "Diverse Adressnummer",
        "Geschäftspartnerbank",
        "Sachverhalt",
        "Zinssperre",
        "Beleglink",
    ]
    .map(str::to_owned)
    .into();
    for n in 1..=8 {
        c.push(format!("Beleginfo - Art {n}"));
        c.push(format!("Beleginfo - Inhalt {n}"));
    }
    c.extend(
        [
            "KOST1 - Kostenstelle",
            "KOST2 - Kostenstelle",
            "Kost-Menge",
            "EU-Land u. UStID",
            "EU-Steuersatz",
            "Abw. Versteuerungsart",
            "Sachverhalt L+L",
            "Funktionsergänzung L+L",
            "BU 49 Hauptfunktionstyp",
            "BU 49 Hauptfunktionsnummer",
            "BU 49 Funktionsergänzung",
        ]
        .map(str::to_owned),
    );
    for n in 1..=20 {
        c.push(format!("Zusatzinformation - Art {n}"));
        c.push(format!("Zusatzinformation - Inhalt {n}"));
    }
    c.extend(
        [
            "Stück",
            "Gewicht",
            "Zahlweise",
            "Forderungsart",
            "Veranlagungsjahr",
            "Zugeordnete Fälligkeit",
            "Skontotyp",
            "Auftragsnummer",
            "Buchungstyp",
            "USt-Schlüssel (Anzahlungen)",
            "EU-Mitgliedstaat (Anzahlungen)",
            "Sachverhalt L+L (Anzahlungen)",
            "EU-Steuersatz (Anzahlungen)",
            "Erlöskonto (Anzahlungen)",
            "Herkunft-Kz",
            "Leerfeld",
            "KOST-Datum",
            "SEPA-Mandatsreferenz",
            "Skontosperre",
            "Gesellschaftername",
            "Beteiligtennummer",
            "Identifikationsnummer",
            "Zeichnernummer",
            "Postensperre bis",
            "Bezeichnung SoBil-Sachverhalt",
            "Kennzeichen SoBil-Buchung",
            "Festschreibung",
            "Leistungsdatum",
            "Datum Zuord. Steuerperiode",
            "Fälligkeit",
            "Generalumkehr (GU)",
            "Steuersatz",
            "Land",
            "Abrechnungsreferenz",
            "BVV-Position",
            "EU-Mitgliedstaat u. UStID (Ursprung)",
            "EU-Steuersatz (Ursprung)",
            "Abw. Skontokonto",
        ]
        .map(str::to_owned),
    );
    c
}

/// One booking: `account` gets the amount in debit, or in credit if negative.
struct Booking {
    amount: Cents,
    account: u32,
    against: u32,
    day: Date,
    /// Number of the invoice or receipt.
    reference: String,
    text: String,
}

fn bookings(
    ledger: &Ledger,
    by_id: &ById<'_>,
    from: Date,
    to: Date,
    s: &DatevSettings,
) -> Vec<Booking> {
    let mut list = Vec::new();
    if s.with_claims {
        for l in ledger.invoices.iter().filter(|l| issued_in(l, from, to)) {
            for g in l.totals.groups.iter().filter(|g| g.gross != Cents::ZERO) {
                list.push(Booking {
                    amount: g.gross,
                    account: s.claims,
                    against: s.revenue(g.kind),
                    day: l.invoice.issued_on,
                    reference: l.invoice.number.to_string(),
                    text: match l.invoice.cancels {
                        Some(n) => format!("Storno zu Rechnung {n}"),
                        None => format!("Rechnung {}", l.invoice.number),
                    },
                });
            }
        }
    }
    for p in &ledger.payments {
        let l = by_id[p.invoice_id.as_str()];
        let what = if p.reverses.is_some() {
            "Rücknahme Zahlung"
        } else if p.amount < Cents::ZERO {
            "Rückzahlung"
        } else {
            "Zahlung"
        };
        let mut add = |amount: Cents, against: u32, what: &str| {
            if amount != Cents::ZERO {
                list.push(Booking {
                    amount,
                    account: s.bank,
                    against,
                    day: p.day,
                    reference: l.invoice.number.to_string(),
                    text: format!("{what} zu Rechnung {}", l.invoice.number),
                });
            }
        };
        if s.with_claims {
            add(p.amount, s.claims, what);
        } else {
            let shares = shares(p, &l.totals);
            for (kind, share) in shares.kinds {
                add(share, s.revenue(kind), what);
            }
            add(shares.excess, s.other, "Mahnkosten/Überzahlung");
        }
    }
    list
}

/// The file as DATEV reads it: Windows-1252, semicolons, texts in quotes.
fn datev_file(
    list: &[Booking],
    from: Date,
    to: Date,
    s: &DatevSettings,
    digits: usize,
    created: &str,
) -> Vec<u8> {
    let columns = datev_columns();
    let mut text = format!(
        "\"EXTF\";700;21;\"Buchungsstapel\";13;{created};;\"OP\";\"openPrax\";\"\";{};{};{}0101;\
         {digits};{};{};\"openPrax {}\";\"\";1;0;0;\"EUR\";;\"\";;;\"\";;;\"\";\"\"\r\n",
        s.consultant,
        s.client,
        from.strftime("%Y"),
        from.strftime("%Y%m%d"),
        to.strftime("%Y%m%d"),
        from.strftime("%Y"),
    );
    text += &columns.join(";");
    text += "\r\n";
    for b in list {
        let mut row = vec![String::new(); columns.len()];
        row[0] = decimal(Cents(b.amount.0.abs()));
        let side = if b.amount < Cents::ZERO { "H" } else { "S" };
        row[1] = format!("\"{side}\"");
        row[6] = b.account.to_string();
        row[7] = b.against.to_string();
        row[9] = b.day.strftime("%d%m").to_string();
        row[10] = format!("\"{}\"", b.reference);
        row[13] = format!("\"{}\"", datev_text(&b.text));
        text += &row.join(";");
        text += "\r\n";
    }
    // Windows-1252 is the same as Latin-1 for letters.
    text.chars()
        .map(|c| match c {
            '€' => 0x80,
            c => u8::try_from(c).unwrap_or(b'?'),
        })
        .collect()
}

/// At most 60 characters, without what would end the field or the row.
fn datev_text(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    words
        .join(" ")
        .chars()
        .map(|c| match c {
            '"' | '„' | '“' | '”' | '‚' | '‘' | '’' => '\'',
            '–' | '—' => '-',
            c => c,
        })
        .take(60)
        .collect()
}

// --- Tax audit (Z3) ---------------------------------------------------------

use Column::{Date as Day, Money, Text, Whole};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Text,
    Date,
    Money,
    Whole,
}

/// A table with its description. File and `index.xml` are made from the same
/// columns, so that they always fit together.
struct Table {
    name: &'static str,
    about: &'static str,
    /// So many columns at the start identify a row.
    key: usize,
    columns: Vec<ColumnDef>,
    rows: Vec<Vec<String>>,
}

impl Table {
    fn file(&self) -> String {
        format!("{}.csv", self.name)
    }

    fn csv(&self) -> String {
        let mut out = self
            .columns
            .iter()
            .map(|(name, ..)| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(";");
        out += "\r\n";
        for row in &self.rows {
            let cells: Vec<String> = row
                .iter()
                .zip(&self.columns)
                .map(|(value, (_, kind, _))| match kind {
                    // The standard does not say how to write a quote or a line
                    // break inside of a text.
                    Column::Text => {
                        let value = value.replace('"', "'");
                        let value: Vec<&str> = value.split_whitespace().collect();
                        format!("\"{}\"", value.join(" "))
                    }
                    _ => value.clone(),
                })
                .collect();
            out += &cells.join(";");
            out += "\r\n";
        }
        out
    }

    fn xml(&self, from: Date, to: Date) -> String {
        let mut x = format!(
            "    <Table>\n      <URL>{}</URL>\n      <Name>{}</Name>\n      \
             <Description>{}</Description>\n      <Validity>\n        <Range>\n          \
             <From>{}</From>\n          <To>{}</To>\n        </Range>\n        \
             <Format>DD.MM.YYYY</Format>\n      </Validity>\n      <UTF8/>\n      \
             <DecimalSymbol>,</DecimalSymbol>\n      \
             <DigitGroupingSymbol>.</DigitGroupingSymbol>\n      <Range>\n        \
             <From>2</From>\n      </Range>\n      <VariableLength>\n        \
             <ColumnDelimiter>;</ColumnDelimiter>\n        \
             <RecordDelimiter>&#13;&#10;</RecordDelimiter>\n        \
             <TextEncapsulator>&quot;</TextEncapsulator>\n",
            self.file(),
            self.name,
            escape(self.about),
            german(from),
            german(to),
        );
        for (n, (name, kind, about)) in self.columns.iter().enumerate() {
            let tag = if n < self.key {
                "VariablePrimaryKey"
            } else {
                "VariableColumn"
            };
            let kind = match kind {
                Column::Text => "<AlphaNumeric/>",
                Column::Date => "<Date><Format>DD.MM.YYYY</Format></Date>",
                Column::Money => "<Numeric><Accuracy>2</Accuracy></Numeric>",
                Column::Whole => "<Numeric><Accuracy>0</Accuracy></Numeric>",
            };
            let _ = write!(
                x,
                "        <{tag}>\n          <Name>{name}</Name>\n          \
                 <Description>{}</Description>\n          {kind}\n        </{tag}>\n",
                escape(*about)
            );
        }
        for (column, table) in LINKS {
            let linked = self.columns.iter().any(|(name, ..)| *name == column);
            if linked && self.name != table {
                let _ = write!(
                    x,
                    "        <ForeignKey>\n          <Name>{column}</Name>\n          \
                     <References>{table}</References>\n        </ForeignKey>\n"
                );
            }
        }
        x + "      </VariableLength>\n    </Table>\n"
    }
}

/// Name, kind and description of a column.
type ColumnDef = (&'static str, Column, &'static str);

const INVOICES: &str = "Rechnungen";
const NUMBER: &str = "Rechnungsnummer";

/// A column of this name leads to the table with the key.
const LINKS: [(&str, &str); 4] = [
    (NUMBER, INVOICES),
    (expenses::BOOKING, expenses::BOOKINGS),
    (expenses::RECEIPT, expenses::RECEIPTS),
    (expenses::ASSET, expenses::ASSETS),
];

const LINK: ColumnDef = (NUMBER, Text, "Nummer der Rechnung");
const CREATED: ColumnDef = (
    "Erfasst_am",
    Text,
    "Zeitpunkt der Speicherung, Weltzeit (UTC)",
);
const AUTHOR: ColumnDef = ("Erfasst_von", Text, "Name der angemeldeten Person");

/// `2026-12-24 06:57:14` from the stored time stamp.
fn moment(stored: &str) -> String {
    stored
        .parse::<jiff::Timestamp>()
        .map_or_else(|_| stored.to_owned(), |t| t.strftime("%F %T").to_string())
}

fn of(by_id: &ById<'_>, invoice: &str) -> String {
    by_id[invoice].invoice.number.to_string()
}

fn invoice_table(ledger: &Ledger, from: Date, to: Date, names: bool) -> Table {
    let mut columns = vec![
        (
            NUMBER,
            Text,
            "Fortlaufende Nummer je Jahr, auch für Stornorechnungen",
        ),
        ("Art", Text, "Rechnung oder Stornorechnung"),
        ("Rechnungsdatum", Day, "Tag der Ausstellung"),
        ("Faellig_am", Day, "Zahlbar bis"),
        (
            "Im_Zeitraum",
            Text,
            "ja: im Zeitraum ausgestellt. nein: früher oder später ausgestellt, aber im Zeitraum \
             bezahlt, gemahnt, erledigt oder storniert",
        ),
        ("Patientennummer", Whole, "Nummer der behandelten Person"),
    ];
    if names {
        columns.push((
            "Empfaenger",
            Text,
            "Name der Person, an die die Rechnung ging",
        ));
    }
    columns.extend([
        (
            "Storno_zu",
            Text,
            "Bei Stornorechnungen: Nummer der stornierten Rechnung",
        ),
        ("Storniert_mit", Text, "Nummer der Stornorechnung"),
        ("Netto", Money, "Betrag ohne Umsatzsteuer in Euro"),
        ("Umsatzsteuer", Money, "Umsatzsteuer in Euro"),
        ("Brutto", Money, "Rechnungsbetrag in Euro"),
        CREATED,
        AUTHOR,
    ]);
    Table {
        name: INVOICES,
        about: "Ausgestellte Rechnungen und Stornorechnungen",
        key: 1,
        columns,
        rows: ledger
            .invoices
            .iter()
            .map(|l| {
                let i = &l.invoice;
                let mut row = vec![
                    i.number.to_string(),
                    kind_label(i.kind).to_owned(),
                    german(i.issued_on),
                    german(i.due_on),
                    if issued_in(l, from, to) { "ja" } else { "nein" }.to_owned(),
                    l.patient_no.to_string(),
                ];
                if names {
                    row.push(i.recipient.clone());
                }
                row.extend([
                    number(i.cancels),
                    number(i.cancelled_by),
                    decimal(i.net),
                    decimal(i.tax),
                    decimal(i.gross),
                    moment(&l.origin.created_at),
                    l.origin.author.clone(),
                ]);
                row
            })
            .collect(),
    }
}

fn tax_table(ledger: &Ledger) -> Table {
    Table {
        name: "Steuersummen",
        about: "Rechnungsbeträge nach Steuerart und Steuersatz",
        key: 3,
        columns: vec![
            LINK,
            ("Steuerart", Text, "Grund der Befreiung oder Art des Satzes"),
            ("Steuersatz", Whole, "Steuersatz in Prozent"),
            ("Netto", Money, "Betrag ohne Umsatzsteuer in Euro"),
            ("Umsatzsteuer", Money, "Umsatzsteuer in Euro"),
            ("Brutto", Money, "Betrag mit Umsatzsteuer in Euro"),
        ],
        rows: ledger
            .invoices
            .iter()
            .flat_map(|l| {
                l.totals.groups.iter().map(|g| {
                    vec![
                        l.invoice.number.to_string(),
                        g.kind.label().to_owned(),
                        g.percent.to_string(),
                        decimal(g.net),
                        decimal(g.tax),
                        decimal(g.gross),
                    ]
                })
            })
            .collect(),
    }
}

fn line_table(ledger: &Ledger, services: bool) -> Table {
    let mut columns = vec![
        LINK,
        ("Position", Whole, "Laufende Nummer auf der Rechnung"),
        ("Leistungsdatum", Day, "Tag der Leistung"),
    ];
    if services {
        columns.extend([
            ("Ziffer", Text, "Nummer aus der Preisliste der Praxis"),
            ("Leistung", Text, "Bezeichnung wie auf der Rechnung"),
        ]);
    }
    columns.extend([
        ("Anzahl", Whole, "Anzahl"),
        ("Einzelpreis", Money, "Preis je Leistung in Euro, brutto"),
        ("Betrag", Money, "Anzahl mal Einzelpreis in Euro, brutto"),
        ("Steuerart", Text, "Grund der Befreiung oder Art des Satzes"),
        ("Steuersatz", Whole, "Steuersatz in Prozent"),
    ]);
    Table {
        name: "Positionen",
        about: "Einzelne Leistungen auf den Rechnungen",
        key: 2,
        columns,
        rows: ledger
            .invoices
            .iter()
            .flat_map(|l| {
                l.lines.iter().zip(1..).map(move |(line, n): (_, u32)| {
                    let mut row = vec![
                        l.invoice.number.to_string(),
                        n.to_string(),
                        german(line.day),
                    ];
                    if services {
                        row.extend([line.number.clone(), line.title.clone()]);
                    }
                    row.extend([
                        line.quantity.to_string(),
                        decimal(line.fee),
                        decimal(line.amount().unwrap_or(Cents::ZERO)),
                        line.vat.label().to_owned(),
                        line.percent.to_string(),
                    ]);
                    row
                })
            })
            .collect(),
    }
}

fn payment_table(ledger: &Ledger, by_id: &ById<'_>) -> Table {
    Table {
        name: "Zahlungen",
        about: "Zahlungen im Zeitraum. Barzahlungen erfasst openPrax nicht",
        key: 1,
        columns: vec![
            ("Zahlung", Text, "Kennung der Zahlung"),
            LINK,
            ("Tag", Day, "Tag des Geldeingangs"),
            (
                "Betrag",
                Money,
                "Betrag in Euro, negativ bei Rückzahlung oder Rücknahme",
            ),
            ("Zahlungsweg", Text, "Überweisung, Karte oder Lastschrift"),
            (
                "Ruecknahme_von",
                Text,
                "Kennung der Zahlung, die diese Zeile aufhebt",
            ),
            CREATED,
            AUTHOR,
        ],
        rows: ledger
            .payments
            .iter()
            .map(|p| {
                vec![
                    p.id.clone(),
                    of(by_id, &p.invoice_id),
                    german(p.day),
                    decimal(p.amount),
                    p.way.label().to_owned(),
                    p.reverses.clone().unwrap_or_default(),
                    moment(&p.origin.created_at),
                    p.origin.author.clone(),
                ]
            })
            .collect(),
    }
}

fn reminder_table(ledger: &Ledger, by_id: &ById<'_>) -> Table {
    Table {
        name: "Mahnungen",
        about: "Zahlungserinnerungen und Mahnungen",
        key: 2,
        columns: vec![
            LINK,
            ("Stufe", Whole, "1 bis 3"),
            ("Datum", Day, "Tag der Ausstellung"),
            ("Zahlbar_bis", Day, "Neue Frist"),
            ("Kosten", Money, "Mahnkosten in Euro"),
            ("Zinsen", Money, "Verzugszinsen in Euro"),
            CREATED,
            AUTHOR,
        ],
        rows: ledger
            .reminders
            .iter()
            .map(|r| {
                vec![
                    of(by_id, &r.invoice_id),
                    r.level.to_string(),
                    german(r.issued_on),
                    german(r.due_on),
                    decimal(r.fee),
                    decimal(r.interest),
                    moment(&r.origin.created_at),
                    r.origin.author.clone(),
                ]
            })
            .collect(),
    }
}

fn closing_table(ledger: &Ledger, by_id: &ById<'_>) -> Table {
    Table {
        name: "Vermerke",
        about: "Rechnungen, die ohne vollständige Zahlung nicht weiter verfolgt werden",
        key: 0,
        columns: vec![
            LINK,
            (
                "Vermerk",
                Text,
                "Erledigt (zum Beispiel laut Kassenbuch bezahlt), Erlassen oder Wieder offen",
            ),
            CREATED,
            AUTHOR,
        ],
        rows: ledger
            .closings
            .iter()
            .map(|c| {
                vec![
                    of(by_id, &c.invoice_id),
                    match c.kind.as_str() {
                        "settled" => "Erledigt",
                        "waived" => "Erlassen",
                        _ => "Wieder offen",
                    }
                    .to_owned(),
                    moment(&c.origin.created_at),
                    c.origin.author.clone(),
                ]
            })
            .collect(),
    }
}

fn series_table(changes: &[SeriesChange]) -> Table {
    Table {
        name: "Nummernfolge",
        about: "Stellen, an denen die Rechnungsnummern nicht lückenlos weitergehen",
        key: 0,
        columns: vec![
            (
                "Weiter_mit",
                Text,
                "Nummer, mit der es weiterging. Die Nummern davor sind nicht vergeben oder \
                 stammen aus einem anderen Programm",
            ),
            ("Grund", Text, "Begründung der Praxis"),
            CREATED,
            AUTHOR,
        ],
        rows: changes
            .iter()
            .map(|c| {
                vec![
                    c.next.to_string(),
                    c.reason.clone(),
                    moment(&c.origin.created_at),
                    c.origin.author.clone(),
                ]
            })
            .collect(),
    }
}

fn index_xml(tables: &[Table], from: Date, to: Date, supplier: &[String; 3]) -> String {
    let [name, location, comment] = supplier.each_ref().map(|s| escape(s.as_str()));
    let mut x = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE DataSet SYSTEM \"{DTD_NAME}\">\n\
         <DataSet>\n  <Version>1.0</Version>\n  <DataSupplier>\n    <Name>{name}</Name>\n    \
         <Location>{location}</Location>\n    <Comment>{comment}</Comment>\n  </DataSupplier>\n  \
         <Media>\n    <Name>openPrax</Name>\n"
    );
    for t in tables {
        x += &t.xml(from, to);
    }
    x + "  </Media>\n</DataSet>\n"
}

/// What an export needs from the accounting.
enum Accounting {
    None,
    Paid(Vec<StoredBooking>),
    Audit(expenses::Books),
}

impl Accounting {
    fn bookings(&self) -> usize {
        match self {
            Self::None => 0,
            Self::Paid(list) => list.len(),
            Self::Audit(books) => books.bookings.len(),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Audit(books) => books.is_empty(),
            _ => self.bookings() == 0,
        }
    }
}

/// What an export writes.
enum Content {
    Bytes(Vec<u8>),
    Archive {
        tables: Vec<Table>,
        index: String,
        /// Name and id of receipts. Each is read when it is written: those of
        /// ten years do not fit into memory.
        files: Vec<(String, String)>,
    },
}

impl Content {
    /// Into a new file. If that fails half way, nothing is left of it.
    fn write(
        &self,
        dest: &Path,
        read: impl Fn(&str) -> Result<Vec<u8>, AppError>,
    ) -> Result<(), AppError> {
        let (tables, index, files) = match self {
            Self::Bytes(data) => return write_new(dest, data),
            Self::Archive {
                tables,
                index,
                files,
            } => (tables, index, files),
        };
        write_new(dest, b"")?;
        let done = std::fs::OpenOptions::new()
            .write(true)
            .open(dest)
            .map_err(|e| invalid(e.to_string()))
            .and_then(|file| write_archive(file, tables, index, files, read));
        if done.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        done
    }
}

fn write_archive(
    file: std::fs::File,
    tables: &[Table],
    index: &str,
    files: &[(String, String)],
    read: impl Fn(&str) -> Result<Vec<u8>, AppError>,
) -> Result<(), AppError> {
    let failed = |e: zip::result::ZipError| invalid(e.to_string());
    let io = |e: std::io::Error| invalid(e.to_string());
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut z = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let parts = [("index.xml", index), (DTD_NAME, DTD)];
    for (name, content) in parts {
        z.start_file(name, options).map_err(failed)?;
        z.write_all(content.as_bytes()).map_err(io)?;
    }
    for t in tables {
        z.start_file(t.file(), options).map_err(failed)?;
        z.write_all(t.csv().as_bytes()).map_err(io)?;
    }
    // PDF files and pictures hardly get smaller.
    let stored = options.compression_method(zip::CompressionMethod::Stored);
    for (name, id) in files {
        z.start_file(name.as_str(), stored).map_err(failed)?;
        z.write_all(&read(id)?).map_err(io)?;
    }
    z.finish().map_err(failed)?.flush().map_err(io)
}

// --- Session ----------------------------------------------------------------

impl Session {
    /// What was used for the last Buchungsstapel.
    pub fn datev_settings(&self) -> Result<DatevSettings, AppError> {
        self.require(Permission::Billing)?;
        let stored = self.store.details(&[DATEV_KEY])?.remove(0);
        Ok(serde_json::from_str(&stored).unwrap_or(DatevSettings::skr03()))
    }

    /// The content of the file. `digits` is the length of the DATEV accounts.
    fn render_export(
        &self,
        ledger: &Ledger,
        from: Date,
        to: Date,
        what: &LedgerExport,
        books: &Accounting,
        digits: usize,
    ) -> Result<Content, AppError> {
        let by_id: ById<'_> = ledger
            .invoices
            .iter()
            .map(|l| (l.invoice.id.as_str(), l))
            .collect();
        Ok(Content::Bytes(match what {
            LedgerExport::Invoices { names } => invoice_list(ledger, from, to, *names)?,
            LedgerExport::Payments { names } => payment_list(ledger, &by_id, *names)?,
            LedgerExport::Datev(s) => {
                let mut list = bookings(ledger, &by_id, from, to, s);
                if let Accounting::Paid(paid) = books {
                    list.extend(expenses::datev_rows(paid, s)?);
                }
                if list.is_empty() {
                    return Err(invalid(
                        "In diesem Zeitraum gibt es keine Zahlungen. Rechnungen stehen nur im \
                         Stapel, wenn Sie Forderungen mitgeben.",
                    ));
                }
                let now = jiff::Zoned::now().strftime("%Y%m%d%H%M%S000").to_string();
                datev_file(&list, from, to, s, digits, &now)
            }
            LedgerExport::Audit {
                names,
                services,
                files: with_files,
                ..
            } => {
                let mut tables = vec![
                    invoice_table(ledger, from, to, *names),
                    tax_table(ledger),
                    line_table(ledger, *services),
                    payment_table(ledger, &by_id),
                    reminder_table(ledger, &by_id),
                    closing_table(ledger, &by_id),
                    series_table(&self.store.series_changes(from.year(), to.year())?),
                ];
                let mut files = Vec::new();
                if let Accounting::Audit(books) = books {
                    tables.extend(expenses::tables(books, *with_files)?);
                    tables.push(expenses::lock_table(&self.store.period_locks()?));
                    if *with_files {
                        files = books.files();
                    }
                }
                let p = self.store.practice()?;
                let supplier = [
                    p.name,
                    p.address,
                    format!(
                        "Steuernummer {}. {} vom {} bis {}, erstellt am {} \
                         mit openPrax {}",
                        p.tax_number,
                        if matches!(books, Accounting::Audit(_)) {
                            "Rechnungen, Zahlungen und Buchungen"
                        } else {
                            "Rechnungen und Zahlungen"
                        },
                        german(from),
                        german(to),
                        german(today()),
                        env!("CARGO_PKG_VERSION")
                    ),
                ];
                return Ok(Content::Archive {
                    index: index_xml(&tables, from, to, &supplier),
                    tables,
                    files,
                });
            }
        }))
    }

    /// What the accounting adds to an export. Only for the Inhaber.
    fn accounting_for(
        &self,
        from: Date,
        to: Date,
        what: &LedgerExport,
    ) -> Result<Accounting, AppError> {
        Ok(match what {
            LedgerExport::Datev(s) if s.expenses => {
                Accounting::Paid(self.datev_bookings(from, to)?)
            }
            LedgerExport::Audit {
                accounting: true, ..
            } => Accounting::Audit(self.audit_books(from, to)?),
            _ => Accounting::None,
        })
    }

    /// Notes that the payments of a period were exported at `at`. Days that
    /// were still to come are not part of it: nobody expects them in the file.
    fn remember_export(
        &mut self,
        what: &LedgerExport,
        from: Date,
        to: Date,
        at: Timestamp,
    ) -> Result<(), AppError> {
        let to = to.min(today());
        let kinds = what.kinds();
        if kinds.is_empty() || from > to {
            return Ok(());
        }
        let mut list = self.exported()?;
        for kind in kinds {
            let kind = kind.to_owned();
            remember(&mut list, Exported { kind, from, to, at });
        }
        let json = serde_json::to_string(&list).expect("plain data");
        let me = self.me();
        Ok(self.store.set_details(me, &[(EXPORTS_KEY, &json)])?)
    }

    /// Writes what was booked from `from` to `to` into a new file. The file is
    /// not encrypted; the export is logged.
    pub fn export_ledger(
        &mut self,
        from: Date,
        to: Date,
        what: &LedgerExport,
        dest: &Path,
    ) -> Result<ExportSummary, AppError> {
        self.require(Permission::Billing)?;
        if from > to {
            return Err(invalid("Der Zeitraum endet, bevor er beginnt."));
        }
        let digits = match what {
            LedgerExport::Datev(s) => {
                if from.year() != to.year() {
                    return Err(invalid(
                        "Ein Buchungsstapel darf nur ein Jahr umfassen. Bitte für jedes Jahr eine \
                         eigene Datei speichern.",
                    ));
                }
                s.check()?
            }
            _ => 0,
        };
        // Before reading: what is entered from now on counts as later.
        let at = Timestamp::now();
        let ledger = self.store.ledger(from, to)?;
        let books = self.accounting_for(from, to, what)?;
        if ledger == Ledger::default() && books.is_empty() {
            // Whoever asks for the file knows this now, so it counts as saved.
            self.remember_export(what, from, to, at)?;
            return Err(invalid("In diesem Zeitraum ist nichts gebucht."));
        }
        let content = self.render_export(&ledger, from, to, what, &books, digits)?;
        let summary = ExportSummary {
            invoices: ledger
                .invoices
                .iter()
                .filter(|l| issued_in(l, from, to))
                .count(),
            payments: ledger.payments.len(),
            bookings: books.bookings(),
            settled_without_payment: ledger
                .invoices
                .iter()
                .filter(|l| issued_in(l, from, to) && l.invoice.cancelled_by.is_none())
                .filter(|l| {
                    l.invoice.closing == Some(Closing::Settled) && l.invoice.open() > Cents::ZERO
                })
                .count(),
        };
        if dest.exists() {
            return Err(invalid(format!("{} existiert bereits", dest.display())));
        }
        // Logged before the file exists: better an entry too many than a copy
        // without one.
        let me = self.me();
        let with = match what {
            LedgerExport::Datev(s) if s.expenses => " mit Ausgaben",
            LedgerExport::Audit {
                accounting: true,
                files: true,
                ..
            } => " mit Buchungen und Belegen",
            LedgerExport::Audit {
                accounting: true, ..
            } => " mit Buchungen",
            _ => "",
        };
        let action = format!(
            "ledger_export: {}{with} {}–{}",
            what.label(),
            german(from),
            german(to)
        );
        self.store.log_access(me, None, &action)?;
        content.write(dest, |id| Ok(self.store.receipt_data(id)?.1))?;
        if let LedgerExport::Datev(s) = what {
            let mut kept = s.clone();
            if !self.user().role.allows(Permission::Accounting) {
                // They do not see these, so they must not take them away.
                let old = self.datev_settings()?;
                (kept.expenses, kept.accounts) = (old.expenses, old.accounts);
            }
            let json = serde_json::to_string(&kept).expect("numbers only");
            self.store.set_details(me, &[(DATEV_KEY, &json)])?;
        }
        self.remember_export(what, from, to, at)?;
        Ok(summary)
    }

    fn exported(&self) -> Result<Vec<Exported>, AppError> {
        let stored = self.store.details(&[EXPORTS_KEY])?.remove(0);
        Ok(serde_json::from_str(&stored).unwrap_or_default())
    }

    /// Payments and reversals entered for a period after it was exported in
    /// this way: the tax adviser does not know them. They stay on the list
    /// until the period is exported again.
    pub fn late_payments(&self, what: &LedgerExport) -> Result<Vec<LatePayment>, AppError> {
        self.require(Permission::Billing)?;
        let Some(kind) = what.payments_kind() else {
            return Ok(Vec::new());
        };
        let mut exports = self.exported()?;
        exports.retain(|e| e.kind == kind);
        let mut late = Vec::new();
        for e in &exports {
            // The latest export of a day is the one that counts.
            let replaced = |day| exports.iter().any(|o| o.at > e.at && o.covers(day));
            let found = self.store.payments_entered_after(e.from, e.to, e.at)?;
            late.extend(found.into_iter().filter(|p| !replaced(p.day)));
        }
        Ok(late)
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read};

    use jiff::ToSpan;
    use jiff::civil::date;
    use openprax_domain::Role;
    use openprax_domain::billing::{LineAmount, PaymentWay, totals};
    use openprax_domain::entry::EntryKind;
    use openprax_store::invoices::{InvoiceFilter, NewPayment};
    use openprax_store::ledger::Origin;
    use tempfile::TempDir;

    use super::*;
    use crate::billing::tests::{KDF, issue, old_invoice, service, setup};

    const PASSWORD: &str = "ein-langes-passwort";

    fn mixed(parts: &[(VatKind, u8, i64)]) -> Totals {
        let lines: Vec<LineAmount> = parts
            .iter()
            .map(|(kind, percent, gross)| LineAmount {
                kind: *kind,
                percent: *percent,
                gross: Cents(*gross),
            })
            .collect();
        totals(&lines).unwrap()
    }

    fn sum(s: &Shares) -> i64 {
        s.kinds.iter().map(|(_, c)| c.0).sum::<i64>() + s.excess.0
    }

    /// Threat model T20: there is no unencrypted copy without an entry in the
    /// log, so the entry comes first, even if the file then cannot be written.
    #[test]
    fn exports_are_logged_before_the_file_exists() {
        let (tmp, _dir, mut s, patient) = setup();
        old_invoice(&mut s, patient, 5, 5200);
        let id = s.add_attachment(patient, "Befund.txt", b"x").unwrap().id;
        let logged = |s: &mut Session, action: &str| {
            let log = s.access_log(None, None, 100).unwrap();
            log.iter().filter(|r| r.action.starts_with(action)).count()
        };
        let list = LedgerExport::Invoices { names: false };
        let from = today().checked_sub(10.days()).unwrap();

        let missing = tmp.path().join("gibt-es-nicht/datei");
        assert!(s.export_ledger(from, today(), &list, &missing).is_err());
        assert_eq!(logged(&mut s, "ledger_export"), 1);
        assert!(s.export_attachment(&id, &missing).is_err());
        assert_eq!(logged(&mut s, "attachment_export"), 1);

        // Nothing happens to a file that is there already.
        let there = tmp.path().join("da.csv");
        std::fs::write(&there, "alt").unwrap();
        assert!(s.export_ledger(from, today(), &list, &there).is_err());
        assert!(s.export_attachment(&id, &there).is_err());
        assert!(s.export_patient(patient, &there).is_err());
        assert_eq!(std::fs::read(&there).unwrap(), b"alt");
        assert_eq!(logged(&mut s, "ledger_export"), 1);
        assert_eq!(logged(&mut s, "attachment_export"), 1);
        assert_eq!(logged(&mut s, "export_art15"), 0);
    }

    #[test]
    fn a_payment_is_divided_to_the_cent() {
        let t = mixed(&[
            (VatKind::Healing, 0, 10_000),
            (VatKind::Standard, 19, 3_333),
            (VatKind::Reduced, 7, 1),
        ]);
        let full = divide(Cents::ZERO, t.gross, &t);
        assert_eq!(
            full.kinds,
            [
                (VatKind::Healing, Cents(10_000)),
                (VatKind::Standard, Cents(3_333)),
                (VatKind::Reduced, Cents(1)),
            ]
        );
        assert_eq!(full.excess, Cents::ZERO);

        // A part, then the rest and 5 € too much.
        let first = divide(Cents::ZERO, Cents(5_000), &t);
        assert_eq!(
            first.kinds,
            [
                (VatKind::Healing, Cents(3_750)),
                (VatKind::Standard, Cents(1_250))
            ]
        );
        let rest = divide(Cents(5_000), Cents(t.gross.0 - 4_500), &t);
        assert_eq!((sum(&rest), rest.excess), (t.gross.0 - 4_500, Cents(500)));
        assert_eq!(first.kinds[1].1 + rest.kinds[1].1, Cents(3_333));

        // Taken back: the same parts with the other sign.
        let back = divide(Cents(5_000), Cents(-5_000), &t);
        assert_eq!(
            back.kinds,
            [
                (VatKind::Healing, Cents(-3_750)),
                (VatKind::Standard, Cents(-1_250))
            ]
        );
        // Free of charge, and money for it all the same.
        let nothing = divide(Cents::ZERO, Cents(100), &Totals::default());
        assert_eq!((nothing.kinds.len(), nothing.excess), (0, Cents(100)));
    }

    /// 100.00 € exempt, 119.00 € with 19.00 € tax and 53.50 € with 3.50 €.
    #[test]
    fn the_tax_of_an_invoice_is_received_in_parts() {
        let totals = mixed(&[
            (VatKind::Healing, 0, 10_000),
            (VatKind::Standard, 19, 11_900),
            (VatKind::Reduced, 7, 5_350),
        ]);
        let pay = |before: i64, amount: i64, reverses: bool| {
            let p = LedgerPayment {
                id: "p".into(),
                invoice_id: "i".into(),
                day: today(),
                amount: Cents(amount),
                way: PaymentWay::Transfer,
                reverses: reverses.then(|| "o".into()),
                paid_before: Cents(before),
                origin: Origin {
                    created_at: String::new(),
                    author: String::new(),
                },
            };
            taxed_parts(&p, &totals)
        };
        let tax = |parts: &[TaxedPart]| {
            KINDS.map(|kind| {
                parts
                    .iter()
                    .filter(|p| p.kind == kind)
                    .map(|p| p.tax.0)
                    .sum::<i64>()
            })
        };
        for rates in [
            vec![27_250],
            vec![1, 27_249],
            vec![9_083, 9_083, 9_084],
            vec![5, 5, 7, 11, 27_222],
        ] {
            let (mut before, mut sum) = (0, [0; 4]);
            for amount in rates {
                let (parts, excess) = pay(before, amount, false);
                assert_eq!(excess, Cents::ZERO);
                assert_eq!(parts.iter().map(|p| p.gross.0).sum::<i64>(), amount);
                for (sum, t) in sum.iter_mut().zip(tax(&parts)) {
                    *sum += t;
                }
                // Undone exactly, whatever was rounded.
                let (undone, _) = pay(before, -amount, true);
                assert_eq!(tax(&undone), tax(&parts).map(|t| -t));
                before += amount;
            }
            assert_eq!(sum, [0, 0, 1_900, 350]);
        }
        let (parts, excess) = pay(27_250, 500, false);
        assert_eq!((parts, excess), (vec![], Cents(500)));
    }

    /// Many invoices and payments: no cent is lost or invented.
    #[test]
    fn divided_payments_always_add_up() {
        let mut seed = 7_u64;
        let mut next = |below: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            i64::try_from((seed >> 33) % u64::try_from(below).unwrap()).unwrap()
        };
        for _ in 0..3_000 {
            let parts: Vec<_> = [
                (VatKind::Healing, 0),
                (VatKind::Standard, 19),
                (VatKind::Reduced, 7),
            ]
            .into_iter()
            .map(|(kind, percent)| (kind, percent, next(20_000)))
            .collect();
            let t = mixed(&parts);
            let (mut paid, mut kept) = (0, HashMap::<VatKind, i64>::new());
            while paid < t.gross.0 {
                let amount = 1 + next(t.gross.0 - paid);
                let shares = divide(Cents(paid), Cents(amount), &t);
                assert_eq!(sum(&shares), amount);
                for (kind, c) in shares.kinds {
                    assert!(c > Cents::ZERO, "{parts:?} {paid} {amount}");
                    *kept.entry(kind).or_default() += c.0;
                }
                paid += amount;
            }
            for (kind, _, gross) in parts {
                assert_eq!(kept.get(&kind).copied().unwrap_or_default(), gross);
            }
        }
    }

    #[test]
    fn values_for_a_spreadsheet() {
        for (cents, text) in [
            (0, "0,00"),
            (-5, "-0,05"),
            (123_456, "1234,56"),
            (-100, "-1,00"),
        ] {
            assert_eq!(decimal(Cents(cents)), text);
        }
        assert_eq!(plain("=cmd|x"), "'=cmd|x");
        assert_eq!(plain("Anna Müller"), "Anna Müller");
        assert_eq!(
            moment("2026-12-24T06:57:11.20757968Z"),
            "2026-12-24 06:57:11"
        );
    }

    /// The columns must be exactly these: DATEV refuses the file otherwise.
    #[test]
    fn the_datev_format_has_125_columns() {
        let c = datev_columns();
        assert_eq!(c.len(), 125);
        for (n, name) in [
            (1, "Umsatz (ohne Soll/Haben-Kz)"),
            (7, "Konto"),
            (8, "Gegenkonto (ohne BU-Schlüssel)"),
            (10, "Belegdatum"),
            (11, "Belegfeld 1"),
            (14, "Buchungstext"),
            (20, "Beleglink"),
            (21, "Beleginfo - Art 1"),
            (37, "KOST1 - Kostenstelle"),
            (48, "Zusatzinformation - Art 1"),
            (88, "Stück"),
            (114, "Festschreibung"),
            (115, "Leistungsdatum"),
            (125, "Abw. Skontokonto"),
        ] {
            assert_eq!(c[n - 1], name, "{n}");
        }
    }

    #[test]
    fn datev_settings_are_checked() {
        let known = DatevSettings {
            consultant: 1001,
            client: 1,
            ..DatevSettings::skr03()
        };
        assert_eq!(known.check().unwrap(), 4);
        for wrong in [
            DatevSettings::skr03(),
            DatevSettings {
                client: 100_000,
                ..known.clone()
            },
            DatevSettings {
                consultant: 1000,
                ..known.clone()
            },
            DatevSettings {
                bank: 12_000,
                ..known.clone()
            },
            DatevSettings {
                reduced: 0,
                ..known
            },
        ] {
            assert!(wrong.check().is_err(), "{wrong:?}");
        }
    }

    struct Example {
        tmp: TempDir,
        s: Session,
        /// Healing 100.00 and taxed 119.00, paid in part.
        first: InvoiceNumber,
        /// Cancelled.
        second: InvoiceNumber,
        third: InvoiceNumber,
    }

    fn payment(amount: i64) -> NewPayment {
        NewPayment {
            day: today(),
            amount: Cents(amount),
            way: PaymentWay::Transfer,
            reference: "Danke für die Migränebehandlung".into(),
            bank_key: String::new(),
        }
    }

    /// Three documents of today and what followed.
    fn example() -> Example {
        let (tmp, _dir, mut s, patient) = setup();
        s.add_entry(patient, EntryKind::Diagnose, "Kreuzschmerz", None)
            .unwrap();
        s.record_services(
            patient,
            &[
                service("Akupunktur", 10_000, VatKind::Healing),
                service("Wellness; \"Massage\"", 11_900, VatKind::Standard),
            ],
        )
        .unwrap();
        let first = issue(&mut s, patient);
        s.add_payment(&first.id, &payment(10_950)).unwrap();
        s.set_closing(&first.id, Some(&Closing::Settled)).unwrap();
        s.record_services(patient, &[service("Beratung", 2_600, VatKind::Healing)])
            .unwrap();
        let second = issue(&mut s, patient);
        let third = s.cancel_invoice(&second.id, false).unwrap();
        Example {
            tmp,
            s,
            first: first.number,
            second: second.number,
            third: third.number,
        }
    }

    impl Example {
        fn export(&mut self, what: &LedgerExport) -> (Vec<u8>, ExportSummary) {
            let day = today();
            let dest = self.tmp.path().join(what.file_name(day, day));
            let _ = std::fs::remove_file(&dest);
            let summary = self.s.export_ledger(day, day, what, &dest).unwrap();
            (std::fs::read(dest).unwrap(), summary)
        }
    }

    fn text(data: &[u8]) -> String {
        String::from_utf8(data.to_vec()).unwrap()
    }

    #[test]
    fn the_lists_show_every_document_and_payment() {
        let mut e = example();
        let day = german(today());
        let (data, summary) = e.export(&LedgerExport::Invoices { names: true });
        assert_eq!(
            summary,
            ExportSummary {
                invoices: 3,
                payments: 1,
                bookings: 0,
                settled_without_payment: 1
            }
        );
        let list = text(&data);
        let rows: Vec<&str> = list.trim_start_matches('\u{feff}').lines().collect();
        assert_eq!(rows.len(), 4);
        let due = german(today().checked_add(14.days()).unwrap());
        assert_eq!(
            rows[1],
            format!(
                "{};Rechnung;{day};{due};Anna Müller;;;100,00;0,00;100,00;19,00;0,00;0,00;219,00;\
                 109,50;0,00;Erledigt",
                e.first
            )
        );
        assert_eq!(
            rows[2],
            format!(
                "{};Rechnung;{day};{due};Anna Müller;;{};26,00;0,00;0,00;0,00;0,00;0,00;26,00;\
                 0,00;0,00;Storniert",
                e.second, e.third
            )
        );
        assert!(rows[3].contains(";-26,00;") && rows[3].contains(&e.second.to_string()));

        let list = text(&e.export(&LedgerExport::Payments { names: false }).0);
        assert_eq!(
            list.lines().nth(1).unwrap(),
            format!(
                "{day};109,50;Überweisung;{};50,00;0,00;59,50;0,00;0,00;",
                e.first
            )
        );
        assert!(!list.contains("Müller"), "without names");
    }

    fn fields(line: &str) -> Vec<&str> {
        line.split(';').collect()
    }

    #[test]
    fn a_booking_file_for_datev() {
        let mut e = example();
        let settings = DatevSettings {
            consultant: 1001,
            client: 55,
            ..DatevSettings::skr03()
        };
        let what = LedgerExport::Datev(settings.clone());
        assert!(what.file_name(today(), today()).starts_with("EXTF_"));
        let latin = |data: Vec<u8>| data.into_iter().map(char::from).collect::<String>();

        let file = latin(e.export(&what).0);
        assert!(file.ends_with("\r\n"));
        let lines: Vec<&str> = file.split_terminator("\r\n").collect();
        let head = fields(lines[0]);
        assert_eq!(head.len(), 31);
        assert_eq!(
            head[..5],
            ["\"EXTF\"", "700", "21", "\"Buchungsstapel\"", "13"]
        );
        assert_eq!(head[5].len(), 17);
        assert_eq!(
            head[10..14],
            ["1001", "55", &format!("{}0101", today().year()), "4"]
        );
        assert_eq!(head[21], "\"EUR\"");
        assert!(lines[1].starts_with("Umsatz") && lines[1].contains("BU-Schlüssel"));
        // Income only: the payment, divided.
        let rows: Vec<Vec<&str>> = lines[2..].iter().map(|l| fields(l)).collect();
        let short: Vec<_> = rows.iter().map(|r| (r[0], r[1], r[6], r[7])).collect();
        assert_eq!(
            short,
            [
                ("50,00", "\"S\"", "1200", "8100"),
                ("59,50", "\"S\"", "1200", "8400")
            ]
        );
        assert!(rows.iter().all(|r| r.len() == 125));
        assert_eq!(rows[0][9], today().strftime("%d%m").to_string());
        assert_eq!(rows[0][10], format!("\"{}\"", e.first));
        assert_eq!(rows[0][13], format!("\"Zahlung zu Rechnung {}\"", e.first));
        assert_eq!(
            e.s.datev_settings().unwrap(),
            settings,
            "kept for next time"
        );

        // With claims: invoices on the day of issue, the cancellation reversed.
        let claims = DatevSettings {
            with_claims: true,
            ..settings
        };
        let file = latin(e.export(&LedgerExport::Datev(claims)).0);
        let short: Vec<_> = file
            .split_terminator("\r\n")
            .skip(2)
            .map(fields)
            .map(|r| (r[0], r[1], r[6], r[7]))
            .collect();
        assert_eq!(
            short,
            [
                ("100,00", "\"S\"", "1410", "8100"),
                ("119,00", "\"S\"", "1410", "8400"),
                ("26,00", "\"S\"", "1410", "8100"),
                ("26,00", "\"H\"", "1410", "8100"),
                ("109,50", "\"S\"", "1200", "1410"),
            ]
        );
    }

    /// Files of the archive by name.
    pub(super) fn unzip(data: &[u8]) -> HashMap<String, String> {
        let mut z = zip::ZipArchive::new(Cursor::new(data)).unwrap();
        (0..z.len())
            .map(|n| {
                let mut f = z.by_index(n).unwrap();
                let mut content = String::new();
                f.read_to_string(&mut content).unwrap();
                (f.name().unwrap().to_string(), content)
            })
            .collect()
    }

    /// What `index.xml` says about each table: file and columns with kind.
    fn described(index: &str) -> Vec<(String, Vec<(String, String)>)> {
        let value = |s: &str, tag: &str| {
            let from = s.find(&format!("<{tag}>")).unwrap() + tag.len() + 2;
            s[from..from + s[from..].find(&format!("</{tag}>")).unwrap()].to_owned()
        };
        index
            .split("<Table>")
            .skip(1)
            .map(|t| {
                let columns = t
                    .replace("VariablePrimaryKey", "VariableColumn")
                    .split("<VariableColumn>")
                    .skip(1)
                    .map(|c| {
                        let kind = ["AlphaNumeric", "Date", "Numeric"]
                            .into_iter()
                            .find(|k| c.contains(&format!("<{k}")))
                            .unwrap();
                        (value(c, "Name"), kind.to_owned())
                    })
                    .collect();
                (value(t, "URL"), columns)
            })
            .collect()
    }

    /// Every table has the columns that `index.xml` names, and their kinds.
    pub(super) fn check_described(files: &HashMap<String, String>) {
        for (file, columns) in described(&files["index.xml"]) {
            let mut csv = csv::ReaderBuilder::new()
                .delimiter(b';')
                .from_reader(files[&file].as_bytes());
            let names: Vec<&str> = columns.iter().map(|(n, _)| n.as_str()).collect();
            assert_eq!(csv.headers().unwrap().iter().collect::<Vec<_>>(), names);
            for row in csv.records().map(Result::unwrap) {
                assert_eq!(row.len(), columns.len(), "{file}");
                for (value, (name, kind)) in row.iter().zip(&columns) {
                    let fits = match kind.as_str() {
                        "Date" => value.len() == 10 && value.split('.').count() == 3,
                        "Numeric" => value.replace(',', ".").parse::<f64>().is_ok(),
                        _ => true,
                    };
                    assert!(fits, "{file} {name}: {value}");
                }
            }
        }
    }

    /// REQ-GOBD-4: the tables fit to their description, and every row leads
    /// to its invoice.
    #[test]
    fn req_gobd_4_the_audit_data_fit_to_their_description() {
        let mut e = example();
        let reason = "Rechnungen nach der Sicherung fehlen";
        e.s.set_next_invoice_number(40, reason).unwrap();
        let everything = LedgerExport::Audit {
            names: true,
            services: true,
            accounting: true,
            files: true,
        };
        let files = unzip(&e.export(&everything).0);
        assert_eq!(files[DTD_NAME], DTD);
        let index = &files["index.xml"];
        assert!(index.contains(&format!("<!DOCTYPE DataSet SYSTEM \"{DTD_NAME}\">")));
        assert!(index.contains("12/345/67890"));
        let tables = described(index);
        assert_eq!(tables.len() + 2, files.len());
        check_described(&files);
        // Every row leads to its invoice.
        let mut numbers = Vec::new();
        for (file, columns) in &tables {
            let Some(invoice) = columns.iter().position(|(name, _)| name == NUMBER) else {
                continue;
            };
            let mut csv = csv::ReaderBuilder::new()
                .delimiter(b';')
                .from_reader(files[file].as_bytes());
            for row in csv.records().map(Result::unwrap) {
                if file == "Rechnungen.csv" {
                    numbers.push(row[invoice].to_owned());
                }
                assert!(numbers.iter().any(|n| n == &row[invoice]), "{file}");
            }
        }
        assert_eq!(numbers.len(), 3);
        assert_eq!(files["Zahlungen.csv"].lines().count(), 2);
        assert!(files["Positionen.csv"].contains("\"Wellness; 'Massage'\""));
        assert!(files["Vermerke.csv"].contains("\"Erledigt\""));
        let series = &files["Nummernfolge.csv"];
        assert!(
            series.contains(&format!("-00040\";\"{reason}\"")),
            "{series}"
        );
    }

    /// Handed to the tax adviser, and corrected afterwards: the correction has
    /// the day of the payment, so the next period's file does not hold it.
    #[test]
    fn corrections_after_an_export_are_named() {
        let mut e = example();
        let datev = LedgerExport::Datev(DatevSettings {
            consultant: 1001,
            client: 55,
            ..DatevSettings::skr03()
        });
        let list = LedgerExport::Payments { names: false };
        assert_eq!(e.s.late_payments(&datev).unwrap(), []);
        e.export(&datev);
        assert_eq!(e.s.late_payments(&datev).unwrap(), []);
        let id = e.s.invoices(&InvoiceFilter::default()).unwrap();
        let id = id.iter().find(|i| i.number == e.first).unwrap().id.clone();
        let paid = e.s.invoice(&id).unwrap().payments[0].id.clone();
        e.s.reverse_payment(&paid).unwrap();
        e.s.add_payment(&id, &payment(500)).unwrap();
        let late: Vec<_> =
            e.s.late_payments(&datev)
                .unwrap()
                .iter()
                .map(|p| (p.number, p.day, p.amount.0))
                .collect();
        assert_eq!(late, [(e.first, today(), -10_950), (e.first, today(), 500)]);
        assert_eq!(
            e.s.late_payments(&list).unwrap(),
            [],
            "this list was never saved"
        );
        // A month without bookings counts as saved, a day to come does not.
        let (day, dest) = (today(), e.tmp.path().join("leer.csv"));
        let before = day.checked_sub(3.days()).unwrap();
        let known = DatevSettings {
            consultant: 1001,
            client: 55,
            ..DatevSettings::skr03()
        };
        if before.year() == day.year() {
            let datev = LedgerExport::Datev(known);
            assert!(e.s.export_ledger(before, before, &datev, &dest).is_err());
            let back = NewPayment {
                day: before,
                ..payment(100)
            };
            e.s.add_payment(&id, &back).unwrap();
            assert_eq!(e.s.late_payments(&datev).unwrap().len(), 3);
        }
        let next = day.checked_add(1.day()).unwrap();
        assert!(e.s.export_ledger(next, next, &list, &dest).is_err());
        assert_eq!(
            e.s.exported()
                .unwrap()
                .iter()
                .filter(|x| x.kind == "payments")
                .count(),
            0
        );

        // Saved again, everything is in it.
        e.export(&datev);
        let left = e.s.late_payments(&datev).unwrap();
        assert!(left.iter().all(|p| p.day == before), "{left:?}");
        assert!(e.s.verify(None).unwrap().0.is_ok());
    }

    #[test]
    fn a_later_export_replaces_those_it_contains() {
        let at = Timestamp::now();
        let new = |kind: &str, from, to| Exported {
            kind: kind.into(),
            from,
            to,
            at,
        };
        let (jan, feb) = (date(2026, 1, 1), date(2026, 2, 1));
        let mut list = Vec::new();
        for (from, to) in [(jan, date(2026, 1, 31)), (feb, date(2026, 2, 28))] {
            remember(&mut list, new("datev", from, to));
            remember(&mut list, new("payments", from, to));
        }
        assert_eq!(list.len(), 4);
        remember(&mut list, new("datev", jan, date(2026, 12, 31)));
        assert_eq!(list.len(), 3, "both months of DATEV are replaced");
        remember(&mut list, new("payments", feb, date(2026, 3, 31)));
        assert_eq!(list.len(), 3);
    }

    /// A wrong payment in one year, the right one in the next, then the wrong
    /// one is taken back. Neither year may keep anything of the wrong one.
    #[test]
    fn a_reversal_takes_back_exactly_what_was_booked() {
        let t = mixed(&[
            (VatKind::Healing, 0, 5_000),
            (VatKind::Standard, 19, 11_900),
        ]);
        let row = |before: i64, amount: i64, reverses: bool| LedgerPayment {
            id: "p".into(),
            invoice_id: "i".into(),
            day: today(),
            amount: Cents(amount),
            way: PaymentWay::Transfer,
            reverses: reverses.then(|| "o".into()),
            paid_before: Cents(before),
            origin: Origin {
                created_at: String::new(),
                author: String::new(),
            },
        };
        for (before, amount) in [(0, 16_900), (3_333, 7_777), (16_000, 2_000), (900, -900)] {
            let booked = shares(&row(before, amount, false), &t);
            let undone = shares(&row(before, -amount, true), &t);
            assert_eq!(sum(&undone), -amount);
            assert_eq!(undone.excess.0, -booked.excess.0);
            for ((kind, a), (same, b)) in booked.kinds.iter().zip(&undone.kinds) {
                assert_eq!((kind, a.0), (same, -b.0));
            }
        }
    }

    /// An invoice of an earlier period comes along when it is paid now.
    #[test]
    fn an_earlier_invoice_comes_with_its_payment() {
        let (tmp, _dir, mut s, patient) = setup();
        let id = old_invoice(&mut s, patient, 40, 5_000);
        s.add_payment(&id, &payment(5_000)).unwrap();
        let day = today();
        let dest = tmp.path().join("z3.zip");
        let what = LedgerExport::Audit {
            names: false,
            services: false,
            accounting: false,
            files: false,
        };
        let summary = s.export_ledger(day, day, &what, &dest).unwrap();
        assert_eq!((summary.invoices, summary.payments), (0, 1));
        let files = unzip(&std::fs::read(&dest).unwrap());
        assert!(files["Rechnungen.csv"].contains("\"nein\""));
        assert!(!files["Rechnungen.csv"].contains("Müller"));
    }

    /// REQ-DS-2: no export tells more than it says. The lines name services
    /// only on request.
    #[test]
    fn req_ds_2_exports_reveal_nothing_about_health() {
        let mut e = example();
        let known = DatevSettings {
            consultant: 1001,
            client: 1,
            with_claims: true,
            ..DatevSettings::skr04()
        };
        for what in [
            LedgerExport::Invoices { names: true },
            LedgerExport::Payments { names: true },
            LedgerExport::Datev(known),
            LedgerExport::Audit {
                names: true,
                services: false,
                accounting: false,
                files: false,
            },
        ] {
            let data = e.export(&what).0;
            let content: String = if matches!(what, LedgerExport::Audit { .. }) {
                unzip(&data).into_values().collect()
            } else {
                data.iter().copied().map(char::from).collect()
            };
            for secret in ["Kreuzschmerz", "Migr", "Akupunktur", "Massage", "Beratung"] {
                assert!(!content.contains(secret), "{what:?}: {secret}");
            }
            if matches!(what, LedgerExport::Datev(_)) {
                assert!(!content.contains("ller"), "no names in DATEV");
            }
        }
        let log = e.s.access_log(None, None, 10).unwrap();
        assert_eq!(
            log.iter()
                .filter(|r| r.action.starts_with("ledger_export: "))
                .count(),
            4
        );
        assert!(e.s.verify(None).unwrap().0.is_ok());
    }

    #[test]
    fn what_cannot_be_exported() {
        let (tmp, dir, mut s, patient) = setup();
        let day = today();
        let list = LedgerExport::Invoices { names: true };
        let dest = tmp.path().join("liste.csv");
        assert!(
            s.export_ledger(day, day, &list, &dest).is_err(),
            "nothing booked"
        );
        assert!(!dest.exists());
        s.record_services(patient, &[service("Akupunktur", 2_600, VatKind::Healing)])
            .unwrap();
        issue(&mut s, patient);
        let tomorrow = day.checked_add(1.day()).unwrap();
        assert!(s.export_ledger(tomorrow, day, &list, &dest).is_err());
        let known = DatevSettings {
            consultant: 1001,
            client: 1,
            ..DatevSettings::skr03()
        };
        let datev = LedgerExport::Datev(known);
        let last_year = day.checked_sub(1.year()).unwrap();
        assert!(s.export_ledger(last_year, day, &datev, &dest).is_err());
        assert!(
            s.export_ledger(day, day, &datev, &dest).is_err(),
            "no payments"
        );
        s.export_ledger(day, day, &list, &dest).unwrap();
        assert!(
            s.export_ledger(day, day, &list, &dest).is_err(),
            "nothing is overwritten"
        );
        s.create_user("tom", "Tom", Role::Therapeut, PASSWORD)
            .unwrap();
        drop(s);
        let mut tom = Session::unlock_with_kdf(&dir, "tom", PASSWORD, KDF).unwrap();
        let other = tmp.path().join("tom.csv");
        assert!(matches!(
            tom.export_ledger(day, day, &list, &other),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(tom.datev_settings(), Err(AppError::Forbidden)));
    }
}
