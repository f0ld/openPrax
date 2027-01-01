//! The figures of a year for the Anlage EÜR (P7-18, REQ-ACC-14 to REQ-ACC-17).
//!
//! Nothing here is stored. Every amount is the sum of its rows, so that each
//! can be followed down to what it was computed from. What openPrax cannot say
//! is a [`Finding`], and the lines it is about show no number: a sum with a
//! part missing is no number either.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::{Date, date};
use openprax_catalogs::euer::{self, Field, Form, Sign};
use openprax_domain::accounting::{AssetKind, Category, Rule, Side, VatRegime, YearItemKind};
use openprax_domain::assets::{DisposalKind, compare_paid};
use openprax_domain::billing::VatKind;
use openprax_domain::booking::{BookingWay, LineData, lacks_vat};
use openprax_domain::depreciation::AssetYear;
use openprax_domain::tax_year::{FIRST_YEAR, Gift, YearAnswers, gifts, other_interest};
use openprax_domain::typed::month_name;
use openprax_domain::year_items::{Basis, CashMonth, YearItemData};
use openprax_domain::{Cents, Permission};
use openprax_store::assets::StoredAsset;
use openprax_store::bookings::StoredBooking;
use openprax_store::ledger::Ledger;
use openprax_store::receipts::ReceiptFilter;
use openprax_store::year_items::StoredYearItem;

use crate::billing::BillingSettings;
use crate::bookkeeping::{ById, taxed_parts};
use crate::calendar::invalid;
use crate::{AppError, Register, Session};

/// Key of the answer whether the practice takes cash, in
/// [`YearAnswers::other`]: [`NO_CASH`] or [`CASH_BOOK`].
pub const CASH: &str = "cash";
pub const NO_CASH: &str = "none";
/// It does, and enters the totals of the months.
pub const CASH_BOOK: &str = "book";

/// To be shown wherever a total of cash income is entered or printed (E-29).
pub const CASH_NOTE: &str = "openPrax ist keine Kasse und kein Kassenbuch. Hier steht nur die \
    Summe eines abgeschlossenen Monats, übernommen aus Ihrem Kassenbuch auf Papier. Ihre \
    täglichen Aufzeichnungen über Bargeld führen Sie weiter wie bisher, mit jeder einzelnen \
    Einnahme. Einzelne Barzahlungen gehören nicht in openPrax. Ob ein Programm, das Rechnungen schreibt, diese \
    Summen übernehmen darf, hat noch keine Steuerberatung bestätigt.";

/// To be shown above the figures, on the page and on paper (E-32).
pub const PREVIEW_NOTE: &str = "Vorschau, nicht geprüft: Keine Steuerberatung und keine Behörde \
    hat bisher geprüft, ob openPrax diese Zahlen richtig berechnet und den richtigen Zeilen \
    zuordnet. Bitte lassen Sie jede Zahl prüfen, bevor Sie sie dem Finanzamt angeben. openPrax \
    ersetzt keine Steuerberatung und sendet nichts an das Finanzamt.";

/// REQ-ACC-15.
pub const ELSTER_NOTE: &str = "Die Anlage EÜR muss elektronisch an das Finanzamt übermittelt \
    werden, zum Beispiel mit „Mein ELSTER“. Dieses Blatt hilft nur beim Ausfüllen.";

/// Where a row comes from, to open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowSource {
    Payment { invoice: String },
    Booking { id: String },
    Asset { id: String },
    YearItem { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetRow {
    pub source: RowSource,
    pub day: Option<Date>,
    /// Never the name of a patient: invoices appear by their number.
    pub text: String,
    pub amount: Cents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetValue {
    Amount(Cents),
    /// The form asks for 1 or 2.
    YesNo(bool),
    /// There is no number; a finding says why.
    Open,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetLine {
    pub field: Field,
    /// `None` if the form of the year is not known.
    pub no: Option<u16>,
    pub label: &'static str,
    pub sign: Sign,
    pub value: SheetValue,
    /// Add up to the value. Empty for sums.
    pub rows: Vec<SheetRow>,
}

/// Where a finding can be solved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Answers,
    Bookings,
    Receipts,
    Assets,
    YearItems,
    /// Nowhere in openPrax.
    Elsewhere,
}

/// What is missing or not covered (REQ-ACC-16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    RegimeOpen,
    /// The rule for small businesses begins or ends within the year.
    RegimeChanges,
    InputTaxOpen,
    /// Bookings with VAT of their own although none is deducted or received.
    VatContradicts(usize),
    /// Taxed income that was booked without its tax.
    VatMissing(usize),
    /// Payments for invoices that were written under the other rule.
    OtherRegime(Cents),
    Interest(Cents),
    SeveralCars(usize),
    CarPrivateUse,
    /// To whom: input tax was deducted that is lost above the limit.
    GiftTax(Vec<String>),
    Cash,
    /// The first days of the months without a total.
    CashMonths(Vec<Date>),
    UnbookedReceipts(usize),
    NoReceipt(usize),
    UnpaidAssets(Vec<String>),
    /// Less or more was paid than the register has as the cost.
    PaidOther(Vec<String>),
    FormUnknown(i16),
    Running(i16),
}

const INCOME: [Field; 4] = [
    euer::SMALL_BUSINESS_INCOME,
    euer::TAXED_INCOME,
    euer::EXEMPT_INCOME,
    euer::VAT_RECEIVED,
];

impl Finding {
    /// The fields for which there is no number because of this.
    #[must_use]
    pub fn blocks(&self) -> &'static [Field] {
        match self {
            Self::RegimeOpen | Self::RegimeChanges => &INCOME,
            Self::InputTaxOpen => &[euer::INPUT_VAT],
            Self::VatContradicts(_) => &[euer::INPUT_VAT, euer::VAT_RECEIVED],
            Self::VatMissing(_) => &[euer::TAXED_INCOME, euer::VAT_RECEIVED],
            Self::Interest(_) => &[euer::OTHER_INTEREST],
            Self::SeveralCars(_) => &[euer::CAR_PRIVATE_USE],
            Self::GiftTax(_) => &[euer::GIFTS, euer::GIFTS_LOST, euer::INPUT_VAT],
            _ => &[],
        }
    }

    #[must_use]
    pub fn place(&self) -> Place {
        match self {
            Self::RegimeOpen | Self::InputTaxOpen | Self::Cash => Place::Answers,
            Self::VatContradicts(_)
            | Self::VatMissing(_)
            | Self::GiftTax(_)
            | Self::NoReceipt(_) => Place::Bookings,
            Self::UnbookedReceipts(_) => Place::Receipts,
            Self::UnpaidAssets(_) | Self::PaidOther(_) => Place::Assets,
            Self::CarPrivateUse | Self::CashMonths(_) => Place::YearItems,
            _ => Place::Elsewhere,
        }
    }

    #[must_use]
    pub fn text(&self) -> String {
        let count = |n: usize, one: &str, many: &str| match n {
            1 => one.to_owned(),
            n => format!("{n} {many}"),
        };
        match self {
            Self::RegimeOpen => "Es ist noch nicht angegeben, ob die Praxis in diesem Jahr \
                Kleinunternehmerin war. Davon hängt ab, in welche Zeile die Einnahmen gehören."
                .into(),
            Self::RegimeChanges => "Die Kleinunternehmerregelung beginnt oder endet mitten im \
                Jahr. Das rechnet openPrax nicht. Die Einnahmen muss eine Steuerberatung aufteilen."
                .into(),
            Self::InputTaxOpen => {
                "Es ist noch nicht angegeben, ob die Praxis Vorsteuer abzieht.".into()
            }
            Self::VatContradicts(n) => format!(
                "{} eigene Umsatzsteuer, obwohl das nach den Angaben zum Jahr nicht vorkommt. \
                 Bitte die Angaben prüfen oder die Buchungen zurücknehmen und neu eingeben.",
                count(*n, "Eine Buchung enthält", "Buchungen enthalten")
            ),
            Self::VatMissing(n) => format!(
                "{} ohne Umsatzsteuer gebucht. Bitte zurücknehmen und mit der Umsatzsteuer neu \
                 eingeben.",
                count(
                    *n,
                    "Eine Einnahme mit Umsatzsteuer ist",
                    "Einnahmen mit Umsatzsteuer sind"
                )
            ),
            Self::OtherRegime(sum) => format!(
                "Zahlungen über {sum} gehören zu Rechnungen, die nach der anderen \
                 Besteuerungsform geschrieben sind. openPrax trägt sie nach der Rechnung ein. \
                 Bitte mit einer Steuerberatung klären, ob das stimmt."
            ),
            Self::Interest(sum) => format!(
                "Die übrigen Schuldzinsen betragen {sum}. Über 2.050 € ist zusätzlich die Anlage \
                 SZ nötig. Die rechnet openPrax nicht, deshalb steht hier kein Betrag."
            ),
            Self::SeveralCars(n) => format!(
                "Zur Praxis gehören {n} Kraftfahrzeuge gleichzeitig. Die private Nutzung mehrerer \
                 Fahrzeuge deckt openPrax nicht ab. Bitte eine Steuerberatung fragen."
            ),
            Self::CarPrivateUse => {
                "Zur Praxis gehört ein Kraftfahrzeug, aber eine private Nutzung \
                ist nicht eingetragen. Wird es auch privat gefahren, fehlt hier ein Betrag."
                    .into()
            }
            Self::GiftTax(names) => format!(
                "Geschenke über 50 € im Jahr zählen nicht, auch ihre Vorsteuer nicht: {}. Bitte \
                 diese Buchungen zurücknehmen und ohne Vorsteuer neu eingeben.",
                names.join(", ")
            ),
            Self::Cash => "Es ist noch nicht angegeben, ob die Praxis Bargeld einnimmt. Einzelne \
                Barzahlungen kennt openPrax nicht. Gab es welche, sind die Summen und der Gewinn \
                unvollständig."
                .into(),
            Self::CashMonths(months) => format!(
                "Ohne Summe der Bareinnahmen: {}. Gab es in diesen Monaten keine, ist nichts zu \
                 tun; sonst sind die Summen und der Gewinn unvollständig.",
                months
                    .iter()
                    .map(|m| month_name(*m))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::UnbookedReceipts(n) => format!(
                "{} noch nicht gebucht.",
                count(*n, "Ein Beleg ist", "Belege sind")
            ),
            Self::NoReceipt(n) => format!(
                "{} keinen Beleg.",
                count(*n, "Eine Ausgabe hat", "Ausgaben haben")
            ),
            Self::UnpaidAssets(names) => format!(
                "Ohne Buchung der Zahlung: {}. Die Abschreibung zählt trotzdem.",
                names.join(", ")
            ),
            Self::PaidOther(names) => format!(
                "Gezahlt ist ein anderer Betrag, als im Anlagenverzeichnis als Kosten steht: {}. \
                 Abgeschrieben wird nach dem Verzeichnis. Bitte vergleichen, wenn alles bezahlt \
                 ist.",
                names.join(", ")
            ),
            Self::FormUnknown(year) => format!(
                "Das Formular für {year} kennt diese Version von openPrax nicht. Deshalb stehen \
                 hier nur die Kennzahlen und keine Zeilennummern."
            ),
            Self::Running(year) => format!("Das Jahr {year} ist noch nicht zu Ende."),
        }
    }
}

/// The figures of a year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearSheet {
    pub year: i16,
    /// Where the form was published.
    pub source: Option<&'static str>,
    /// In the order of the form, first the Anlage EÜR. Only lines with
    /// something in them or with a finding, and the sums.
    pub lines: Vec<SheetLine>,
    /// Income that has no line before the practice has said how it is taxed.
    pub income_without_line: Vec<SheetRow>,
    pub findings: Vec<Finding>,
    /// The assets behind the lines, one row each.
    pub register: Register,
    /// By the id in [`RowSource::Booking`], for the journal.
    pub(crate) numbers: BTreeMap<String, String>,
}

