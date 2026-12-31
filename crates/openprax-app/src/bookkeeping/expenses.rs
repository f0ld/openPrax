//! Bookings, receipts and assets in the exports (P7-22, spec 4.7).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::ops::RangeInclusive;

use jiff::civil::Date;
use openprax_catalogs::euer;
use openprax_domain::accounting::{Side, YearItemKind};
use openprax_domain::booking::{BookingWay, LineData, LineDetails};
use openprax_domain::depreciation::Method;
use openprax_domain::{Cents, Permission};
use openprax_store::StoreError;
use openprax_store::assets::StoredAsset;
use openprax_store::bookings::StoredBooking;
use openprax_store::receipts::{Receipt, ReceiptFilter, ReceiptState};
use openprax_store::year_items::StoredYearItem;

use super::Column::{Date as Day, Money, Text, Whole};
use super::{AUTHOR, Booking, CREATED, ColumnDef, DatevSettings, Table, decimal, invalid, moment};
use crate::billing::german;
use crate::{AppError, Session};

/// Accounts next to those of the categories.
pub const INPUT_TAX: &str = "input_tax";
pub const OUTPUT_TAX: &str = "output_tax";

const WITHDRAWAL: &str = "withdrawal";
const DEPOSIT: &str = "deposit";

pub(super) const BOOKING: &str = "Buchung";
pub(super) const BOOKINGS: &str = "Buchungen";
pub(super) const RECEIPT: &str = "Beleg";
pub(super) const RECEIPTS: &str = "Belege";
pub(super) const ASSET: &str = "Anlage";
pub(super) const ASSETS: &str = "Anlagen";

/// Everything a Buchungsstapel with expenses may need an account for: key and
/// label, in the order of the form.
pub fn expense_accounts() -> impl Iterator<Item = (&'static str, &'static str)> {
    euer::categories()
        .map(|c| (c.key.as_str(), c.label.as_str()))
        .chain([
            (INPUT_TAX, "Abziehbare Vorsteuer"),
            (OUTPUT_TAX, "Umsatzsteuer aus sonstigen Einnahmen"),
        ])
}

fn label_of(key: &str) -> &str {
    expense_accounts()
        .find(|(k, _)| *k == key)
        .map_or(key, |(_, label)| label)
}

/// What the accounting holds about a period.
pub(super) struct Books {
    pub bookings: Vec<StoredBooking>,
    receipts: Vec<Receipt>,
    assets: Vec<StoredAsset>,
    /// With the time at which it was undone.
    items: Vec<(StoredYearItem, Option<String>)>,
    years: RangeInclusive<i16>,
}

impl Books {
    /// Whether nothing was entered for the period. Assets alone do not count:
    /// they are in every file.
    pub fn is_empty(&self) -> bool {
        self.bookings.is_empty() && self.receipts.is_empty() && self.items.is_empty()
    }

    /// Name in the archive and id of every receipt file.
    pub fn files(&self) -> Vec<(String, String)> {
        let name = |r: &Receipt| (file_name(r), r.id.clone());
        self.receipts.iter().map(name).collect()
    }
}

/// By the number, not by the name of the file: that one may say anything.
fn file_name(r: &Receipt) -> String {
    let ending = match r.mime.as_str() {
        "application/pdf" => "pdf",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/tiff" => "tif",
        "text/xml" | "application/xml" => "xml",
        "text/plain" => "txt",
        _ => "bin",
    };
    format!("{RECEIPTS}/{}.{ending}", r.number)
}

// --- DATEV ------------------------------------------------------------------

/// What a line is booked as: the key of its account, the one against it
/// (`None` is the bank), and the amount.
fn parts<'a>(b: &StoredBooking, l: &'a LineData) -> Vec<(&'a str, Option<&'static str>, Cents)> {
    let side = euer::category(&l.category).map(|c| c.side);
    // Only expenses can be paid with private money.
    let privately = b.data.way == BookingWay::Private;
    let against = privately.then_some(DEPOSIT);
    let tax = if side == Some(Side::Income) {
        OUTPUT_TAX
    } else {
        INPUT_TAX
    };
    // Private money for a private purpose is none of the practice.
    let private = if privately { Cents::ZERO } else { l.private };
    let mut all = vec![
        (
            l.category.as_str(),
            against,
            l.gross - l.private - l.vat_apart,
        ),
        (tax, against, l.vat_apart),
        (WITHDRAWAL, against, private),
    ];
    all.retain(|(_, _, amount)| *amount != Cents::ZERO);
    all
}

/// The rows for DATEV: what counts for the practice on the account of the
/// category, VAT and private parts on accounts of their own, each against the
/// bank or against the money of the owner.
pub(super) fn datev_rows(
    list: &[StoredBooking],
    s: &DatevSettings,
) -> Result<Vec<Booking>, AppError> {
    let mut missing = BTreeSet::new();
    let mut rows = Vec::new();
    for b in list {
        for l in &b.data.lines {
            let mut account = |key: &str| {
                s.accounts.get(key).copied().unwrap_or_else(|| {
                    missing.insert(label_of(key).to_owned());
                    0
                })
            };
            for (key, against, amount) in parts(b, l) {
                rows.push(Booking {
                    amount,
                    account: account(key),
                    against: against.map_or(s.bank, &mut account),
                    day: b.data.day,
                    reference: b
                        .receipts
                        .first()
                        .map_or_else(|| b.number.to_string(), |(_, n)| n.to_string()),
                    text: row_text(b, &l.text, key == WITHDRAWAL && l.category != WITHDRAWAL),
                });
            }
        }
    }
    if !missing.is_empty() {
        let list: Vec<_> = missing.into_iter().collect();
        return Err(invalid(format!(
            "Für den Buchungsstapel mit Ausgaben fehlen Konten: {}. Die Nummern kennt Ihre \
             Steuerberatung.",
            list.join(", ")
        )));
    }
    Ok(rows)
}

