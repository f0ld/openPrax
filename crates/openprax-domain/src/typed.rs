//! Days, times, lengths and working hours as people type them in the calendar
//! (P5-08, P5-12). What can be read in two ways is refused with both readings,
//! never guessed: „3 Uhr“ is the night or the afternoon, „10.10“ a time or a
//! day. The texts of the errors are for the user.

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};

use crate::calendar::{DAY_MINUTES, MIN_MINUTES, TimeRange, clock};
use crate::patient::search_key;

/// Monday first, as in the calendar.
pub const WEEKDAYS: [(Weekday, &str); 7] = [
    (Weekday::Monday, "Montag"),
    (Weekday::Tuesday, "Dienstag"),
    (Weekday::Wednesday, "Mittwoch"),
    (Weekday::Thursday, "Donnerstag"),
    (Weekday::Friday, "Freitag"),
    (Weekday::Saturday, "Samstag"),
    (Weekday::Sunday, "Sonntag"),
];

const MONTHS: [&str; 12] = [
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];

/// A day without a year is the next one, unless it has only just passed. From
/// this distance on (in days) it is more likely the one that has passed.
const TOO_FAR: i32 = 300;

#[must_use]
pub fn weekday_name(day: Date) -> &'static str {
    let i = day.weekday().to_monday_zero_offset();
    WEEKDAYS[usize::try_from(i).unwrap_or(0)].1
}

#[must_use]
pub fn month_name(day: Date) -> &'static str {
    MONTHS[usize::try_from(day.month() - 1).unwrap_or(0)]
}

fn short(day: Date) -> String {
    day.strftime("%d.%m.%Y").to_string()
}

/// „Donnerstag, 24. Dezember 2026“
#[must_use]
pub fn long_day(day: Date) -> String {
    format!(
        "{}, {}. {} {}",
        weekday_name(day),
        day.day(),
        month_name(day),
        day.year()
    )
}

/// Which way a day without a year is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Towards {
    /// An appointment: from today on.
    Future,
    /// Something that has happened: up to today.
    Past,
}

/// The weekday a word stands for: „mo“, „Mo.“ or „Montag“.
#[must_use]
pub fn parse_weekday(word: &str) -> Option<Weekday> {
    let word = search_key(word);
    if word == "sonnabend" {
        return Some(Weekday::Saturday);
    }
    WEEKDAYS
        .into_iter()
        .find(|(_, name)| {
            let name = search_key(name);
            word == name || word == name[..2]
        })
        .map(|(day, _)| day)
}

fn parse_month(word: &str) -> Option<i8> {
    let word = search_key(word);
    if word.len() < 3 {
        return None;
    }
    let i = MONTHS.iter().position(|m| {
        let m = search_key(m);
        // „Jan.“, „Sept.“, and „Maerz“ for a keyboard without umlauts.
        m == word || (word.len() <= 4 && m.starts_with(&word)) || (m == "marz" && word == "maerz")
    })?;
    i8::try_from(i + 1).ok()
}

