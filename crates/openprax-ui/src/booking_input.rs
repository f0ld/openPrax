//! What somebody typed into „Ausgabe buchen“, and the booking it means
//! (P7-10). No window here, so that the rules of typing can be tested alone.
//!
//! The user never types or sees a minus for income: the form has a direction,
//! and the signs of the domain ([`openprax_domain::booking`]) are set here.

use jiff::civil::Date;
use openprax_app::BookedAsset;
use openprax_catalogs::euer;
use openprax_domain::Cents;
use openprax_domain::accounting::{AssetKind, Category, Rule, Side, VatRegime};
use openprax_domain::assets::{AssetData, AssetDataError};
use openprax_domain::billing::contained_tax;
use openprax_domain::booking::{
    BankEntryRef, BookingData, BookingWay, Entertainment, GiftTo, LineData, Recurrence, VAT_RATES,
};
use openprax_domain::depreciation::{AssetError, Method, best_change, highest_rate};
use openprax_domain::tax_year::{Recurring, YearAnswers, usual_year, year_decides, year_of};
use openprax_domain::typed::{Towards, parse_day};
use serde::{Deserialize, Serialize};

/// The kinds offered for a new asset, in the order of the choice.
pub const ASSET_KINDS: [AssetKind; 4] = [
    AssetKind::Other,
    AssetKind::Office,
    AssetKind::Car,
    AssetKind::Intangible,
];

/// The choice „Wie wird abgeschrieben?“.
pub const LINEAR: u8 = 0;
pub const DECLINING: u8 = 1;
pub const AT_ONCE: u8 = 2;
pub const NEVER: u8 = 3;
pub const ELECTRIC: u8 = 4;

/// One line as typed. Kept in the draft.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LineInput {
    /// Key of the category; empty if none is chosen.
    pub category: String,
    pub amount: String,
    /// 0 not chosen, then the rates of [`VAT_RATES`].
    pub vat: u8,
    pub vat_amount: String,
    pub apart: String,
    pub private: String,
    pub private_euro: bool,
    pub pieces: String,
    pub note: String,
    pub recipient: String,
    pub participants: String,
    pub occasion: String,
    pub restaurant: bool,
    pub place: String,
    pub meal_day: String,
    pub delivered: String,
    pub asset_name: String,
    /// Index in [`ASSET_KINDS`].
    pub asset_kind: u8,
    pub electric: bool,
    pub asset_day: String,
    pub asset_years: String,
    pub asset_method: u8,
    /// The asset of a booking that was undone, which stays.
    pub keeps_asset: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormInput {
    pub income: bool,
    pub party: String,
    pub day: String,
    pub way: BookingWay,
    pub recurring: bool,
    pub due: String,
    pub belongs: String,
    pub lines: Vec<LineInput>,
    pub receipts: Vec<String>,
    pub bank: Option<BankEntryRef>,
}

impl Default for FormInput {
    fn default() -> Self {
        Self {
            income: false,
            party: String::new(),
            day: String::new(),
            way: BookingWay::Transfer,
            recurring: false,
            due: String::new(),
            belongs: String::new(),
            lines: vec![LineInput::default()],
            receipts: Vec::new(),
            bank: None,
        }
    }
}

/// Where a message belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Party,
    Day,
    Way,
    Due,
    Belongs,
    Category,
    Amount,
    Vat,
    Apart,
    Private,
    Pieces,
    Recipient,
    Participants,
    Occasion,
    Place,
    MealDay,
    Delivered,
    AssetName,
    AssetDay,
    AssetYears,
    AssetMethod,
    /// Nowhere in particular: below the form.
    General,
}

impl Field {
    /// The key of the control that shows it, for the focus.
    pub fn key(self, line: Option<usize>) -> String {
        let of_line = |name: &str| format!("{}.{name}", line.unwrap_or(0));
        match self {
            Self::Party => "party".into(),
            Self::Day => "day".into(),
            Self::Way => "way".into(),
            Self::Due => "due".into(),
            Self::Belongs => "belongs".into(),
            Self::Category => of_line("category"),
            Self::Amount => of_line("amount"),
            Self::Vat => of_line("vat"),
            Self::Apart => of_line("apart"),
            Self::Private => of_line("private"),
            Self::Pieces => of_line("pieces"),
            Self::Recipient => of_line("recipient"),
            Self::Participants => of_line("participants"),
            Self::Occasion => of_line("occasion"),
            Self::Place => of_line("place"),
            Self::MealDay => of_line("meal-day"),
            Self::Delivered => of_line("delivered"),
            Self::AssetName => of_line("asset-name"),
            Self::AssetDay => of_line("asset-day"),
            Self::AssetYears => of_line("asset-years"),
            Self::AssetMethod => of_line("asset-method"),
            Self::General => String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: Option<usize>,
    pub field: Field,
    pub message: String,
}

/// The booking that was meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub booking: BookingData,
    pub assets: Vec<(usize, BookedAsset)>,
}

/// An amount as typed: `1.234,56` or a simple sum such as `12,50+3`. No minus
/// in front: which way the money went is chosen, not typed.
pub fn sum(text: &str) -> Option<Cents> {
    let text = text.trim();
    let text = text.strip_suffix('€').unwrap_or(text);
    let mut total = Cents::ZERO;
    let mut sign = 1;
    let mut rest = text;
    loop {
        let end = rest.find(['+', '-']).unwrap_or(rest.len());
        let term = Cents::parse_german(&rest[..end])?;
        total = total.checked_add(Cents(term.0 * sign))?;
        let Some(operator) = rest[end..].chars().next() else {
            return Some(total);
        };
        sign = if operator == '-' { -1 } else { 1 };
        rest = &rest[end + 1..];
    }
}

fn percent(text: &str) -> Option<u8> {
    let text = text.trim();
    let text = text.strip_suffix('%').unwrap_or(text).trim_end();
    text.parse().ok().filter(|p| *p < 100)
}

/// A day that has happened; empty is `None`.
fn day(text: &str, today: Date) -> Result<Option<Date>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    parse_day(text, today, Towards::Past).map(Some)
}