impl YearSheet {
    #[must_use]
    pub fn line(&self, field: Field) -> Option<&SheetLine> {
        self.lines.iter().find(|l| l.field == field)
    }

    fn amount(&self, field: Field) -> Option<Cents> {
        match self.line(field)?.value {
            SheetValue::Amount(sum) => Some(sum),
            _ => None,
        }
    }

    /// Income minus expenses, `None` if one of them cannot be said.
    #[must_use]
    pub fn profit(&self) -> Option<Cents> {
        Some(self.amount(euer::INCOME_SUM)? - self.amount(euer::EXPENSE_SUM)?)
    }
}

/// Everything a year is computed from.
struct Books<'a> {
    year: i16,
    today: Date,
    answers: YearAnswers,
    billing: BillingSettings,
    ledger: &'a Ledger,
    /// Without those that were undone and what undid them.
    bookings: Vec<StoredBooking>,
    assets: Vec<StoredAsset>,
    items: Vec<StoredYearItem>,
}

#[derive(Default)]
struct Sheet {
    rows: BTreeMap<Field, Vec<SheetRow>>,
    without_line: Vec<SheetRow>,
    findings: Vec<Finding>,
    electric: Option<bool>,
}

impl Sheet {
    fn add(&mut self, field: Field, row: &SheetRow, amount: Cents) {
        if amount != Cents::ZERO {
            self.rows.entry(field).or_default().push(SheetRow {
                amount,
                ..row.clone()
            });
        }
    }

    fn sum(&self, field: Field) -> Cents {
        let rows = self.rows.get(&field).into_iter().flatten();
        rows.fold(Cents::ZERO, |sum, r| sum + r.amount)
    }

    /// Payments of invoices (REQ-ACC-6).
    fn payments(&mut self, books: &Books<'_>) {
        let by_id: ById<'_> = books
            .ledger
            .invoices
            .iter()
            .map(|i| (i.invoice.id.as_str(), i))
            .collect();
        let small = books
            .answers
            .vat_regime
            .map(|r| r == VatRegime::SmallBusiness);
        let mut other = Cents::ZERO;
        for p in &books.ledger.payments {
            let invoice = by_id[p.invoice_id.as_str()];
            let row = SheetRow {
                source: RowSource::Payment {
                    invoice: p.invoice_id.clone(),
                },
                day: Some(p.day),
                text: format!("Rechnung {}", invoice.invoice.number),
                amount: p.amount,
            };
            let Some(small) = small else {
                self.without_line.push(row);
                continue;
            };
            let (parts, excess) = taxed_parts(p, &invoice.totals);
            for part in parts {
                self.income(small, &row, (part.kind, part.gross, part.tax));
                let fits = match part.kind {
                    VatKind::Healing => true,
                    VatKind::SmallBusiness => small,
                    VatKind::Standard | VatKind::Reduced => !small,
                };
                if !fits {
                    other = other + part.gross;
                }
            }
            // Overpaid, or costs of a reminder (A-55).
            self.exempt(small, &row, excess);
        }
        if other != Cents::ZERO {
            self.findings.push(Finding::OtherRegime(other));
        }
    }

    /// Income by kind of VAT, as in section 4.4 of the spec.
    fn income(&mut self, small: bool, row: &SheetRow, (kind, gross, tax): (VatKind, Cents, Cents)) {
        match kind {
            VatKind::Healing => self.exempt(small, row, gross),
            VatKind::SmallBusiness if small => {
                self.add(euer::SMALL_BUSINESS_INCOME, row, gross);
            }
            // Exempt too (§ 19 Abs. 1 UStG).
            VatKind::SmallBusiness => self.add(euer::EXEMPT_INCOME, row, gross),
            VatKind::Standard | VatKind::Reduced => {
                self.add(euer::TAXED_INCOME, row, gross - tax);
                self.add(euer::VAT_RECEIVED, row, tax);
            }
        }
    }