/// Digits only, and few enough to be a number.
fn number(s: &str) -> Option<i16> {
    (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// Day and month with the year that is meant.
fn without_year(day: i8, month: i8, today: Date, towards: Towards) -> Result<Date, String> {
    // Eight years, because of 29 February.
    let found = (0..=8).find_map(|n| {
        let year = match towards {
            Towards::Future => today.year() + n,
            Towards::Past => today.year() - n,
        };
        Date::new(year, month, day).ok().filter(|d| match towards {
            Towards::Future => *d >= today,
            Towards::Past => *d <= today,
        })
    });
    let Some(found) = found else {
        return Err(no_such_day(day.into(), month.into()));
    };
    let distance = (found - today).get_days().abs();
    // 29 February is always far away.
    if distance > TOO_FAR && (day, month) != (29, 2) {
        return Err(format!(
            "Welches Jahr? Bitte ganz schreiben, zum Beispiel {}.",
            short(found)
        ));
    }
    Ok(found)
}

fn no_such_day(day: i16, month: i16) -> String {
    format!("Den {day}.{month}. gibt es nicht.")
}

/// Two digits are this century: nobody books appointments for 1999.
fn full_year(year: &str) -> Option<i16> {
    let n = number(year)?;
    match year.len() {
        2 => Some(2000 + n),
        4 => Some(n),
        _ => None,
    }
}

/// „12.1.“, „12.01.27“, „12.1.2027“; `None` if it does not look like a day.
/// „12.1“ counts too: whether it could be a time has to be asked before.
pub(crate) fn dotted_day(
    text: &str,
    today: Date,
    towards: Towards,
) -> Option<Result<Date, String>> {
    let mut parts = text.split('.');
    let (day, month) = (number(parts.next()?)?, number(parts.next()?)?);
    let year = parts.next().unwrap_or("");
    if parts.next().is_some() || day > 99 || month > 99 {
        return None;
    }
    let (Ok(d), Ok(m)) = (i8::try_from(day), i8::try_from(month)) else {
        return None;
    };
    if year.is_empty() {
        return Some(without_year(d, m, today, towards));
    }
    let year = full_year(year)?;
    Some(Date::new(year, m, d).map_err(|_| no_such_day(day, month)))
}

/// Whether „12.10“ is a time, a day or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dotted {
    Day,
    Time(u16),
    Either(u16),
}

pub(crate) fn time_or_day(text: &str) -> Option<Dotted> {
    let (a, b) = text.split_once('.')?;
    let (a, b, digits) = (number(a)?, number(b)?, b.len());
    let day = (1..=31).contains(&a) && (1..=12).contains(&b);
    let time = (digits == 2 && a < 24 && b < 60).then(|| a.unsigned_abs() * 60 + b.unsigned_abs());
    match (day, time) {
        (true, Some(t)) => Some(Dotted::Either(t)),
        (true, None) => Some(Dotted::Day),
        (false, Some(t)) => Some(Dotted::Time(t)),
        (false, None) => None,
    }
}

/// The next day that is this weekday. Today is not guessed: „Montag“, said on a
/// Monday, is today for some and in a week for others.
pub(crate) fn next_weekday(
    weekday: Weekday,
    today: Date,
    towards: Towards,
) -> Result<Date, String> {
    let nth = match towards {
        Towards::Future => 1,
        Towards::Past => -1,
    };
    let day = today
        .nth_weekday(nth, weekday)
        .map_err(|_| "Bitte das Datum schreiben.".to_owned())?;
    if weekday == today.weekday() {
        return Err(format!(
            "Heute ist {}. Bitte „heute“ oder „{}“ schreiben.",
            weekday_name(today),
            day.strftime("%d.%m.")
        ));
    }
    Ok(day)
}

pub(crate) fn fits_weekday(day: Date, weekday: Weekday) -> Result<Date, String> {
    if day.weekday() == weekday {
        return Ok(day);
    }
    Err(format!("Der {} ist ein {}.", short(day), weekday_name(day)))
}

/// A day in a field: „heute“, „mo“, „12.1.“, „Mo, 12.01.2027“, „12. Januar“,
/// „120127“, „2027-01-12“.
pub fn parse_day(text: &str, today: Date, towards: Towards) -> Result<Date, String> {
    let not_a_day = || {
        let example = match towards {
            Towards::Future => "12.1. oder „morgen“",
            Towards::Past => "23.12. oder „gestern“",
        };
        format!("Bitte ein Datum eingeben, zum Beispiel {example}.")
    };
    let text = text.trim();
    if text.is_empty() {
        return Err(not_a_day());
    }
    if let Some(day) = relative_day(text, today) {
        return Ok(day);
    }
    if let Some(weekday) = parse_weekday(text) {
        return next_weekday(weekday, today, towards);
    }
    // A weekday in front must fit the date.
    if let Some((first, rest)) = text.split_once([' ', ','])
        && let Some(weekday) = parse_weekday(first)
        && !rest.trim_matches([' ', ',']).is_empty()
    {
        let day = parse_day(rest.trim_matches([' ', ',']), today, towards)?;
        return fits_weekday(day, weekday);
    }
    if let Ok(day) = text.parse::<Date>()
        && text.contains('-')
    {
        return Ok(day);
    }
    let digits = text.bytes().all(|b| b.is_ascii_digit());
    if digits && matches!(text.len(), 6 | 8) {
        let dotted = format!("{}.{}.{}", &text[..2], &text[2..4], &text[4..]);
        return dotted_day(&dotted, today, towards).unwrap_or_else(|| Err(not_a_day()));
    }
    if let Some((day, rest)) = text.split_once('.')
        && let mut words = rest.split_whitespace()
        && let Some(month) = words.next().and_then(parse_month)
        && let Some(d) = number(day)
    {
        let year = words.next().unwrap_or("");
        let dotted = format!("{d}.{month}.{year}");
        if words.next().is_none() {
            return dotted_day(&dotted, today, towards).unwrap_or_else(|| Err(not_a_day()));
        }
    }
    let joined: String = text.split_whitespace().collect();
    dotted_day(&joined, today, towards).unwrap_or_else(|| Err(not_a_day()))
}

/// When something happened: a day up to today, and the time if it is known:
/// „Freitag“, „23.12.“, „23.12.2026 14:30“, „gestern um 9 Uhr“.
pub fn parse_past(text: &str, today: Date) -> Result<(Date, Option<u16>), String> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let with_unit;
    if let [.., hour, unit] = words[..]
        && unit.eq_ignore_ascii_case("uhr")
    {
        with_unit = format!("{hour}uhr");
        words.truncate(words.len() - 2);
        words.push(&with_unit);
    }
    let time = match words[..] {
        [_, .., last] => clear_time(last).transpose()?,
        _ => None,
    };
    if time.is_some() {
        words.pop();
        if words.len() > 1 && words.last().is_some_and(|w| w.eq_ignore_ascii_case("um")) {
            words.pop();
        }
    }
    if time.is_some_and(|t| t >= DAY_MINUTES) {
        return Err("Bitte eine Uhrzeit bis 23:59 eingeben.".into());
    }
    let day = words.join(" ");
    let day = parse_day(day.trim_end_matches(','), today, Towards::Past)?;
    if day > today {
        return Err(format!("Der {} liegt in der Zukunft.", short(day)));
    }
    Ok((day, time))
}

