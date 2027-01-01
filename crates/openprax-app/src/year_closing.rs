//! Locking the books, closing a year, and its figures on paper (P7-20, P7-21,
//! REQ-ACC-18, REQ-ACC-19).
//!
//! A closing keeps the figures, the rows behind them and the printed sheet as
//! they were. What openPrax computes later is only compared with them.

use std::fmt;
use std::path::Path;

use jiff::civil::Date;
use openprax_catalogs::euer::{self, Form, Sign};
use openprax_docs::PracticeHeader;
use openprax_docs::year::{YearDoc, YearRow, YearSection, year_pdf};
use openprax_domain::{Cents, Permission};
use openprax_store::StoreError;
use openprax_store::year_close::{Closing, Frozen, PeriodLock};
use serde::{Deserialize, Serialize};

use crate::billing::write_new;
use crate::bookkeeping::{plain, sheet as csv};
use crate::calendar::invalid;
use crate::tax_year::{ELSTER_NOTE, Place, RowSource, SheetLine, SheetRow, SheetValue, YearSheet};
use crate::{AppError, CASH_NOTE, PREVIEW_NOTE, Session};

/// As [`SheetValue`], but for storage: never change what is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosedValue {
    Amount(Cents),
    YesNo(bool),
    Open,
}

impl From<SheetValue> for ClosedValue {
    fn from(v: SheetValue) -> Self {
        match v {
            SheetValue::Amount(sum) => Self::Amount(sum),
            SheetValue::YesNo(yes) => Self::YesNo(yes),
            SheetValue::Open => Self::Open,
        }
    }
}

impl fmt::Display for ClosedValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Amount(sum) => sum.fmt(f),
            Self::YesNo(true) => f.write_str("1 (ja)"),
            Self::YesNo(false) => f.write_str("2 (nein)"),
            Self::Open => f.write_str("offen"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedLine {
    pub block: u8,
    pub kz: u16,
    pub no: Option<u16>,
    pub label: String,
    pub value: ClosedValue,
}

/// The figures of a year as they were frozen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedSheet {
    /// The version of openPrax that has computed them.
    pub program: String,
    pub lines: Vec<ClosedLine>,
    pub findings: Vec<String>,
    pub profit: Option<Cents>,
}

