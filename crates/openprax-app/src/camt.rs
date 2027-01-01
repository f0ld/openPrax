//! Reads bank statements in the format CAMT (ISO 20022), which every German
//! bank offers: camt.053 (statement) and camt.052 (transactions of the day),
//! versions 001.02 and 001.08, as an XML file or a ZIP with several of them.
//!
//! The rules follow part 4 of annex 3 of the DFÜ-Abkommen: only booked entries
//! count, a batch may list its transactions, `CdtDbtInd` alone says whether
//! money came or went. What cannot be read for certain is an error: an amount
//! must never be guessed.
//!
//! The file holds all payments of the practice, also private ones. Nothing of
//! it is stored but the entries someone books.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::path::Path;

use jiff::civil::Date;
use openprax_domain::Cents;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use sha2::{Digest, Sha256};

/// Largest statement read, also after unpacking.
pub(crate) const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_FILES: usize = 1000;
const MAX_DEPTH: usize = 40;
/// Larger amounts are a mistake; so no sum of a statement can overflow.
const MAX_AMOUNT: i64 = 10_000_000_000_000;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CamtError {
    #[error(
        "Das ist kein Kontoauszug im Format CAMT. Bitte im Online-Banking den Export „CAMT“ \
         (XML oder ZIP) wählen."
    )]
    NotCamt,
    #[error(
        "Das ist ein Auszug im alten Format MT940. Bitte im Online-Banking den Export „CAMT“ \
         wählen."
    )]
    Mt940,
    #[error(
        "Das ist eine Sammler-Information (camt.054). Bitte den Kontoauszug (camt.053) oder die \
         Umsätze (camt.052) wählen."
    )]
    Notification,
    #[error("Der Kontoauszug ist beschädigt: {0}")]
    Damaged(String),
    #[error("Die Datei ist zu groß.")]
    TooLarge,
}

fn damaged(what: impl Into<String>) -> CamtError {
    CamtError::Damaged(what.into())
}

/// Money that arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub day: Date,
    pub amount: Cents,
    /// Who paid, as the bank writes it; or empty.
    pub payer: String,
    /// What the payer wrote.
    pub reference: String,
    /// The same entry has the same key in every statement.
    pub key: String,
    /// So much of the entry is booked already, `amount` is the rest. The
    /// statement does not say; [`crate::Session::read_bank_statement`] does.
    pub booked: Cents,
}

/// Money that went out. Read for the accounting and stored only if someone
/// books it: a mixed account shows private life (A-19, A-52).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Debit {
    pub day: Date,
    /// Positive.
    pub amount: Cents,
    /// Who was paid, as the bank writes it; or empty.
    pub payee: String,
    pub reference: String,
    /// The same payment has the same key in every statement, and never that of
    /// a credit.
    pub key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaidOut {
    /// In the order of the file, each payment once.
    pub entries: Vec<Debit>,
    /// Entries that are not in euros or have no day.
    pub left_out: usize,
    /// Equal payments in several files of one ZIP.
    pub repeated: usize,
}

/// What a file contains.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BankStatement {
    /// IBANs of the accounts.
    pub accounts: Vec<String>,
    /// In the order of the file, each entry once.
    pub credits: Vec<Credit>,
    /// Entries with money that went out.
    pub debits: usize,
    pub paid_out: PaidOut,
    /// Payments that came back, such as a direct debit that failed.
    pub returned: usize,
    /// Not in euros.
    pub foreign: usize,
    /// Equal entries in several files of one ZIP. Statements overlap, so they
    /// count once; but they could also be two payments.
    pub repeated: usize,
}

/// Reads an XML file or a ZIP of XML files.
pub fn read_statement(bytes: &[u8]) -> Result<BankStatement, CamtError> {
    let mut result = BankStatement::default();
    let mut seen = HashSet::new();
    if bytes.starts_with(b"PK\x03\x04") {
        let mut zip =
            zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| damaged(e.to_string()))?;
        if zip.len() > MAX_FILES {
            return Err(CamtError::TooLarge);
        }
        let mut left = MAX_BYTES;
        let mut found = false;
        for i in 0..zip.len() {
            let file = zip.by_index(i).map_err(|e| damaged(e.to_string()))?;
            let name = file.name().map_err(|e| damaged(e.to_string()))?;
            if !Path::new(&*name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
            {
                continue;
            }
            let mut xml = Vec::new();
            file.take(left + 1)
                .read_to_end(&mut xml)
                .map_err(|e| damaged(e.to_string()))?;
            left = left
                .checked_sub(xml.len() as u64)
                .ok_or(CamtError::TooLarge)?;
            read_xml(&xml, &mut result, &mut seen)?;
            found = true;
        }
        if !found {
            return Err(CamtError::NotCamt);
        }
    } else {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(CamtError::TooLarge);
        }
        read_xml(bytes, &mut result, &mut seen)?;
    }
    Ok(result)
}

