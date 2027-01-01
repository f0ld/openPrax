//! What a booking must say (P7-08, REQ-ACC-5 to REQ-ACC-11).
//!
//! **Signs.** Amounts are positive when the practice pays and negative when it
//! receives money. A refund of an expense is therefore a negative expense, and
//! undoing a booking changes every sign.

use std::fmt;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::Cents;
use crate::accounting::{Category, Rule, Side, VatRegime};
use crate::billing::{MAX_AMOUNT, contained_tax};
use crate::tax_year::{
    self, FIRST_YEAR, Gift, Recurring, Shares, SmallAssetClass, SmallAssets, YearAnswers,
    legal_vat_due_day, private_part, small_asset_class,
};

/// How it was paid. There is no cash (REQ-KASSE-1, REQ-ACC-7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookingWay {
    Transfer,
    Card,
    DirectDebit,
    /// By the owner from their own account.
    Private,
}

impl BookingWay {
    pub const ALL: [Self; 4] = [Self::Transfer, Self::Card, Self::DirectDebit, Self::Private];

    /// As stored in the database.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Transfer => "transfer",
            Self::Card => "card",
            Self::DirectDebit => "direct_debit",
            Self::Private => "private",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.code() == code)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Transfer => "Überweisung",
            Self::Card => "Karte",
            Self::DirectDebit => "Lastschrift",
            Self::Private => "Privat ausgelegt",
        }
    }
}

/// Number of a booking within its tax year, without gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BookingNumber {
    pub year: i16,
    pub no: u32,
}

impl fmt::Display for BookingNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{:04}", self.year, self.no)
    }
}

/// The entry of a bank statement that is booked, as the bank wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankEntryRef {
    pub key: String,
    /// Positive if the practice paid, like the booking, which must take the
    /// whole of it.
    pub amount: Cents,
    pub name: String,
    pub reference: String,
}

/// Only for payments that recur, such as rent or the advance VAT payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recurrence {
    pub due_on: Date,
    /// The year it is paid for.
    pub belongs_to: i16,
}

/// § 4 Abs. 5 Satz 1 Nr. 2 EStG.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entertainment {
    pub participants: String,
    pub occasion: String,
    /// With the bill of a restaurant, participants and occasion are enough.
    pub restaurant: bool,
    pub place: String,
    pub day: Option<Date>,
}

/// § 4 Abs. 5 Satz 1 Nr. 1 EStG.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GiftTo {
    pub recipient: String,
    /// Of the gross amount of the line, with its sign.
    pub amount: Cents,
}

/// What some categories ask for. Stored as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineDetails {
    /// From which the private part was computed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_percent: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entertainment: Option<Entertainment>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gifts: Vec<GiftTo>,
    /// Day of delivery of a small asset, if it is not the day of payment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivered_on: Option<Date>,
}

/// A line of a booking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineData {
    pub category: String,
    pub text: String,
    pub pieces: u32,
    pub gross: Cents,
    pub vat_percent: u8,
    /// Contained in `gross`, as on the bill.
    pub vat: Cents,
    /// The part of `vat` with a line of its own in the form: input tax that is
    /// deducted, or VAT received with income.
    pub vat_apart: Cents,
    /// The part of `gross` that is not business.
    pub private: Cents,
    pub details: LineDetails,
}

/// A booking as entered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookingData {
    /// Day of payment.
    pub day: Date,
    pub recurrence: Option<Recurrence>,
    /// Who was paid, or who paid.
    pub party: String,
    pub text: String,
    pub way: BookingWay,
    pub bank: Option<BankEntryRef>,
    pub lines: Vec<LineData>,
}

/// A booking that says everything it must. Only [`BookingData::check`] makes
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedBooking {
    data: BookingData,
    tax_year: i16,
    due_on: Option<Date>,
    gross: Cents,
    rules: Vec<Rule>,
}

impl CheckedBooking {
    /// What each line demands, in their order.
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    #[must_use]
    pub fn data(&self) -> &BookingData {
        &self.data
    }

    /// The year it counts in.
    #[must_use]
    pub fn tax_year(&self) -> i16 {
        self.tax_year
    }

    #[must_use]
    pub fn due_on(&self) -> Option<Date> {
        self.due_on
    }

    #[must_use]
    pub fn gross(&self) -> Cents {
        self.gross
    }
}

/// What is missing or wrong, for the person who enters it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BookingError {
    /// Which line, counted from 0; `None` for the booking itself.
    pub line: Option<usize>,
    pub message: String,
}

fn wrong<T>(message: impl Into<String>) -> Result<T, String> {
    Err(message.into())
}

const MAX_LINES: usize = 50;
const MAX_NAME: usize = 200;
const MAX_TEXT: usize = 2_000;

/// Rates a bill from Germany can have (§ 12 UStG).
pub const VAT_RATES: [u8; 3] = [0, 7, 19];