impl ClosedSheet {
    fn of(sheet: &YearSheet) -> Self {
        Self {
            program: env!("CARGO_PKG_VERSION").into(),
            lines: sheet
                .lines
                .iter()
                .map(|l| ClosedLine {
                    block: l.field.block,
                    kz: l.field.kz,
                    no: l.no,
                    label: l.label.into(),
                    value: l.value.into(),
                })
                .collect(),
            findings: sheet.findings.iter().map(crate::Finding::text).collect(),
            profit: sheet.profit(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearClosing {
    pub year: i16,
    pub version: u32,
    pub sheet: ClosedSheet,
    pub created_at: String,
    pub author_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YearFile {
    /// The figures as they are now, as PDF.
    Sheet,
    /// Every row behind them, as CSV.
    Journal,
    /// The register of assets, as CSV. That of a closing is in its PDF.
    Register,
    /// The same of a closing, by its number.
    ClosedSheet(u32),
    ClosedJournal(u32),
}

/// A line that says something else now than in the last closing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub no: Option<u16>,
    pub label: String,
    /// `None`: the line was not there.
    pub before: Option<ClosedValue>,
    pub now: Option<ClosedValue>,
}

/// In the order of the form as it is now; lines that are gone come last.
fn differences(before: &ClosedSheet, now: &ClosedSheet) -> Vec<Difference> {
    let find = |sheet: &ClosedSheet, l: &ClosedLine| {
        let same = |o: &&ClosedLine| (o.block, o.kz) == (l.block, l.kz);
        sheet.lines.iter().find(same).map(|o| o.value)
    };
    let gone = before.lines.iter().filter(|l| find(now, l).is_none());
    now.lines
        .iter()
        .chain(gone)
        .map(|l| Difference {
            no: l.no,
            label: l.label.clone(),
            before: find(before, l),
            now: find(now, l),
        })
        .filter(|d| d.before != d.now)
        .collect()
}

/// Every row behind the figures, as CSV. Invoices appear by their number, never
/// with the name of a patient: this file outlives the records (section 4.6 of
/// the spec).
fn journal(sheet: &YearSheet) -> Result<Vec<u8>, AppError> {
    let source = |r: &SheetRow| match &r.source {
        RowSource::Payment { .. } => "Zahlung".to_owned(),
        RowSource::Booking { id } => {
            format!(
                "Buchung {}",
                sheet.numbers.get(id).map_or("", String::as_str)
            )
        }
        RowSource::Asset { .. } => "Anlage".into(),
        RowSource::YearItem { .. } => "Angabe zum Jahr".into(),
    };
    let row = |line: Option<&SheetLine>, r: &SheetRow| {
        vec![
            line.and_then(|l| l.no)
                .map(|n| n.to_string())
                .unwrap_or_default(),
            line.map(|l| l.field.kz.to_string()).unwrap_or_default(),
            line.map_or("Ohne Zeile", |l| l.label).into(),
            source(r),
            r.day
                .map(|d| d.strftime("%d.%m.%Y").to_string())
                .unwrap_or_default(),
            plain(&r.text),
            crate::bookkeeping::decimal(r.amount),
        ]
    };
    let rows: Vec<Vec<String>> = sheet
        .lines
        .iter()
        .flat_map(|l| l.rows.iter().map(move |r| (Some(l), r)))
        .chain(sheet.income_without_line.iter().map(|r| (None, r)))
        .map(|(l, r)| row(l, r))
        .collect();
    let header = [
        "Zeile",
        "Kennzahl",
        "Bezeichnung",
        "Herkunft",
        "Datum",
        "Text",
        "Betrag",
    ];
    csv(&header, &rows)
}

fn has_cash(sheet: &YearSheet) -> bool {
    let cash = openprax_domain::accounting::YearItemKind::CashIncome.label();
    let lines = sheet.lines.iter().flat_map(|l| &l.rows);
    lines
        .chain(&sheet.income_without_line)
        .any(|r| matches!(r.source, RowSource::YearItem { .. }) && r.text.starts_with(cash))
}

fn sections(sheet: &YearSheet) -> Vec<YearSection> {
    let row = |l: &SheetLine| YearRow {
        no: l.no.map(|n| n.to_string()).unwrap_or_default(),
        kz: l.field.kz.to_string(),
        label: if l.sign == Sign::Minus {
            format!("{} (wird abgezogen)", l.label)
        } else {
            l.label.into()
        },
        value: ClosedValue::from(l.value).to_string(),
        sum: l.sign == Sign::Sum,
    };
    let of = |title: &str, wanted: &dyn Fn(&SheetLine) -> bool| YearSection {
        title: title.into(),
        rows: sheet.lines.iter().filter(|l| wanted(l)).map(row).collect(),
    };
    let block = |sum: euer::Field| {
        move |l: &SheetLine| l.field.form == Form::Euer && l.field.block == sum.block
    };
    let profit = YearSection {
        title: "Ergebnis".into(),
        rows: vec![YearRow {
            label: "Betriebseinnahmen minus Betriebsausgaben".into(),
            value: sheet
                .profit()
                .map_or_else(|| "offen".into(), |p| p.to_string()),
            sum: true,
            ..YearRow::default()
        }],
    };
    let mut all = vec![
        of("Betriebseinnahmen", &block(euer::INCOME_SUM)),
        of("Betriebsausgaben", &block(euer::EXPENSE_SUM)),
        profit,
        of("Entnahmen und Einlagen", &block(euer::WITHDRAWALS)),
        of("Anlageverzeichnis (Anlage AVEÜR)", &|l| {
            l.field.form == Form::Aveuer
        }),
    ];
    all.retain(|s| !s.rows.is_empty());
    all
}

impl Session {
    fn year_doc(&self, sheet: &YearSheet) -> Result<YearDoc, AppError> {
        let practice = self.practice()?;
        let mut notes = vec![PREVIEW_NOTE.to_owned(), ELSTER_NOTE.to_owned()];
        if has_cash(sheet) {
            notes.push(CASH_NOTE.to_owned());
        }
        if !sheet.income_without_line.is_empty() {
            let sum = sheet
                .income_without_line
                .iter()
                .fold(Cents::ZERO, |sum, r| sum + r.amount);
            notes.push(format!(
                "Einnahmen von {sum} stehen in keiner Zeile, weil die Angaben zum Jahr fehlen."
            ));
        }
        Ok(YearDoc {
            practice: PracticeHeader {
                name: practice.name,
                owner: practice.owner,
                address: practice.address.replace('\n', ", "),
            },
            tax_number: practice.tax_number,
            year: sheet.year.to_string(),
            state: "nicht abgeschlossen".into(),
            notes,
            findings: sheet.findings.iter().map(crate::Finding::text).collect(),
            sections: sections(sheet),
            register: sheet.register.doc(),
            source: sheet.source.unwrap_or_default().into(),
            version: env!("CARGO_PKG_VERSION").into(),
            author: self.user().display_name.clone(),
            created: jiff::Zoned::now()
                .strftime("%d.%m.%Y, %H:%M Uhr")
                .to_string(),
        })
    }

    /// One of the files of a year. What a closing has frozen comes as it was
    /// written then.
    pub fn year_file(&self, year: i16, file: YearFile, today: Date) -> Result<Vec<u8>, AppError> {
        self.require(Permission::Accounting)?;
        let frozen = |version: u32| {
            let all = self.stored_closings(year)?;
            let mut found = all.into_iter().filter(|c| c.version == version);
            found
                .next()
                .ok_or_else(|| invalid("Diesen Abschluss gibt es nicht."))
        };
        Ok(match file {
            YearFile::Sheet => {
                let sheet = self.year_sheet(year, today)?;
                render(&self.year_doc(&sheet)?)?
            }
            YearFile::Journal => journal(&self.year_sheet(year, today)?)?,
            YearFile::Register => self.year_sheet(year, today)?.register.csv()?,
            YearFile::ClosedSheet(version) => self.store.get_blob(&frozen(version)?.pdf)?,
            YearFile::ClosedJournal(version) => self.store.get_blob(&frozen(version)?.journal)?,
        })
    }

    /// The day until which nothing changes any more.
    pub fn locked_until(&self) -> Result<Option<Date>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.locked_until()?)
    }

    /// Every decision about the lock, the newest first.
    pub fn period_locks(&self) -> Result<Vec<PeriodLock>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.period_locks()?)
    }