/// The number first: a name never stands where a program expects a formula.
fn row_text(b: &StoredBooking, line: &str, private: bool) -> String {
    let mut text = b.number.to_string();
    if let Some(undone) = b.reverses {
        let _ = write!(text, " Rücknahme von {undone}");
    }
    if private {
        // Without the reason.
        return text + " Privatanteil";
    }
    if let Some(r) = b
        .data
        .recurrence
        .filter(|_| b.number.year != b.data.day.year())
    {
        let _ = write!(text, " für {}", r.belongs_to);
    }
    let said = if line.is_empty() { &b.data.text } else { line };
    for part in [&b.data.party, said] {
        if !part.is_empty() {
            text += " ";
            text += part;
        }
    }
    text
}

// --- Tax audit (Z3) ---------------------------------------------------------

/// Tables with the receipts, bookings and assets of the period.
pub(super) fn tables(books: &Books, with_files: bool) -> Result<Vec<Table>, AppError> {
    Ok(vec![
        receipt_table(books, with_files),
        booking_table(books),
        link_table(books),
        asset_table(books),
        depreciation_table(books)?,
        line_table(books),
        item_table(books),
    ])
}

const BOOKING_LINK: ColumnDef = (BOOKING, Text, "Nummer der Buchung");
const ASSET_LINK: ColumnDef = (ASSET, Text, "Kennung der Anlage");

fn booking_table(books: &Books) -> Table {
    Table {
        name: BOOKINGS,
        about: "Ausgaben, sonstige Einnahmen, Entnahmen und Einlagen. Zahlungen auf Rechnungen \
                stehen in Zahlungen, Bargeld steht im Kassenbuch",
        key: 1,
        columns: vec![
            (BOOKING, Text, "Fortlaufende Nummer je Steuerjahr"),
            ("Steuerjahr", Whole, "Jahr, in dem die Buchung zählt"),
            ("Tag", Day, "Tag der Zahlung"),
            (
                "Faellig_am",
                Text,
                "Nur bei Zahlungen, die sich wiederholen: Tag der Fälligkeit",
            ),
            (
                "Geschaeftspartner",
                Text,
                "Wer bezahlt wurde oder bezahlt hat",
            ),
            ("Text", Text, "Zweck; bei einer Rücknahme der Grund"),
            ("Zahlungsweg", Text, "Bank oder privat ausgelegt"),
            (
                "Betrag",
                Money,
                "Betrag in Euro: Ausgaben positiv, Einnahmen negativ, Rücknahmen umgekehrt",
            ),
            (
                "Ruecknahme_von",
                Text,
                "Nummer der Buchung, die diese Zeile aufhebt",
            ),
            CREATED,
            AUTHOR,
        ],
        rows: books
            .bookings
            .iter()
            .map(|b| {
                let due = b.data.recurrence.map(|r| german(r.due_on));
                let undone = b.reverses.map(|n| n.to_string());
                vec![
                    b.number.to_string(),
                    b.number.year.to_string(),
                    german(b.data.day),
                    due.unwrap_or_default(),
                    b.data.party.clone(),
                    b.data.text.clone(),
                    b.data.way.label().to_owned(),
                    decimal(b.gross),
                    undone.unwrap_or_default(),
                    moment(&b.created_at),
                    b.author_name.clone(),
                ]
            })
            .collect(),
    }
}

/// What the law wants to know about gifts and entertainment (§ 4 Abs. 5 EStG).
fn particulars(d: &LineDetails) -> String {
    let mut parts = Vec::new();
    if let Some(e) = &d.entertainment {
        parts.push(format!("Anlass: {}", e.occasion));
        parts.push(format!("Teilnehmende: {}", e.participants));
        if !e.place.is_empty() {
            parts.push(format!("Ort: {}", e.place));
        }
        if let Some(day) = e.day {
            parts.push(format!("Tag: {}", german(day)));
        }
    }
    for g in &d.gifts {
        parts.push(format!("Geschenk an {}: {}", g.recipient, g.amount));
    }
    if let Some(day) = d.delivered_on {
        parts.push(format!("Geliefert am {}", german(day)));
    }
    parts.join("; ")
}

fn line_table(books: &Books) -> Table {
    Table {
        name: "Buchungszeilen",
        about: "Aufteilung der Buchungen",
        key: 2,
        columns: vec![
            BOOKING_LINK,
            ("Zeile", Whole, "Zeile der Buchung"),
            ("Art", Text, "Art der Ausgabe oder Einnahme"),
            ("Text", Text, "Bezeichnung"),
            ("Stueck", Whole, "Anzahl"),
            ("Betrag", Money, "Betrag in Euro mit Umsatzsteuer"),
            (
                "Steuersatz",
                Whole,
                "Umsatzsteuersatz in Prozent laut Beleg",
            ),
            ("Umsatzsteuer", Money, "Im Betrag enthalten, laut Beleg"),
            (
                "Davon_eigene_Zeile",
                Money,
                "Teil der Umsatzsteuer, der als Vorsteuer oder vereinnahmte Umsatzsteuer zählt",
            ),
            ("Davon_privat", Money, "Privater Teil des Betrags"),
            ("Angaben", Text, "Zu Geschenken und Bewirtung"),
            (ASSET, Text, "Kennung der Anlage, falls es um eine geht"),
        ],
        rows: books
            .bookings
            .iter()
            .flat_map(|b| {
                b.data.lines.iter().enumerate().map(|(n, l)| {
                    let asset = b.assets.iter().find(|(line, _)| *line == n);
                    vec![
                        b.number.to_string(),
                        (n + 1).to_string(),
                        label_of(&l.category).to_owned(),
                        l.text.clone(),
                        l.pieces.to_string(),
                        decimal(l.gross),
                        l.vat_percent.to_string(),
                        decimal(l.vat),
                        decimal(l.vat_apart),
                        decimal(l.private),
                        particulars(&l.details),
                        asset.map(|(_, id)| id.clone()).unwrap_or_default(),
                    ]
                })
            })
            .collect(),
    }
}