/// Whether `vat` can be the tax contained in `gross`. A bill rounds line by
/// line, so its tax can differ a little.
#[must_use]
pub fn vat_fits(gross: Cents, percent: u8, vat: Cents) -> bool {
    let tolerance = if percent == 0 {
        0
    } else {
        (gross.0.abs() / 10_000).max(5)
    };
    (vat.0 - contained_tax(gross, percent).0).abs() <= tolerance
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl LineData {
    /// The usual line: VAT contained at `vat_percent`, a private share, and
    /// the VAT apart as the answers of the year say. A practice with exempt
    /// and taxed services may deduct less (§ 15 Abs. 4 UStG), so the interface
    /// lets people lower `vat_apart`.
    #[must_use]
    pub fn new(
        category: &Category,
        gross: Cents,
        vat_percent: u8,
        private_percent: u8,
        answers: &YearAnswers,
    ) -> Self {
        let vat = if category.vat {
            contained_tax(gross, vat_percent)
        } else {
            Cents::ZERO
        };
        let apart = match category.side {
            Side::Expense if answers.deducts_input_tax() => {
                vat - private_part(vat, private_percent)
            }
            Side::Income if answers.vat_regime == Some(VatRegime::Regular) => vat,
            _ => Cents::ZERO,
        };
        Self {
            category: category.key.clone(),
            text: String::new(),
            pieces: 1,
            gross,
            vat_percent: if category.vat { vat_percent } else { 0 },
            vat,
            vat_apart: apart,
            private: private_part(gross, private_percent),
            details: LineDetails {
                private_percent: (private_percent > 0).then_some(private_percent),
                ..LineDetails::default()
            },
        }
    }

    /// How the line counts in the form.
    #[must_use]
    pub fn shares(&self, rule: Rule) -> Shares {
        tax_year::shares(rule, self.gross, self.private, self.vat_apart)
    }

    /// The gifts of this line for the limit of the year. The input tax is
    /// divided like the amounts, without losing a cent.
    #[must_use]
    pub fn gifts(&self) -> Vec<Gift> {
        let (mut amount, mut tax) = (0_i128, 0_i128);
        self.details
            .gifts
            .iter()
            .map(|g| {
                amount += i128::from(g.amount.0);
                let until = i128::from(self.vat_apart.0) * amount / i128::from(self.gross.0);
                let part = Cents(i64::try_from(until - tax).expect("a part of an amount"));
                tax = until;
                Gift {
                    recipient: g.recipient.clone(),
                    cost: g.amount - part,
                    input_tax: part,
                }
            })
            .collect()
    }

    fn check(
        &mut self,
        category: &Category,
        answers: &YearAnswers,
        has_receipt: bool,
        tax_year: i16,
    ) -> Result<(), String> {
        self.text = one_line(&self.text);
        if self.text.chars().count() > MAX_NAME {
            return wrong("Der Text ist zu lang.");
        }
        if self.gross == Cents::ZERO {
            return wrong("Bitte einen Betrag angeben.");
        }
        if self.gross > MAX_AMOUNT || self.gross < Cents::ZERO - MAX_AMOUNT {
            return wrong("Der Betrag ist zu groß.");
        }
        if self.pieces == 0 {
            return wrong("Bitte die Anzahl angeben.");
        }
        // In the other direction it would be subtracted in the wrong line.
        let paid = self.gross > Cents::ZERO;
        match category.rule {
            Rule::VatPaid if !paid => {
                return wrong(
                    "Eine Erstattung vom Finanzamt bitte als „Umsatzsteuer vom Finanzamt“ buchen.",
                );
            }
            Rule::VatRefund if paid => {
                return wrong(
                    "Eine Zahlung an das Finanzamt bitte als „Umsatzsteuer an das Finanzamt“ buchen.",
                );
            }
            Rule::Withdrawal if !paid => {
                return wrong("Geld, das auf das Praxiskonto kommt, ist eine Privateinlage.");
            }
            Rule::Deposit if paid => {
                return wrong("Geld, das vom Praxiskonto abgeht, ist eine Privatentnahme.");
            }
            _ => {}
        }
        self.check_vat(category)?;
        self.check_private(category)?;
        self.check_vat_apart(category, answers)?;
        self.check_details(category, has_receipt)?;
        self.check_small_asset(category, answers, tax_year)
    }

    fn check_vat(&self, category: &Category) -> Result<(), String> {
        if !category.vat {
            if self.vat_percent != 0 || self.vat != Cents::ZERO {
                return wrong(format!("„{}“ enthält keine Umsatzsteuer.", category.label));
            }
            return Ok(());
        }
        if !VAT_RATES.contains(&self.vat_percent) {
            return wrong(
                "Möglich sind 0 %, 7 % und 19 % Umsatzsteuer. Ausländische Steuer bitte nicht abziehen: 0 % wählen.",
            );
        }
        if !vat_fits(self.gross, self.vat_percent, self.vat) {
            return wrong(format!(
                "Die Umsatzsteuer passt nicht zum Betrag. Bei {} % wären es {}.",
                self.vat_percent,
                contained_tax(self.gross, self.vat_percent)
            ));
        }
        Ok(())
    }

    fn check_private(&mut self, category: &Category) -> Result<(), String> {
        if self.private == Cents::ZERO {
            self.details.private_percent = None;
            return Ok(());
        }
        let allowed = category.side == Side::Expense
            && matches!(
                category.rule,
                Rule::Plain | Rule::LowValue | Rule::OtherInterest
            );
        if !allowed {
            return wrong(match category.rule {
                Rule::Asset | Rule::Pool => {
                    "Bei einer Anlage wird die private Nutzung am Ende des Jahres eingetragen, nicht beim Kauf."
                }
                _ => "Hier ist kein privater Anteil möglich.",
            });
        }
        if self.private.0.signum() != self.gross.0.signum()
            || self.private.0.abs() >= self.gross.0.abs()
        {
            return wrong(
                "Der private Anteil muss kleiner sein als der Betrag. Rein private Ausgaben gehören nicht in die Buchhaltung.",
            );
        }
        if let Some(percent) = self.details.private_percent
            && private_part(self.gross, percent) != self.private
        {
            return wrong("Der private Anteil passt nicht zum angegebenen Prozentsatz.");
        }
        Ok(())
    }

    fn check_vat_apart(&self, category: &Category, answers: &YearAnswers) -> Result<(), String> {
        match category.side {
            Side::Income if self.vat != Cents::ZERO => {
                if answers.vat_regime != Some(VatRegime::Regular) {
                    return wrong(
                        "Einnahmen mit Umsatzsteuer gibt es nur, wenn die Praxis Umsatzsteuer berechnet. Das steht in den Angaben zum Jahr.",
                    );
                }
                if self.vat_apart != self.vat {
                    return wrong("Vereinnahmte Umsatzsteuer steht immer in einer eigenen Zeile.");
                }
            }
            Side::Income if lacks_vat(category, self.vat, answers.vat_regime) => {
                return wrong(
                    "Hier fehlt die Umsatzsteuer. Einnahmen ohne Umsatzsteuer haben eine eigene Kategorie.",
                );
            }
            _ if self.vat_apart == Cents::ZERO => {}
            Side::Expense => {
                if !answers.deducts_input_tax() {
                    return wrong(
                        "Vorsteuer wird in diesem Jahr nicht abgezogen. Das steht in den Angaben zum Jahr.",
                    );
                }
                // Only what belongs to the business part of the bill.
                let business = i128::from(self.gross.0 - self.private.0);
                let most = i128::from(self.vat.0) * business / i128::from(self.gross.0);
                // One cent for rounding.
                let most = most.abs() + i128::from(self.private != Cents::ZERO);
                if self.vat_apart.0.signum() != self.gross.0.signum()
                    || i128::from(self.vat_apart.0).abs() > most
                    || self.vat_apart.0.abs() > self.vat.0.abs()
                {
                    return wrong(
                        "Es wird mehr Vorsteuer abgezogen, als auf den beruflichen Teil entfällt.",
                    );
                }
            }
            _ => return wrong("Hier gibt es keine Umsatzsteuer."),
        }
        Ok(())
    }

    /// § 4 Abs. 5 und 7 EStG (REQ-ACC-8).
    fn check_details(&mut self, category: &Category, has_receipt: bool) -> Result<(), String> {
        let d = &mut self.details;
        if category.rule == Rule::Entertainment {
            let Some(e) = &mut d.entertainment else {
                return wrong("Bitte Teilnehmer und Anlass der Bewirtung angeben.");
            };
            e.participants = one_line(&e.participants);
            e.occasion = one_line(&e.occasion);
            e.place = one_line(&e.place);
            if e.participants.is_empty() || e.occasion.is_empty() {
                return wrong("Bitte Teilnehmer und Anlass der Bewirtung angeben.");
            }
            if e.restaurant && !has_receipt {
                return wrong(
                    "Zu einer Bewirtung im Restaurant gehört die Rechnung. Bitte den Beleg hinzufügen.",
                );
            }
            if !e.restaurant && (e.place.is_empty() || e.day.is_none()) {
                return wrong("Bitte Ort und Tag der Bewirtung angeben.");
            }
        } else {
            d.entertainment = None;
        }
        if category.rule == Rule::Gift {
            let mut sum = Cents::ZERO;
            for g in &mut d.gifts {
                g.recipient = one_line(&g.recipient);
                if g.recipient.is_empty() {
                    return wrong("Bitte angeben, wer das Geschenk bekommen hat.");
                }
                if g.amount.0.signum() != self.gross.0.signum() {
                    return wrong("Bitte für jedes Geschenk den Wert angeben.");
                }
                sum = sum.checked_add(g.amount).ok_or("Der Betrag ist zu groß.")?;
            }
            if d.gifts.is_empty() {
                return wrong("Bitte angeben, wer das Geschenk bekommen hat.");
            }
            if sum != self.gross {
                return wrong(format!(
                    "Die Geschenke ergeben zusammen {sum}, der Betrag ist {}.",
                    self.gross
                ));
            }
        } else {
            d.gifts.clear();
        }
        if !matches!(category.rule, Rule::LowValue) {
            d.delivered_on = None;
        }
        Ok(())
    }

    /// § 6 Abs. 2 und 2a EStG (REQ-ACC-13).
    fn check_small_asset(
        &self,
        category: &Category,
        answers: &YearAnswers,
        tax_year: i16,
    ) -> Result<(), String> {
        if !matches!(category.rule, Rule::LowValue | Rule::Pool | Rule::Asset)
            || self.gross < Cents::ZERO
        {
            return Ok(());
        }
        let choice = answers.small_assets.unwrap_or(SmallAssets::AtOnce);
        let net = self.gross - self.vat;
        let class = small_asset_class(net, self.pieces, choice);
        match category.rule {
            Rule::LowValue => {
                if self
                    .details
                    .delivered_on
                    .is_some_and(|d| d.year() != tax_year)
                {
                    return wrong(
                        "Eine Anlage zählt in dem Jahr, in dem sie geliefert wird. Bitte die Kategorie „Anlage“ wählen, wenn sie in einem anderen Jahr geliefert als bezahlt wurde, und danach unter „Anlagen“ die Art „Geringwertiges Wirtschaftsgut“.",
                    );
                }
                if class != SmallAssetClass::LowValue {
                    let limit = match choice {
                        SmallAssets::AtOnce => 800,
                        SmallAssets::Pool => 250,
                    };
                    return wrong(format!(
                        "Sofort abziehen lässt sich eine Anlage nur bis {limit} € ohne Umsatzsteuer je Stück. Hier sind es {net} für {} Stück. Bitte sie als Anlage erfassen.",
                        self.pieces
                    ));
                }
            }
            Rule::Pool if choice != SmallAssets::Pool => {
                return wrong(format!(
                    "Für {tax_year} ist kein Sammelposten gewählt. Das lässt sich in den Angaben zum Jahr ändern."
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

/// Taxed income without tax in a year with VAT: booked before the question of
/// the year was answered. An asset can be sold without (§ 4 Nr. 28 UStG).
#[must_use]
pub fn lacks_vat(category: &Category, vat: Cents, regime: Option<VatRegime>) -> bool {
    regime == Some(VatRegime::Regular)
        && category.side == Side::Income
        && category.rule == Rule::Plain
        && category.vat
        && vat == Cents::ZERO
}

/// An advance VAT payment, and nothing else with it.
fn only_vat(categories: &[&Category]) -> bool {
    categories.iter().all(|c| c.rule == Rule::VatPaid)
}

impl BookingData {
    /// The year it counts in, before everything else is known: the answers of
    /// that year decide about the rest.
    fn year(&self, categories: &[&Category]) -> i16 {
        tax_year::year_of(
            self.day,
            self.recurrence.map(|r| Recurring {
                due_on: r.due_on,
                belongs_to: r.belongs_to,
                vat: only_vat(categories),
                direct_debit: self.way == BookingWay::DirectDebit,
            }),
        )
    }

    /// Tidies the booking and checks that nothing is missing.
    ///
    /// `answers` gives the answers of a year. `has_receipt` says whether a
    /// receipt belongs to the booking.
    ///
    /// # Errors
    ///
    /// Says what to change, and in which line.
    pub fn check<'c, E: From<BookingError>>(
        &self,
        category: impl Fn(&str) -> Option<&'c Category>,
        answers: impl FnOnce(i16) -> Result<YearAnswers, E>,
        has_receipt: bool,
        today: Date,
    ) -> Result<CheckedBooking, E> {
        let of_booking = |message: String| BookingError {
            line: None,
            message,
        };
        let mut data = self.clone();
        data.tidy(today).map_err(of_booking)?;
        let categories = data
            .lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                category(&l.category).ok_or_else(|| BookingError {
                    line: Some(i),
                    message: "Bitte angeben, wofür das war.".into(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        data.check_way(&categories).map_err(of_booking)?;
        let tax_year = data.year(&categories);
        if tax_year < FIRST_YEAR {
            return Err(of_booking(format!("openPrax führt Bücher ab {FIRST_YEAR}.")).into());
        }
        let answers = answers(tax_year)?;
        let mut gross = Cents::ZERO;
        for (i, (l, c)) in data.lines.iter_mut().zip(&categories).enumerate() {
            l.check(c, &answers, has_receipt, tax_year)
                .map_err(|message| BookingError {
                    line: Some(i),
                    message,
                })?;
            gross = gross + l.gross;
        }
        if gross == Cents::ZERO || gross > MAX_AMOUNT || gross < Cents::ZERO - MAX_AMOUNT {
            return Err(of_booking("Die Summe der Zeilen ist 0 € oder zu groß.".into()).into());
        }
        if let Some(b) = data.bank.as_ref().filter(|b| b.amount != gross) {
            return Err(of_booking(format!(
                "Die Zeilen ergeben zusammen {gross}, auf dem Kontoauszug stehen {}.",
                b.amount
            ))
            .into());
        }
        let due_on = data.recurrence.map(|r| {
            if only_vat(&categories) {
                legal_vat_due_day(r.due_on)
            } else {
                r.due_on
            }
        });
        Ok(CheckedBooking {
            data,
            tax_year,
            due_on,
            gross,
            rules: categories.iter().map(|c| c.rule).collect(),
        })
    }

    fn tidy(&mut self, today: Date) -> Result<(), String> {
        self.party = one_line(&self.party);
        self.text = self.text.trim().to_owned();
        if self.party.is_empty() {
            return wrong("Bitte angeben, an wen gezahlt wurde oder von wem das Geld kam.");
        }
        if self.party.chars().count() > MAX_NAME || self.text.chars().count() > MAX_TEXT {
            return wrong("Der Name oder der Text ist zu lang.");
        }
        if self.day > today {
            return wrong("Das Zahlungsdatum liegt in der Zukunft.");
        }
        if self.lines.is_empty() || self.lines.len() > MAX_LINES {
            return wrong(format!("Eine Buchung hat 1 bis {MAX_LINES} Zeilen."));
        }
        if self.bank.as_ref().is_some_and(|b| b.key.is_empty()) {
            self.bank = None;
        }
        Ok(())
    }

    fn check_way(&self, categories: &[&Category]) -> Result<(), String> {
        if self.way == BookingWay::Private {
            if self.bank.is_some() {
                return wrong(
                    "Was auf dem Kontoauszug der Praxis steht, wurde nicht privat ausgelegt.",
                );
            }
            if categories.iter().any(|c| c.side != Side::Expense) {
                return wrong("Privat auslegen lassen sich nur Ausgaben.");
            }
        }
        let recurs = |c: &&Category| {
            c.side != Side::Neutral
                && matches!(
                    c.rule,
                    Rule::Plain | Rule::VatPaid | Rule::VatRefund | Rule::OtherInterest
                )
        };
        if self.recurrence.is_some() && !categories.iter().all(recurs) {
            return wrong(
                "Die Regel für wiederkehrende Zahlungen zum Jahreswechsel gilt nicht für Anlagen, Geschenke, Bewirtung und private Buchungen.",
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    const TODAY: Date = date(2027, 2, 1);

    fn category(key: &str, side: Side, rule: Rule, vat: bool) -> Category {
        Category {
            key: key.into(),
            label: key.into(),
            hint: String::new(),
            side,
            rule,
            vat,
            owner_only: false,
        }
    }

    fn all() -> Vec<Category> {
        use Side::{Expense, Income, Neutral};
        vec![
            category("rent", Expense, Rule::Plain, true),
            category("staff", Expense, Rule::Plain, false),
            category("low_value", Expense, Rule::LowValue, true),
            category("asset", Expense, Rule::Asset, true),
            category("pool", Expense, Rule::Pool, true),
            category("gifts", Expense, Rule::Gift, true),
            category("meal", Expense, Rule::Entertainment, true),
            category("vat_paid", Expense, Rule::VatPaid, false),
            category("vat_refund", Income, Rule::VatRefund, false),
            category("income", Income, Rule::Plain, true),
            category("withdrawal", Neutral, Rule::Withdrawal, false),
            category("deposit", Neutral, Rule::Deposit, false),
        ]
    }

    fn regular() -> YearAnswers {
        YearAnswers {
            vat_regime: Some(VatRegime::Regular),
            input_tax: Some(true),
            ..YearAnswers::default()
        }
    }

    fn line_with(
        key: &str,
        cents: i64,
        percent: u8,
        private: u8,
        answers: &YearAnswers,
    ) -> LineData {
        let all = all();
        let c = all.iter().find(|c| c.key == key).unwrap();
        LineData::new(c, Cents(cents), percent, private, answers)
    }

    fn line(key: &str, cents: i64) -> LineData {
        line_with(key, cents, 0, 0, &YearAnswers::default())
    }

    fn booking(lines: Vec<LineData>) -> BookingData {
        BookingData {
            day: date(2026, 5, 4),
            recurrence: None,
            party: " Muster  GmbH ".into(),
            text: String::new(),
            way: BookingWay::Transfer,
            bank: None,
            lines,
        }
    }

    fn check(b: &BookingData, answers: &YearAnswers) -> Result<CheckedBooking, BookingError> {
        let all = all();
        b.check(
            |key| all.iter().find(|c| c.key == key),
            |_| Ok(answers.clone()),
            false,
            TODAY,
        )
    }

    #[track_caller]
    fn refused(b: &BookingData, answers: &YearAnswers, line: Option<usize>, because: &str) {
        let e = check(b, answers).unwrap_err();
        assert!(e.message.contains(because), "{e}");
        assert_eq!(e.line, line, "{e}");
    }

    /// One line, changed.
    #[track_caller]
    fn line_refused(
        key: &str,
        cents: i64,
        answers: &YearAnswers,
        change: impl FnOnce(&mut LineData),
        because: &str,
    ) {
        let mut l = line(key, cents);
        change(&mut l);
        refused(
            &booking(vec![line("staff", 1), l]),
            answers,
            Some(1),
            because,
        );
    }

    /// BFH X R 44/16, A-57: the day after the weekend does not move the year,
    /// whatever the way of payment.
    #[test]
    fn vat_by_transfer_keeps_the_tenth() {
        for way in [BookingWay::Transfer, BookingWay::Card, BookingWay::Private] {
            let b = BookingData {
                day: date(2027, 1, 8),
                way,
                recurrence: Some(Recurrence {
                    due_on: date(2027, 1, 11), // the Monday after the 10th
                    belongs_to: 2026,
                }),
                ..booking(vec![line("vat_paid", 10_000)])
            };
            let b = check(&b, &YearAnswers::default()).unwrap();
            assert_eq!(
                (b.tax_year(), b.due_on()),
                (2026, Some(date(2027, 1, 10))),
                "{way:?}"
            );
        }
        // Paid on the Monday itself is too late, as before.
        let b = BookingData {
            day: date(2027, 1, 11),
            recurrence: Some(Recurrence {
                due_on: date(2027, 1, 11),
                belongs_to: 2026,
            }),
            ..booking(vec![line("vat_paid", 10_000)])
        };
        assert_eq!(check(&b, &YearAnswers::default()).unwrap().tax_year(), 2027);
    }

    #[test]
    fn a_booking_is_tidied_and_says_what_is_missing() {
        let no = YearAnswers::default();
        let ok = check(&booking(vec![line("rent", 50_000)]), &no).unwrap();
        assert_eq!(ok.data().party, "Muster GmbH");
        assert_eq!(
            (ok.tax_year(), ok.due_on(), ok.gross()),
            (2026, None, Cents(50_000))
        );

        let with = |change: fn(&mut BookingData)| {
            let mut b = booking(vec![line("rent", 50_000)]);
            change(&mut b);
            b
        };
        for (change, because) in [
            ((|b| b.party = " ".into()) as fn(&mut BookingData), "an wen"),
            (|b| b.party = "x".repeat(201), "zu lang"),
            (|b| b.text = "x".repeat(2_001), "zu lang"),
            (|b| b.day = date(2027, 2, 2), "Zukunft"),
            (|b| b.day = date(2024, 12, 31), "ab 2025"),
            (|b| b.lines.clear(), "1 bis 50"),
            (|b| b.lines = vec![b.lines[0].clone(); 51], "1 bis 50"),
            (
                |b| {
                    b.lines.push(LineData {
                        gross: Cents(-50_000),
                        ..b.lines[0].clone()
                    });
                },
                "Summe",
            ),
            (
                |b| {
                    b.lines = vec![
                        LineData {
                            gross: MAX_AMOUNT,
                            ..b.lines[0].clone()
                        };
                        2
                    ];
                },
                "Summe",
            ),
        ] {
            refused(&with(change), &no, None, because);
        }
        line_refused("rent", 1, &no, |l| l.category = "?".into(), "wofür");
        line_refused("rent", 1, &no, |l| l.gross = Cents(0), "Betrag");
        line_refused(
            "rent",
            1,
            &no,
            |l| l.gross = Cents(MAX_AMOUNT.0 + 1),
            "zu groß",
        );
        line_refused("rent", 1, &no, |l| l.gross = Cents(i64::MIN), "zu groß");
        line_refused("rent", 1, &no, |l| l.pieces = 0, "Anzahl");
        line_refused("rent", 1, &no, |l| l.text = "x".repeat(201), "zu lang");
    }

    /// REQ-ACC-9, § 11 EStG.
    #[test]
    fn req_acc_9_the_year_is_computed_not_chosen() {
        use BookingWay::{DirectDebit, Transfer};
        let recurring = |key: &str, way, day, due_on, belongs_to| {
            let b = BookingData {
                day,
                way,
                recurrence: Some(Recurrence { due_on, belongs_to }),
                ..booking(vec![line(key, 10_000)])
            };
            let b = check(&b, &YearAnswers::default()).unwrap();
            (b.tax_year(), b.due_on())
        };
        let due = date(2027, 1, 10); // a Sunday
        // VAT for December 2026.
        assert_eq!(
            recurring("vat_paid", Transfer, date(2027, 1, 8), due, 2026),
            (2026, Some(due))
        );
        assert_eq!(
            recurring("vat_paid", Transfer, date(2027, 1, 11), due, 2026).0,
            2027
        );
        assert_eq!(
            recurring("vat_paid", DirectDebit, date(2027, 1, 14), due, 2026).0,
            2026
        );
        // The day moved to Monday is the same payment.
        assert_eq!(
            recurring(
                "vat_paid",
                DirectDebit,
                date(2027, 1, 14),
                date(2027, 1, 11),
                2026
            ),
            (2026, Some(due))
        );
        // Only VAT has the exception for direct debits.
        assert_eq!(
            recurring("rent", DirectDebit, date(2027, 1, 14), due, 2026).0,
            2027
        );
        assert_eq!(
            recurring("rent", DirectDebit, date(2027, 1, 4), due, 2026).0,
            2026
        );

        let mut b = booking(vec![line("low_value", 100), line("rent", 100)]);
        b.recurrence = Some(Recurrence {
            due_on: due,
            belongs_to: 2026,
        });
        refused(&b, &YearAnswers::default(), None, "wiederkehrende");
    }

    /// Paid in the last days before the first year, but counted in it.
    #[test]
    fn the_first_year_begins_with_the_ten_day_rule() {
        let mut b = booking(vec![line("rent", 50_000)]);
        b.day = date(FIRST_YEAR - 1, 12, 29);
        refused(&b, &YearAnswers::default(), None, "ab 2025");
        b.recurrence = Some(Recurrence {
            due_on: date(FIRST_YEAR, 1, 1),
            belongs_to: FIRST_YEAR,
        });
        let all = all();
        let checked = b.check(
            |key| all.iter().find(|c| c.key == key),
            |_| Ok::<_, BookingError>(YearAnswers::default()),
            false,
            TODAY,
        );
        assert_eq!(checked.unwrap().tax_year(), FIRST_YEAR);
    }

    /// The answers asked for are those of the year it counts in.
    #[test]
    fn the_answers_of_the_right_year_decide() {
        let asked = Cell::new(0);
        let all = all();
        let mut b = booking(vec![line("vat_paid", 100)]);
        b.day = date(2027, 1, 4);
        b.recurrence = Some(Recurrence {
            due_on: date(2027, 1, 10),
            belongs_to: 2026,
        });
        b.check(
            |key| all.iter().find(|c| c.key == key),
            |year| {
                asked.set(year);
                Ok::<_, BookingError>(YearAnswers::default())
            },
            false,
            TODAY,
        )
        .unwrap();
        assert_eq!(asked.get(), 2026);
    }

    /// REQ-ACC-11 and REQ-ACC-10.
    #[test]
    fn req_acc_10_and_11_the_worked_examples() {
        let no = YearAnswers::default();
        let phone = line_with("rent", 11_900, 19, 0, &no);
        assert_eq!((phone.vat, phone.vat_apart), (Cents(1_900), Cents::ZERO));
        assert_eq!(phone.shares(Rule::Plain).main, Cents(11_900));
        let phone = line_with("rent", 11_900, 19, 0, &regular());
        let s = phone.shares(Rule::Plain);
        assert_eq!((s.main, s.vat), (Cents(10_000), Cents(1_900)));
        check(&booking(vec![phone]), &regular()).unwrap();

        let mixed = line_with("rent", 5_000, 0, 30, &no);
        let s = mixed.shares(Rule::Plain);
        assert_eq!((s.main, s.private), (Cents(3_500), Cents(1_500)));
        check(&booking(vec![mixed]), &no).unwrap();
        let both = line_with("rent", 11_900, 19, 50, &regular());
        let s = both.shares(Rule::Plain);
        assert_eq!(
            (s.main, s.vat, s.private),
            (Cents(5_000), Cents(950), Cents(5_950))
        );
        check(&booking(vec![both]), &regular()).unwrap();
    }

    #[test]
    fn vat_must_fit_the_bill_and_the_year() {
        let no = YearAnswers::default();
        line_refused(
            "staff",
            11_900,
            &no,
            |l| l.vat_percent = 19,
            "keine Umsatzsteuer",
        );
        line_refused(
            "rent",
            11_900,
            &no,
            |l| l.vat_percent = 20,
            "0 %, 7 % und 19 %",
        );
        line_refused("rent", 11_900, &no, |l| l.vat = Cents(1), "passt nicht");
        let vat = |cents: i64, percent: u8| {
            move |l: &mut LineData| (l.vat, l.vat_percent) = (Cents(cents), percent)
        };
        line_refused("rent", 11_900, &no, vat(1_906, 19), "19,00");
        line_refused("rent", 11_900, &no, vat(1_894, 19), "19,00");
        for cents in [1_895, 1_905] {
            let mut l = line("rent", 11_900);
            vat(cents, 19)(&mut l);
            check(&booking(vec![l]), &no).unwrap();
        }

        // Input tax only if the practice deducts it, and never too much.
        let apart = |cents: i64| {
            move |l: &mut LineData| {
                (l.vat, l.vat_percent, l.vat_apart) = (Cents(1_900), 19, Cents(cents));
            }
        };
        line_refused("rent", 11_900, &no, apart(1_900), "Vorsteuer wird");
        let no_input = YearAnswers {
            input_tax: Some(false),
            ..regular()
        };
        line_refused("rent", 11_900, &no_input, apart(1_900), "Vorsteuer wird");
        line_refused("rent", 11_900, &regular(), apart(1_901), "mehr Vorsteuer");
        line_refused("rent", 11_900, &regular(), apart(-1), "mehr Vorsteuer");
        line_refused(
            "rent",
            11_900,
            &regular(),
            |l| {
                apart(1_000)(l);
                l.private = Cents(5_950);
            },
            "mehr Vorsteuer",
        );
        // Less is possible: § 15 Abs. 4 UStG.
        let mut l = line("rent", 11_900);
        apart(700)(&mut l);
        check(&booking(vec![l]), &regular()).unwrap();
    }

    #[test]
    fn income_with_vat_needs_a_practice_that_charges_it() {
        let sale = line_with("income", -11_900, 19, 0, &regular());
        assert_eq!((sale.vat, sale.vat_apart), (Cents(-1_900), Cents(-1_900)));
        let b = booking(vec![sale.clone()]);
        assert_eq!(check(&b, &regular()).unwrap().gross(), Cents(-11_900));
        for regime in [None, Some(VatRegime::SmallBusiness)] {
            let answers = YearAnswers {
                vat_regime: regime,
                ..YearAnswers::default()
            };
            refused(&b, &answers, Some(0), "Praxis Umsatzsteuer berechnet");
        }
        let hidden = LineData {
            vat_apart: Cents::ZERO,
            ..sale
        };
        refused(&booking(vec![hidden]), &regular(), Some(0), "eigenen Zeile");
    }

    #[test]
    fn a_private_part_only_where_the_law_knows_one() {
        let no = YearAnswers::default();
        let half = |l: &mut LineData| l.private = Cents(l.gross.0 / 2);
        for key in ["asset", "pool", "gifts", "meal", "vat_paid"] {
            line_refused(key, 1_000, &no, half, "");
        }
        line_refused("asset", 1_000, &no, half, "am Ende des Jahres");
        line_refused("income", -1_000, &no, half, "kein privater Anteil");
        line_refused("withdrawal", 1_000, &no, half, "kein privater Anteil");
        line_refused("rent", 1_000, &no, |l| l.private = l.gross, "kleiner");
        line_refused("rent", 1_000, &no, |l| l.private = Cents(-1), "kleiner");
        line_refused(
            "rent",
            1_000,
            &no,
            |l| {
                half(l);
                l.details.private_percent = Some(30);
            },
            "Prozentsatz",
        );
    }

    #[test]
    fn each_direction_has_its_category() {
        let no = YearAnswers::default();
        for (key, cents, because) in [
            ("vat_paid", -100, "vom Finanzamt"),
            ("vat_refund", 100, "an das Finanzamt"),
            ("withdrawal", -100, "Privateinlage"),
            ("deposit", 100, "Privatentnahme"),
        ] {
            line_refused(key, cents, &no, |_| {}, because);
            check(&booking(vec![line(key, -cents)]), &no).unwrap();
        }
        // A refund of an expense lowers it.
        check(&booking(vec![line("rent", -100)]), &no).unwrap();
    }

    #[test]
    fn paid_privately() {
        let no = YearAnswers::default();
        let private = |key: &str, cents| BookingData {
            way: BookingWay::Private,
            ..booking(vec![line(key, cents)])
        };
        check(&private("rent", 100), &no).unwrap();
        refused(&private("income", -100), &no, None, "nur Ausgaben");
        refused(&private("withdrawal", 100), &no, None, "nur Ausgaben");
        let bank = Some(BankEntryRef {
            key: "k".into(),
            amount: Cents(100),
            name: String::new(),
            reference: String::new(),
        });
        let b = BookingData {
            bank: bank.clone(),
            ..private("rent", 100)
        };
        refused(&b, &no, None, "nicht privat ausgelegt");
        // The whole entry is booked, or nothing would show what is missing.
        let transfer = |cents| BookingData {
            bank: bank.clone(),
            ..booking(vec![line("rent", cents)])
        };
        check(&transfer(100), &no).unwrap();
        refused(&transfer(99), &no, None, "auf dem Kontoauszug");
    }

    /// REQ-ACC-8, § 4 Abs. 5 und 7 EStG.
    #[test]
    fn req_acc_8_entertainment_and_gifts_need_their_record() {
        let no = YearAnswers::default();
        let meal = |e: Option<Entertainment>, has_receipt| {
            let mut l = line("meal", 10_000);
            l.details.entertainment = e;
            let all = all();
            booking(vec![l]).check(
                |key| all.iter().find(|c| c.key == key),
                |_| Ok::<_, BookingError>(no.clone()),
                has_receipt,
                TODAY,
            )
        };
        let full = Entertainment {
            participants: "A. Beispiel, B. Beispiel".into(),
            occasion: "Planung der Vertretung".into(),
            restaurant: true,
            ..Entertainment::default()
        };
        let ok = meal(Some(full.clone()), true).unwrap();
        let s = ok.data().lines[0].shares(Rule::Entertainment);
        assert_eq!((s.main, s.not_deductible), (Cents(7_000), Cents(3_000)));
        assert!(meal(None, true).is_err());
        for broken in [
            Entertainment {
                participants: " ".into(),
                ..full.clone()
            },
            Entertainment {
                occasion: " ".into(),
                ..full.clone()
            },
        ] {
            assert!(meal(Some(broken), true).is_err());
        }
        assert!(
            meal(Some(full.clone()), false)
                .unwrap_err()
                .message
                .contains("Rechnung")
        );
        let elsewhere = Entertainment {
            restaurant: false,
            ..full
        };
        assert!(
            meal(Some(elsewhere.clone()), false)
                .unwrap_err()
                .message
                .contains("Ort")
        );
        let elsewhere = Entertainment {
            place: "Praxis".into(),
            day: Some(date(2026, 5, 3)),
            ..elsewhere
        };
        assert!(meal(Some(elsewhere), false).is_ok());

        let to = |name: &str, cents| GiftTo {
            recipient: name.into(),
            amount: Cents(cents),
        };
        let gifts = |list: Vec<GiftTo>| move |l: &mut LineData| l.details.gifts = list;
        line_refused("gifts", 1_000, &no, |_| {}, "wer das Geschenk");
        line_refused(
            "gifts",
            1_000,
            &no,
            gifts(vec![to(" ", 1_000)]),
            "wer das Geschenk",
        );
        line_refused(
            "gifts",
            1_000,
            &no,
            gifts(vec![to("A", 999)]),
            "ergeben zusammen",
        );
        line_refused(
            "gifts",
            1_000,
            &no,
            gifts(vec![to("A", 2_000), to("B", -1_000)]),
            "Wert",
        );
        let mut l = line("gifts", 1_000);
        l.details.gifts = vec![to("A", 400), to("B", 600)];
        check(&booking(vec![l]), &no).unwrap();
    }

    /// REQ-ACC-13, § 6 Abs. 2 und 2a EStG.
    #[test]
    fn req_acc_13_small_assets_keep_their_limit() {
        let no = YearAnswers::default();
        let pool = YearAnswers {
            small_assets: Some(SmallAssets::Pool),
            ..YearAnswers::default()
        };
        // 800.00 € net, with and without deduction.
        for answers in [&no, &regular()] {
            check(
                &booking(vec![line_with("low_value", 95_200, 19, 0, answers)]),
                answers,
            )
            .unwrap();
        }
        let above = |l: &mut LineData| *l = line_with("low_value", 95_201, 19, 0, &no);
        line_refused("low_value", 1, &no, above, "bis 800 €");
        let two = |l: &mut LineData| (l.gross, l.pieces) = (Cents(160_000), 2);
        let mut l = line("low_value", 1);
        two(&mut l);
        check(&booking(vec![l]), &no).unwrap();
        line_refused("low_value", 25_001, &pool, |_| {}, "bis 250 €");
        check(&booking(vec![line("low_value", 25_000)]), &pool).unwrap();
        line_refused("pool", 50_000, &no, |_| {}, "kein Sammelposten");
        check(&booking(vec![line("pool", 50_000)]), &pool).unwrap();
        // Delivered in another year than paid.
        let delivered = |day| move |l: &mut LineData| l.details.delivered_on = Some(day);
        line_refused(
            "low_value",
            100,
            &no,
            delivered(date(2025, 12, 30)),
            "geliefert",
        );
        let mut l = line("low_value", 100);
        delivered(date(2026, 12, 30))(&mut l);
        check(&booking(vec![l]), &no).unwrap();
    }

    #[test]
    fn details_of_other_categories_are_dropped() {
        let mut l = line("rent", 100);
        l.details = LineDetails {
            private_percent: Some(0),
            entertainment: Some(Entertainment::default()),
            gifts: vec![GiftTo {
                recipient: "A".into(),
                amount: Cents(1),
            }],
            delivered_on: Some(TODAY),
        };
        let ok = check(&booking(vec![l]), &YearAnswers::default()).unwrap();
        assert_eq!(ok.data().lines[0].details, LineDetails::default());
    }

    proptest! {
        /// What the form proposes can always be booked, and no cent is lost.
        #[test]
        fn proposed_lines_are_valid(
            cents in 1..=MAX_AMOUNT.0, percent in prop::sample::select(vec![0_u8, 7, 19]),
            private in 0_u8..100, deduct: bool, refund: bool,
        ) {
            let answers = if deduct { regular() } else { YearAnswers::default() };
            let cents = if refund { -cents } else { cents };
            let l = line_with("rent", cents, percent, private, &answers);
            prop_assume!(l.private.0.abs() < cents.abs());
            let s = l.shares(Rule::Plain);
            prop_assert_eq!(s.main + s.vat + s.private + s.not_deductible, Cents(cents));
            prop_assert!(s.main.0 == 0 || s.main.0.signum() == cents.signum());
            let checked = check(&booking(vec![l]), &answers);
            prop_assert!(checked.is_ok(), "{:?}", checked);
        }

        #[test]
        fn input_tax_of_gifts_is_divided_without_loss(
            amounts in prop::collection::vec(1_i64..100_000, 1..12),
        ) {
            let sum = amounts.iter().sum();
            let mut l = line_with("gifts", sum, 19, 0, &regular());
            l.details.gifts = amounts
                .iter()
                .map(|a| GiftTo { recipient: "A".into(), amount: Cents(*a) })
                .collect();
            let gifts = l.gifts();
            let tax: i64 = gifts.iter().map(|g| g.input_tax.0).sum();
            let cost: i64 = gifts.iter().map(|g| g.cost.0).sum();
            prop_assert_eq!(tax, l.vat_apart.0);
            prop_assert_eq!(cost + tax, sum);
            prop_assert!(gifts.iter().all(|g| g.input_tax.0 >= 0 && g.cost.0 >= 0));
        }
    }
}