    pub fn lock_books(&mut self, until: Date) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.lock_books(me, until)?)
    }

    pub fn reopen_books(&mut self, until: Option<Date>, reason: &str) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.reopen_books(me, until, reason)?)
    }

    fn stored_closings(&self, year: i16) -> Result<Vec<Closing>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.closings(year)?)
    }

    /// All closings of a year, the newest first.
    pub fn year_closings(&self, year: i16) -> Result<Vec<YearClosing>, AppError> {
        self.stored_closings(year)?.into_iter().map(shown).collect()
    }

    /// What the last closing says and openPrax now computes differently.
    /// Empty without a closing.
    pub fn year_differences(&self, year: i16, today: Date) -> Result<Vec<Difference>, AppError> {
        let now = ClosedSheet::of(&self.year_sheet(year, today)?);
        let last = self.year_closings(year)?.into_iter().next();
        Ok(last.map_or_else(Vec::new, |c| differences(&c.sheet, &now)))
    }

    /// Freezes figures, journal and PDF of a year and locks it.
    pub fn close_year(&mut self, year: i16, today: Date) -> Result<YearClosing, AppError> {
        let sheet = self.year_sheet(year, today)?;
        // They cannot be answered any more once the year is locked.
        if let Some(open) = sheet.findings.iter().find(|f| f.place() == Place::Answers) {
            return Err(invalid(format!(
                "Vor dem Abschluss bitte die Fragen zum Jahr beantworten. {}",
                open.text()
            )));
        }
        let closed = ClosedSheet::of(&sheet);
        let journal = journal(&sheet)?;
        if let Some(last) = self.stored_closings(year)?.into_iter().next()
            && self.store.get_blob(&last.journal)? == journal
            && {
                let last = shown(last)?.sheet;
                (last.lines, last.findings) == (closed.lines.clone(), closed.findings.clone())
            }
        {
            return Err(invalid(format!(
                "Seit dem letzten Abschluss hat sich für {year} nichts geändert."
            )));
        }
        let content = serde_json::to_string(&closed).map_err(|e| invalid(e.to_string()))?;
        let mut doc = self.year_doc(&sheet)?;
        let me = self.me();
        shown(self.store.close_year(me, year, |version| {
            doc.state = format!("Abschluss Nr. {version}");
            Ok(Frozen {
                content,
                journal,
                pdf: render(&doc)?,
            })
        })?)
    }

    /// Writes one of these files unencrypted to `dest`; the interface confirms
    /// first. It is logged before the file exists.
    pub fn export_year_file(
        &mut self,
        year: i16,
        file: YearFile,
        today: Date,
        dest: &Path,
    ) -> Result<(), AppError> {
        let data = self.year_file(year, file, today)?;
        if dest.exists() {
            return Err(invalid(format!("{} existiert bereits", dest.display())));
        }
        let me = self.me();
        self.store
            .log_access(me, None, &format!("year_export: {year}"))?;
        write_new(dest, &data)
    }
}