/// „heute“, „morgen“, „übermorgen“, „gestern“, „vorgestern“.
pub(crate) fn relative_day(word: &str, today: Date) -> Option<Date> {
    let days = match search_key(word).as_str() {
        "vorgestern" => -2,
        "gestern" => -1,
        "heute" => 0,
        "morgen" => 1,
        "ubermorgen" | "uebermorgen" => 2,
        _ => return None,
    };
    today.checked_add(days.days()).ok()
}

/// A day with its month as a word, for the quick line: „12.“ and „Januar“.
pub(crate) fn day_and_month(
    day: &str,
    month: &str,
    today: Date,
    towards: Towards,
) -> Option<Result<Date, String>> {
    let day = number(day.strip_suffix('.')?)?;
    let month = parse_month(month)?;
    dotted_day(&format!("{day}.{month}."), today, towards)
}

/// An hour written without a zero in front, that may be meant twelve hours
/// later. From seven on the day has begun, and nobody asks.
fn in_the_night(hour: u16, minute: u16, digits: usize) -> Result<u16, String> {
    let time = hour * 60 + minute;
    if digits < 2 && (1..7).contains(&hour) {
        return Err(format!(
            "Bitte {} oder {} schreiben.",
            clock(time),
            clock(time + DAY_MINUTES / 2)
        ));
    }
    Ok(time)
}

/// A time that cannot be anything else: „14:30“, „14h“, „14uhr“. `None` if it is
/// not one.
pub(crate) fn clear_time(text: &str) -> Option<Result<u16, String>> {
    let text = text.to_lowercase();
    if let Some((h, m)) = text.trim_end_matches("uhr").split_once(':') {
        let (hour, minute) = (number(h)?, number(m)?);
        if h.len() > 2 || m.len() != 2 {
            return None;
        }
        return Some(checked_time(hour, minute, h.len()));
    }
    let hour = text
        .strip_suffix("uhr")
        .or_else(|| text.strip_suffix('h'))?;
    if hour.len() > 2 {
        return None;
    }
    Some(checked_time(number(hour)?, 0, hour.len()))
}

fn checked_time(hour: i16, minute: i16, digits: usize) -> Result<u16, String> {
    match (u16::try_from(hour), u16::try_from(minute)) {
        (Ok(h), Ok(m)) if h < 24 && m < 60 => in_the_night(h, m, digits),
        (Ok(24), Ok(0)) => Ok(DAY_MINUTES),
        _ => Err(format!("{hour}:{minute:02} ist keine Uhrzeit.")),
    }
}

/// A full hour in digits.
pub(crate) fn hour(text: &str) -> Option<Result<u16, String>> {
    let n = number(text).filter(|n| text.len() <= 2 && *n <= 24)?;
    Some(checked_time(n, 0, text.len()))
}