fn receipt_table(books: &Books, with_files: bool) -> Table {
    Table {
        name: RECEIPTS,
        about: "Belege zu den Buchungen und alle, die im Zeitraum eingegangen sind",
        key: 1,
        columns: vec![
            (RECEIPT, Text, "Fortlaufende Nummer je Jahr"),
            ("Art", Text, "Wie der Beleg in das Programm kam"),
            ("Eingang", Day, "Tag des Eingangs"),
            ("Dateiname", Text, "Name der Datei beim Hinzufügen"),
            ("Pruefsumme", Text, "SHA-256 der Datei"),
            ("Datei", Text, "Ort in diesem Archiv; leer: nicht beigefügt"),
            ("Stand", Text, "Gebucht, Offen oder Beiseitegelegt"),
            ("Grund", Text, "Warum der Beleg beiseitegelegt wurde"),
            CREATED,
            AUTHOR,
        ],
        rows: books
            .receipts
            .iter()
            .map(|r| {
                let (state, reason) = match &r.state {
                    ReceiptState::New => ("Offen", ""),
                    ReceiptState::Booked => ("Gebucht", ""),
                    ReceiptState::Discarded { reason, .. } => ("Beiseitegelegt", reason.as_str()),
                };
                vec![
                    r.number.to_string(),
                    r.kind.label().to_owned(),
                    german(r.received_on),
                    r.name.clone(),
                    r.sha256.as_str().to_owned(),
                    if with_files {
                        file_name(r)
                    } else {
                        String::new()
                    },
                    state.to_owned(),
                    reason.to_owned(),
                    moment(&r.added_at),
                    r.added_by.clone(),
                ]
            })
            .collect(),
    }
}

fn link_table(books: &Books) -> Table {
    Table {
        name: "Buchungsbelege",
        about: "Welcher Beleg zu welcher Buchung gehört",
        key: 2,
        columns: vec![BOOKING_LINK, (RECEIPT, Text, "Nummer des Belegs")],
        rows: books
            .bookings
            .iter()
            .flat_map(|b| {
                let row = |(_, n): &(String, _)| vec![b.number.to_string(), format!("{n}")];
                b.receipts.iter().map(row).collect::<Vec<_>>()
            })
            .collect(),
    }
}

fn asset_table(books: &Books) -> Table {
    Table {
        name: ASSETS,
        about: "Verzeichnis der Anlagen, auch früherer Jahre",
        key: 1,
        columns: vec![
            ASSET_LINK,
            ("Bezeichnung", Text, "Name in der Praxis"),
            ("Bemerkung", Text, "Zum Beispiel Seriennummer oder Standort"),
            ("Art", Text, "Gruppe in der Anlage AVEÜR"),
            ("Angeschafft_am", Day, "Tag der Lieferung"),
            (
                "Anschaffungskosten",
                Money,
                "Was abgeschrieben wird, in Euro",
            ),
            ("Netto", Money, "Preis ohne Umsatzsteuer"),
            ("Stueck", Whole, "Anzahl"),
            ("Abschreibung", Text, "Methode"),
            (
                "Nutzungsdauer",
                Text,
                "In Monaten, falls die Methode eine braucht",
            ),
            ("Abgang_am", Text, "Tag des Abgangs"),
            (
                "Abgang",
                Text,
                "Verkauft, ausgemustert oder privat übernommen",
            ),
            ("Irrtum", Text, "Warum der Eintrag nicht zählt"),
        ],
        rows: books
            .assets
            .iter()
            .map(|a| {
                let months = match a.data.method {
                    Method::Linear { months } | Method::Declining { months, .. } => {
                        months.to_string()
                    }
                    _ => String::new(),
                };
                let gone = a.disposal.as_ref();
                vec![
                    a.id.clone(),
                    a.data.name.clone(),
                    a.data.note.clone(),
                    a.data.kind.label().to_owned(),
                    german(a.data.acquired_on),
                    decimal(a.data.cost),
                    decimal(a.data.net),
                    a.data.pieces.to_string(),
                    a.data.method.label().to_owned(),
                    months,
                    gone.map(|d| german(d.day)).unwrap_or_default(),
                    gone.map(|d| d.kind.label().to_owned()).unwrap_or_default(),
                    a.void.clone().unwrap_or_default(),
                ]
            })
            .collect(),
    }
}