/// Whether the form of this direction offers a category.
pub fn offered(category: &Category, income: bool) -> bool {
    let paid = category.side == Side::Expense || category.rule == Rule::Withdrawal;
    if income {
        // Also what comes back of an expense.
        !paid
            || matches!(
                category.rule,
                Rule::Plain | Rule::OtherInterest | Rule::LowValue
            )
    } else {
        paid
    }
}

/// The name in the list of the form.
pub fn category_label(category: &Category, income: bool) -> String {
    if income && category.side == Side::Expense {
        format!("Erstattung: {}", category.label)
    } else {
        category.label.clone()
    }
}

/// Which questions a category asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "one field of the form each")]
pub struct Asks {
    pub vat: bool,
    pub apart: bool,
    pub private: bool,
    pub pieces: bool,
    pub gift: bool,
    pub meal: bool,
    pub delivery: bool,
    /// A new asset is described.
    pub asset: bool,
}

pub fn asks(category: &Category, line: &LineInput, income: bool, answers: &YearAnswers) -> Asks {
    let regular = answers.vat_regime == Some(VatRegime::Regular);
    let vat = category.vat && (category.side != Side::Income || regular);
    let asset = matches!(category.rule, Rule::Asset | Rule::Pool) && !income;
    Asks {
        vat,
        apart: vat && category.side == Side::Expense && answers.deducts_input_tax(),
        private: category.side == Side::Expense
            && matches!(
                category.rule,
                Rule::Plain | Rule::LowValue | Rule::OtherInterest
            ),
        pieces: matches!(category.rule, Rule::LowValue | Rule::Asset | Rule::Pool),
        gift: category.rule == Rule::Gift,
        meal: category.rule == Rule::Entertainment,
        delivery: category.rule == Rule::LowValue && !income,
        asset: asset && line.keeps_asset.is_none(),
    }
}

/// The day of payment and the tax year, as far as they can be said.
pub fn pay_day(input: &FormInput, today: Date) -> Option<Date> {
    day(&input.day, today).ok().flatten()
}

pub fn tax_year(input: &FormInput, today: Date) -> Option<i16> {
    let paid_on = pay_day(input, today)?;
    let vat = only_vat(input);
    let recurring = input.recurring.then(|| {
        let due_on = day(&input.due, today).ok().flatten()?;
        Some(Recurring {
            due_on,
            belongs_to: year(&input.belongs).unwrap_or_else(|| usual_year(due_on, vat)),
            vat,
            direct_debit: input.way == BookingWay::DirectDebit,
        })
    });
    Some(year_of(paid_on, recurring.flatten()))
}

/// A year in four digits, or the last two of them.
fn year(typed: &str) -> Option<i16> {
    let typed = typed.trim();
    let year: i16 = typed.parse().ok()?;
    match typed.len() {
        2 => Some(2000 + year),
        4 => Some(year),
        _ => None,
    }
}

/// An advance VAT payment, and nothing else with it.
fn only_vat(input: &FormInput) -> bool {
    input
        .lines
        .iter()
        .all(|l| euer::category(&l.category).is_some_and(|c| c.rule == Rule::VatPaid))
}

/// VAT paid in the first days of a year is usually the one for December,
/// which counts in the year before. Only the user knows.
pub fn may_be_for_december(input: &FormInput, today: Date) -> bool {
    !input.recurring
        && only_vat(input)
        && pay_day(input, today).is_some_and(|d| d.month() == 1 && d.day() <= 10)
}

struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, line: Option<usize>, field: Field, message: impl Into<String>) {
        self.0.push(Problem {
            line,
            field,
            message: message.into(),
        });
    }
}