/// Hours and minutes without anything between: „1430“, „930“.
pub(crate) fn joined_time(text: &str) -> Option<u16> {
    if !(3..=4).contains(&text.len()) {
        return None;
    }
    let n = number(text)?.unsigned_abs();
    let (h, m) = (n / 100, n % 100);
    (h < 24 && m < 60 && (text.len() == 4 || h >= 7)).then_some(h * 60 + m)
}

/// A time in a field: „14:30“, „14.30“, „1430“, „14“, „14 Uhr“, „14 Uhr 30“.
/// Midnight at the end of a day is „24:00“.
pub fn parse_clock(text: &str) -> Result<u16, String> {
    let not_a_time = || "Bitte eine Uhrzeit eingeben, zum Beispiel 14:30.".to_owned();
    let text = text.trim().to_lowercase();
    let text = text.strip_prefix("um ").unwrap_or(&text);
    let mut joined: String = text.split_whitespace().collect();
    if let Some((h, m)) = joined.split_once("uhr")
        && !m.is_empty()
    {
        joined = format!("{h}:{m:0>2}");
    }
    if let Some(time) = clear_time(&joined).or_else(|| hour(&joined)) {
        return time;
    }
    // In a field for times „10.10“ is one.
    let dotted = joined.trim_end_matches("uhr").replacen('.', ":", 1);
    if let Some(time) = clear_time(&dotted) {
        return time;
    }
    joined_time(&joined).ok_or_else(not_a_time)
}

/// A length: „60“, „60 min“, „90'“, „1,5 Std“, „1 h“, „1:30“.
pub fn parse_length(text: &str) -> Result<u16, String> {
    let error = || {
        format!("Bitte die Dauer in Minuten eingeben, mindestens {MIN_MINUTES}, zum Beispiel 45.")
    };
    let joined: String = text.split_whitespace().collect::<String>().to_lowercase();
    let minutes = number(&joined)
        .map(i16::unsigned_abs)
        .or_else(|| length_with_unit(&joined))
        .or_else(|| {
            let (h, m) = joined.split_once(':')?;
            let (h, m) = (number(h)?.unsigned_abs(), number(m)?.unsigned_abs());
            (h < 24 && m < 60).then(|| h * 60 + m)
        });
    minutes
        .filter(|m| (MIN_MINUTES..=DAY_MINUTES).contains(m))
        .ok_or_else(error)
}

/// „60min“, „1h“, „1,5std“; `None` without a unit.
pub(crate) fn length_with_unit(text: &str) -> Option<u16> {
    let ends = |units: &[&str]| units.iter().find_map(|u| text.strip_suffix(u));
    if let Some(n) = ends(&["minuten", "min.", "min", "'"]) {
        return number(n).map(i16::unsigned_abs);
    }
    let hours = ends(&["stunden", "stunde", "std.", "std", "h"])?;
    let (whole, part) = hours.split_once(',').unwrap_or((hours, ""));
    let whole = number(whole)?.unsigned_abs();
    let part = match part {
        "" | "0" => 0,
        "25" => 15,
        "5" | "50" => 30,
        "75" => 45,
        _ => return None,
    };
    (whole <= 24).then(|| whole * 60 + part)
}

/// The working hours of one day: „9-12, 14-18:30“. Nothing, „-“ or „frei“ is a
/// day without work.
pub fn parse_hours(text: &str) -> Result<Vec<TimeRange>, String> {
    let error = || "Bitte Zeiten eingeben wie „9-12, 14-18“.".to_owned();
    let text = text.trim().to_lowercase().replace(['–', '—'], "-");
    if matches!(text.as_str(), "" | "-" | "frei" | "zu" | "geschlossen") {
        return Ok(Vec::new());
    }
    let text = text
        .replace("bis", "-")
        .replace("uhr", " ")
        .replace("und", ",")
        .replace(['/', ';', '+'], ",");
    let mut out: Vec<TimeRange> = Vec::new();
    for part in text.split(',') {
        let (from, to) = part.split_once('-').ok_or_else(error)?;
        let (from, to) = (parse_clock(from)?, parse_clock(to)?);
        let range = TimeRange::new(from, to)
            .ok_or_else(|| format!("{} liegt nicht vor {}.", clock(from), clock(to)))?;
        if out.iter().any(|r| r.overlaps(range)) {
            return Err("Diese Zeiten überschneiden sich.".into());
        }
        out.push(range);
    }
    out.sort_unstable();
    Ok(out)
}