/// The part of an entry that one payment is about.
#[derive(Default)]
struct Transaction {
    amount: Option<(Cents, bool)>,
    payer: String,
    payee: String,
    reference: String,
    end_to_end: String,
    returned: bool,
}

#[derive(Default)]
struct Entry {
    amount: Option<(Cents, bool)>,
    credit: Option<bool>,
    booked: bool,
    reversal: bool,
    booking_day: Option<Date>,
    value_day: Option<Date>,
    info: String,
    transactions: Vec<Transaction>,
}

/// `10007.60`: digits and at most two decimals that count.
pub(crate) fn amount(text: &str) -> Option<Cents> {
    let (euros, cents) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if euros.is_empty() || !digits(euros) || !digits(cents) {
        return None;
    }
    let (cents, rest) = cents.split_at(cents.len().min(2));
    if rest.bytes().any(|b| b != b'0') {
        return None;
    }
    let cents: i64 = format!("{cents:0<2}").parse().ok()?;
    euros
        .parse::<i64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(cents)
        .filter(|c| *c <= MAX_AMOUNT)
        .map(Cents)
}

/// `2026-12-23`, also with a time or a time zone behind it.
pub(crate) fn day(text: &str) -> Option<Date> {
    text.get(..10)?.parse().ok()
}

fn push(to: &mut String, text: &str) {
    if !text.is_empty() {
        if !to.is_empty() {
            to.push(' ');
        }
        to.push_str(text);
    }
}

fn is_euro(e: &BytesStart<'_>) -> bool {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == "Ccy")
        .is_none_or(|a| {
            a.normalized_value(XmlVersion::Implicit1_0)
                .is_ok_and(|v| v == "EUR")
        })
}

fn read_xml(
    bytes: &[u8],
    result: &mut BankStatement,
    seen: &mut HashSet<String>,
) -> Result<(), CamtError> {
    let text = std::str::from_utf8(bytes).map_err(|_| CamtError::NotCamt)?;
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with('<') {
        let old = text.starts_with(":20:") || text.contains("\n:61:");
        return Err(if old {
            CamtError::Mt940
        } else {
            CamtError::NotCamt
        });
    }
    let mut reader = Reader::from_str(text);
    let mut path: Vec<String> = Vec::new();
    let mut content = String::new();
    let mut euro = true;
    let mut is_statement = false;
    let mut account = String::new();
    let mut entry: Option<Entry> = None;
    // How often the same entry occurs in this file.
    let mut same: HashMap<String, usize> = HashMap::new();
    loop {
        let event = reader.read_event().map_err(|e| {
            if is_statement {
                damaged(e.to_string())
            } else {
                CamtError::NotCamt
            }
        })?;
        match event {
            Event::Start(e) => {
                if path.len() >= MAX_DEPTH {
                    return Err(damaged("zu tief verschachtelt"));
                }
                let name = e.local_name().as_ref().to_owned();
                match name.as_str() {
                    "BkToCstmrStmt" | "BkToCstmrAcctRpt" => is_statement = true,
                    "BkToCstmrDbtCdtNtfctn" => return Err(CamtError::Notification),
                    "Stmt" | "Rpt" => account.clear(),
                    "Ntry" => entry = Some(Entry::default()),
                    "TxDtls" => {
                        if let Some(entry) = &mut entry {
                            entry.transactions.push(Transaction::default());
                        }
                    }
                    "Amt" => euro = is_euro(&e),
                    _ => {}
                }
                path.push(name);
                content.clear();
            }
            Event::Text(t) => content.push_str(&t.xml_content(XmlVersion::Implicit1_0)),
            Event::CData(t) => content.push_str(&t),
            Event::GeneralRef(r) => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    content.push(c);
                }
                content.push_str(match r.as_ref() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    _ => "",
                });
            }
            Event::End(_) => {
                let value = content.split_whitespace().collect::<Vec<_>>().join(" ");
                content.clear();
                if let Some(e) = &mut entry {
                    let start = path.iter().position(|p| p == "Ntry").unwrap_or(0) + 1;
                    let inside: Vec<&str> = path.iter().skip(start).map(String::as_str).collect();
                    field(e, &inside, &value, euro)?;
                    if inside.is_empty()
                        && let Some(e) = entry.take()
                    {
                        finish(&e, &account, result, seen, &mut same)?;
                    }
                } else if path.ends_with(&["Acct".into(), "Id".into(), "IBAN".into()]) {
                    account = value.replace(' ', "");
                    if !result.accounts.contains(&account) {
                        result.accounts.push(account.clone());
                    }
                }
                path.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !is_statement {
        return Err(CamtError::NotCamt);
    }
    if !path.is_empty() {
        return Err(damaged("Das Ende der Datei fehlt."));
    }
    Ok(())
}