fn depreciation_table(books: &Books) -> Result<Table, StoreError> {
    let mut rows = Vec::new();
    for a in &books.assets {
        let Some(schedule) = a.schedule()? else {
            continue;
        };
        for y in schedule.years() {
            if books.years.contains(&y.year) {
                let mut row = vec![a.id.clone(), y.year.to_string()];
                row.extend(
                    [
                        y.opening,
                        y.additions,
                        y.regular,
                        y.special,
                        y.disposed,
                        y.closing,
                    ]
                    .map(decimal),
                );
                rows.push(row);
            }
        }
    }
    Ok(Table {
        name: "Abschreibungen",
        about: "Buchwerte der Anlagen in den Jahren des Zeitraums, in Euro",
        key: 2,
        columns: vec![
            ASSET_LINK,
            ("Jahr", Whole, "Steuerjahr"),
            ("Anfang", Money, "Buchwert am Anfang des Jahres"),
            ("Zugang", Money, "Im Jahr angeschafft"),
            ("Abschreibung", Money, "Abschreibung des Jahres"),
            ("Sonderabschreibung", Money, "Nach § 7g Abs. 5 EStG"),
            ("Abgang", Money, "Restbuchwert beim Abgang"),
            ("Ende", Money, "Buchwert am Ende des Jahres"),
        ],
        rows,
    })
}

fn item_table(books: &Books) -> Table {
    let kind = |k: YearItemKind| k.label().to_owned();
    Table {
        name: "Jahreswerte",
        about: "Pauschalen und Summen ohne eigene Zahlung",
        key: 0,
        columns: vec![
            ("Jahr", Whole, "Steuerjahr"),
            ("Art", Text, "Worum es geht"),
            ("Betrag", Money, "Betrag in Euro"),
            ("Bemerkung", Text, "Wie der Betrag ermittelt wurde"),
            (
                "Zurueckgenommen_am",
                Text,
                "Zeitpunkt, Weltzeit (UTC); leer: der Wert zählt",
            ),
            CREATED,
            AUTHOR,
        ],
        rows: books
            .items
            .iter()
            .map(|(i, undone)| {
                vec![
                    i.year.to_string(),
                    kind(i.kind()),
                    decimal(i.amount),
                    i.data.note.clone(),
                    undone.as_deref().map(moment).unwrap_or_default(),
                    moment(&i.created_at),
                    i.author_name.clone(),
                ]
            })
            .collect(),
    }
}

/// Which period is locked, and every time it was opened again.
pub(super) fn lock_table(locks: &[openprax_store::year_close::PeriodLock]) -> Table {
    Table {
        name: "Festschreibungen",
        about: "Bis zu welchem Tag die Bücher festgeschrieben wurden",
        key: 0,
        columns: vec![
            ("Bis", Text, "Letzter festgeschriebener Tag; leer: keiner"),
            ("Grund", Text, "Begründung, falls wieder geöffnet wurde"),
            CREATED,
            AUTHOR,
        ],
        rows: locks
            .iter()
            .map(|l| {
                vec![
                    l.until.map(german).unwrap_or_default(),
                    l.reason.clone(),
                    moment(&l.created_at),
                    l.author_name.clone(),
                ]
            })
            .collect(),
    }
}

// --- Session ----------------------------------------------------------------

impl Session {
    /// Bookings paid in the period. One of January may belong to the year
    /// before, and one of December to the next.
    fn bookings_paid(&self, from: Date, to: Date) -> Result<Vec<StoredBooking>, AppError> {
        let mut list = Vec::new();
        for year in from.year() - 1..=to.year() + 1 {
            list.extend(self.store.year_bookings(year)?);
        }
        list.retain(|b| (from..=to).contains(&b.data.day));
        list.sort_by_key(|b| (b.data.day, b.number));
        Ok(list)
    }

    /// Only what is paid in the period, for DATEV.
    pub(super) fn datev_bookings(
        &self,
        from: Date,
        to: Date,
    ) -> Result<Vec<StoredBooking>, AppError> {
        self.require(Permission::Accounting)?;
        self.bookings_paid(from, to)
    }

    /// Everything for a tax audit: what was paid in the period, and what
    /// counts in a year that lies in it as a whole.
    pub(super) fn audit_books(&self, from: Date, to: Date) -> Result<Books, AppError> {
        self.require(Permission::Accounting)?;
        let years = from.year()..=to.year();
        let whole = |year: i16| {
            from <= jiff::civil::date(year, 1, 1) && jiff::civil::date(year, 12, 31) <= to
        };
        let mut bookings = self.bookings_paid(from, to)?;
        let known: HashSet<String> = bookings.iter().map(|b| b.id.clone()).collect();
        let mut items = Vec::new();
        for year in years.clone().filter(|y| whole(*y)) {
            let more = self.store.year_bookings(year)?.into_iter();
            bookings.extend(more.filter(|b| !known.contains(&b.id)));
            items.extend(self.store.year_item_history(year)?);
        }
        bookings.sort_by_key(|b| (b.data.day, b.number));

        let mut receipts = BTreeMap::new();
        for year in self.store.receipt_years()? {
            for r in self.store.receipts(ReceiptFilter::Year(year))? {
                receipts.insert(r.number, r);
            }
        }
        let linked: HashSet<_> = bookings
            .iter()
            .flat_map(|b| b.receipts.iter().map(|(_, n)| *n))
            .collect();
        receipts.retain(|n, r| linked.contains(n) || (from..=to).contains(&r.received_on));
        Ok(Books {
            bookings,
            receipts: receipts.into_values().collect(),
            assets: self.store.assets(true)?,
            items,
            years,
        })
    }

    /// Key and label of every account that the bookings of a period need.
    pub fn needed_accounts(
        &self,
        from: Date,
        to: Date,
    ) -> Result<Vec<(&'static str, &'static str)>, AppError> {
        let list = self.datev_bookings(from, to)?;
        let mut needed = HashSet::new();
        for b in &list {
            for (key, against, _) in b.data.lines.iter().flat_map(|l| parts(b, l)) {
                needed.extend([Some(key), against].into_iter().flatten());
            }
        }
        let all = expense_accounts();
        Ok(all.filter(|(key, _)| needed.contains(key)).collect())
    }

