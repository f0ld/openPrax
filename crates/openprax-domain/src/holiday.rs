//! Public holidays of the 16 German states (P5-03, REQ-CAL-6), computed
//! without network access.
//!
//! The rules were compared with the holiday acts of the states on 2026-12-24,
//! some of them only in a copy. The act stands next to each table; full links
//! and where sources disagree are in `docs/holidays.md`. The acts change: look
//! through them before every release (docs/assumptions.md, A-36).

use jiff::ToSpan;
use jiff::civil::{Date, Weekday, date};

/// The first year the table is checked for. Older years give no holidays at
/// all, because a list with gaps would look complete.
pub const FIRST_YEAR: i16 = 2017;

/// A German state (Bundesland).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    BadenWuerttemberg,
    Bayern,
    Berlin,
    Brandenburg,
    Bremen,
    Hamburg,
    Hessen,
    MecklenburgVorpommern,
    Niedersachsen,
    NordrheinWestfalen,
    RheinlandPfalz,
    Saarland,
    Sachsen,
    SachsenAnhalt,
    SchleswigHolstein,
    Thueringen,
}

impl State {
    /// Sorted by name, for a list to choose from.
    pub const ALL: [State; 16] = [
        State::BadenWuerttemberg,
        State::Bayern,
        State::Berlin,
        State::Brandenburg,
        State::Bremen,
        State::Hamburg,
        State::Hessen,
        State::MecklenburgVorpommern,
        State::Niedersachsen,
        State::NordrheinWestfalen,
        State::RheinlandPfalz,
        State::Saarland,
        State::Sachsen,
        State::SachsenAnhalt,
        State::SchleswigHolstein,
        State::Thueringen,
    ];

