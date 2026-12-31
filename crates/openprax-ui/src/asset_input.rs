//! What is typed in the form of an asset (P7-17) and what it means. The rules
//! are checked by the app layer; here only texts become values.

use jiff::civil::Date;
use openprax_domain::Cents;
use openprax_domain::accounting::AssetKind;
use openprax_domain::assets::AssetData;
use openprax_domain::depreciation::{Method, Opening};
use openprax_domain::typed::{Towards, parse_day};

/// The methods in the order of the list, after „bitte wählen“.
pub const METHODS: [Method; 6] = [
    Method::Linear { months: 0 },
    Method::Declining {
        months: 0,
        rate: 0,
        linear_from: None,
    },
    Method::AtOnce,
    Method::ElectricCar,
    Method::Pool,
    Method::Never,
];

/// What each method means, in the order of [`METHODS`].
pub const METHOD_HINTS: [&str; 6] = [
    "Jedes Jahr der Nutzungsdauer derselbe Teil der Kosten, im ersten Jahr anteilig nach Monaten.",
    "Jedes Jahr ein fester Prozentsatz vom Restwert. Nur für Anschaffungen aus bestimmten Zeiträumen.",
    "Alles im Jahr der Anschaffung.",
    "75 % im ersten Jahr, der Rest in den fünf Jahren danach. Nur für Elektroautos aus bestimmten Zeiträumen.",
    "Ein Fünftel je Jahr, fünf Jahre lang. Für den Sammelposten.",
    "Nichts wird abgeschrieben, die Kosten zählen erst beim Verkauf.",
];

#[derive(Debug, Clone, Default)]
pub struct AssetInput {
    pub name: String,
    pub note: String,
    /// 0 is none, then [`AssetKind::ALL`].
    pub kind: usize,
    pub electric: bool,
    pub day: String,
    pub cost: String,
    pub net: String,
    pub pieces: String,
    /// 0 is none, then [`METHODS`].
    pub method: usize,
    pub life: String,
    pub rate: String,
    pub change_year: String,
    pub opening_year: String,
    pub opening_value: String,
    pub opening_special: String,
}