    /// Bookings entered for a period after it was exported for DATEV: the tax
    /// adviser does not know them.
    pub fn late_bookings(&self) -> Result<Vec<StoredBooking>, AppError> {
        self.require(Permission::Accounting)?;
        let mut exports = self.exported()?;
        exports.retain(|e| e.kind == super::EXPENSES_KIND);
        let mut late = Vec::new();
        for e in &exports {
            let replaced = |day| exports.iter().any(|o| o.at > e.at && o.covers(day));
            late.extend(self.bookings_paid(e.from, e.to)?.into_iter().filter(|b| {
                let entered = b.created_at.parse::<jiff::Timestamp>();
                !replaced(b.data.day) && entered.is_ok_and(|t| t > e.at)
            }));
        }
        Ok(late)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use jiff::ToSpan;
    use jiff::civil::date;
    use openprax_domain::Role;
    use openprax_domain::accounting::{AssetKind, ReceiptKind, VatRegime};
    use openprax_domain::assets::AssetData;
    use openprax_domain::billing::{PaymentWay, VatKind};
    use openprax_domain::booking::{BookingData, Entertainment, LineData, Recurrence};
    use openprax_domain::tax_year::YearAnswers;
    use openprax_domain::year_items::{Basis, YearItemData};
    use openprax_store::attachments::ContentHash;
    use openprax_store::bookings::{BookedAsset, NewBooking};
    use openprax_store::invoices::NewPayment;
    use openprax_store::receipts::{Added, NewReceipt};
    use openprax_store::retention::today;
    use tempfile::TempDir;

    use super::*;
    use crate::billing::tests::{KDF, issue, service, setup};
    use crate::bookkeeping::tests::{check_described, unzip};
    use crate::{DataDir, LedgerExport};

    const PDF: &[u8] = b"%PDF-1.7 Rechnung";

    fn taxed() -> YearAnswers {
        YearAnswers {
            vat_regime: Some(VatRegime::Regular),
            input_tax: Some(true),
            ..YearAnswers::default()
        }
    }

    fn line(key: &str, cents: i64, vat: u8, private: u8) -> LineData {
        let category = euer::category(key).unwrap();
        LineData::new(category, Cents(cents), vat, private, &taxed())
    }

    fn data(day: Date, lines: Vec<LineData>) -> BookingData {
        BookingData {
            day,
            recurrence: None,
            party: "Muster GmbH".into(),
            text: "Mai".into(),
            way: BookingWay::Transfer,
            bank: None,
            lines,
        }
    }

    fn book(
        s: &mut Session,
        data: &BookingData,
        receipts: &[String],
        assets: &[(usize, BookedAsset)],
    ) -> StoredBooking {
        let new = NewBooking {
            data,
            receipts,
            assets,
            draft: None,
        };
        s.add_booking(&new).unwrap()
    }

    fn receipt(s: &mut Session, name: &str, content: &[u8]) -> Receipt {
        let new = NewReceipt {
            kind: ReceiptKind::File,
            received_on: today(),
            name,
            data: content,
        };
        match s.store.add_receipt(s.me(), &new).unwrap() {
            Added::New(r) => r,
            Added::Known(r) => panic!("{r:?}"),
        }
    }

    /// Two days of this year on which everything of the test was paid.
    fn period() -> (Date, Date) {
        let year = today().year();
        (date(year, 1, 1), date(year, 12, 31))
    }

    /// Bookings of every kind, all paid on the first of January.
    fn practice() -> (TempDir, DataDir, Session) {
        let (tmp, dir, mut s, _) = setup();
        let (day, _) = period();
        s.save_year_answers(day.year(), &taxed()).unwrap();
        let bill = receipt(&mut s, "=Telefon.pdf", PDF);
        // 119 € with 20 % private use, and a dinner.
        let mut dinner = line("entertainment", 5_000, 0, 0);
        dinner.details.entertainment = Some(Entertainment {
            participants: "Berta Beispiel".into(),
            occasion: "Kooperation".into(),
            restaurant: true,
            ..Entertainment::default()
        });
        let both = data(day, vec![line("telecom", 11_900, 19, 20), dinner]);
        book(&mut s, &both, &[bill.id], &[]);
        let couch = AssetData {
            name: "Behandlungsliege".into(),
            note: String::new(),
            kind: AssetKind::Other,
            electric: false,
            acquired_on: day,
            cost: Cents(120_000),
            net: Cents(120_000),
            pieces: 1,
            method: Method::Linear { months: 120 },
            opening: None,
        };
        let bought = data(day, vec![line("asset", 120_000, 0, 0)]);
        book(&mut s, &bought, &[], &[(0, BookedAsset::New(couch))]);
        let privately = BookingData {
            way: BookingWay::Private,
            ..data(day, vec![line("supplies", 1_000, 0, 50)])
        };
        let wrong = book(&mut s, &privately, &[], &[]);
        s.reverse_booking(&wrong.id, "doppelt „erfasst“", false)
            .unwrap();
        let interest = data(day, vec![line("income_exempt", -700, 0, 0)]);
        book(&mut s, &interest, &[], &[]);
        (tmp, dir, s)
    }

    fn settings(but: &[&str]) -> DatevSettings {
        let accounts = expense_accounts()
            .filter(|(key, _)| !but.contains(key))
            .zip(5000..)
            .map(|((key, _), n)| (key.to_owned(), n));
        DatevSettings {
            consultant: 1001,
            client: 55,
            expenses: true,
            accounts: accounts.collect(),
            ..DatevSettings::skr03()
        }
    }

    fn export(s: &mut Session, dir: &Path, what: &LedgerExport) -> Result<Vec<u8>, AppError> {
        let (from, to) = period();
        let dest = dir.join(what.file_name(from, to));
        let _ = std::fs::remove_file(&dest);
        s.export_ledger(from, to, what, &dest)?;
        Ok(std::fs::read(dest).unwrap())
    }

    fn rows(files: &HashMap<String, String>, table: &str) -> Vec<HashMap<String, String>> {
        csv::ReaderBuilder::new()
            .delimiter(b';')
            .from_reader(files[&format!("{table}.csv")].as_bytes())
            .deserialize()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn expenses_for_datev() {
        let (tmp, _dir, mut s) = practice();
        let all = settings(&[]);
        let file = export(&mut s, tmp.path(), &LedgerExport::Datev(all.clone())).unwrap();
        let file: String = file.into_iter().map(char::from).collect();
        let list: Vec<Vec<&str>> = file
            .split_terminator("\r\n")
            .skip(2)
            .map(|l| l.split(';').collect())
            .collect();
        assert!(list.iter().all(|r| r.len() == 125));
        let account = |key: &str| all.accounts[key].to_string();
        let found: Vec<_> = list
            .iter()
            .map(|r| (r[0], r[1], r[6].to_owned(), r[7].to_owned()))
            .collect();
        let bank = "1200".to_owned();
        let row = |sum, side, key: &str, against: &str| (sum, side, account(key), against.into());
        assert_eq!(
            found,
            [
                // 119 €: 23.80 € are private, 15.20 € input tax.
                row("80,00", "\"S\"", "telecom", &bank),
                row("15,20", "\"S\"", INPUT_TAX, &bank),
                row("23,80", "\"S\"", WITHDRAWAL, &bank),
                row("50,00", "\"S\"", "entertainment", &bank),
                row("1200,00", "\"S\"", "asset", &bank),
                row("5,00", "\"S\"", "supplies", &account(DEPOSIT)),
                row("5,00", "\"H\"", "supplies", &account(DEPOSIT)),
                row("7,00", "\"H\"", "income_exempt", &bank),
            ]
        );
        let year = today().year();
        assert_eq!(list[0][10], format!("\"B{year}-0001\""));
        assert_eq!(list[0][13], format!("\"{year}/0001 Muster GmbH Mai\""));
        assert_eq!(list[2][13], format!("\"{year}/0001 Privatanteil\""));
        let undone =
            format!("\"{year}/0004 Rücknahme von {year}/0003 Muster GmbH doppelt 'erfas\"");
        assert_eq!(list[6][13], undone, "60 characters");
        assert_eq!(s.datev_settings().unwrap(), all, "kept for next time");
    }

    /// Nothing is guessed: which accounts fit is for the tax adviser to say.
    #[test]
    fn missing_accounts_are_named() {
        let (tmp, _dir, mut s) = practice();
        let refused = |s: &mut Session, set: DatevSettings| {
            let done = export(s, tmp.path(), &LedgerExport::Datev(set));
            done.unwrap_err().to_string()
        };
        let none = refused(&mut s, settings(&["telecom", INPUT_TAX, "rent"]));
        assert!(
            none.contains("Abziehbare Vorsteuer, Telefon und Internet."),
            "{none}"
        );
        assert!(!none.contains("Miete"), "not needed: {none}");
        let (from, to) = period();
        let needed: Vec<_> = s.needed_accounts(from, to).unwrap();
        let labels: Vec<_> = needed.iter().map(|(_, l)| *l).collect();
        for label in ["Abziehbare Vorsteuer", "Telefon und Internet"] {
            assert!(labels.contains(&label), "{labels:?}");
        }
        assert!(needed.iter().any(|(key, _)| *key == DEPOSIT));
        assert!(!needed.iter().any(|(key, _)| *key == "rent"));
        let keys: Vec<_> = needed.iter().map(|(key, _)| *key).collect();
        let mut set = settings(&[]);
        set.accounts.retain(|k, _| keys.contains(&k.as_str()));
        let done = export(&mut s, tmp.path(), &LedgerExport::Datev(set));
        done.expect("these are all");
        let mut long = settings(&[]);
        long.accounts.insert("rent".into(), 42_100);
        assert!(refused(&mut s, long.clone()).contains("gleich viele Ziffern"));
        // Without expenses they do not matter, and there is nothing to book.
        long.expenses = false;
        assert!(refused(&mut s, long).contains("nichts gebucht"));
    }

    #[test]
    fn a_payment_of_january_for_the_year_before() {
        let (tmp, _dir, mut s, _) = setup();
        let (day, _) = period();
        let before = day.year() - 1;
        let rent = BookingData {
            recurrence: Some(Recurrence {
                due_on: date(before, 12, 31),
                belongs_to: before,
            }),
            ..data(day, vec![line("rent", 60_000, 0, 0)])
        };
        let b = book(&mut s, &rent, &[], &[]);
        assert_eq!(b.number.year, before);
        let file = export(&mut s, tmp.path(), &LedgerExport::Datev(settings(&[]))).unwrap();
        let file: String = file.into_iter().map(char::from).collect();
        assert!(file.contains(&format!("\"{before}/0001 für {before} Muster GmbH Mai\"")));
        assert!(file.contains(";0101;"), "on the day of payment");

        // The audit of either year has it.
        let everything = audit(false);
        assert_eq!(s.audit_books(day, day).unwrap().bookings.len(), 1);
        let (from, to) = (date(before, 1, 1), date(before, 12, 31));
        let dest = tmp.path().join("vorjahr.zip");
        let sum = s.export_ledger(from, to, &everything, &dest).unwrap();
        assert_eq!(sum.bookings, 1);
        assert!(s.audit_books(from, to - 1.day()).unwrap().is_empty());
    }

    fn audit(files: bool) -> LedgerExport {
        LedgerExport::Audit {
            names: true,
            services: true,
            accounting: true,
            files,
        }
    }

    /// REQ-GOBD-4: every row leads to what it belongs to, and the files are
    /// those of the receipts.
    #[test]
    fn req_gobd_4_bookings_receipts_and_assets_for_an_audit() {
        let (tmp, _dir, mut s) = practice();
        let year = today().year();
        let item = |note: &str| YearItemData {
            basis: Basis::ByHand {
                kind: YearItemKind::Withdrawal,
                amount: Cents(5_000),
            },
            note: note.into(),
        };
        let wrong = s.add_year_item(year, &item("vertippt")).unwrap();
        s.undo_year_item(year, &wrong.id).unwrap();
        s.add_year_item(year, &item("geschätzt")).unwrap();
        receipt(&mut s, "offen.xml", b"<?xml version=\"1.0\"?><a/>");
        s.lock_books(date(year - 1, 12, 31)).unwrap();

        let files = unzip(&export(&mut s, tmp.path(), &audit(true)).unwrap());
        check_described(&files);
        let of = |table: &str| rows(&files, table);
        for (table, column, to) in [
            ("Buchungszeilen", BOOKING, BOOKINGS),
            ("Buchungszeilen", ASSET, ASSETS),
            ("Buchungsbelege", BOOKING, BOOKINGS),
            ("Buchungsbelege", RECEIPT, RECEIPTS),
            ("Abschreibungen", ASSET, ASSETS),
        ] {
            let known: HashSet<_> = of(to).iter().map(|r| r[column].clone()).collect();
            let rows = of(table);
            assert!(!rows.is_empty(), "{table}");
            for row in rows.iter().filter(|r| !r[column].is_empty()) {
                assert!(known.contains(&row[column]), "{table}: {row:?}");
            }
        }
        // Lines add up to their booking.
        let cents = |s: &str| s.replace(',', "").parse::<i64>().unwrap();
        for b in of(BOOKINGS) {
            let lines = of("Buchungszeilen");
            let sum: i64 = lines
                .iter()
                .filter(|l| l[BOOKING] == b[BOOKING])
                .map(|l| cents(&l["Betrag"]))
                .sum();
            assert_eq!(sum, cents(&b["Betrag"]), "{b:?}");
        }
        assert_eq!(of(BOOKINGS).len(), 5);
        let dinner = of("Buchungszeilen").remove(1);
        let about = "Anlass: Kooperation; Teilnehmende: Berta Beispiel";
        assert_eq!(dinner["Angaben"], about);

        let receipts = of(RECEIPTS);
        assert_eq!(receipts.len(), 2);
        assert_eq!(receipts[0]["Datei"], format!("Belege/B{year}-0001.pdf"));
        for r in &receipts {
            let hash = ContentHash::of(files[&r["Datei"]].as_bytes());
            assert_eq!(hash.as_str(), r["Pruefsumme"]);
        }
        let items = of("Jahreswerte");
        let undone: Vec<_> = items
            .iter()
            .map(|i| (i["Bemerkung"].as_str(), i["Zurueckgenommen_am"].is_empty()))
            .collect();
        assert_eq!(undone, [("vertippt", false), ("geschätzt", true)]);
        assert_eq!(of("Festschreibungen").len(), 1);
        assert_eq!(of("Abschreibungen").len(), 1, "only this year");

        let without = unzip(&export(&mut s, tmp.path(), &audit(false)).unwrap());
        assert!(without.keys().all(|name| !name.contains('/')));
        assert!(
            rows(&without, RECEIPTS)
                .iter()
                .all(|r| r["Datei"].is_empty())
        );
    }

    /// A damaged receipt must not leave an archive that looks complete.
    #[test]
    fn half_an_archive_is_removed() {
        let (tmp, dir, mut s) = practice();
        std::fs::remove_dir_all(dir.attachments()).unwrap();
        assert!(export(&mut s, tmp.path(), &audit(true)).is_err());
        let (from, to) = period();
        assert!(!tmp.path().join(audit(true).file_name(from, to)).exists());
        assert!(export(&mut s, tmp.path(), &audit(false)).is_ok());
        // And a file that was there before stays.
        let dest = tmp.path().join("da.zip");
        std::fs::write(&dest, "da").unwrap();
        assert!(s.export_ledger(from, to, &audit(false), &dest).is_err());
        assert_eq!(std::fs::read(&dest).unwrap(), b"da");
    }

    #[test]
    fn bookings_after_the_export_are_named() {
        let (tmp, _dir, mut s) = practice();
        let (day, _) = period();
        assert_eq!(s.late_bookings().unwrap(), []);
        let what = LedgerExport::Datev(settings(&[]));
        export(&mut s, tmp.path(), &what).unwrap();
        assert_eq!(s.late_bookings().unwrap(), []);
        let late = data(day, vec![line("supplies", 900, 0, 0)]);
        let late = book(&mut s, &late, &[], &[]);
        let found: Vec<_> = s.late_bookings().unwrap();
        assert_eq!(found, [late]);
        // The income alone does not tell the tax adviser.
        let income = LedgerExport::Datev(DatevSettings {
            expenses: false,
            ..settings(&[])
        });
        assert!(export(&mut s, tmp.path(), &income).is_err());
        assert_eq!(s.late_bookings().unwrap().len(), 1);
        // A shorter period, exported later, replaces its days.
        let dest = tmp.path().join("ein-tag.csv");
        s.export_ledger(day, day, &what, &dest).unwrap();
        assert_eq!(s.late_bookings().unwrap(), []);
    }

    #[test]
    fn only_the_owner_hands_out_the_books() {
        let (tmp, dir, mut s) = practice();
        s.create_user("tom", "Tom", Role::Abrechnung, "tom-passwort-1")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        tom.require(Permission::Billing).unwrap();
        for what in [audit(false), LedgerExport::Datev(settings(&[]))] {
            let done = export(&mut tom, tmp.path(), &what);
            assert!(matches!(done, Err(AppError::Forbidden)), "{done:?}");
        }
        assert!(matches!(tom.late_bookings(), Err(AppError::Forbidden)));
        let (from, to) = period();
        let needed = tom.needed_accounts(from, to);
        assert!(matches!(needed, Err(AppError::Forbidden)));
    }

    /// Whoever only writes invoices does not see these accounts.
    #[test]
    fn the_accounts_survive_an_export_without_them() {
        let (tmp, dir, mut s, p) = setup();
        let done = service("Akupunktur", 5_000, VatKind::Healing);
        s.record_services(p, &[done]).unwrap();
        let invoice = issue(&mut s, p).id;
        let paid = NewPayment {
            day: today(),
            amount: Cents(5_000),
            way: PaymentWay::Transfer,
            reference: String::new(),
            bank_key: String::new(),
        };
        s.add_payment(&invoice, &paid).unwrap();
        let all = settings(&[]);
        export(&mut s, tmp.path(), &LedgerExport::Datev(all.clone())).unwrap();
        s.create_user("tom", "Tom", Role::Abrechnung, "tom-passwort-1")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        let without = DatevSettings {
            client: 56,
            expenses: false,
            accounts: BTreeMap::new(),
            ..settings(&[])
        };
        export(&mut tom, tmp.path(), &LedgerExport::Datev(without)).unwrap();
        let kept = tom.datev_settings().unwrap();
        assert_eq!(kept, DatevSettings { client: 56, ..all });
    }

    /// VAT of other income.
    #[test]
    fn income_for_datev() {
        let (_tmp, _dir, mut s, _) = setup();
        let (day, _) = period();
        s.save_year_answers(day.year(), &taxed()).unwrap();
        let taxed = BookingData {
            text: "50 €".into(),
            ..data(day, vec![line("income_taxed", -11_900, 19, 0)])
        };
        let first = book(&mut s, &taxed, &[], &[]);
        let set = settings(&[]);
        let rows = datev_rows(&[first], &set).unwrap();
        let found: Vec<_> = rows
            .iter()
            .map(|r| (r.amount.0, r.account, r.against))
            .collect();
        let account = |key: &str| set.accounts[key];
        assert_eq!(
            found,
            [
                (-10_000, account("income_taxed"), set.bank),
                (-1_900, account(OUTPUT_TAX), set.bank),
            ]
        );
        let file = super::super::datev_file(&rows, day, day, &set, 4, "0");
        let text = b"Muster GmbH 50 \x80\"";
        assert!(file.windows(text.len()).any(|w| w == text));
    }

    /// A part of a year: what was paid in it with its receipts, whenever they
    /// came in, but nothing that counts for the whole year.
    #[test]
    fn an_audit_of_a_part_of_a_year() {
        let (_tmp, _dir, mut s, _) = setup();
        let (day, last) = period();
        let old = NewReceipt {
            kind: ReceiptKind::File,
            received_on: day.yesterday().unwrap(),
            name: "alt.pdf",
            data: PDF,
        };
        let Added::New(old) = s.store.add_receipt(s.me(), &old).unwrap() else {
            panic!("new")
        };
        let rent = data(day, vec![line("rent", 60_000, 0, 0)]);
        let voided = AssetData {
            name: "Irrtum".into(),
            note: String::new(),
            kind: AssetKind::Other,
            electric: false,
            acquired_on: day,
            cost: Cents(120_000),
            net: Cents(120_000),
            pieces: 1,
            method: Method::Linear { months: 120 },
            opening: None,
        };
        let me = s.me();
        let voided = s.store.add_asset(me, &voided).unwrap().id;
        s.store.void_asset(me, &voided, "doppelt").unwrap();
        book(&mut s, &rent, &[old.id], &[]);
        let item = YearItemData {
            basis: Basis::ByHand {
                kind: YearItemKind::Withdrawal,
                amount: Cents(5_000),
            },
            note: "geschätzt".into(),
        };
        s.add_year_item(day.year(), &item).unwrap();

        let part = s.audit_books(day, day).unwrap();
        assert_eq!((part.bookings.len(), part.items.len()), (1, 0));
        assert_eq!(part.receipts.len(), 1);
        assert_eq!(part.assets[0].void.as_deref(), Some("doppelt"));
        assert_eq!(s.audit_books(day, last).unwrap().items.len(), 1);
        let later = s.audit_books(day.tomorrow().unwrap(), last).unwrap();
        assert_eq!((later.bookings.len(), later.items.len()), (0, 0));
        let index = booking_table(&part).xml(day, day);
        assert!(!index.contains("ForeignKey"), "not to itself");
        assert!(
            link_table(&part)
                .xml(day, day)
                .contains("<References>Belege<")
        );
    }
}