    /// The code of ISO 3166-2 without „DE-“.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            State::BadenWuerttemberg => "BW",
            State::Bayern => "BY",
            State::Berlin => "BE",
            State::Brandenburg => "BB",
            State::Bremen => "HB",
            State::Hamburg => "HH",
            State::Hessen => "HE",
            State::MecklenburgVorpommern => "MV",
            State::Niedersachsen => "NI",
            State::NordrheinWestfalen => "NW",
            State::RheinlandPfalz => "RP",
            State::Saarland => "SL",
            State::Sachsen => "SN",
            State::SachsenAnhalt => "ST",
            State::SchleswigHolstein => "SH",
            State::Thueringen => "TH",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<State> {
        Self::ALL.into_iter().find(|s| s.code() == code)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            State::BadenWuerttemberg => "Baden-Württemberg",
            State::Bayern => "Bayern",
            State::Berlin => "Berlin",
            State::Brandenburg => "Brandenburg",
            State::Bremen => "Bremen",
            State::Hamburg => "Hamburg",
            State::Hessen => "Hessen",
            State::MecklenburgVorpommern => "Mecklenburg-Vorpommern",
            State::Niedersachsen => "Niedersachsen",
            State::NordrheinWestfalen => "Nordrhein-Westfalen",
            State::RheinlandPfalz => "Rheinland-Pfalz",
            State::Saarland => "Saarland",
            State::Sachsen => "Sachsen",
            State::SachsenAnhalt => "Sachsen-Anhalt",
            State::SchleswigHolstein => "Schleswig-Holstein",
            State::Thueringen => "Thüringen",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holiday {
    pub day: Date,
    pub name: &'static str,
    /// `false` if the day is a holiday only in some municipalities of the
    /// state. The practice has to say whether it is in one of them, day by day:
    /// Bavaria has two such days, and they do not hold in the same places.
    pub everywhere: bool,
}

/// The holidays of a year, sorted by day. Empty before [`FIRST_YEAR`].
///
/// Two holidays on one day stay two entries, because each has its own name and
/// its own reach (Christi Himmelfahrt on 1 May, next in 2160). Later years
/// follow the law as it stands today.
#[must_use]
pub fn holidays(state: State, year: i16) -> Vec<Holiday> {
    if !(FIRST_YEAR..=Date::MAX.year()).contains(&year) {
        return Vec::new();
    }
    let easter = easter_sunday(year);
    let mut found: Vec<Holiday> = IN_EVERY_STATE
        .iter()
        .chain(rules_of(state))
        .filter(|rule| (rule.first..=rule.last).contains(&year))
        .map(|rule| Holiday {
            day: rule.when.in_year(year, easter),
            name: rule.name,
            everywhere: rule.everywhere,
        })
        .collect();
    found.sort_by_key(|h| h.day);
    found
}

#[derive(Debug, Clone, Copy)]
enum When {
    Fixed(i8, i8),
    /// Days after Easter Sunday.
    Easter(i64),
    /// The Wednesday before 23 November.
    PenanceDay,
}

impl When {
    fn in_year(self, year: i16, easter: Date) -> Date {
        match self {
            When::Fixed(month, day) => date(year, month, day),
            When::Easter(days) => easter + days.days(),
            When::PenanceDay => {
                let last = date(year, 11, 22);
                last - i64::from(last.weekday().since(Weekday::Wednesday)).days()
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Rule {
    name: &'static str,
    when: When,
    /// First and last year in which the day is a holiday.
    first: i16,
    last: i16,
    everywhere: bool,
}

impl Rule {
    const fn new(name: &'static str, when: When) -> Self {
        Rule {
            name,
            when,
            first: FIRST_YEAR,
            last: i16::MAX,
            everywhere: true,
        }
    }

    const fn since(self, year: i16) -> Self {
        Rule {
            first: year,
            ..self
        }
    }

    const fn only_in(self, year: i16) -> Self {
        Rule {
            first: year,
            last: year,
            ..self
        }
    }

    const fn in_some_places(self) -> Self {
        Rule {
            everywhere: false,
            ..self
        }
    }
}

/// In the act of every state; only 3 October comes from federal law (Art. 2
/// Abs. 2 Einigungsvertrag), and the act of Baden-Württemberg leaves it out.
const IN_EVERY_STATE: &[Rule] = &[
    Rule::new("Neujahr", When::Fixed(1, 1)),
    Rule::new("Karfreitag", When::Easter(-2)),
    Rule::new("Ostermontag", When::Easter(1)),
    Rule::new("Tag der Arbeit", When::Fixed(5, 1)),
    Rule::new("Christi Himmelfahrt", When::Easter(39)),
    Rule::new("Pfingstmontag", When::Easter(50)),
    Rule::new("Tag der Deutschen Einheit", When::Fixed(10, 3)),
    Rule::new("Erster Weihnachtstag", When::Fixed(12, 25)),
    Rule::new("Zweiter Weihnachtstag", When::Fixed(12, 26)),
];

const EPIPHANY: Rule = Rule::new("Heilige Drei Könige", When::Fixed(1, 6));
const WOMENS_DAY: Rule = Rule::new("Internationaler Frauentag", When::Fixed(3, 8));
const EASTER_SUNDAY: Rule = Rule::new("Ostersonntag", When::Easter(0));
const LIBERATION: Rule = Rule::new("Tag der Befreiung", When::Fixed(5, 8));
const WHIT_SUNDAY: Rule = Rule::new("Pfingstsonntag", When::Easter(49));
const UPRISING: Rule = Rule::new("75. Jahrestag des 17. Juni 1953", When::Fixed(6, 17));
const CORPUS_CHRISTI: Rule = Rule::new("Fronleichnam", When::Easter(60));
const PEACE_FESTIVAL: Rule = Rule::new("Augsburger Friedensfest", When::Fixed(8, 8));
const ASSUMPTION: Rule = Rule::new("Mariä Himmelfahrt", When::Fixed(8, 15));
const CHILDRENS_DAY: Rule = Rule::new("Weltkindertag", When::Fixed(9, 20));
/// In 2017, 500 years after the Reformation, a holiday in all states once. In
/// Bremen, Hamburg, Niedersachsen and Schleswig-Holstein it stayed from 2018
/// on, so for them the rule has no gap.
const REFORMATION: Rule = Rule::new("Reformationstag", When::Fixed(10, 31));
const ALL_SAINTS: Rule = Rule::new("Allerheiligen", When::Fixed(11, 1));
const PENANCE_DAY: Rule = Rule::new("Buß- und Bettag", When::PenanceDay);

/// What a state has beyond [`IN_EVERY_STATE`]. All read on 2026-12-24; „copy“
/// means that the act could not be read on an official page.
const fn rules_of(state: State) -> &'static [Rule] {
    match state {
        State::BadenWuerttemberg => BADEN_WUERTTEMBERG,
        State::Bayern => BAYERN,
        State::Berlin => BERLIN,
        State::Brandenburg => BRANDENBURG,
        State::Hessen => HESSEN,
        State::MecklenburgVorpommern => MECKLENBURG_VORPOMMERN,
        State::NordrheinWestfalen => NORDRHEIN_WESTFALEN,
        State::RheinlandPfalz => RHEINLAND_PFALZ,
        State::Saarland => SAARLAND,
        State::Sachsen => SACHSEN,
        State::SachsenAnhalt => SACHSEN_ANHALT,
        State::Thueringen => THUERINGEN,
        State::Bremen | State::Hamburg | State::Niedersachsen | State::SchleswigHolstein => NORTH,
    }
}

// FTG § 1 (copy); im.baden-wuerttemberg.de/de/service/feiertage
const BADEN_WUERTTEMBERG: &[Rule] = &[
    EPIPHANY,
    CORPUS_CHRISTI,
    REFORMATION.only_in(2017),
    ALL_SAINTS,
];

// FTG Art. 1; gesetze-bayern.de/Content/Document/BayFTG-1
const BAYERN: &[Rule] = &[
    EPIPHANY,
    CORPUS_CHRISTI,
    // Only in the city of Augsburg (Abs. 2).
    PEACE_FESTIVAL.in_some_places(),
    // Where more Catholics than Protestants live (Abs. 1 Nr. 2, Abs. 3).
    ASSUMPTION.in_some_places(),
    REFORMATION.only_in(2017),
    ALL_SAINTS,
];

// Gesetz über die Sonn- und Feiertage § 1 (copy); GVBl. 2015 S. 378,
// 2019 S. 22, 2024 S. 460, all at pardok.parlament-berlin.de
const BERLIN: &[Rule] = &[
    WOMENS_DAY.since(2019),
    LIBERATION.only_in(2020),
    LIBERATION.only_in(2025),
    UPRISING.only_in(2028),
    REFORMATION.only_in(2017),
];

// FTG § 2 Abs. 1; bravors.brandenburg.de/gesetze/ftg_2015
const BRANDENBURG: &[Rule] = &[EASTER_SUNDAY, WHIT_SUNDAY, REFORMATION];

// HFeiertagsG § 1 Abs. 1 (copy); lexaris.de/book/version/documentflat/head/1324552
// The act makes every Sunday a holiday; § 9 names these two.
const HESSEN: &[Rule] = &[
    EASTER_SUNDAY,
    WHIT_SUNDAY,
    CORPUS_CHRISTI,
    REFORMATION.only_in(2017),
];

// FTG M-V § 2 Abs. 1. Not verified: the full list was not found, only the
// change of 2022; dokumentation.landtag-mv.de/parldok/dokument/53736
const MECKLENBURG_VORPOMMERN: &[Rule] = &[WOMENS_DAY.since(2023), REFORMATION];

// Bremen: Gesetz über die Sonn-, Gedenk- und Feiertage § 2; transparenz.bremen.de
// Hamburg: Feiertagsgesetz § 1 (copy); HmbGVBl. 2018 Nr. 9, luewu.de/gvbl
// Niedersachsen: NFeiertagsG § 2; voris.wolterskluwer-online.de
// Schleswig-Holstein: SFTG § 2 (copy); gesetze.co/SH/SFTG/2
const NORTH: &[Rule] = &[REFORMATION];

// Feiertagsgesetz NW § 2; recht.nrw.de, and for 2017 GV. NRW. 2015 S. 496
const NORDRHEIN_WESTFALEN: &[Rule] = &[CORPUS_CHRISTI, REFORMATION.only_in(2017), ALL_SAINTS];

// LFtG § 2 (copy); gesetze.co/RP/LFtG/2
const RHEINLAND_PFALZ: &[Rule] = &[CORPUS_CHRISTI, REFORMATION.only_in(2017), ALL_SAINTS];

// SFG § 2 (copy); gesetze.co/SL/SFG/2
const SAARLAND: &[Rule] = &[
    CORPUS_CHRISTI,
    ASSUMPTION,
    REFORMATION.only_in(2017),
    ALL_SAINTS,
];

// SächsSFG § 1 Abs. 1; revosax.sachsen.de/vorschrift/3997-SaechsSFG
const SACHSEN: &[Rule] = &[
    // Only in the places named in the FronleichnamsVO.
    CORPUS_CHRISTI.in_some_places(),
    REFORMATION,
    PENANCE_DAY,
];

// FeiertG LSA § 2 (copy); kirchenrecht-ekm.de/pdf/9628.pdf
const SACHSEN_ANHALT: &[Rule] = &[EPIPHANY, REFORMATION];

// ThürFGtG § 2 (copy); kirchenrecht-ekm.de/pdf/9627.pdf
const THUERINGEN: &[Rule] = &[
    // Where it was a holiday in 1994, mainly in the Eichsfeld (§ 10 Abs. 1).
    CORPUS_CHRISTI.in_some_places(),
    CHILDRENS_DAY.since(2019),
    REFORMATION,
];

/// Easter Sunday in the Gregorian calendar, by the method published in
/// „Nature“ in 1876.
fn easter_sunday(year: i16) -> Date {
    let y = i32::from(year);
    let golden = y % 19;
    let (century, in_century) = (y / 100, y % 100);
    // The age of the moon, corrected for the leap days left out and for the
    // drift of the lunar cycle.
    let drift = (century - (century + 8) / 25 + 1) / 3;
    let moon = (19 * golden + century - century / 4 - drift + 15) % 30;
    let sunday = (32 + 2 * (century % 4) + 2 * (in_century / 4) - moon - in_century % 4) % 7;
    // The church never allows 26 April, and 25 April only early in the lunar
    // cycle: then Easter is a week before.
    let late = (golden + 11 * moon + 22 * sunday) / 451;
    let days = moon + sunday - 7 * late;
    date(year, 3, 22) + i64::from(days).days()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authority::AUTHORITIES;

    const YEARS: std::ops::RangeInclusive<i16> = 2024..=2030;

    /// Movable days of [`YEARS`]: Karfreitag, Ostersonntag, Ostermontag,
    /// Christi Himmelfahrt, Pfingstsonntag, Pfingstmontag, Fronleichnam, Buß-
    /// und Bettag. 2027 to 2029 from the DGB, the others compared with a second
    /// program (`docs/holidays.md`).
    #[rustfmt::skip]
    const MOVABLE: [[(i8, i8); 8]; 7] = [
        [(3, 29), (3, 31), (4, 1), (5, 9), (5, 19), (5, 20), (5, 30), (11, 20)],
        [(4, 18), (4, 20), (4, 21), (5, 29), (6, 8), (6, 9), (6, 19), (11, 19)],
        [(4, 3), (4, 5), (4, 6), (5, 14), (5, 24), (5, 25), (6, 4), (11, 18)],
        [(3, 26), (3, 28), (3, 29), (5, 6), (5, 16), (5, 17), (5, 27), (11, 17)],
        [(4, 14), (4, 16), (4, 17), (5, 25), (6, 4), (6, 5), (6, 15), (11, 22)],
        [(3, 30), (4, 1), (4, 2), (5, 10), (5, 20), (5, 21), (5, 31), (11, 21)],
        [(4, 19), (4, 21), (4, 22), (5, 30), (6, 9), (6, 10), (6, 20), (11, 20)],
    ];

    enum Published {
        On(i8, i8),
        /// Column of [`MOVABLE`].
        Column(usize),
        OnceOn(i16, i8, i8),
    }

    const ALL_STATES: &str = "BW BY BE BB HB HH HE MV NI NW RP SL SN ST SH TH";

    /// `(holiday, when, in the whole state, in some places)`, by holiday and
    /// not by state, from the overviews of the city of Hamburg and of the DGB
    /// (`docs/holidays.md`). They name the two Sundays only for Brandenburg;
    /// for Hessen they follow from its act.
    #[rustfmt::skip]
    const PUBLISHED: [(&str, Published, &str, &str); 23] = [
        ("Neujahr", Published::On(1, 1), ALL_STATES, ""),
        ("Heilige Drei Könige", Published::On(1, 6), "BW BY ST", ""),
        ("Internationaler Frauentag", Published::On(3, 8), "BE MV", ""),
        ("Karfreitag", Published::Column(0), ALL_STATES, ""),
        ("Ostersonntag", Published::Column(1), "BB HE", ""),
        ("Ostermontag", Published::Column(2), ALL_STATES, ""),
        ("Tag der Arbeit", Published::On(5, 1), ALL_STATES, ""),
        ("Tag der Befreiung", Published::OnceOn(2025, 5, 8), "BE", ""),
        ("Christi Himmelfahrt", Published::Column(3), ALL_STATES, ""),
        ("Pfingstsonntag", Published::Column(4), "BB HE", ""),
        ("Pfingstmontag", Published::Column(5), ALL_STATES, ""),
        ("75. Jahrestag des 17. Juni 1953", Published::OnceOn(2028, 6, 17), "BE", ""),
        ("Fronleichnam", Published::Column(6), "BW BY HE NW RP SL", "SN TH"),
        ("Augsburger Friedensfest", Published::On(8, 8), "", "BY"),
        ("Mariä Himmelfahrt", Published::On(8, 15), "SL", "BY"),
        ("Weltkindertag", Published::On(9, 20), "TH", ""),
        ("Tag der Deutschen Einheit", Published::On(10, 3), ALL_STATES, ""),
        ("Reformationstag", Published::On(10, 31), "BB HB HH MV NI SN ST SH TH", ""),
        ("Allerheiligen", Published::On(11, 1), "BW BY NW RP SL", ""),
        ("Buß- und Bettag", Published::Column(7), "SN", ""),
        ("Erster Weihnachtstag", Published::On(12, 25), ALL_STATES, ""),
        ("Zweiter Weihnachtstag", Published::On(12, 26), ALL_STATES, ""),
        ("Reformationstag", Published::OnceOn(2017, 10, 31), ALL_STATES, ""),
    ];

    fn published(state: State, year: i16) -> Vec<Holiday> {
        let row = usize::try_from(year - YEARS.start()).unwrap();
        let mut list = Vec::new();
        for (name, when, whole, places) in &PUBLISHED {
            let (month, day) = match *when {
                Published::On(month, day) => (month, day),
                Published::Column(column) => MOVABLE[row][column],
                Published::OnceOn(only, month, day) if only == year => (month, day),
                Published::OnceOn(..) => continue,
            };
            let listed = |states: &str| states.split(' ').any(|code| code == state.code());
            if listed(whole) || listed(places) {
                list.push(Holiday {
                    day: date(year, month, day),
                    name,
                    everywhere: listed(whole),
                });
            }
        }
        list.sort_by_key(|h| h.day);
        list
    }

    fn has(state: State, day: Date) -> bool {
        holidays(state, day.year()).iter().any(|h| h.day == day)
    }

    fn states_with(day: Date) -> String {
        let with: Vec<_> = State::ALL.into_iter().filter(|s| has(*s, day)).collect();
        with.iter().map(|s| s.code()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn req_cal_6_all_states_match_the_published_lists() {
        for year in YEARS {
            for state in State::ALL {
                let (ours, theirs) = (holidays(state, year), published(state, year));
                assert_eq!(ours, theirs, "{} {year}", state.name());
            }
        }
    }

    #[test]
    fn number_of_holidays() {
        // Without days that hold only in some places.
        let count = |state, year| {
            let list = holidays(state, year);
            list.iter().filter(|h| h.everywhere).count()
        };
        let expected = [
            12, 12, 10, 12, 10, 10, 12, 11, 10, 11, 11, 12, 11, 11, 10, 11,
        ];
        for (state, expected) in State::ALL.into_iter().zip(expected) {
            assert_eq!(count(state, 2026), expected, "{}", state.name());
        }
    }

    #[test]
    fn rules_begin_in_their_year() {
        assert_eq!(states_with(date(2018, 3, 8)), "");
        assert_eq!(states_with(date(2019, 3, 8)), "BE");
        assert_eq!(states_with(date(2022, 3, 8)), "BE");
        assert_eq!(states_with(date(2023, 3, 8)), "BE MV");
        assert_eq!(states_with(date(2018, 9, 20)), "");
        assert_eq!(states_with(date(2019, 9, 20)), "TH");
        let reformation = "BB HB HH MV NI SN ST SH TH";
        assert_eq!(states_with(date(2018, 10, 31)), reformation);
        assert_eq!(states_with(date(2020, 10, 31)), reformation);
    }

    #[test]
    fn holidays_that_happened_once() {
        assert_eq!(states_with(date(2017, 10, 31)), ALL_STATES);
        // Only one entry where the day is a holiday every year.
        for state in State::ALL {
            let list = holidays(state, 2017);
            let named = list.iter().filter(|h| h.name == "Reformationstag");
            assert_eq!(named.count(), 1, "{}", state.name());
        }
        for (year, states) in [
            (2019, ""),
            (2020, "BE"),
            (2021, ""),
            (2025, "BE"),
            (2026, ""),
        ] {
            assert_eq!(states_with(date(year, 5, 8)), states, "{year}");
        }
        for (year, states) in [(2027, ""), (2028, "BE"), (2029, "")] {
            assert_eq!(states_with(date(year, 6, 17)), states, "{year}");
        }
    }

    #[test]
    fn some_days_hold_only_in_some_places() {
        let local = |state| -> Vec<&str> {
            let list = holidays(state, 2026);
            let local = list.iter().filter(|h| !h.everywhere);
            local.map(|h| h.name).collect()
        };
        for state in State::ALL {
            let expected: &[&str] = match state {
                State::Bayern => &["Augsburger Friedensfest", "Mariä Himmelfahrt"],
                State::Sachsen | State::Thueringen => &["Fronleichnam"],
                _ => &[],
            };
            assert_eq!(local(state), expected, "{}", state.name());
        }
    }

    #[test]
    fn sorted_without_repetition() {
        for state in State::ALL {
            for year in FIRST_YEAR..=2200 {
                let list = holidays(state, year);
                assert!(list.is_sorted_by_key(|h| h.day), "{} {year}", state.name());
                let mut names: Vec<_> = list.iter().map(|h| h.name).collect();
                names.sort_unstable();
                names.dedup();
                assert_eq!(names.len(), list.len(), "{} {year}", state.name());
            }
        }
    }

    #[test]
    fn two_holidays_on_one_day_are_two_entries() {
        let list = holidays(State::Berlin, 2160);
        let names: Vec<_> = list
            .iter()
            .filter(|h| h.day == date(2160, 5, 1))
            .map(|h| h.name)
            .collect();
        assert_eq!(names, ["Tag der Arbeit", "Christi Himmelfahrt"]);
    }

    #[test]
    fn penance_day_is_the_wednesday_before_23_november() {
        // 23 November was itself a Wednesday in 2022: the earliest possible day.
        for (year, day) in [(2021, 17), (2022, 16), (2023, 22), (2033, 16)] {
            assert_eq!(states_with(date(year, 11, day)), "SN", "{year}");
        }
        assert_eq!(states_with(date(2022, 11, 23)), "");
    }

    #[test]
    fn nothing_is_guessed_for_years_before_the_table() {
        for year in [i16::MIN, -1, 0, 1990, 2016, 10_000, i16::MAX] {
            assert_eq!(holidays(State::Bayern, year), [], "{year}");
        }
        assert!(!holidays(State::Bayern, 2017).is_empty());
        assert!(!holidays(State::Bayern, 9999).is_empty());
    }

    #[test]
    fn easter_on_known_days() {
        // From the list of the US Census Bureau for 1600 to 2099, with the
        // earliest and the latest possible day.
        for (year, month, day) in [
            (1600, 4, 2),
            (1693, 3, 22),
            (1734, 4, 25),
            (1761, 3, 22),
            (1818, 3, 22),
            (1886, 4, 25),
            (1900, 4, 15),
            (1943, 4, 25),
            (1954, 4, 18),
            (1981, 4, 19),
            (2000, 4, 23),
            (2008, 3, 23),
            (2011, 4, 24),
            (2017, 4, 16),
            (2019, 4, 21),
            (2038, 4, 25),
            (2049, 4, 18),
            (2076, 4, 19),
            (2099, 4, 12),
        ] {
            assert_eq!(easter_sunday(year), date(year, month, day));
        }
    }

    /// The formula of Gauß with its two exceptions, written differently.
    fn easter_by_gauss(year: i16) -> Date {
        let y = i32::from(year);
        let century = y / 100;
        let moon_shift = (15 + century - (13 + 8 * century) / 25 - century / 4) % 30;
        let week_shift = (4 + century - century / 4) % 7;
        let moon = (19 * (y % 19) + moon_shift) % 30;
        let sunday = (2 * (y % 4) + 4 * (y % 7) + 6 * moon + week_shift) % 7;
        let days = match (moon, sunday) {
            (29, 6) => 28,
            (28, 6) if (11 * moon_shift + 11) % 30 < 19 => 27,
            _ => moon + sunday,
        };
        date(year, 3, 22) + i64::from(days).days()
    }

    #[test]
    fn easter_agrees_with_a_second_formula() {
        for year in 1583..=9999 {
            assert_eq!(easter_sunday(year), easter_by_gauss(year));
        }
    }

    #[test]
    fn states_have_code_and_name() {
        let codes = State::ALL.map(State::code).join(" ");
        assert_eq!(codes, ALL_STATES);
        for state in State::ALL {
            assert_eq!(State::from_code(state.code()), Some(state));
        }
        for unknown in ["", "by", "DE", "DE-BY", "Bayern"] {
            assert_eq!(State::from_code(unknown), None);
        }
        // Same spelling and order as the list of authorities.
        assert_eq!(State::ALL.map(State::name), AUTHORITIES.map(|(s, _)| s));
    }
}