/// The field a problem is about, and what is wrong.
pub type Problem = (&'static str, String);

fn money(text: &str, field: &'static str, all: &mut Vec<Problem>) -> Cents {
    match Cents::parse_german(text) {
        Some(c) if c >= Cents::ZERO => c,
        _ => {
            all.push((field, "Bitte einen Betrag angeben, z. B. 1.234,56.".into()));
            Cents::ZERO
        }
    }
}

fn year(text: &str, field: &'static str, all: &mut Vec<Problem>) -> i16 {
    text.trim().parse().unwrap_or_else(|_| {
        all.push((field, "Bitte ein Jahr angeben, z. B. 2025.".into()));
        0
    })
}

/// Whole years, or „30 Monate“ for a life that is no number of years.
pub fn life_text(months: u32) -> String {
    if months.is_multiple_of(12) {
        (months / 12).to_string()
    } else {
        format!("{months} Monate")
    }
}

/// The same in a sentence: „13 Jahre“, „1 Jahr“, „30 Monate“.
pub fn life_words(months: u32) -> String {
    match months {
        12 => "1 Jahr".into(),
        m if m.is_multiple_of(12) => format!("{} Jahre", m / 12),
        m => life_text(m),
    }
}

fn months(text: &str) -> Option<u32> {
    let text = text.trim();
    match text.strip_suffix("Monate") {
        Some(months) => months.trim().parse().ok(),
        None => text.parse::<u32>().ok()?.checked_mul(12),
    }
    .filter(|m| *m > 0)
}

fn method(i: &AssetInput, all: &mut Vec<Problem>) -> Method {
    let Some(chosen) = i.method.checked_sub(1).and_then(|n| METHODS.get(n)) else {
        all.push(("method", "Bitte wählen, wie abgeschrieben wird.".into()));
        return Method::Never;
    };
    let mut life = || {
        months(&i.life).unwrap_or_else(|| {
            all.push((
                "life",
                "Bitte die Nutzungsdauer in ganzen Jahren angeben.".into(),
            ));
            0
        })
    };
    match *chosen {
        Method::Linear { .. } => Method::Linear { months: life() },
        Method::Declining { .. } => {
            let months = life();
            // Percent with two decimals, as an amount.
            let percent = i.rate.trim().trim_end_matches('%');
            let rate = Cents::parse_german(percent).and_then(|c| u32::try_from(c.0).ok());
            if rate.is_none() {
                all.push(("rate", "Bitte den Prozentsatz angeben, z. B. 30.".into()));
            }
            let linear_from = (!i.change_year.trim().is_empty())
                .then(|| year(&i.change_year, "change-year", all));
            Method::Declining {
                months,
                rate: rate.unwrap_or(0),
                linear_from,
            }
        }
        other => other,
    }
}

fn opening(i: &AssetInput, all: &mut Vec<Problem>) -> Option<Opening> {
    let typed = [&i.opening_year, &i.opening_value, &i.opening_special];
    if typed.iter().all(|t| t.trim().is_empty()) {
        return None;
    }
    let year = year(&i.opening_year, "opening-year", all);
    let value = money(&i.opening_value, "opening-value", all);
    let special = if i.opening_special.trim().is_empty() {
        Cents::ZERO
    } else {
        money(&i.opening_special, "opening-special", all)
    };
    Some(Opening {
        year,
        value,
        special,
    })
}

/// The asset that was meant, or every field that cannot be read.
pub fn build(i: &AssetInput, today: Date) -> Result<AssetData, Vec<Problem>> {
    let mut all = Vec::new();
    if i.name.trim().is_empty() {
        all.push(("name", "Bitte sagen, was es ist.".into()));
    }
    let kind = i.kind.checked_sub(1).and_then(|n| AssetKind::ALL.get(n));
    if kind.is_none() {
        all.push(("kind", "Bitte die Art wählen.".into()));
    }
    let day = parse_day(&i.day, today, Towards::Past).unwrap_or_else(|e| {
        all.push(("day", e));
        today
    });
    let cost = money(&i.cost, "cost", &mut all);
    let net = money(&i.net, "net", &mut all);
    let pieces = i.pieces.trim().parse().unwrap_or_else(|_| {
        all.push(("pieces", "Bitte die Anzahl angeben.".into()));
        0
    });
    let method = method(i, &mut all);
    let opening = opening(i, &mut all);
    match kind {
        Some(kind) if all.is_empty() => Ok(AssetData {
            name: i.name.clone(),
            note: i.note.clone(),
            kind: *kind,
            electric: i.electric && *kind == AssetKind::Car,
            acquired_on: day,
            cost,
            net,
            pieces,
            method,
            opening,
        }),
        _ => Err(all),
    }
}

/// The fields for an asset that is there.
pub fn typed(d: &AssetData) -> AssetInput {
    let place = |m: Method| METHODS.iter().position(|x| x.code() == m.code());
    let mut i = AssetInput {
        name: d.name.clone(),
        note: d.note.clone(),
        kind: AssetKind::ALL
            .iter()
            .position(|k| *k == d.kind)
            .map_or(0, |n| n + 1),
        electric: d.electric,
        day: d.acquired_on.strftime("%d.%m.%Y").to_string(),
        cost: d.cost.plain(),
        net: d.net.plain(),
        pieces: d.pieces.to_string(),
        method: place(d.method).map_or(0, |n| n + 1),
        ..AssetInput::default()
    };
    match d.method {
        Method::Linear { months } => i.life = life_text(months),
        Method::Declining {
            months,
            rate,
            linear_from,
        } => {
            i.life = life_text(months);
            i.rate = Cents(i64::from(rate)).plain();
            i.change_year = linear_from.map(|y| y.to_string()).unwrap_or_default();
        }
        _ => {}
    }
    if let Some(o) = d.opening {
        i.opening_year = o.year.to_string();
        i.opening_value = o.value.plain();
        if o.special != Cents::ZERO {
            i.opening_special = o.special.plain();
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    const TODAY: Date = date(2026, 12, 28);

    fn couch() -> AssetData {
        AssetData {
            name: "Liege".into(),
            note: "Nr. 7".into(),
            kind: AssetKind::Other,
            electric: false,
            acquired_on: date(2023, 4, 15),
            cost: Cents(120_000),
            net: Cents(100_840),
            pieces: 1,
            method: Method::Declining {
                months: 156,
                rate: 2307,
                linear_from: Some(2028),
            },
            opening: Some(Opening {
                year: 2025,
                value: Cents(80_000),
                special: Cents(1_000),
            }),
        }
    }

    #[test]
    fn what_is_shown_is_read_back_unchanged() {
        for method in [
            couch().method,
            Method::Linear { months: 30 },
            Method::Linear { months: 120 },
            Method::AtOnce,
            Method::Never,
        ] {
            let data = AssetData { method, ..couch() };
            assert_eq!(build(&typed(&data), TODAY), Ok(data));
        }
    }

    #[test]
    fn a_life_in_a_sentence() {
        assert_eq!(
            [12, 30, 156].map(life_words),
            ["1 Jahr", "30 Monate", "13 Jahre"]
        );
    }

    #[test]
    fn nothing_is_assumed_and_no_sign_is_dropped() {
        let fields = |i: &AssetInput| {
            let all = build(i, TODAY).expect_err("not complete");
            all.into_iter().map(|(f, _)| f).collect::<Vec<_>>()
        };
        assert_eq!(
            fields(&AssetInput::default()),
            ["name", "kind", "day", "cost", "net", "pieces", "method"]
        );
        let mut i = typed(&couch());
        i.cost = "-1200".into();
        i.opening_value = "-5".into();
        assert_eq!(fields(&i), ["cost", "opening-value"]);
        let mut i = typed(&couch());
        i.opening_year = String::new();
        assert_eq!(fields(&i), ["opening-year"]);
    }
}