/// The same as [`parse_hours`] reads it: „09:00–12:00, 14:00–18:30“.
#[must_use]
pub fn format_hours(hours: &[TimeRange]) -> String {
    let parts: Vec<String> = hours
        .iter()
        .map(|t| format!("{}–{}", clock(t.start()), clock(t.end())))
        .collect();
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    /// A Thursday.
    const TODAY: Date = date(2026, 12, 24);

    fn ahead(text: &str) -> Result<Date, String> {
        parse_day(text, TODAY, Towards::Future)
    }

    #[test]
    fn days_as_people_write_them() {
        for (text, day) in [
            ("heute", TODAY),
            ("Morgen", date(2026, 12, 25)),
            ("übermorgen", date(2026, 12, 26)),
            ("uebermorgen", date(2026, 12, 26)),
            ("mo", date(2026, 12, 28)),
            ("Mi.", date(2026, 12, 30)),
            ("sonnabend", date(2026, 12, 26)),
            ("12.1.", date(2027, 1, 12)),
            ("12.1", date(2027, 1, 12)),
            ("12. 1.", date(2027, 1, 12)),
            ("12.01.27", date(2027, 1, 12)),
            (" 12.1.2027 ", date(2027, 1, 12)),
            ("120127", date(2027, 1, 12)),
            ("12012027", date(2027, 1, 12)),
            ("2027-01-12", date(2027, 1, 12)),
            ("12. Januar", date(2027, 1, 12)),
            ("12. jan 2028", date(2028, 1, 12)),
            ("3. März", date(2027, 3, 3)),
            ("3. maerz", date(2027, 3, 3)),
            ("Di, 12.01.2027", date(2027, 1, 12)),
            ("di 12.1.", date(2027, 1, 12)),
            ("24.12.", TODAY),
            ("29.2.", date(2028, 2, 29)),
        ] {
            assert_eq!(ahead(text), Ok(day), "{text}");
        }
    }

    #[test]
    fn an_ambiguous_day_is_not_guessed() {
        // Said on a Thursday.
        let e = ahead("do").unwrap_err();
        assert_eq!(
            e,
            "Heute ist Donnerstag. Bitte „heute“ oder „31.12.“ schreiben."
        );
        // Yesterday, or in a year?
        let e = ahead("23.12.").unwrap_err();
        assert!(e.contains("23.12.2027"), "{e}");
        // The weekday does not fit.
        let e = ahead("Mo 12.1.").unwrap_err();
        assert_eq!(e, "Der 12.01.2027 ist ein Dienstag.");
        for text in [
            "",
            "31.2.",
            "31.02.2027",
            "müller",
            "12",
            "1.13.",
            "0.1.",
            "mo di",
            "12.1.1",
        ] {
            assert!(ahead(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_message_came_in_the_past() {
        let back = |text| parse_day(text, TODAY, Towards::Past);
        assert_eq!(back("23.12."), Ok(date(2026, 12, 23)));
        assert_eq!(back("gestern"), Ok(date(2026, 12, 23)));
        assert_eq!(back("mo"), Ok(date(2026, 12, 21)));
        assert_eq!(back("24.12."), Ok(TODAY));
        assert!(back("26.12.").is_err(), "last year's is far away");
    }

    /// Documented later: the day before, after the weekend, any time.
    #[test]
    fn a_treatment_was_on_some_day_and_maybe_at_some_time() {
        let past = |text| parse_past(text, TODAY);
        for (text, day, time) in [
            ("gestern", 23, None),
            ("Vorgestern", 22, None),
            ("so", 20, None),
            ("Fr, 18.12.", 18, None),
            ("23.12.2026 14:30", 23, Some(870)),
            ("23.12., 14:30 Uhr", 23, Some(870)),
            ("gestern um 9:15", 23, Some(555)),
            ("gestern 09 uhr", 23, Some(540)),
            ("18. Dezember 16h", 18, Some(960)),
            ("heute", 24, None),
        ] {
            assert_eq!(past(text), Ok((date(2026, 12, day), time)), "{text}");
        }
        assert_eq!(past("24.12.2020"), Ok((date(2020, 12, 24), None)));
        for (text, message) in [
            ("morgen", "Der 25.12.2026 liegt in der Zukunft."),
            ("1.1.2027", "Der 01.01.2027 liegt in der Zukunft."),
            ("gestern 24:00", "bis 23:59"),
            ("gestern 3 Uhr", "03:00 oder 15:00"),
            ("14:30", "Datum"),
            ("um 14:30", "Datum"),
            ("", "„gestern“"),
            ("31.11.", "gibt es nicht"),
            ("Mo 23.12.", "Mittwoch"),
        ] {
            let e = past(text).unwrap_err();
            assert!(e.contains(message), "{text}: {e}");
        }
    }

    #[test]
    fn times_as_people_write_them() {
        for (text, time) in [
            ("14:30", 870),
            ("14.30", 870),
            ("10.10", 610),
            ("1430", 870),
            ("930", 570),
            ("14", 840),
            ("9", 540),
            ("14 Uhr", 840),
            ("14uhr", 840),
            ("14 h", 840),
            ("14 Uhr 30", 870),
            ("14.30 Uhr", 870),
            ("14:30 uhr", 870),
            ("um 8", 480),
            ("03:30", 210),
            ("0:15", 15),
            ("24:00", DAY_MINUTES),
        ] {
            assert_eq!(parse_clock(text), Ok(time), "{text}");
        }
        assert_eq!(
            parse_clock("3").unwrap_err(),
            "Bitte 03:00 oder 15:00 schreiben."
        );
        assert_eq!(
            parse_clock("3:30 Uhr").unwrap_err(),
            "Bitte 03:30 oder 15:30 schreiben."
        );
        for text in [
            "", "25", "24:15", "14:60", "14:3", "halb 3", "1:2:3", "x", "230",
        ] {
            assert!(parse_clock(text).is_err(), "{text}");
        }
    }

    #[test]
    fn lengths_as_people_write_them() {
        for (text, minutes) in [
            ("60", 60),
            ("45 min", 45),
            ("90'", 90),
            ("1 h", 60),
            ("1,5 Std", 90),
            ("2 Stunden", 120),
            ("1:15", 75),
        ] {
            assert_eq!(parse_length(text), Ok(minutes), "{text}");
        }
        for text in [
            "",
            "0",
            "4",
            "-60",
            "1,33 h",
            "2000",
            "eine Stunde",
            "1100:00",
        ] {
            assert!(parse_length(text).is_err(), "{text}");
        }
    }

    #[test]
    fn hours_as_people_write_them() {
        let range = |a: u16, b: u16| TimeRange::new(a * 60, b * 60).unwrap();
        let day = vec![range(9, 12), range(14, 18)];
        for text in [
            "9-12, 14-18",
            "14–18, 9–12",
            "9 bis 12 und 14 bis 18 Uhr",
            "09:00-12:00/14:00-18:00",
            "09:00–12:00, 14:00–18:00",
        ] {
            assert_eq!(parse_hours(text), Ok(day.clone()), "{text}");
        }
        for text in ["", " - ", "frei", "geschlossen"] {
            assert_eq!(parse_hours(text), Ok(vec![]), "{text}");
        }
        for text in ["9", "9-", "12-9", "9-12, 11-14", "9-3", "x-y", "9-12-14"] {
            assert!(parse_hours(text).is_err(), "{text}");
        }
    }

    proptest! {
        /// Whatever the calendar shows in a field can be read again.
        #[test]
        fn what_is_shown_can_be_typed(days in -400i32..800, start in 0u16..1435, len in 5u16..600) {
            let day = TODAY.saturating_add(days.days());
            prop_assert_eq!(ahead(&short(day)), Ok(day));
            prop_assert_eq!(ahead(&format!("{}, {}", weekday_name(day), short(day))), Ok(day));
            prop_assert_eq!(parse_clock(&clock(start)), Ok(start));
            prop_assert_eq!(parse_length(&len.to_string()), Ok(len));
            if let Some(t) = TimeRange::lasting(start, len) {
                prop_assert_eq!(parse_hours(&format_hours(&[t])), Ok(vec![t]));
            }
        }

        #[test]
        fn never_panics(text in "\\PC{0,24}", digits in "[0-9.:, -]{0,14}") {
            for t in [&text, &digits] {
                let _ = ahead(t);
                let _ = parse_day(t, TODAY, Towards::Past);
                let _ = parse_past(t, TODAY);
                let _ = parse_clock(t);
                let _ = parse_length(t);
                let _ = parse_hours(t);
            }
        }
    }
}