/// Takes over one value; `path` starts below `Ntry`.
fn field(e: &mut Entry, path: &[&str], value: &str, euro: bool) -> Result<(), CamtError> {
    let money = || {
        amount(value)
            .map(|a| (a, euro))
            .ok_or_else(|| damaged(format!("„{value}“ ist kein Betrag.")))
    };
    let date = || {
        day(value)
            .map(Some)
            .ok_or_else(|| damaged(format!("„{value}“ ist kein Datum.")))
    };
    match path {
        ["Amt"] => e.amount = Some(money()?),
        ["CdtDbtInd"] => {
            e.credit = Some(match value {
                "CRDT" => true,
                "DBIT" => false,
                _ => return Err(damaged(format!("Soll oder Haben? „{value}“"))),
            });
        }
        ["RvslInd"] => e.reversal = matches!(value, "true" | "1"),
        // Version 2 has the text itself, version 8 a code below it.
        ["Sts"] if !value.is_empty() => e.booked = value == "BOOK",
        ["Sts", "Cd"] => e.booked = value == "BOOK",
        ["BookgDt", "Dt" | "DtTm"] => e.booking_day = date()?,
        ["ValDt", "Dt" | "DtTm"] => e.value_day = date()?,
        ["AddtlNtryInf"] => push(&mut e.info, value),
        ["NtryDtls", "TxDtls", rest @ ..] => {
            let Some(t) = e.transactions.last_mut() else {
                return Ok(());
            };
            match rest {
                ["Amt"] => t.amount = Some(money()?),
                ["AmtDtls", "TxAmt", "Amt"] if t.amount.is_none() => t.amount = Some(money()?),
                ["RltdPties", "Dbtr", "Nm"] | ["RltdPties", "Dbtr", "Pty", "Nm"] => {
                    value.clone_into(&mut t.payer);
                }
                ["RltdPties", "Cdtr", "Nm"] | ["RltdPties", "Cdtr", "Pty", "Nm"] => {
                    value.clone_into(&mut t.payee);
                }
                ["RmtInf", "Ustrd"] | ["RmtInf", "Strd", "CdtrRefInf", "Ref"] => {
                    push(&mut t.reference, value);
                }
                ["Refs", "EndToEndId"] if value != "NOTPROVIDED" => {
                    value.clone_into(&mut t.end_to_end);
                }
                ["RtrInf", ..] => t.returned = true,
                _ => {}
            }
        }
        _ => {}
    }
    Ok(())
}

/// The same payment has the same key in every statement of an account. `nth`
/// tells equal ones of one file apart.
fn key(
    same: &mut HashMap<String, usize>,
    account: &str,
    day: Date,
    amount: Cents,
    (name, reference): (&str, &str),
) -> String {
    // Without spaces: banks break the text at different places.
    let identity = [
        account,
        &day.to_string(),
        &amount.0.to_string(),
        name,
        reference,
    ]
    .map(|s| s.split_whitespace().collect::<String>().to_lowercase())
    .join("\n");
    let nth = same.entry(identity.clone()).or_insert(0);
    *nth += 1;
    hex::encode(Sha256::digest(format!("{identity}\n{nth}")))
}