/// The amounts of a line, signed, with the VAT apart as the year says.
fn amounts(
    input: &LineInput,
    i: usize,
    category: &Category,
    income: bool,
    answers: &YearAnswers,
    problems: &mut Problems,
) -> Option<LineData> {
    let at = Some(i);
    let asks = asks(category, input, income, answers);
    let sign = if income { -1 } else { 1 };
    let signed = |c: Cents| Cents(c.0 * sign);
    let Some(gross) = sum(&input.amount).filter(|c| *c > Cents::ZERO) else {
        let message = if input.amount.trim().is_empty() {
            "Bitte den Betrag angeben."
        } else {
            "Bitte den Betrag so schreiben: 1.234,56 oder 12,50+3. Er muss über 0 € liegen."
        };
        problems.add(at, Field::Amount, message);
        return None;
    };
    let rate = if asks.vat {
        let rate = usize::from(input.vat)
            .checked_sub(1)
            .and_then(|v| VAT_RATES.get(v).copied());
        if rate.is_none() {
            problems.add(
                at,
                Field::Vat,
                "Bitte die Umsatzsteuer wählen, die auf dem Beleg steht.",
            );
            return None;
        }
        rate.unwrap_or_default()
    } else {
        0
    };
    let mut private_percent = 0;
    let mut private_euro = Cents::ZERO;
    if asks.private && !input.private.trim().is_empty() {
        let read = if input.private_euro {
            sum(&input.private).map(|c| private_euro = c)
        } else {
            percent(&input.private).map(|p| private_percent = p)
        };
        if read.is_none() {
            problems.add(
                at,
                Field::Private,
                "Bitte den privaten Anteil als Prozent (0 bis 99) oder als Betrag angeben.",
            );
            return None;
        }
    }
    let mut line = LineData::new(category, signed(gross), rate, private_percent, answers);
    line.private = if input.private_euro {
        signed(private_euro)
    } else {
        line.private
    };
    if asks.vat && !input.vat_amount.trim().is_empty() && rate > 0 {
        let Some(vat) = sum(&input.vat_amount).filter(|c| *c >= Cents::ZERO) else {
            problems.add(at, Field::Vat, "Bitte den Steuerbetrag als Zahl angeben.");
            return None;
        };
        line.vat = signed(vat);
    }
    line.vat_apart = default_apart(&line, category, answers);
    if asks.apart && rate > 0 && !input.apart.trim().is_empty() {
        let Some(apart) = sum(&input.apart).filter(|c| *c >= Cents::ZERO) else {
            problems.add(at, Field::Apart, "Bitte die Vorsteuer als Zahl angeben.");
            return None;
        };
        line.vat_apart = signed(apart);
    }
    Some(line)
}

/// What has a line of its own in the form if nobody says otherwise: of input
/// tax the business part, rounded down.
pub fn default_apart(line: &LineData, category: &Category, answers: &YearAnswers) -> Cents {
    match category.side {
        Side::Income if answers.vat_regime == Some(VatRegime::Regular) => line.vat,
        Side::Expense if answers.deducts_input_tax() && line.gross.0 != 0 => {
            let business = i128::from(line.gross.0 - line.private.0);
            let part = i128::from(line.vat.0) * business / i128::from(line.gross.0);
            Cents(i64::try_from(part).unwrap_or_default())
        }
        _ => Cents::ZERO,
    }
}

/// Gifts, entertainment, delivery and pieces.
fn details(
    input: &LineInput,
    line: &mut LineData,
    i: usize,
    asks: Asks,
    today: Date,
    problems: &mut Problems,
) {
    let at = Some(i);
    line.text.clone_from(&input.note);
    if asks.pieces && !input.pieces.trim().is_empty() {
        match input.pieces.trim().parse() {
            Ok(n) if n > 0 => line.pieces = n,
            _ => problems.add(at, Field::Pieces, "Bitte die Anzahl als Zahl angeben."),
        }
    }
    if asks.gift {
        if input.recipient.trim().is_empty() {
            problems.add(
                at,
                Field::Recipient,
                "Bitte angeben, wer das Geschenk bekommen hat.",
            );
        }
        line.details.gifts = vec![GiftTo {
            recipient: input.recipient.clone(),
            amount: line.gross,
        }];
    }
    let mut date = |text: &str, field| match day(text, today) {
        Ok(d) => d,
        Err(e) => {
            problems.add(at, field, e);
            None
        }
    };
    if asks.delivery {
        line.details.delivered_on = date(&input.delivered, Field::Delivered);
    }
    if asks.meal {
        let meal_day = if input.restaurant {
            None
        } else {
            date(&input.meal_day, Field::MealDay)
        };
        let missing = [
            (
                &input.participants,
                Field::Participants,
                "Bitte angeben, wer dabei war.",
            ),
            (
                &input.occasion,
                Field::Occasion,
                "Bitte den Anlass angeben.",
            ),
        ];
        for (value, field, message) in missing {
            if value.trim().is_empty() {
                problems.add(at, field, message);
            }
        }
        if !input.restaurant {
            if input.place.trim().is_empty() {
                problems.add(at, Field::Place, "Bitte den Ort angeben.");
            }
            if input.meal_day.trim().is_empty() {
                problems.add(at, Field::MealDay, "Bitte den Tag angeben.");
            }
        }
        line.details.entertainment = Some(Entertainment {
            participants: input.participants.clone(),
            occasion: input.occasion.clone(),
            restaurant: input.restaurant,
            place: input.place.clone(),
            day: meal_day,
        });
    }
}