    /// The total of a month from the cash book on paper (P7-26).
    fn cash(&mut self, books: &Books<'_>, cash: &CashMonth, row: &SheetRow) {
        let Some(regime) = books.answers.vat_regime else {
            self.without_line.push(row.clone());
            return;
        };
        let small = regime == VatRegime::SmallBusiness;
        for part in cash.parts(books.year, small) {
            self.income(small, row, part);
        }
    }

    fn exempt(&mut self, small: bool, row: &SheetRow, amount: Cents) {
        if small {
            self.add(euer::SMALL_BUSINESS_INCOME, row, amount);
            self.add(euer::SMALL_BUSINESS_EXEMPT, row, amount);
        } else {
            self.add(euer::EXEMPT_INCOME, row, amount);
        }
    }

    fn bookings(&mut self, books: &Books<'_>) {
        let mut given: Vec<(SheetRow, Gift)> = Vec::new();
        let (mut contradicts, mut missing, mut no_receipt) = (0, 0, 0);
        for b in &books.bookings {
            let row = |l: &LineData| SheetRow {
                source: RowSource::Booking { id: b.id.clone() },
                day: Some(b.data.day),
                text: [&b.data.party, &b.data.text, &l.text]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" · "),
                amount: l.gross,
            };
            let privately = b.data.way == BookingWay::Private;
            let (mut wrong_vat, mut no_vat, mut wants_receipt) = (false, false, false);
            for l in &b.data.lines {
                let row = row(l);
                let category = euer::category(&l.category).expect("checked when it was booked");
                wrong_vat |= self.line_of_booking(books, category, l, &row);
                no_vat |= lacks_vat(category, l.vat, books.answers.vat_regime);
                wants_receipt |= category.side == Side::Expense && category.rule != Rule::VatPaid;
                if category.rule == Rule::Gift {
                    given.extend(l.gifts().into_iter().map(|g| (row.clone(), g)));
                }
                self.between_owner_and_practice(category.side, privately, l, &row);
            }
            contradicts += usize::from(wrong_vat);
            missing += usize::from(no_vat);
            no_receipt += usize::from(wants_receipt && b.receipts.is_empty());
        }
        self.gifts(&given);
        if contradicts > 0 {
            self.findings.push(Finding::VatContradicts(contradicts));
        }
        if missing > 0 {
            self.findings.push(Finding::VatMissing(missing));
        }
        if no_receipt > 0 {
            self.findings.push(Finding::NoReceipt(no_receipt));
        }
        let interest = self.sum(euer::OTHER_INTEREST);
        if other_interest(interest).is_none() {
            self.findings.push(Finding::Interest(interest));
        }
    }

    /// Returns whether its VAT contradicts the answers.
    fn line_of_booking(
        &mut self,
        books: &Books<'_>,
        category: &Category,
        l: &LineData,
        row: &SheetRow,
    ) -> bool {
        let shares = l.shares(category.rule);
        // Money that leaves the practice is positive in a booking; in the form
        // everything is, wherever it goes.
        let comes_in = category.side == Side::Income || category.rule == Rule::Deposit;
        let shown = |c: Cents| if comes_in { Cents::ZERO - c } else { c };
        let regime = books.answers.vat_regime;
        let targets = euer::targets(&l.category, regime.unwrap_or(VatRegime::Regular))
            .expect("a known category");
        let undecided = [Some(euer::EXEMPT_INCOME), Some(euer::TAXED_INCOME)];
        if regime.is_none() && undecided.contains(&targets.main) {
            self.without_line.push(SheetRow {
                amount: shown(l.gross),
                ..row.clone()
            });
            return false;
        }
        // Gifts have to be added up over the year first.
        if category.rule != Rule::Gift {
            for field in [targets.main, targets.again].into_iter().flatten() {
                self.add(field, row, shown(shares.main));
            }
            if let Some(field) = targets.not_deductible {
                self.add(field, row, shown(shares.not_deductible));
            }
        }
        let Some(vat) = targets.vat else {
            return shares.vat != Cents::ZERO;
        };
        self.add(vat, row, shown(shares.vat));
        let expected = if category.side == Side::Expense {
            books.answers.deducts_input_tax()
        } else {
            regime == Some(VatRegime::Regular)
        };
        shares.vat != Cents::ZERO && !expected
    }

    /// What was paid for the practice with private money is a deposit, what
    /// was paid by the practice for private use a withdrawal (A-74).
    fn between_owner_and_practice(
        &mut self,
        side: Side,
        privately: bool,
        l: &LineData,
        row: &SheetRow,
    ) {
        match (side, privately) {
            (Side::Expense, true) => self.add(euer::DEPOSITS, row, l.gross - l.private),
            (Side::Expense, false) => self.add(euer::WITHDRAWALS, row, l.private),
            _ => {}
        }
    }

    /// The limit is one per person and year.
    fn gifts(&mut self, given: &[(SheetRow, Gift)]) {
        let all: Vec<Gift> = given.iter().map(|(_, g)| g.clone()).collect();
        for person in gifts(&all) {
            let field = if person.deductible {
                euer::GIFTS
            } else {
                euer::GIFTS_LOST
            };
            for (row, g) in given.iter().filter(|(_, g)| person.is(&g.recipient)) {
                self.add(field, row, g.cost);
            }
        }
        let wrong: Vec<_> = gifts(&all)
            .into_iter()
            .filter(|p| p.input_tax_to_correct != Cents::ZERO)
            .map(|p| p.recipient)
            .collect();
        if !wrong.is_empty() {
            self.findings.push(Finding::GiftTax(wrong));
        }
    }

    fn assets(&mut self, books: &Books<'_>) -> Result<(), AppError> {
        let (mut unpaid, mut other) = (Vec::new(), Vec::new());
        let mut cars = Vec::new();
        for a in &books.assets {
            let Some(y) = a.schedule()?.and_then(|s| s.year(books.year)) else {
                continue;
            };
            let row = SheetRow {
                source: RowSource::Asset { id: a.id.clone() },
                day: Some(a.data.acquired_on),
                text: a.data.name.clone(),
                amount: Cents::ZERO,
            };
            self.add(euer::depreciation_field(a.data.kind), &row, y.regular);
            self.add(euer::SPECIAL_DEPRECIATION, &row, y.special);
            self.add(euer::REMAINING_VALUE, &row, y.disposed);
            self.register(books.year, a, y, &row);
            let gone = a.disposal.as_ref().filter(|d| d.day.year() == books.year);
            if let Some(d) = gone
                && let DisposalKind::Withdrawn { value } = d.kind
            {
                let row = SheetRow {
                    day: Some(d.day),
                    ..row
                };
                self.add(euer::ASSET_SALES, &row, value);
                self.add(euer::WITHDRAWALS, &row, value);
            }
            if y.additions != Cents::ZERO && a.paid == Cents::ZERO {
                unpaid.push(a.data.name.clone());
            } else if y.additions != Cents::ZERO && compare_paid(a.paid, a.data.cost).is_ne() {
                other.push(a.data.name.clone());
            }
            if a.data.kind == AssetKind::Car {
                cars.push(a);
            }
        }
        if !unpaid.is_empty() {
            self.findings.push(Finding::UnpaidAssets(unpaid));
        }
        if !other.is_empty() {
            self.findings.push(Finding::PaidOther(other));
        }
        self.cars(books, &cars);
        Ok(())
    }

    fn cars(&mut self, books: &Books<'_>, cars: &[&StoredAsset]) {
        if cars.is_empty() {
            return;
        }
        self.electric = Some(cars.iter().any(|a| a.data.electric));
        // Sold one day and replaced the next is one after the other.
        let there = |a: &StoredAsset, day: Date| {
            a.data.acquired_on <= day && a.disposal.as_ref().is_none_or(|d| d.day > day)
        };
        let first = date(books.year, 1, 1);
        let most = cars
            .iter()
            .map(|a| a.data.acquired_on.max(first))
            .map(|day| cars.iter().filter(|a| there(a, day)).count())
            .max()
            .unwrap_or(0);
        let entered = |i: &StoredYearItem| i.kind() == YearItemKind::CarPrivateUse;
        if most > 1 {
            self.findings.push(Finding::SeveralCars(most));
        } else if !books.items.iter().any(entered) {
            self.findings.push(Finding::CarPrivateUse);
        }
    }

    /// The Anlage AVEÜR.
    fn register(&mut self, year: i16, a: &StoredAsset, y: AssetYear, row: &SheetRow) {
        if let Some(f) = euer::asset_fields(a.data.kind) {
            self.add(f.cost, row, a.data.cost);
            self.add(f.opening, row, y.opening);
            self.add(f.additions, row, y.additions);
            self.add(f.depreciation, row, y.regular);
            self.add(f.disposals, row, y.disposed);
            self.add(f.closing, row, y.closing);
            if let Some(special) = f.special {
                self.add(special, row, y.special);
                self.add(euer::SPECIAL_SUM, row, y.special);
                self.add(euer::DEPRECIATION_SUM, row, y.regular);
            }
        }
        if a.data.kind != AssetKind::Pool {
            return;
        }
        let years_ago = u8::try_from(year - a.data.acquired_on.year()).ok();
        if let Some(f) = years_ago.and_then(euer::pool_fields) {
            self.add(f.cost, row, a.data.cost);
            if let Some(opening) = f.opening {
                self.add(opening, row, y.opening);
            }
            self.add(f.depreciation, row, y.regular);
            if let Some(closing) = f.closing {
                self.add(closing, row, y.closing);
            }
            self.add(euer::POOL_SUM, row, y.regular);
        }
    }

    fn year_items(&mut self, books: &Books<'_>) {
        for i in &books.items {
            let kind = i.kind();
            let row = SheetRow {
                source: RowSource::YearItem { id: i.id.clone() },
                day: None,
                text: [kind.label(), &i.data.note]
                    .into_iter()
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
                amount: i.amount,
            };
            if let Basis::Cash(cash) = &i.data.basis {
                let row = SheetRow {
                    text: format!(
                        "{}, {}",
                        kind.label(),
                        month_name(date(books.year, cash.month, 1))
                    ),
                    ..row
                };
                self.cash(books, cash, &row);
                continue;
            }
            if let Some(field) = euer::year_item_field(kind) {
                self.add(field, &row, i.amount);
            }
            if matches!(
                kind,
                YearItemKind::CarPrivateUse
                    | YearItemKind::OtherPrivateUse
                    | YearItemKind::PrivateUseVat
            ) {
                self.add(euer::WITHDRAWALS, &row, i.amount);
            }
        }
    }

    fn answers(&mut self, books: &Books<'_>) {
        match books.answers.vat_regime {
            None => self.findings.push(Finding::RegimeOpen),
            Some(VatRegime::Regular) if books.answers.input_tax.is_none() => {
                self.findings.push(Finding::InputTaxOpen);
            }
            Some(_) => {}
        }
        let s = &books.billing;
        let within =
            |d: Option<Date>, edge: Date| d.is_some_and(|d| d.year() == books.year && d != edge);
        if s.small_business
            && (within(s.small_business_from, date(books.year, 1, 1))
                || within(s.small_business_until, date(books.year, 12, 31)))
        {
            self.findings.push(Finding::RegimeChanges);
        }
        self.missing_cash(books);
    }

    fn missing_cash(&mut self, books: &Books<'_>) {
        match books.answers.other.get(CASH).map(String::as_str) {
            Some(NO_CASH) => {}
            Some(CASH_BOOK) => {
                let entered: BTreeSet<i8> = books
                    .items
                    .iter()
                    .filter_map(|i| match &i.data.basis {
                        Basis::Cash(c) => Some(c.month),
                        _ => None,
                    })
                    .collect();
                let missing: Vec<Date> = (1..=12)
                    .filter(|m| !entered.contains(m))
                    .map(|m| date(books.year, m, 1))
                    .filter(|first| *first < books.today.first_of_month())
                    .collect();
                if !missing.is_empty() {
                    self.findings.push(Finding::CashMonths(missing));
                }
            }
            _ => self.findings.push(Finding::Cash),
        }
    }

    /// Puts the rows into the form.
    fn finish(mut self, year: i16) -> YearSheet {
        // Without a form of its own a year gets the order and the words of the
        // last one, but no numbers.
        let known = euer::lines(year);
        if known.is_none() {
            self.findings.push(Finding::FormUnknown(year));
        }
        let form = known.unwrap_or_else(euer::newest_lines);
        let blocked: BTreeSet<Field> = self
            .findings
            .iter()
            .flat_map(|f| f.blocks().iter().copied())
            .collect();
        let mut lines = Vec::new();
        for l in form {
            let is_total = [euer::INCOME_SUM, euer::EXPENSE_SUM].contains(&l.field);
            let rows = self.rows.remove(&l.field).unwrap_or_default();
            let value = if l.field == euer::ELECTRIC_CAR {
                let Some(electric) = self.electric else {
                    continue;
                };
                SheetValue::YesNo(electric)
            } else if is_total {
                total(&lines, l.field, &blocked)
            } else if blocked.contains(&l.field) {
                SheetValue::Open
            } else if rows.is_empty() {
                continue;
            } else {
                SheetValue::Amount(rows.iter().fold(Cents::ZERO, |sum, r| sum + r.amount))
            };
            lines.push(SheetLine {
                field: l.field,
                no: known.is_some().then_some(l.no),
                label: l.label,
                sign: l.sign,
                value,
                rows,
            });
        }
        assert!(self.rows.is_empty(), "an amount without a line");
        YearSheet {
            year,
            source: euer::source(year),
            lines,
            income_without_line: self.without_line,
            findings: self.findings,
            register: Register::default(),
            numbers: BTreeMap::new(),
        }
    }
}