/// The entry is complete.
fn finish(
    e: &Entry,
    account: &str,
    result: &mut BankStatement,
    seen: &mut HashSet<String>,
    same: &mut HashMap<String, usize>,
) -> Result<(), CamtError> {
    if !e.booked {
        return Ok(()); // may still change
    }
    let (Some((total, euro)), Some(credit)) = (e.amount, e.credit) else {
        return Err(damaged("Bei einem Umsatz fehlt der Betrag."));
    };
    let returned = e.transactions.iter().filter(|t| t.returned).count();
    if e.reversal || returned > 0 && (!credit || returned == e.transactions.len()) {
        result.returned += 1;
        return Ok(());
    }
    let day = e.booking_day.or(e.value_day);
    if !credit {
        result.debits += 1;
        // A debit that cannot be booked from here does not stop the import.
        let Some(day) = day.filter(|_| euro) else {
            result.paid_out.left_out += 1;
            return Ok(());
        };
        for (amount, payee, mut reference) in payments(e, total, |t| &t.payee) {
            if payee.is_empty() && reference.is_empty() {
                reference.clone_from(&e.info);
            }
            // Negative, so that it never has the key of a credit.
            let minus = Cents::ZERO - amount;
            let key = key(same, account, day, minus, (&payee, &reference));
            if amount <= Cents::ZERO {
                continue;
            }
            if !seen.insert(key.clone()) {
                result.paid_out.repeated += 1;
                continue;
            }
            result.paid_out.entries.push(Debit {
                day,
                amount,
                payee,
                reference,
                key,
            });
        }
        return Ok(());
    }
    if !euro {
        result.foreign += 1;
        return Ok(());
    }
    let day = day.ok_or_else(|| damaged("Bei einem Umsatz fehlt das Datum."))?;
    for (amount, payer, reference) in payments(e, total, |t| &t.payer) {
        let key = key(same, account, day, amount, (&payer, &reference));
        if amount <= Cents::ZERO {
            continue;
        }
        if !seen.insert(key.clone()) {
            result.repeated += 1;
            continue;
        }
        result.credits.push(Credit {
            day,
            amount,
            payer,
            reference,
            key,
            booked: Cents::ZERO,
        });
    }
    result.returned += returned;
    Ok(())
}