fn render(doc: &YearDoc) -> Result<Vec<u8>, StoreError> {
    year_pdf(doc).map_err(|e| StoreError::Invalid(e.to_string()))
}

fn shown(c: Closing) -> Result<YearClosing, AppError> {
    Ok(YearClosing {
        year: c.year,
        version: c.version,
        sheet: serde_json::from_str(&c.content).map_err(|e| invalid(e.to_string()))?,
        created_at: c.created_at,
        author_name: c.author_name,
    })
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_domain::Role;
    use openprax_domain::accounting::{ReceiptKind, VatRegime};
    use openprax_domain::billing::{PaymentWay, VatKind};
    use openprax_domain::booking::{BookingData, BookingWay, LineData};
    use openprax_domain::tax_year::YearAnswers;
    use openprax_domain::year_items::{Basis, CashMonth, YearItemData};
    use openprax_store::bookings::NewBooking;
    use openprax_store::invoices::NewPayment;
    use openprax_store::receipts::NewReceipt;
    use openprax_store::retention::today;

    use super::*;
    use crate::billing::tests::{KDF, issue, service, setup};
    use crate::{CASH, CASH_BOOK, NO_CASH};

    const PASSWORD: &str = "ein-langes-passwort";

    fn rent(s: &mut Session, year: i16, cents: i64) -> Result<(), AppError> {
        let answers = YearAnswers::default();
        let category = euer::category("rent").unwrap();
        let data = BookingData {
            day: date(year, 5, 4),
            recurrence: None,
            party: "=Muster GmbH".into(),
            text: String::new(),
            way: BookingWay::Transfer,
            bank: None,
            lines: vec![LineData::new(category, Cents(cents), 0, 0, &answers)],
        };
        let new = NewBooking {
            data: &data,
            receipts: &[],
            assets: &[],
            draft: None,
        };
        s.add_booking(&new).map(drop)
    }

    fn answer(s: &mut Session, year: i16, cash: &str) {
        let answers = YearAnswers {
            vat_regime: Some(VatRegime::SmallBusiness),
            other: [(CASH.to_owned(), cash.to_owned())].into(),
            ..YearAnswers::default()
        };
        s.save_year_answers(year, &answers).unwrap();
    }

    /// REQ-ACC-19: what was closed stays, whatever is entered later.
    #[test]
    fn a_closing_stays_as_it_was() {
        let (_t, _d, mut s, patient) = setup();
        let (now, year) = (today(), today().year() - 1);
        let done = service("Akupunktur", 6_000, VatKind::Healing);
        s.record_services(patient, &[done]).unwrap();
        let invoice = issue(&mut s, patient);
        let paid = NewPayment {
            day: date(year, 3, 2),
            amount: Cents(6_000),
            way: PaymentWay::Transfer,
            reference: String::new(),
            bank_key: String::new(),
        };
        s.add_payment(&invoice.id, &paid).unwrap();
        rent(&mut s, year, 80_000).unwrap();
        let open = s.close_year(year, now).unwrap_err().to_string();
        assert!(open.contains("Fragen zum Jahr"), "{open}");
        assert_eq!(s.locked_until().unwrap(), None);

        answer(&mut s, year, NO_CASH);
        assert!(s.year_differences(year, now).unwrap().is_empty());
        let first = s.close_year(year, now).unwrap();
        assert_eq!(
            (first.version, first.sheet.profit),
            (1, Some(Cents(-74_000)))
        );
        assert_eq!(s.locked_until().unwrap(), Some(date(year, 12, 31)));
        let file = |s: &Session, f| s.year_file(year, f, now).unwrap();
        let (sheet, journal) = (
            file(&s, YearFile::ClosedSheet(1)),
            file(&s, YearFile::ClosedJournal(1)),
        );
        let text = String::from_utf8(journal.clone()).unwrap();
        assert_eq!(
            text,
            String::from_utf8(file(&s, YearFile::Journal)).unwrap()
        );
        for part in [
            invoice.number.to_string().as_str(),
            ";Zahlung;02.03.",
            ";60,00",
            ";800,00",
            ";'=Muster GmbH;",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("Müller"), "{text}");
        assert!(rent(&mut s, year, 100).is_err(), "locked");
        assert!(s.close_year(year, now).is_err(), "nothing new");
        // An open point is something new, though no figure changes.
        let me = s.me();
        let late = NewReceipt {
            kind: ReceiptKind::File,
            received_on: date(year, 12, 30),
            name: "nachgereicht.pdf",
            data: b"%PDF-1.7",
        };
        s.store.add_receipt(me, &late).unwrap();
        let first = {
            let again = s.close_year(year, now).unwrap();
            assert_eq!(
                (again.version, again.sheet.findings.len()),
                (2, first.sheet.findings.len() + 1)
            );
            [again, first]
        };

        s.reopen_books(None, "Beleg vergessen").unwrap();
        rent(&mut s, year, 100).unwrap();
        let changed = s.year_differences(year, now).unwrap();
        let amounts = |d: &Difference| (d.before, d.now);
        let was = |a, b| {
            let of = |c| Some(ClosedValue::Amount(Cents(c)));
            (of(a), of(b))
        };
        // The line itself and the sum.
        assert_eq!(
            changed.iter().map(amounts).collect::<Vec<_>>(),
            [was(80_000, 80_100), was(80_000, 80_100)]
        );
        let second = s.close_year(year, now).unwrap();
        assert_eq!(second.version, 3);
        let [again, first] = first;
        assert_eq!(s.year_closings(year).unwrap(), [second, again, first]);
        assert_eq!(file(&s, YearFile::ClosedSheet(1)), sheet);
        assert_eq!(file(&s, YearFile::ClosedJournal(1)), journal);
        assert!(s.year_file(year, YearFile::ClosedSheet(4), now).is_err());
        let locks = s.period_locks().unwrap();
        assert_eq!(
            (locks.len(), locks[1].reason.as_str()),
            (3, "Beleg vergessen")
        );
    }

    #[test]
    fn differences_name_new_and_missing_lines() {
        let line = |kz: u16, value| ClosedLine {
            block: 25,
            kz,
            no: None,
            label: kz.to_string(),
            value,
        };
        let sheet = |lines| ClosedSheet {
            program: String::new(),
            lines,
            findings: vec![],
            profit: None,
        };
        let one = ClosedValue::Amount(Cents(1));
        // The same Kennzahl in another block is another line.
        let other = ClosedLine {
            block: 29,
            label: "other".into(),
            ..line(3, one)
        };
        let before = sheet(vec![line(1, one), line(2, one), line(3, one)]);
        let open = line(3, ClosedValue::Open);
        let now = sheet(vec![line(2, one), open, line(4, one), other]);
        let found: Vec<_> = differences(&before, &now)
            .into_iter()
            .map(|d| (d.label, d.before, d.now))
            .collect();
        assert_eq!(
            found,
            [
                ("3".into(), Some(one), Some(ClosedValue::Open)),
                ("4".into(), None, Some(one)),
                ("other".into(), None, Some(one)),
                ("1".into(), Some(one), None),
            ]
        );
    }

    /// The notes stand on paper, the one about cash only if there is some.
    #[test]
    fn the_paper_says_what_it_is_not() {
        let (_t, _d, mut s, _) = setup();
        let (now, year) = (today(), today().year() - 1);
        let notes = |s: &Session| {
            let sheet = s.year_sheet(year, now).unwrap();
            s.year_doc(&sheet).unwrap().notes
        };
        assert_eq!(notes(&s), [PREVIEW_NOTE, ELSTER_NOTE]);
        let cash = YearItemData {
            basis: Basis::Cash(CashMonth {
                month: 2,
                healing: Cents(5_000),
                ..CashMonth::default()
            }),
            note: String::new(),
        };
        s.add_year_item(year, &cash).unwrap();
        let without = notes(&s);
        assert!(without.contains(&CASH_NOTE.to_owned()));
        assert!(without.iter().any(|n| n.contains("50,00 €")), "{without:?}");
        let journal = s.year_file(year, YearFile::Journal, now).unwrap();
        let journal = String::from_utf8(journal).unwrap();
        assert!(
            journal.contains(";;Ohne Zeile;Angabe zum Jahr;"),
            "{journal}"
        );
        answer(&mut s, year, CASH_BOOK);
        assert_eq!(notes(&s), [PREVIEW_NOTE, ELSTER_NOTE, CASH_NOTE]);
        let pdf = s.year_file(year, YearFile::Sheet, now).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }

    #[test]
    fn only_the_owner_closes_and_exports() {
        let (tmp, dir, mut s, _) = setup();
        let (now, year) = (today(), today().year() - 1);
        let dest = tmp.path().join("jahr.csv");
        s.export_year_file(year, YearFile::Journal, now, &dest)
            .unwrap();
        assert!(dest.exists());
        let again = s.export_year_file(year, YearFile::Journal, now, &dest);
        assert!(again.is_err(), "never overwrites");
        let logged: i64 = s
            .store
            .conn()
            .query_row(
                "SELECT count(*) FROM access_log WHERE action LIKE 'year_export: %'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(logged, 1, "only what was written");
        s.create_user("ben", "Ben", Role::Abrechnung, PASSWORD)
            .unwrap();
        drop(s);
        let mut s = Session::unlock_with_kdf(&dir, "ben", PASSWORD, KDF).unwrap();
        let other = tmp.path().join("nein.csv");
        for refused in [
            s.lock_books(date(year, 1, 31)),
            s.reopen_books(None, "x"),
            s.close_year(year, now).map(drop),
            s.year_closings(year).map(drop),
            s.year_differences(year, now).map(drop),
            s.year_file(year, YearFile::ClosedSheet(1), now).map(drop),
            s.period_locks().map(drop),
            s.locked_until().map(drop),
            s.export_year_file(year, YearFile::Sheet, now, &other),
        ] {
            assert!(matches!(refused, Err(AppError::Forbidden)), "{refused:?}");
        }
        assert!(!other.exists());
    }
}