/// The sum of the lines before it, unless one of them has no number.
fn total(lines: &[SheetLine], sum: Field, blocked: &BTreeSet<Field>) -> SheetValue {
    let same = |f: &Field| f.form == Form::Euer && f.block == sum.block;
    if blocked.iter().any(same) {
        return SheetValue::Open;
    }
    let mut total = Cents::ZERO;
    for l in lines.iter().filter(|l| same(&l.field)) {
        if let SheetValue::Amount(amount) = l.value {
            total = match l.sign {
                Sign::Plus => total + amount,
                Sign::Minus => total - amount,
                Sign::Sum | Sign::None => total,
            };
        }
    }
    SheetValue::Amount(total)
}

fn compute(books: &Books<'_>) -> Result<YearSheet, AppError> {
    let mut sheet = Sheet::default();
    sheet.answers(books);
    sheet.payments(books);
    sheet.bookings(books);
    sheet.assets(books)?;
    sheet.year_items(books);
    let mut sheet = sheet.finish(books.year);
    sheet.register = Register::of(books.year, &books.assets, &books.bookings)?;
    sheet.numbers = books
        .bookings
        .iter()
        .map(|b| (b.id.clone(), b.number.to_string()))
        .collect();
    Ok(sheet)
}

fn known_year(year: i16, today: Date) -> Result<(), AppError> {
    if (FIRST_YEAR..=today.year()).contains(&year) {
        Ok(())
    } else {
        Err(invalid(format!(
            "openPrax führt Bücher ab {FIRST_YEAR} und nicht für kommende Jahre."
        )))
    }
}