/// Amount, name and text of the payments of an entry: one, or one for each
/// part of a batch.
fn payments(
    e: &Entry,
    total: Cents,
    name: impl Fn(&Transaction) -> &String,
) -> Vec<(Cents, String, String)> {
    let text = |t: &Transaction| {
        let mut text = t.reference.clone();
        push(&mut text, &t.end_to_end);
        text
    };
    // The parts of a batch count only if they make up the whole.
    let parts: Option<Vec<Cents>> = e
        .transactions
        .iter()
        .map(|t| t.amount.filter(|(_, euro)| *euro).map(|(a, _)| a))
        .collect();
    let sum = parts
        .iter()
        .flatten()
        .try_fold(Cents::ZERO, |sum, a| sum.checked_add(*a));
    if let Some(parts) = parts.filter(|p| p.len() > 1 && sum == Some(total)) {
        // Only what came back is left out, not the whole batch.
        let parts = e.transactions.iter().zip(parts);
        parts
            .filter(|(t, _)| !t.returned)
            .map(|(t, amount)| (amount, name(t).clone(), text(t)))
            .collect()
    } else if let [t] = e.transactions.as_slice() {
        vec![(total, name(t).clone(), text(t))]
    } else {
        let mut all = String::new();
        for t in &e.transactions {
            push(&mut all, name(t));
            push(&mut all, &text(t));
        }
        if all.is_empty() {
            all.clone_from(&e.info);
        }
        vec![(total, String::new(), all)]
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use jiff::civil::date;

    use super::*;

    const V2: &str = include_str!("../tests/fixtures/camt/camt053-v02.xml");
    const V8: &str = include_str!("../tests/fixtures/camt/camt052-v08.xml");

    #[test]
    fn a_statement_of_version_2() {
        let s = read_statement(V2.as_bytes()).unwrap();
        assert_eq!(s.accounts, ["DE89370400440532013000"]);
        assert_eq!((s.debits, s.returned, s.foreign), (1, 1, 1));
        let short: Vec<_> = s
            .credits
            .iter()
            .map(|c| (c.day, c.amount, c.payer.as_str(), c.reference.as_str()))
            .collect();
        let d = date(2026, 12, 21);
        assert_eq!(
            short,
            [
                (d, Cents(8900), "Anna Maria Mueller", "Rechnung 2026-00002"),
                // Two of a batch, broken text joined, end-to-end reference kept.
                (d, Cents(5200), "Weiss & Sohn", "RG 2026-00 001 Danke RF-77"),
                (d, Cents(1000), "Tom Beispiel", "Trinkgeld"),
                // A batch without its parts.
                (
                    date(2026, 12, 22),
                    Cents(30000),
                    "",
                    "KARTENUMSAETZE 21.12."
                ),
            ]
        );
    }

    #[test]
    fn transactions_of_version_8_and_zip() {
        let s = read_statement(V8.as_bytes()).unwrap();
        assert_eq!(s.credits.len(), 2, "the pending one is left out");
        assert_eq!(s.credits[0].payer, "Anna Maria Mueller");
        // The same entry as in the statement of the next day.
        let old = read_statement(V2.as_bytes()).unwrap();
        assert_eq!(s.credits[0].key, old.credits[0].key);

        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, text) in [("a.xml", V2), ("b.XML", V8), ("liesmich.txt", "Hallo")] {
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let both = read_statement(&zip.finish().unwrap().into_inner()).unwrap();
        assert_eq!(both.credits.len(), 5, "each entry once");
        assert_eq!((both.repeated, old.repeated), (1, 0), "and it is said");
    }

    /// The keys are stored with the payments: another key would book an entry
    /// a second time.
    #[test]
    fn the_keys_of_credits_never_change() {
        let keys = |xml: &str| {
            let s = read_statement(xml.as_bytes()).unwrap();
            let keys = s.credits.iter().map(|c| c.key[..16].to_owned());
            keys.collect::<Vec<_>>()
        };
        assert_eq!(
            keys(V2),
            [
                "6b23dd8e275a45b7",
                "40f39eacbac1ed7d",
                "60c620b4395a4c88",
                "fa5efa3f48ed1191"
            ]
        );
        assert_eq!(keys(V8), ["6b23dd8e275a45b7", "6995d9e01e289032"]);
    }

    /// P7-14.
    #[test]
    fn money_that_went_out() {
        let s = read_statement(V2.as_bytes()).unwrap();
        assert_eq!((s.paid_out.left_out, s.paid_out.repeated), (0, 0));
        let [rent] = s.paid_out.entries.as_slice() else {
            panic!("{:?}", s.paid_out)
        };
        assert_eq!((rent.day, rent.amount), (date(2026, 12, 22), Cents(65_000)));
        assert_eq!(rent.payee, "Hausverwaltung Muster");
        assert_eq!(rent.reference, "Miete Praxis Dezember");
        // The payee in version 8, and never the owner of the account.
        let v8 = "<Cdtr><Pty><Nm>Hausverwaltung Muster</Nm></Pty></Cdtr><Dbtr><Nm>Ich</Nm></Dbtr>";
        let other = V2.replacen("<Cdtr><Nm>Hausverwaltung Muster</Nm></Cdtr>", v8, 1);
        let other = read_statement(other.as_bytes()).unwrap();
        assert_eq!(other.paid_out, s.paid_out);
    }

    fn debit(amount: &str, details: &str) -> String {
        format!(
            "<Ntry><Amt Ccy=\"EUR\">{amount}</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>\
             <BookgDt><Dt>2026-12-22</Dt></BookgDt>{details}</Ntry>"
        )
    }

    /// The first entry of the sample is replaced.
    fn statement(entries: &str) -> BankStatement {
        let (a, b) = (V2.find("<Ntry>").unwrap(), V2.rfind("</Ntry>").unwrap() + 7);
        let xml = format!("{}{entries}{}", &V2[..a], &V2[b..]);
        read_statement(xml.as_bytes()).unwrap()
    }

    #[test]
    fn debits_follow_the_rules_of_credits() {
        let part = |amount: &str, name: &str| {
            format!(
                "<TxDtls><AmtDtls><TxAmt><Amt Ccy=\"EUR\">{amount}</Amt></TxAmt></AmtDtls>\
                 <RltdPties><Cdtr><Nm>{name}</Nm></Cdtr></RltdPties></TxDtls>"
            )
        };
        let batch = |second: &str| {
            let parts = part("10.00", "A") + &part(second, "B");
            debit("30.00", &format!("<NtryDtls>{parts}</NtryDtls>"))
        };
        let short = |s: &BankStatement| {
            let entries = s.paid_out.entries.iter();
            entries
                .map(|d| (d.amount.0, d.payee.clone(), d.reference.clone()))
                .collect::<Vec<_>>()
        };
        let row = |cents, payee: &str, text: &str| (cents, payee.to_owned(), text.to_owned());
        // One transfer for two payees, and one whose parts do not add up.
        let s = statement(&(batch("20.00") + &batch("19.00")));
        assert_eq!(s.debits, 2);
        assert_eq!(
            short(&s),
            [row(1000, "A", ""), row(2000, "B", ""), row(3000, "", "A B")]
        );
        // Paid by card: only the bank says for what.
        let info = "<AddtlNtryInf>KARTENZAHLUNG BAUMARKT</AddtlNtryInf>";
        let card = debit(
            "9.99",
            &format!("<NtryDtls><TxDtls></TxDtls></NtryDtls>{info}"),
        );
        assert_eq!(
            short(&statement(&card)),
            [row(999, "", "KARTENZAHLUNG BAUMARKT")]
        );
        // Equal ones are two; in francs or without a day they are counted.
        let twice = statement(&card.repeat(2)).paid_out;
        assert_eq!(twice.entries.len(), 2);
        assert_ne!(twice.entries[0].key, twice.entries[1].key);
        let francs = card.replace("EUR", "CHF");
        let no_day = card.replace("<BookgDt><Dt>2026-12-22</Dt></BookgDt>", "");
        let s = statement(&(francs + &no_day));
        assert_eq!((s.debits, s.paid_out.left_out, s.foreign), (2, 2, 0));
        assert_eq!(s.paid_out.entries, []);
        // Not yet booked, or taken back.
        let pending = card.replace("BOOK", "PDNG");
        let undone = card.replace("<Sts>", "<RvslInd>true</RvslInd><Sts>");
        let s = statement(&(pending + &undone));
        assert_eq!((s.debits, s.returned, short(&s).len()), (0, 1, 0));
    }

    /// The same words and the same amount in both directions.
    #[test]
    fn a_debit_never_has_the_key_of_a_credit() {
        let out = debit("5.00", "<AddtlNtryInf>GLEICH</AddtlNtryInf>");
        let s = statement(&(out.replace("DBIT", "CRDT") + &out));
        assert_eq!((s.credits.len(), s.paid_out.entries.len()), (1, 1));
        assert_ne!(s.credits[0].key, s.paid_out.entries[0].key);
    }

    #[test]
    fn debits_of_overlapping_files_count_once() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for name in ["a.xml", "b.xml"] {
            zip.start_file(name, options).unwrap();
            zip.write_all(V2.as_bytes()).unwrap();
        }
        let s = read_statement(&zip.finish().unwrap().into_inner()).unwrap();
        assert_eq!((s.paid_out.entries.len(), s.paid_out.repeated), (1, 1));
        assert_eq!((s.credits.len(), s.repeated), (4, 4), "counted apart");
    }

    #[test]
    fn two_equal_payments_on_one_day_are_two() {
        let entry = |s: &str| {
            let (a, b) = (s.find("<Ntry>").unwrap(), s.find("</Ntry>").unwrap() + 7);
            s[a..b].to_owned()
        };
        let twice = V8.replacen("<Ntry>", &format!("{}<Ntry>", entry(V8)), 1);
        let s = read_statement(twice.as_bytes()).unwrap();
        assert_eq!(s.credits[0].amount, s.credits[1].amount);
        assert_ne!(s.credits[0].key, s.credits[1].key);
    }

    /// One returned payment does not hide the others of the batch.
    #[test]
    fn a_batch_with_a_returned_payment() {
        let at = V2.find("Tom Beispiel").unwrap();
        let start = V2[..at].rfind("<TxDtls>").unwrap() + "<TxDtls>".len();
        let back = "<RtrInf><Rsn><Cd>AC04</Cd></Rsn></RtrInf>";
        let text = format!("{}{back}{}", &V2[..start], &V2[start..]);
        let (all, s) = (
            read_statement(V2.as_bytes()).unwrap(),
            read_statement(text.as_bytes()).unwrap(),
        );
        assert_eq!(s.returned, all.returned + 1);
        assert_eq!(s.credits.len(), all.credits.len() - 1);
        assert!(s.credits.iter().any(|c| c.payer == "Weiss & Sohn"));
        assert!(s.credits.iter().all(|c| c.payer != "Tom Beispiel"));
    }

    #[test]
    fn other_files_are_named() {
        let error = |s: &str| read_statement(s.as_bytes()).unwrap_err();
        assert_eq!(error(""), CamtError::NotCamt);
        assert_eq!(error("Datum;Betrag\n1;2"), CamtError::NotCamt);
        assert_eq!(error("<html></html>"), CamtError::NotCamt);
        assert_eq!(error(":20:STARTUMS\n:25:1/2"), CamtError::Mt940);
        assert_eq!(
            error("<Document><BkToCstmrDbtCdtNtfctn/></Document>"),
            CamtError::NotCamt,
        );
        assert_eq!(
            error("<Document><BkToCstmrDbtCdtNtfctn></BkToCstmrDbtCdtNtfctn></Document>"),
            CamtError::Notification
        );
        assert!(matches!(error(&V2[..V2.len() / 2]), CamtError::Damaged(_)));
    }

    #[test]
    fn doubtful_values_are_refused() {
        for (from, to) in [
            ("89.00", "89,00"),
            ("89.00", "-89.00"),
            ("89.00", "89.001"),
            ("89.00", ""),
            ("2026-12-21", "21.12.2026"),
            ("CRDT", "Haben"),
            ("<BookgDt><Dt>2026-12-21</Dt></BookgDt>", ""),
        ] {
            // Not the balance before the first entry.
            let (head, entries) = V2.split_at(V2.find("<Ntry>").unwrap());
            let entries = entries.replacen("<ValDt><Dt>2026-12-21</Dt></ValDt>", "", 1);
            let text = format!("{head}{}", entries.replacen(from, to, 1));
            assert!(
                matches!(read_statement(text.as_bytes()), Err(CamtError::Damaged(_))),
                "{from} → {to}"
            );
        }
        for (text, cents) in [("3", 300), ("4.5", 450), ("0.05", 5), ("1.500", 150)] {
            assert_eq!(amount(text), Some(Cents(cents)));
        }
        assert_eq!(amount("99999999999999999999"), None);
        assert_eq!(amount("92233720368547758.08"), None);
        assert_eq!(amount("100000000000.01"), None);
    }

    /// The fuzz target `camt` does the same for longer.
    #[test]
    fn damaged_files_never_panic() {
        let rounds = std::env::var("OPENPRAX_CAMT_ROUNDS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(2_000);
        let mut x = 0x2026_1223_u64;
        let mut random = |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            usize::try_from(x % n as u64).unwrap()
        };
        let mut readable = 0;
        for round in 0..rounds {
            let mut file = [V2, V8][round % 2].as_bytes().to_vec();
            for _ in 0..=random(4) {
                let (at, len) = (random(file.len()), random(40));
                let end = (at + len).min(file.len());
                match random(4) {
                    0 => file[at] = u8::try_from(random(256)).unwrap(),
                    1 => drop(file.drain(at..end)),
                    2 => {
                        let copy = file[at..end].to_vec();
                        let to = random(file.len());
                        file.splice(to..to, copy);
                    }
                    _ => file[at] = b"0123456789.<>/&;-"[random(17)],
                }
            }
            if let Ok(s) = read_statement(&file) {
                readable += 1;
                assert!(s.credits.iter().all(|c| c.amount > Cents::ZERO));
            }
        }
        assert!(readable > rounds / 50, "the damage is not always fatal");
    }

    /// No entity is ever fetched or expanded (XXE, „billion laughs“).
    #[test]
    fn entities_are_not_expanded() {
        let text = V2.replacen(
            "<Document",
            "<!DOCTYPE d [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><Document",
            1,
        );
        let text = text.replacen("Trinkgeld", "&x;", 1);
        let s = read_statement(text.as_bytes()).unwrap();
        assert_eq!(s.credits[2].reference, "");
    }
}