/// What is entered about a new asset bought with `line`.
pub fn asset(
    input: &LineInput,
    line: &LineData,
    pool: bool,
    paid_on: Date,
    today: Date,
    answers: &YearAnswers,
) -> Result<AssetData, (Field, String)> {
    if input.asset_name.trim().is_empty() {
        return Err((Field::AssetName, "Bitte sagen, was es ist.".into()));
    }
    let acquired_on = day(&input.asset_day, today)
        .map_err(|e| (Field::AssetDay, e))?
        .unwrap_or(paid_on);
    let kind = if pool {
        AssetKind::Pool
    } else {
        ASSET_KINDS
            .get(usize::from(input.asset_kind))
            .copied()
            .unwrap_or(AssetKind::Other)
    };
    let months = || {
        let years: Option<u32> = input.asset_years.trim().parse().ok();
        years
            .and_then(|y| y.checked_mul(12))
            .filter(|m| *m > 0)
            .ok_or((
                Field::AssetYears,
                "Bitte die Jahre als ganze Zahl angeben.".to_owned(),
            ))
    };
    let method = if pool {
        Method::Pool
    } else {
        match input.asset_method {
            DECLINING => {
                let months = months()?;
                let rate = highest_rate(kind, acquired_on, months).ok_or((
                    Field::AssetMethod,
                    AssetError::DecliningNotAllowed.to_string(),
                ))?;
                Method::Declining {
                    months,
                    rate,
                    linear_from: best_change(acquired_on, months, rate),
                }
            }
            AT_ONCE => Method::AtOnce,
            NEVER => Method::Never,
            ELECTRIC => Method::ElectricCar,
            _ => Method::Linear { months: months()? },
        }
    };
    let data = AssetData {
        name: input.asset_name.clone(),
        note: String::new(),
        kind,
        electric: kind == AssetKind::Car && input.electric,
        acquired_on,
        cost: line.gross - line.vat_apart,
        net: line.gross - line.vat,
        pieces: line.pieces,
        method,
        opening: None,
    };
    data.checked(answers.small_assets, today)
        .map_err(|e| (asset_field(&e), e.to_string()))
}

fn asset_field(e: &AssetDataError) -> Field {
    use AssetDataError as E;
    match e {
        E::Name | E::TooLong => Field::AssetName,
        E::Future | E::OpeningMissing => Field::AssetDay,
        E::Depreciation(AssetError::Life) => Field::AssetYears,
        E::Electric | E::Depreciation(_) => Field::AssetMethod,
        E::Net | E::NotLowValue { .. } | E::NotPool | E::NoPool(_) | E::PoolChosen(_) => {
            Field::Amount
        }
        E::Pieces => Field::Pieces,
        E::OpeningYear => Field::General,
    }
}

/// The booking, or everything that is missing to say what was meant. What the
/// law asks beyond that is checked by the session (`check_booking`).
pub fn build(input: &FormInput, answers: &YearAnswers, today: Date) -> Result<Built, Vec<Problem>> {
    let mut problems = Problems(Vec::new());
    if input.party.trim().is_empty() {
        let message = if input.income {
            "Bitte angeben, von wem das Geld kam."
        } else {
            "Bitte angeben, an wen gezahlt wurde."
        };
        problems.add(None, Field::Party, message);
    }
    let paid_on = match day(&input.day, today) {
        Ok(Some(d)) if d > today => {
            problems.add(None, Field::Day, "Das Zahlungsdatum liegt in der Zukunft.");
            None
        }
        Ok(Some(d)) => Some(d),
        Ok(None) => {
            problems.add(None, Field::Day, "Bitte den Tag der Zahlung angeben.");
            None
        }
        Err(e) => {
            problems.add(None, Field::Day, e);
            None
        }
    };
    let recurrence = recurrence(input, today, &mut problems);
    let mut lines = Vec::new();
    let mut assets = Vec::new();
    for (i, l) in input.lines.iter().enumerate() {
        let Some(category) = euer::category(&l.category).filter(|c| offered(c, input.income))
        else {
            problems.add(Some(i), Field::Category, "Bitte wählen, wofür das war.");
            continue;
        };
        let Some(mut line) = amounts(l, i, category, input.income, answers, &mut problems) else {
            continue;
        };
        let asks = asks(category, l, input.income, answers);
        details(l, &mut line, i, asks, today, &mut problems);
        if matches!(category.rule, Rule::Asset | Rule::Pool) && !input.income {
            if let Some(id) = &l.keeps_asset {
                assets.push((i, BookedAsset::Known(id.clone())));
            } else if let Some(paid_on) = paid_on {
                let pool = category.rule == Rule::Pool;
                match asset(l, &line, pool, paid_on, today, answers) {
                    Ok(data) => assets.push((i, BookedAsset::New(data))),
                    Err((field, message)) => problems.add(Some(i), field, message),
                }
            }
        }
        lines.push(line);
    }
    let (Some(day), true) = (paid_on, problems.0.is_empty()) else {
        return Err(problems.0);
    };
    Ok(Built {
        booking: BookingData {
            day,
            recurrence,
            party: input.party.clone(),
            text: String::new(),
            way: input.way,
            bank: input.bank.clone(),
            lines,
        },
        assets,
    })
}