impl Session {
    fn books<'a>(&self, year: i16, today: Date, ledger: &'a Ledger) -> Result<Books<'a>, AppError> {
        let mut bookings = self.store.year_bookings(year)?;
        // A booking and what undid it count in the same year and cancel out.
        bookings.retain(|b| b.reverses.is_none() && b.reversed_by.is_none());
        Ok(Books {
            year,
            today,
            answers: self.store.year_answers(year)?,
            billing: self.billing_settings()?,
            ledger,
            bookings,
            assets: self.store.assets(false)?,
            items: self.store.year_items(year)?,
        })
    }

    /// The figures of a year as they are now.
    pub fn year_sheet(&self, year: i16, today: Date) -> Result<YearSheet, AppError> {
        self.require(Permission::Accounting)?;
        known_year(year, today)?;
        let ledger = self.ledger_of(year)?;
        self.year_sheet_from(&ledger, year, today)
    }

    /// Invoices and payments of a year. Slow to load, so whoever needs it more
    /// than once hands it on.
    pub(crate) fn ledger_of(&self, year: i16) -> Result<Ledger, AppError> {
        Ok(self.store.ledger(date(year, 1, 1), date(year, 12, 31))?)
    }

    /// The same as [`Session::year_sheet`]; `ledger` is that of the year.
    pub(crate) fn year_sheet_from(
        &self,
        ledger: &Ledger,
        year: i16,
        today: Date,
    ) -> Result<YearSheet, AppError> {
        self.require(Permission::Accounting)?;
        known_year(year, today)?;
        let mut sheet = compute(&self.books(year, today, ledger)?)?;
        let open = self.store.receipts(ReceiptFilter::Open)?;
        let open = open.iter().filter(|r| r.received_on.year() == year).count();
        if open > 0 {
            sheet.findings.push(Finding::UnbookedReceipts(open));
        }
        if today.year() == year {
            sheet.findings.push(Finding::Running(year));
        }
        Ok(sheet)
    }

    /// Flat rates and private use of a year, in the order of entry.
    pub fn year_items(&self, year: i16) -> Result<Vec<StoredYearItem>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.year_items(year)?)
    }

    pub fn add_year_item(
        &mut self,
        year: i16,
        data: &YearItemData,
    ) -> Result<StoredYearItem, AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.add_year_item(me, year, data)?)
    }

    pub fn undo_year_item(&mut self, year: i16, id: &str) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.undo_year_item(me, year, id)?)
    }
}

#[cfg(test)]
mod tests {
    use openprax_domain::Role;
    use openprax_domain::assets::AssetData;
    use openprax_domain::billing::PaymentWay;
    use openprax_domain::booking::{BookingData, Entertainment, GiftTo};
    use openprax_domain::depreciation::Method;
    use openprax_store::bookings::{BookedAsset, NewBooking};
    use openprax_store::invoices::NewPayment;
    use openprax_store::retention::today;

    use super::*;
    use crate::RegisterRow;
    use crate::billing::tests::{KDF, issue, service, setup};

    const PASSWORD: &str = "ein-langes-passwort";
    const YEAR: i16 = 2026;

    fn kz(block: u8, kz: u16) -> Field {
        let all = euer::newest_lines().iter().map(|l| l.field);
        let mut found = all.filter(|f| f.block == block && f.kz == kz);
        found.next().expect("a line of the form")
    }

    fn answers(regime: Option<VatRegime>, input_tax: bool) -> YearAnswers {
        YearAnswers {
            vat_regime: regime,
            input_tax: Some(input_tax),
            ..YearAnswers::default()
        }
    }

    fn line(key: &str, cents: i64, vat: u8, private: u8, a: &YearAnswers) -> LineData {
        LineData::new(euer::category(key).unwrap(), Cents(cents), vat, private, a)
    }

    fn book_as(s: &mut Session, l: LineData, way: BookingWay, asset: Option<AssetData>) -> String {
        let data = BookingData {
            day: date(YEAR, 5, 4),
            recurrence: None,
            party: "Muster GmbH".into(),
            text: String::new(),
            way,
            bank: None,
            lines: vec![l],
        };
        let assets: Vec<_> = asset
            .map(|a| (0, BookedAsset::New(a)))
            .into_iter()
            .collect();
        let new = NewBooking {
            data: &data,
            receipts: &[],
            assets: &assets,
            draft: None,
        };
        s.add_booking(&new).unwrap().id
    }

    fn book(s: &mut Session, key: &str, cents: i64) -> String {
        let l = line(key, cents, 0, 0, &YearAnswers::default());
        book_as(s, l, BookingWay::Transfer, None)
    }

    fn gift(to: &str, cents: i64, vat: u8, a: &YearAnswers) -> LineData {
        let mut l = line("gifts", cents, vat, 0, a);
        l.details.gifts = vec![GiftTo {
            recipient: to.into(),
            amount: Cents(cents),
        }];
        l
    }

    fn asset(name: &str, kind: AssetKind, on: Date, method: Method) -> AssetData {
        AssetData {
            name: name.into(),
            note: String::new(),
            kind,
            electric: false,
            acquired_on: on,
            cost: Cents(120_000),
            net: Cents(120_000),
            pieces: 1,
            method,
            opening: None,
        }
    }

    fn item(s: &mut Session, basis: Basis) {
        let data = YearItemData {
            basis,
            note: "nach Fahrtenliste".into(),
        };
        s.add_year_item(YEAR, &data).unwrap();
    }

    fn by_hand(kind: YearItemKind, cents: i64) -> Basis {
        Basis::ByHand {
            kind,
            amount: Cents(cents),
        }
    }

    /// Also checks what holds for every sheet (REQ-ACC-17).
    fn sheet_of(s: &Session, year: i16) -> YearSheet {
        let sheet = s.year_sheet(year, today()).unwrap();
        for l in &sheet.lines {
            let rows = l.rows.iter().fold(Cents::ZERO, |sum, r| sum + r.amount);
            if let SheetValue::Amount(sum) = l.value
                && ![euer::INCOME_SUM, euer::EXPENSE_SUM].contains(&l.field)
            {
                assert_eq!(rows, sum, "{l:?}");
            }
        }
        let amount = |f: Field| sheet.amount(f).unwrap_or(Cents::ZERO);
        for kind in AssetKind::ALL {
            let Some(f) = euer::asset_fields(kind) else {
                continue;
            };
            let special = f.special.map_or(Cents::ZERO, amount);
            let left = amount(f.opening) + amount(f.additions)
                - special
                - amount(f.depreciation)
                - amount(f.disposals);
            assert_eq!(amount(f.closing), left, "{kind:?}");
            // The register has the same assets with the same figures.
            let of = |column: fn(&RegisterRow) -> Cents| {
                let rows = sheet.register.assets.iter().filter(|a| a.kind == kind);
                rows.fold(Cents::ZERO, |sum, a| sum + column(a))
            };
            assert_eq!(of(|a| a.cost), amount(f.cost), "{kind:?}");
            assert_eq!(of(|a| a.figures.opening), amount(f.opening));
            assert_eq!(of(|a| a.figures.additions), amount(f.additions));
            assert_eq!(of(|a| a.figures.regular), amount(f.depreciation));
            assert_eq!(of(|a| a.figures.special), special);
            assert_eq!(of(|a| a.figures.disposed), amount(f.disposals));
            assert_eq!(of(|a| a.figures.closing), amount(f.closing));
        }
        // Both forms say the same.
        for (register, form) in [
            (euer::DEPRECIATION_SUM, kz(25, 130)),
            (euer::SPECIAL_SUM, euer::SPECIAL_DEPRECIATION),
            (euer::POOL_SUM, euer::POOL),
        ] {
            assert_eq!(amount(register), amount(form));
        }
        sheet
    }

    fn sheet(s: &Session) -> YearSheet {
        sheet_of(s, YEAR)
    }

    fn cents(sheet: &YearSheet, field: Field) -> Option<i64> {
        sheet.amount(field).map(|c| c.0)
    }

    /// A small year, added up by hand.
    #[test]
    fn a_year_adds_up() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::Regular), false);
        s.save_year_answers(YEAR, &a).unwrap();
        let rent = book(&mut s, "rent", 80_000);
        let way = BookingWay::Transfer;
        book_as(&mut s, line("telecom", 5_000, 19, 30, &a), way, None);
        let stamps = line("supplies", 2_000, 0, 0, &a);
        book_as(&mut s, stamps, BookingWay::Private, None);
        let mut dinner = line("entertainment", 10_000, 0, 0, &a);
        dinner.details.entertainment = Some(Entertainment {
            participants: "Eva Beispiel".into(),
            occasion: "Zusammenarbeit".into(),
            restaurant: false,
            place: "Musterstadt".into(),
            day: Some(date(YEAR, 5, 2)),
        });
        book_as(&mut s, dinner, way, None);
        let couch = asset(
            "Liege",
            AssetKind::Other,
            date(YEAR, 4, 15),
            Method::Linear { months: 120 },
        );
        let buy = line("asset", 120_000, 0, 0, &a);
        book_as(&mut s, buy, way, Some(couch));
        book_as(&mut s, gift("Ina Muster", 3_500, 0, &a), way, None);
        book_as(&mut s, gift("ina  muster", 2_500, 0, &a), way, None);
        book_as(&mut s, gift("Ben Muster", 4_000, 0, &a), way, None);
        book(&mut s, "interest_other", 10_000);
        book(&mut s, "income_exempt", -20_000);
        book(&mut s, "withdrawal", 50_000);
        book(&mut s, "deposit", -30_000);
        item(&mut s, Basis::PrivateCar { kilometres: 310 });
        item(&mut s, by_hand(YearItemKind::CommutingCosts, 4_000));
        item(&mut s, by_hand(YearItemKind::OtherPrivateUse, 2_500));

        let year = sheet(&s);
        for (field, sum) in [
            (euer::EXEMPT_INCOME, 20_000),
            (kz(20, 108), 2_500),
            (euer::INCOME_SUM, 22_500),
            (kz(25, 130), 9_000),
            (kz(25, 150), 80_000),
            (kz(25, 280), 3_500),
            (kz(25, 229), 2_000),
            (euer::OTHER_INTEREST, 10_000),
            // 60 € to one person, 40 € to another.
            (euer::GIFTS_LOST, 6_000),
            (euer::GIFTS, 4_000),
            (kz(25, 165), 3_000),
            (kz(25, 175), 7_000),
            (kz(25, 147), 9_300),
            (euer::COMMUTING_COSTS, 4_000),
            // 90 + 800 + 35 + 20 + 100 + 40 + 70 + 93 - 40
            (euer::EXPENSE_SUM, 120_800),
            // 500 + 15 + 25 and 300 + 20
            (euer::WITHDRAWALS, 54_000),
            (euer::DEPOSITS, 32_000),
            (kz(40, 426), 111_000),
        ] {
            assert_eq!(cents(&year, field), Some(sum), "{field:?}");
        }
        assert_eq!(year.profit(), Some(Cents(22_500 - 120_800)));
        assert_eq!(year.line(kz(25, 150)).unwrap().no, Some(40));
        let order: Vec<_> = year.lines.iter().map(|l| (l.field.form, l.no)).collect();
        assert!(order.is_sorted(), "{order:?}");
        assert!(year.findings.contains(&Finding::Cash));

        // What was undone leaves no trace, also not in the drill-down.
        s.reverse_booking(&rent, "falsch", false).unwrap();
        let year = sheet(&s);
        assert_eq!(year.line(kz(25, 150)), None);
        assert_eq!(cents(&year, euer::EXPENSE_SUM), Some(40_800));
    }

    /// REQ-ACC-11: with and without input tax.
    #[test]
    fn input_tax_has_a_line_of_its_own() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::Regular), true);
        s.save_year_answers(YEAR, &a).unwrap();
        let way = BookingWay::Transfer;
        book_as(&mut s, line("telecom", 11_900, 19, 0, &a), way, None);
        let course = line("income_taxed", -23_800, 19, 0, &a);
        book_as(&mut s, course, way, None);
        let year = sheet(&s);
        assert_eq!(cents(&year, kz(25, 280)), Some(10_000));
        assert_eq!(cents(&year, euer::INPUT_VAT), Some(1_900));
        assert_eq!(cents(&year, euer::TAXED_INCOME), Some(20_000));
        assert_eq!(cents(&year, euer::VAT_RECEIVED), Some(3_800));
        assert_eq!(year.profit(), Some(Cents(11_900)));

        // The answers were changed after the bookings.
        let small = answers(Some(VatRegime::SmallBusiness), false);
        s.save_year_answers(YEAR, &small).unwrap();
        let year = sheet(&s);
        assert!(year.findings.contains(&Finding::VatContradicts(2)));
        assert_eq!(year.line(euer::INPUT_VAT).unwrap().value, SheetValue::Open);
        assert_eq!(year.profit(), None);
    }

    #[test]
    fn a_gift_above_the_limit_loses_its_input_tax() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::Regular), true);
        s.save_year_answers(YEAR, &a).unwrap();
        let l = gift("Ina Muster", 11_900, 19, &a);
        book_as(&mut s, l, BookingWay::Transfer, None);
        let year = sheet(&s);
        let wrong = Finding::GiftTax(vec!["Ina Muster".into()]);
        assert!(year.findings.contains(&wrong));
        assert_eq!(cents(&year, euer::EXPENSE_SUM), None);
    }

    /// REQ-ACC-6: the income is what was paid, to the cent.
    #[test]
    fn payments_go_where_the_answer_says() {
        let (_t, _d, mut s, patient) = setup();
        let year = today().year();
        for (title, fee, vat) in [
            ("Beratung", 10_000, VatKind::Healing),
            ("Massage", 11_900, VatKind::Standard),
        ] {
            s.record_services(patient, &[service(title, fee, vat)])
                .unwrap();
        }
        let invoice = issue(&mut s, patient);
        for amount in [9_999, invoice.gross.0 - 9_999] {
            let paid = NewPayment {
                day: today(),
                amount: Cents(amount),
                way: PaymentWay::Transfer,
                reference: String::new(),
                bank_key: String::new(),
            };
            s.add_payment(&invoice.id, &paid).unwrap();
        }
        let healing = invoice.gross.0 - 11_900;
        let of = |s: &mut Session, regime| {
            s.save_year_answers(year, &answers(regime, false)).unwrap();
            sheet_of(s, year)
        };

        let open = of(&mut s, None);
        assert!(open.findings.contains(&Finding::RegimeOpen));
        assert_eq!(open.profit(), None);
        assert_eq!(cents(&open, euer::INCOME_SUM), None);
        let rows = &open.income_without_line;
        let sum = rows.iter().fold(Cents::ZERO, |sum, r| sum + r.amount);
        assert_eq!(sum, invoice.gross);
        assert!(rows.iter().all(|r| !r.text.contains("Müller")), "{rows:?}");

        let regular = of(&mut s, Some(VatRegime::Regular));
        assert_eq!(cents(&regular, euer::EXEMPT_INCOME), Some(healing));
        assert_eq!(cents(&regular, euer::TAXED_INCOME), Some(10_000));
        assert_eq!(cents(&regular, euer::VAT_RECEIVED), Some(1_900));
        assert_eq!(cents(&regular, euer::INCOME_SUM), Some(invoice.gross.0));

        // Line 13 names a part of line 12 once more; it is not added.
        let small = of(&mut s, Some(VatRegime::SmallBusiness));
        assert_eq!(cents(&small, euer::SMALL_BUSINESS_INCOME), Some(healing));
        assert_eq!(cents(&small, euer::SMALL_BUSINESS_EXEMPT), Some(healing));
        assert_eq!(cents(&small, euer::INCOME_SUM), Some(invoice.gross.0));
        // Costs of a reminder come on top of the invoice.
        let mut ledger = s.ledger_of(year).unwrap();
        let last = &mut ledger.payments[1].amount;
        *last = *last + Cents(500);
        let mut books = s.books(year, today(), &ledger).unwrap();
        for (regime, field) in [
            (VatRegime::SmallBusiness, euer::SMALL_BUSINESS_EXEMPT),
            (VatRegime::Regular, euer::EXEMPT_INCOME),
        ] {
            books.answers.vat_regime = Some(regime);
            let more = compute(&books).unwrap();
            assert_eq!(cents(&more, field), Some(healing + 500));
        }
        let other = Finding::OtherRegime(Cents(11_900));
        assert!(small.findings.contains(&other), "{:?}", small.findings);

        let mut billing = s.billing_settings().unwrap();
        billing.small_business = true;
        billing.small_business_until = Some(date(year, 6, 30));
        s.set_billing_settings(&billing).unwrap();
        let changed = of(&mut s, Some(VatRegime::Regular));
        assert!(changed.findings.contains(&Finding::RegimeChanges));
        assert_eq!(changed.profit(), None);
        billing.small_business_until = Some(date(year, 12, 31));
        s.set_billing_settings(&billing).unwrap();
        let whole = of(&mut s, Some(VatRegime::Regular));
        assert!(whole.profit().is_some());
    }

    /// REQ-ACC-16: a warning, not a number.
    #[test]
    fn cases_that_are_not_covered() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::Regular), false);
        s.save_year_answers(YEAR, &a).unwrap();
        book(&mut s, "interest_other", 205_000);
        assert_eq!(sheet(&s).profit(), Some(Cents(-205_000)));
        book(&mut s, "interest_other", 1);
        let year = sheet(&s);
        assert!(year.findings.contains(&Finding::Interest(Cents(205_001))));
        let interest = year.line(euer::OTHER_INTEREST).unwrap();
        assert_eq!((interest.value, interest.rows.len()), (SheetValue::Open, 2));
        assert_eq!(cents(&year, euer::EXPENSE_SUM), None);
    }

    #[test]
    fn cars_one_after_the_other_and_side_by_side() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::Regular), false);
        s.save_year_answers(YEAR, &a).unwrap();
        let car = |on| {
            asset(
                "Kleinwagen",
                AssetKind::Car,
                on,
                Method::Linear { months: 72 },
            )
        };
        let old = s.add_asset(&car(date(YEAR, 1, 10))).unwrap().id;
        let year = sheet(&s);
        assert!(year.findings.contains(&Finding::CarPrivateUse));
        assert!(
            year.findings
                .contains(&Finding::UnpaidAssets(vec!["Kleinwagen".into()]))
        );
        assert_eq!(
            year.line(euer::ELECTRIC_CAR).unwrap().value,
            SheetValue::YesNo(false)
        );
        item(&mut s, by_hand(YearItemKind::CarPrivateUse, 60_000));
        assert!(!sheet(&s).findings.contains(&Finding::CarPrivateUse));

        s.add_asset(&car(date(YEAR, 6, 10))).unwrap();
        let year = sheet(&s);
        assert!(year.findings.contains(&Finding::SeveralCars(2)));
        assert_eq!(cents(&year, euer::INCOME_SUM), None);

        // Taken home on the day the new one came: what it is worth counts.
        let home = DisposalKind::Withdrawn {
            value: Cents(90_000),
        };
        s.dispose_asset(&old, date(YEAR, 6, 10), home, "").unwrap();
        let year = sheet(&s);
        assert!(year.findings.iter().all(|f| f.blocks().is_empty()));
        assert_eq!(cents(&year, euer::ASSET_SALES), Some(90_000));
        assert_eq!(cents(&year, euer::WITHDRAWALS), Some(150_000));
        // January to May of 72 months.
        assert_eq!(cents(&year, euer::REMAINING_VALUE), Some(120_000 - 8_333));
    }

    #[test]
    fn a_pool_has_lines_by_its_age() {
        let (_t, _d, mut s, _) = setup();
        for year in [YEAR - 1, YEAR] {
            let mut a = answers(Some(VatRegime::Regular), false);
            a.small_assets = Some(openprax_domain::tax_year::SmallAssets::Pool);
            s.save_year_answers(year, &a).unwrap();
            let mut lamp = asset("Lampe", AssetKind::Pool, date(year, 3, 1), Method::Pool);
            (lamp.cost, lamp.net) = (Cents(50_000), Cents(50_000));
            s.add_asset(&lamp).unwrap();
        }
        let year = sheet(&s);
        for (field, sum) in [
            (432, 50_000),
            (434, 10_000),
            (436, 40_000),
            (440, 50_000),
            (441, 40_000),
            (444, 10_000),
            (446, 30_000),
            (499, 20_000),
        ] {
            assert_eq!(cents(&year, kz(40, field)), Some(sum), "{field}");
        }
        assert_eq!(cents(&year, euer::EXPENSE_SUM), Some(20_000));
    }

    /// P7-20: one row per asset, and what was written off at once above 250 €.
    #[test]
    fn the_register_lists_every_asset() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::Regular), true);
        for year in [YEAR - 1, YEAR] {
            s.save_year_answers(year, &a).unwrap();
        }
        let ten = Method::Linear { months: 120 };
        let mut add =
            |name, kind, on, method| s.add_asset(&asset(name, kind, on, method)).unwrap().id;
        let couch = add("=Liege", AssetKind::Other, date(YEAR - 1, 7, 1), ten);
        add(
            "Rechner",
            AssetKind::Office,
            date(YEAR - 1, 2, 1),
            Method::AtOnce,
        );
        add("Regal", AssetKind::Office, date(YEAR, 1, 5), ten);
        s.dispose_asset(&couch, date(YEAR, 7, 2), DisposalKind::Sold, "")
            .unwrap();

        // 250.00 € net are not listed, 250.01 € are; two pieces have twice the
        // limit. The private half is not deducted, and neither is its VAT of
        // 47.50 €, which therefore belongs to the cost.
        for (gross, pieces, private) in [
            (29_750, 1, 0),
            (29_751, 1, 0),
            (59_500, 2, 0),
            (59_502, 2, 50),
        ] {
            let mut l = line("low_value", gross, 19, private, &a);
            l.pieces = pieces;
            l.text = format!("{pieces} Lampen");
            book_as(&mut s, l, BookingWay::Transfer, None);
        }

        let year = sheet(&s);
        let r = &year.register;
        let assets: Vec<_> = r
            .assets
            .iter()
            .map(|a| (a.name.as_str(), a.figures.regular.0, a.figures.closing.0))
            .collect();
        assert_eq!(
            assets,
            [
                // Written off, still in use.
                ("Rechner", 0, 0),
                ("=Liege", 6_000, 0),
                ("Regal", 12_000, 108_000)
            ]
        );
        assert_eq!(
            r.assets[1].left,
            Some((DisposalKind::Sold, date(YEAR, 7, 2)))
        );
        assert_eq!(r.total(|y| y.disposed), Cents(108_000));
        let small: Vec<_> = r
            .small
            .iter()
            .map(|s| (s.pieces, s.net.0, s.cost.0, s.deducted.0))
            .collect();
        assert_eq!(
            small,
            [(1, 25_001, 25_001, 25_001), (2, 50_002, 54_752, 25_001)]
        );

        let csv = String::from_utf8(r.csv().unwrap()).unwrap();
        for part in [
            "'=Liege;;01.07.2025;1;1200,00;1200,00;Linear über 10 Jahre;1140,00;0,00;60,00;0,00;1080,00;0,00;Verkauft am 02.07.2026",
            ";2 Lampen · Muster GmbH;2026/",
            ";250,01;250,01;Sofort in voller Höhe;;;250,01;",
        ] {
            assert!(csv.contains(part), "{part}: {csv}");
        }

        let doc = r.doc();
        assert_eq!((doc.assets.len(), doc.small.len()), (3, 2));
        assert_eq!(doc.total.disposed, "1.080,00 €");
        assert!(doc.assets[1].info.ends_with("Verkauft am 02.07.2026"));
        assert!(sheet_of(&s, YEAR - 1).register.small.is_empty());
    }

    /// P7-26: only totals of months that are over, once each, without a word.
    #[test]
    fn cash_comes_as_totals_of_months() {
        let (_t, _d, mut s, _) = setup();
        let year = YEAR - 1;
        let mut a = answers(Some(VatRegime::Regular), false);
        s.save_year_answers(year, &a).unwrap();
        assert!(sheet_of(&s, year).findings.contains(&Finding::Cash));
        let entry = |month, healing, standard| YearItemData {
            basis: Basis::Cash(CashMonth {
                month,
                healing: Cents(healing),
                standard: Cents(standard),
                reduced: Cents::ZERO,
            }),
            note: String::new(),
        };
        let march = s.add_year_item(year, &entry(3, 40_000, 11_900)).unwrap();
        assert!(s.add_year_item(year, &entry(3, 100, 0)).is_err(), "twice");
        for month in 5..=12 {
            s.add_year_item(year, &entry(month, 1_000, 0)).unwrap();
        }
        a.other.insert(CASH.into(), CASH_BOOK.into());
        s.save_year_answers(year, &a).unwrap();
        let sheet = sheet_of(&s, year);
        let missing = [1, 2, 4].map(|m| date(year, m, 1)).to_vec();
        assert!(sheet.findings.contains(&Finding::CashMonths(missing)));
        assert_eq!(cents(&sheet, euer::EXEMPT_INCOME), Some(48_000));
        assert_eq!(cents(&sheet, euer::TAXED_INCOME), Some(10_000));
        assert_eq!(cents(&sheet, euer::VAT_RECEIVED), Some(1_900));
        let rows = &sheet.line(euer::TAXED_INCOME).unwrap().rows;
        assert_eq!(rows[0].text, "Bareinnahmen laut Kassenbuch, März");

        // A small business charges no VAT, whatever the drawer was called.
        a.vat_regime = Some(VatRegime::SmallBusiness);
        s.save_year_answers(year, &a).unwrap();
        let sheet = sheet_of(&s, year);
        assert_eq!(cents(&sheet, euer::SMALL_BUSINESS_INCOME), Some(59_900));
        assert_eq!(cents(&sheet, euer::SMALL_BUSINESS_EXEMPT), Some(48_000));
        assert_eq!(cents(&sheet, euer::INCOME_SUM), Some(59_900));
        a.vat_regime = None;
        s.save_year_answers(year, &a).unwrap();
        assert_eq!(sheet_of(&s, year).income_without_line.len(), 9);

        s.undo_year_item(year, &march.id).unwrap();
        s.add_year_item(year, &entry(3, 100, 0)).unwrap();
        a.other.insert(CASH.into(), NO_CASH.into());
        s.save_year_answers(year, &a).unwrap();
        let findings = sheet_of(&s, year).findings;
        let about = |f: &Finding| matches!(f, Finding::Cash | Finding::CashMonths(_));
        assert!(!findings.iter().any(about), "{findings:?}");
    }

    /// What must be said about cash and about the preview is said.
    #[test]
    fn the_notes_say_what_matters() {
        for part in [
            "keine Kasse",
            "Einzelne Barzahlungen",
            "keine Steuerberatung",
        ] {
            assert!(CASH_NOTE.contains(part), "{part}");
        }
        for part in [
            "nicht geprüft",
            "ersetzt keine Steuerberatung",
            "sendet nichts",
        ] {
            assert!(PREVIEW_NOTE.contains(part), "{part}");
        }
        for note in [CASH_NOTE, PREVIEW_NOTE] {
            assert!(!note.contains("  ") && !note.contains('\n'), "{note}");
        }
    }

    /// REQ-ACC-14: no line is guessed.
    #[test]
    fn a_year_without_a_form_has_no_line_numbers() {
        let mut sheet = Sheet::default();
        let row = SheetRow {
            source: RowSource::Booking { id: "b".into() },
            day: None,
            text: String::new(),
            amount: Cents(100),
        };
        sheet.add(kz(25, 150), &row, row.amount);
        let year = sheet.finish(2099);
        assert!(year.lines.iter().all(|l| l.no.is_none()));
        assert_eq!((year.source, year.profit()), (None, Some(Cents(-100))));
        assert!(year.findings.contains(&Finding::FormUnknown(2099)));
    }

    #[test]
    fn the_year_is_only_for_the_owner() {
        let (_t, dir, mut s, _) = setup();
        s.create_user("ben", "Ben", Role::Abrechnung, PASSWORD)
            .unwrap();
        let next = today().year() + 1;
        for year in [FIRST_YEAR - 1, next] {
            assert!(s.year_sheet(year, today()).is_err());
        }
        drop(s);
        let mut s = Session::unlock_with_kdf(&dir, "ben", PASSWORD, KDF).unwrap();
        let trip = YearItemData {
            basis: Basis::PrivateCar { kilometres: 1 },
            note: String::new(),
        };
        for refused in [
            s.year_sheet(YEAR, today()).map(drop),
            s.year_items(YEAR).map(drop),
            s.add_year_item(YEAR, &trip).map(drop),
            s.undo_year_item(YEAR, "x"),
        ] {
            assert!(matches!(refused, Err(AppError::Forbidden)), "{refused:?}");
        }
    }

    /// Undoes the purchase, keeps the asset and books `l` for it, as
    /// „Mit den alten Werten neu erfassen“ does.
    fn buy_again(s: &mut Session, old: &str, l: LineData) -> bool {
        s.reverse_booking(old, "Falscher Betrag", false).unwrap();
        let kept = s.assets(false).unwrap().remove(0).id;
        let data = BookingData {
            day: date(YEAR, 5, 4),
            recurrence: None,
            party: "Muster GmbH".into(),
            text: String::new(),
            way: BookingWay::Transfer,
            bank: None,
            lines: vec![l],
        };
        let new = NewBooking {
            data: &data,
            receipts: &[],
            assets: &[(0, BookedAsset::Known(kept))],
            draft: None,
        };
        s.add_booking(&new).is_ok()
    }

    /// Booked before the answers of the year, then again with input tax.
    #[test]
    fn a_purchase_entered_again_counts_its_input_tax_once() {
        let (_t, _d, mut s, _) = setup();
        let couch = AssetData {
            cost: Cents(119_000),
            net: Cents(100_000),
            ..asset(
                "Liege",
                AssetKind::Other,
                date(YEAR, 1, 15),
                Method::Linear { months: 120 },
            )
        };
        let open = YearAnswers::default();
        let l = line("asset", 119_000, 19, 0, &open);
        let old = book_as(&mut s, l, BookingWay::Transfer, Some(couch));
        let a = answers(Some(VatRegime::Regular), true);
        s.save_year_answers(YEAR, &a).unwrap();
        assert!(buy_again(&mut s, &old, line("asset", 119_000, 19, 0, &a)));
        let year = sheet(&s);
        assert_eq!(cents(&year, euer::INPUT_VAT), Some(19_000));
        // The register still writes off 1,190 €, of which 190 € are deducted.
        assert_eq!(cents(&year, kz(25, 130)), Some(11_900));
        let other = Finding::PaidOther(vec!["Liege".into()]);
        assert!(year.findings.contains(&other), "{:?}", year.findings);
        assert_eq!(other.place(), Place::Assets);
    }

    /// More than the cost is refused for a new asset, but not for a kept one.
    #[test]
    fn a_purchase_entered_again_does_not_lose_money() {
        let (_t, _d, mut s, _) = setup();
        let a = answers(Some(VatRegime::SmallBusiness), false);
        s.save_year_answers(YEAR, &a).unwrap();
        let couch = asset(
            "Liege",
            AssetKind::Other,
            date(YEAR, 1, 15),
            Method::Linear { months: 120 },
        );
        let l = line("asset", 120_000, 0, 0, &a);
        let old = book_as(&mut s, l, BookingWay::Transfer, Some(couch));
        let again = |s: &mut Session, gross| buy_again(s, &old, line("asset", gross, 0, 0, &a));
        // 300 € of it would be in no year.
        assert!(!again(&mut s, 150_000));
    }

    #[test]
    fn taxed_income_from_before_the_answer_is_pointed_out() {
        let (_t, _d, mut s, _) = setup();
        // The form does not ask for VAT while the question of the year is open.
        let l = line("income_taxed", -11_900, 0, 0, &YearAnswers::default());
        book_as(&mut s, l, BookingWay::Transfer, None);
        let a = answers(Some(VatRegime::Regular), false);
        s.save_year_answers(YEAR, &a).unwrap();
        let year = sheet(&s);
        let said = year
            .findings
            .iter()
            .any(|f| matches!(f, Finding::VatMissing(1)));
        assert!(
            said,
            "{:?} {:?}",
            cents(&year, euer::TAXED_INCOME),
            cents(&year, euer::VAT_RECEIVED)
        );
    }
}