fn recurrence(input: &FormInput, today: Date, problems: &mut Problems) -> Option<Recurrence> {
    if !input.recurring {
        return None;
    }
    let due_on = match day(&input.due, today) {
        Ok(Some(d)) => d,
        Ok(None) => {
            problems.add(
                None,
                Field::Due,
                "Bitte angeben, wann die Zahlung fällig war.",
            );
            return None;
        }
        Err(e) => {
            problems.add(None, Field::Due, e);
            return None;
        }
    };
    let vat = only_vat(input);
    let problem = if input.belongs.trim().is_empty() {
        let decides = pay_day(input, today).is_some_and(|paid_on| year_decides(paid_on, due_on));
        if vat || !decides {
            let belongs_to = usual_year(due_on, vat);
            return Some(Recurrence { due_on, belongs_to });
        }
        "Bitte angeben, für welches Jahr gezahlt wurde. Davon hängt ab, in welchem Jahr es zählt."
    } else {
        match year(&input.belongs) {
            Some(belongs_to) if (due_on.year() - belongs_to).abs() <= 1 => {
                return Some(Recurrence { due_on, belongs_to });
            }
            Some(_) => "Das Jahr passt nicht zum Tag der Fälligkeit.",
            None => "Bitte das Jahr mit vier Ziffern angeben.",
        }
    };
    problems.add(None, Field::Belongs, problem);
    None
}

/// Where a message of the domain belongs, by what it speaks of.
pub fn field_of(line: Option<usize>, message: &str) -> Field {
    let has = |part: &str| message.contains(part);
    if line.is_none() {
        return if has("an wen") || has("Name oder") {
            Field::Party
        } else if has("Zahlungsdatum") || has("Bücher ab") {
            Field::Day
        } else if has("privat ausgelegt") || has("Privat auslegen") {
            Field::Way
        } else if has("wiederkehrende") {
            Field::Due
        } else {
            Field::General
        };
    }
    if has("Teilnehmer") || has("Restaurant") {
        Field::Participants
    } else if has("Ort und Tag") {
        Field::Place
    } else if has("Geschenk") {
        Field::Recipient
    } else if has("in dem Jahr, in dem sie geliefert") {
        Field::Delivered
    } else if has("Sofort abziehen") || has("Betrag angeben") || has("Der Betrag ist zu groß") {
        Field::Amount
    } else if has("Anzahl") {
        Field::Pieces
    } else if has("Vorsteuer wird") || has("mehr Vorsteuer") {
        Field::Apart
    } else if has("privat") && !has("Privatentnahme") && !has("Privateinlage") {
        Field::Private
    } else if has("Sammelposten") || has("Finanzamt") && !has("Umsatzsteuer passt") {
        Field::Category
    } else if has("Umsatzsteuer") || has("0 %, 7 %") {
        Field::Vat
    } else {
        Field::Category
    }
}

/// The domain names amounts with their sign. In an income nobody typed one.
pub fn without_minus(message: &str) -> String {
    let mut out = String::new();
    let mut rest = message.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '-' && rest.peek().is_some_and(char::is_ascii_digit) {
            continue;
        }
        out.push(c);
    }
    out
}

/// The default VAT of a line, to show what „leer“ means.
pub fn computed_vat(input: &LineInput) -> Option<Cents> {
    let rate = VAT_RATES.get(usize::from(input.vat).checked_sub(1)?)?;
    Some(contained_tax(sum(&input.amount)?, *rate))
}

/// The input tax of a line if none is typed, to show what „leer“ means.
pub fn computed_apart(
    input: &LineInput,
    category: &Category,
    income: bool,
    answers: &YearAnswers,
) -> Option<Cents> {
    let empty = LineInput {
        apart: String::new(),
        ..input.clone()
    };
    let mut unsaid = Problems(Vec::new());
    let line = amounts(&empty, 0, category, income, answers, &mut unsaid)?;
    Some(Cents(line.vat_apart.0.saturating_abs()))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    const TODAY: Date = date(2027, 5, 4);

    fn input(category: &str, amount: &str) -> FormInput {
        FormInput {
            party: "Muster GmbH".into(),
            day: "3.5.".into(),
            lines: vec![LineInput {
                category: category.into(),
                amount: amount.into(),
                vat: 1,
                ..LineInput::default()
            }],
            ..FormInput::default()
        }
    }

    fn regular() -> YearAnswers {
        YearAnswers {
            vat_regime: Some(VatRegime::Regular),
            input_tax: Some(true),
            ..YearAnswers::default()
        }
    }

    fn line(input: &FormInput, answers: &YearAnswers) -> LineData {
        build(input, answers, TODAY)
            .unwrap()
            .booking
            .lines
            .remove(0)
    }

    #[test]
    fn amounts_and_sums() {
        for (typed, cents) in [
            ("1.234,56", Some(123_456)),
            ("12,50+3", Some(1_550)),
            ("10 - 2,5 + 1 €", Some(850)),
            ("3", Some(300)),
            ("-3", None),
            ("3+", None),
            ("zwölf", None),
            ("", None),
        ] {
            assert_eq!(sum(typed), cents.map(Cents), "{typed}");
        }
    }

    /// Money that comes in is negative in the books; nobody types that.
    #[test]
    fn income_is_turned_round_by_the_form() {
        let answers = YearAnswers::default();
        let mut i = input("income_exempt", "50");
        i.income = true;
        assert_eq!(line(&i, &answers).gross, Cents(-5_000));
        // What comes back of an expense, the same way.
        let mut back = input("rent", "20");
        back.income = true;
        back.lines[0].vat = 3;
        let l = line(&back, &regular());
        assert_eq!((l.gross, l.vat_apart), (Cents(-2_000), Cents(-319)));
        // And an expense stays positive.
        assert_eq!(line(&input("rent", "20"), &answers).gross, Cents(2_000));
        // A typed minus is not understood.
        i.lines[0].amount = "-50".into();
        assert!(build(&i, &answers, TODAY).is_err());
        assert_eq!(
            without_minus("Die Zeilen ergeben zusammen -50,00 €, E-Mail"),
            "Die Zeilen ergeben zusammen 50,00 €, E-Mail"
        );
    }

    #[test]
    fn private_part_in_percent_or_euro() {
        let mut i = input("telecom", "50");
        i.lines[0].private = "30 %".into();
        let l = line(&i, &YearAnswers::default());
        assert_eq!(
            (l.private, l.details.private_percent),
            (Cents(1_500), Some(30))
        );
        i.lines[0].private = "12,50".into();
        assert!(
            build(&i, &YearAnswers::default(), TODAY).is_err(),
            "no percent"
        );
        i.lines[0].private_euro = true;
        let l = line(&i, &YearAnswers::default());
        assert_eq!((l.private, l.details.private_percent), (Cents(1_250), None));
        // Input tax only of the business part, never rounded up.
        i.lines[0].vat = 3;
        let l = line(&i, &regular());
        assert_eq!((l.vat, l.vat_apart), (Cents(798), Cents(598)));
    }

    #[test]
    fn vat_is_chosen_and_never_guessed() {
        let mut i = input("rent", "119");
        i.lines[0].vat = 0;
        let e = build(&i, &regular(), TODAY).unwrap_err();
        assert_eq!(e[0].field, Field::Vat);
        i.lines[0].vat = 3;
        let l = line(&i, &regular());
        assert_eq!((l.vat, l.vat_apart), (Cents(1_900), Cents(1_900)));
        i.lines[0].apart = "10".into();
        assert_eq!(line(&i, &regular()).vat_apart, Cents(1_000));
        // Wages have no VAT, so nothing is asked.
        let mut wages = input("staff", "100");
        wages.lines[0].vat = 0;
        assert_eq!(line(&wages, &regular()).vat, Cents::ZERO);
    }

    #[test]
    fn every_missing_field_is_named() {
        let i = FormInput::default();
        let e = build(&i, &YearAnswers::default(), TODAY).unwrap_err();
        let fields: Vec<Field> = e.iter().map(|p| p.field).collect();
        assert_eq!(fields, [Field::Party, Field::Day, Field::Category]);
        let mut meal = input("entertainment", "50");
        meal.lines[0].vat = 3;
        let e = build(&meal, &YearAnswers::default(), TODAY).unwrap_err();
        let fields: Vec<Field> = e.iter().map(|p| p.field).collect();
        assert_eq!(
            fields,
            [
                Field::Participants,
                Field::Occasion,
                Field::Place,
                Field::MealDay
            ]
        );
    }

    #[test]
    fn an_asset_says_what_is_missing_and_what_it_costs() {
        let mut i = input("asset", "1.428");
        i.lines[0].vat = 3;
        let answers = regular();
        let field = |i: &FormInput| build(i, &answers, TODAY).unwrap_err()[0].field;
        assert_eq!(field(&i), Field::AssetName);
        i.lines[0].asset_name = "Behandlungsliege".into();
        assert_eq!(field(&i), Field::AssetYears);
        i.lines[0].asset_years = "10".into();
        let built = build(&i, &answers, TODAY).unwrap();
        let BookedAsset::New(data) = &built.assets[0].1 else {
            panic!("new")
        };
        // Input tax is deducted: it is no cost.
        assert_eq!((data.cost, data.net), (Cents(120_000), Cents(120_000)));
        assert_eq!(data.method, Method::Linear { months: 120 });
        assert_eq!(data.acquired_on, date(2027, 5, 3));
        i.lines[0].asset_method = DECLINING;
        let built = build(&i, &answers, TODAY).unwrap();
        let BookedAsset::New(data) = &built.assets[0].1 else {
            panic!("new")
        };
        assert!(matches!(data.method, Method::Declining { rate: 3000, .. }));
        // Kept from the undone booking: nothing is asked.
        i.lines[0].keeps_asset = Some("x".into());
        i.lines[0].asset_name.clear();
        let built = build(&i, &answers, TODAY).unwrap();
        assert_eq!(built.assets, [(0, BookedAsset::Known("x".into()))]);
    }

    /// VAT that is due by 10 January is never for the year that has just begun.
    #[test]
    fn vat_due_in_january_belongs_to_the_year_before() {
        for (paid, due, belongs) in [
            ("8.1.2027", "10.1.2027", ""),
            ("28.12.2026", "10.1.2027", ""),
            ("8.1.2027", "11.1.2027", "2026"),
        ] {
            let mut i = input("vat_paid", "100");
            i.day = paid.into();
            i.recurring = true;
            i.due = due.into();
            i.belongs = belongs.into();
            assert_eq!(tax_year(&i, TODAY), Some(2026), "{paid} {due}");
            let built = build(&i, &YearAnswers::default(), TODAY).unwrap();
            assert_eq!(built.booking.recurrence.unwrap().belongs_to, 2026);
        }
    }

    #[test]
    fn vat_paid_in_the_first_days_is_asked_about() {
        let mut i = input("vat_paid", "100");
        i.day = "8.1.2027".into();
        assert!(may_be_for_december(&i, TODAY));
        i.recurring = true;
        assert!(!may_be_for_december(&i, TODAY));
        i.recurring = false;
        i.day = "11.1.2027".into();
        assert!(!may_be_for_december(&i, TODAY));
        i = input("rent", "100");
        i.day = "8.1.2027".into();
        assert!(!may_be_for_december(&i, TODAY));
    }

    #[test]
    fn a_recurring_payment_counts_for_its_year() {
        let mut i = input("rent", "1");
        i.day = "8.1.2027".into();
        assert_eq!(tax_year(&i, TODAY), Some(2027));
        i.recurring = true;
        assert_eq!(
            build(&i, &YearAnswers::default(), TODAY).unwrap_err()[0].field,
            Field::Due
        );
        i.due = "1.1.2027".into();
        i.belongs = "2026".into();
        assert_eq!(tax_year(&i, TODAY), Some(2026));
        let built = build(&i, &YearAnswers::default(), TODAY).unwrap();
        assert_eq!(built.booking.recurrence.unwrap().belongs_to, 2026);
        // Without the year nobody can say where it counts.
        i.belongs.clear();
        let problems = build(&i, &YearAnswers::default(), TODAY).unwrap_err();
        assert_eq!(problems[0].field, Field::Belongs);
        // Within the year it does not matter.
        i.day = "3.3.2027".into();
        i.due = "1.3.2027".into();
        let built = build(&i, &YearAnswers::default(), TODAY).unwrap();
        assert_eq!(built.booking.recurrence.unwrap().belongs_to, 2027);
    }

    /// The messages of the domain reach their field.
    #[test]
    fn messages_find_their_field() {
        let answers = YearAnswers::default();
        let check = |change: &dyn Fn(&mut BookingData)| {
            let mut b = build(&input("rent", "10"), &answers, TODAY)
                .unwrap()
                .booking;
            change(&mut b);
            let e = b
                .check(
                    euer::category,
                    |_| Ok::<_, openprax_domain::booking::BookingError>(answers.clone()),
                    false,
                    TODAY,
                )
                .unwrap_err();
            field_of(e.line, &e.message)
        };
        assert_eq!(check(&|b| b.party.clear()), Field::Party);
        assert_eq!(
            check(&|b| b.lines[0].private = Cents(2_000)),
            Field::Private
        );
        assert_eq!(check(&|b| b.lines[0].vat = Cents(99)), Field::Vat);
        assert_eq!(check(&|b| b.lines[0].vat_apart = Cents(1)), Field::Apart);
        assert_eq!(check(&|b| b.lines[0].pieces = 0), Field::Pieces);
        assert_eq!(
            check(&|b| b.lines[0].category = "gifts".into()),
            Field::Recipient
        );
        assert_eq!(
            check(&|b| {
                b.lines[0].category = "vat_refund".into();
            }),
            Field::Category
        );
        assert_eq!(
            check(&|b| {
                b.way = BookingWay::Private;
                b.lines[0].category = "withdrawal".into();
            }),
            Field::Way
        );
    }

    /// openPrax is no till: the pages do not offer cash or talk about it. The
    /// one exception is the question of the year whether there are totals of
    /// months to take over (P7-26, E-29), which has to name what it asks about.
    #[test]
    fn nothing_about_cash_on_the_pages() {
        let pages = [
            include_str!("../ui/accounting.slint"),
            include_str!("../ui/accounting-common.slint"),
            include_str!("../ui/accounting-form.slint"),
            include_str!("../ui/accounting-receipts.slint"),
            include_str!("../ui/accounting-bookings.slint"),
            include_str!("../ui/accounting-assets.slint"),
            include_str!("../ui/accounting-year.slint"),
            include_str!("../ui/statistics.slint"),
        ];
        let cash = |word: &str| {
            let word = word.to_lowercase();
            word == "bar"
                || ["bargeld", "barzahl", "kasse"]
                    .iter()
                    .any(|c| word.starts_with(c))
        };
        let question = [
            "label: \"Hat die Praxis in diesem Jahr Bargeld eingenommen?\";",
            "name: \"Bargeld\";",
        ];
        assert!(question.iter().all(|q| pages[6].contains(q)));
        for page in pages {
            let page = question
                .iter()
                .fold(page.to_owned(), |p, q| p.replace(q, ""));
            let found: Vec<&str> = page
                .split(|c: char| !c.is_alphabetic())
                .filter(|w| cash(w))
                .collect();
            assert!(found.is_empty(), "{found:?}");
        }
    }

    /// REQ-ACC-9: The VAT prepayment for December 2026, paid on
    /// 8 January 2027, counts in 2026. Nobody is told that the empty field means
    /// 2027. Asking for the year is as good as knowing it.
    #[test]
    fn a_vat_prepayment_of_december_does_not_slip_into_the_new_year() {
        let today = date(2027, 1, 20);
        for (paid, way) in [
            ("8.1.2027", BookingWay::Transfer),
            // Booked late by the bank, due on the 10th.
            ("14.1.2027", BookingWay::DirectDebit),
        ] {
            let mut i = input("vat_paid", "500");
            i.day = paid.into();
            i.way = way;
            i.recurring = true;
            i.due = "10.1.2027".into();
            match build(&i, &regular(), today) {
                Err(problems) => assert!(
                    problems.iter().any(|p| p.field == Field::Belongs),
                    "{paid}: {problems:?}"
                ),
                Ok(_) => assert_eq!(tax_year(&i, today), Some(2026), "{paid}"),
            }
        }
    }

    /// Finding 1b: "27" is read as the year 27, which no rule takes, and the
    /// payment counted in the year before without a word.
    #[test]
    fn a_year_in_two_digits_is_understood_or_refused() {
        let today = date(2027, 1, 20);
        for typed in ["27", "2072"] {
            let mut i = input("rent", "1.000");
            i.day = "30.12.2026".into();
            i.recurring = true;
            i.due = "1.1.2027".into();
            i.belongs = typed.into();
            match build(&i, &regular(), today) {
                Err(problems) => assert!(
                    problems.iter().any(|p| p.field == Field::Belongs),
                    "{typed}: {problems:?}"
                ),
                Ok(_) => assert_eq!(tax_year(&i, today), Some(2027), "{typed}"),
            }
        }
    }

    /// BFH X R 44/16 was about just this, paid on 8 January with the due
    /// day moved by a weekend. 10 January 2027 is a Sunday, the tax office names
    /// the 11th. The right year is even typed.
    #[test]
    fn a_vat_transfer_in_time_counts_before_although_the_due_day_moved() {
        let today = date(2027, 1, 20);
        let mut i = input("vat_paid", "500");
        i.day = "8.1.2027".into();
        i.recurring = true;
        i.due = "11.1.2027".into();
        i.belongs = "2026".into();
        assert!(build(&i, &regular(), today).is_ok());
        assert_eq!(tax_year(&i, today), Some(2026));
    }

    /// The field for the input tax is not shown at 0 %, so what was
    /// typed there before must not count.
    #[test]
    fn a_hidden_input_tax_does_not_count() {
        let mut i = input("rent", "119");
        i.lines[0].vat = 3;
        i.lines[0].apart = "19".into();
        assert_eq!(line(&i, &regular()).vat_apart, Cents(1_900));
        i.lines[0].vat = 1;
        assert_eq!(line(&i, &regular()).vat_apart, Cents::ZERO);
    }
}
