//! Seeded generator of synthetic practice data (P0-04, spec 9.3).
//!
//! The output is deterministic for a given seed on every platform, so
//! benchmarks and bug reports can refer to "seed 42". All names, addresses and
//! texts are invented combinations; they do not describe real people.

use jiff::civil::{Date, date};
use jiff::{Span, Timestamp, ToSpan};
use serde::Serialize;

/// `SplitMix64`: tiny, fast, and stable across platforms and crate versions.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        // Multiply-shift; the bias is negligible for test data.
        u64::try_from((u128::from(self.next_u64()) * u128::from(n)) >> 64).expect("fits")
    }

    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + i64::try_from(self.below(u64::try_from(hi - lo + 1).expect("hi >= lo"))).expect("fits")
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[usize::try_from(self.below(items.len() as u64)).expect("fits")]
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

const GIVEN_F: &[&str] = &[
    "Anna",
    "Maria",
    "Ursula",
    "Monika",
    "Petra",
    "Sabine",
    "Claudia",
    "Susanne",
    "Andrea",
    "Birgit",
    "Julia",
    "Katharina",
    "Laura",
    "Lena",
    "Sophie",
    "Lea",
    "Hannah",
    "Emma",
    "Mia",
    "Johanna",
    "Gisela",
    "Helga",
    "Renate",
    "Ingrid",
    "Karin",
    "Jutta",
    "Elke",
    "Anke",
    "Nicole",
    "Stefanie",
    "Özlem",
    "Zeynep",
    "Natalia",
    "Agnieszka",
    "Elena",
    "Svetlana",
];
const GIVEN_M: &[&str] = &[
    "Peter",
    "Michael",
    "Thomas",
    "Andreas",
    "Wolfgang",
    "Klaus",
    "Jürgen",
    "Stefan",
    "Frank",
    "Uwe",
    "Lukas",
    "Jonas",
    "Leon",
    "Felix",
    "Paul",
    "Maximilian",
    "Ben",
    "Noah",
    "Elias",
    "Finn",
    "Günter",
    "Horst",
    "Dieter",
    "Manfred",
    "Bernd",
    "Ralf",
    "Jörg",
    "Matthias",
    "Tobias",
    "Sebastian",
    "Mehmet",
    "Murat",
    "Piotr",
    "Dmitri",
    "Luca",
    "Marco",
];
const SURNAMES: &[&str] = &[
    "Müller",
    "Schmidt",
    "Schneider",
    "Fischer",
    "Weber",
    "Meyer",
    "Wagner",
    "Becker",
    "Schulz",
    "Hoffmann",
    "Schäfer",
    "Koch",
    "Bauer",
    "Richter",
    "Klein",
    "Wolf",
    "Schröder",
    "Neumann",
    "Schwarz",
    "Zimmermann",
    "Braun",
    "Krüger",
    "Hofmann",
    "Hartmann",
    "Lange",
    "Schmitt",
    "Werner",
    "Schmitz",
    "Krause",
    "Meier",
    "Lehmann",
    "Schmid",
    "Schulze",
    "Maier",
    "Köhler",
    "Herrmann",
    "König",
    "Walter",
    "Mayer",
    "Huber",
    "Kaiser",
    "Fuchs",
    "Peters",
    "Lang",
    "Scholz",
    "Möller",
    "Weiß",
    "Jung",
    "Hahn",
    "Schubert",
    "Vogel",
    "Friedrich",
    "Keller",
    "Günther",
    "Frank",
    "Berger",
    "Winkler",
    "Roth",
    "Beck",
    "Lorenz",
    "Yılmaz",
    "Kaya",
    "Nowak",
    "Kowalski",
    "Popović",
    "Rossi",
    "Ivanova",
    "Öztürk",
];
const STREETS: &[&str] = &[
    "Hauptstraße",
    "Schulstraße",
    "Gartenstraße",
    "Bahnhofstraße",
    "Dorfstraße",
    "Bergstraße",
    "Birkenweg",
    "Lindenstraße",
    "Kirchstraße",
    "Waldstraße",
    "Ringstraße",
    "Schillerstraße",
    "Goethestraße",
    "Am Anger",
    "Mühlenweg",
    "Wiesenweg",
    "Rosenstraße",
    "Uhlandstraße",
    "Feldstraße",
    "Talstraße",
];
/// (postcode prefix, city, phone area code)
const CITIES: &[(&str, &str, &str)] = &[
    ("10", "Berlin", "030"),
    ("20", "Hamburg", "040"),
    ("80", "München", "089"),
    ("50", "Köln", "0221"),
    ("60", "Frankfurt am Main", "069"),
    ("70", "Stuttgart", "0711"),
    ("40", "Düsseldorf", "0211"),
    ("04", "Leipzig", "0341"),
    ("01", "Dresden", "0351"),
    ("90", "Nürnberg", "0911"),
    ("30", "Hannover", "0511"),
    ("28", "Bremen", "0421"),
    ("79", "Freiburg im Breisgau", "0761"),
    ("69", "Heidelberg", "06221"),
    ("24", "Kiel", "0431"),
    ("18", "Rostock", "0381"),
    ("99", "Erfurt", "0361"),
    ("66", "Saarbrücken", "0681"),
];
const INSURERS: &[&str] = &[
    "Allianz Private Krankenversicherung",
    "Debeka",
    "DKV",
    "Signal Iduna",
    "Barmenia",
    "Gothaer",
    "HanseMerkur",
    "Continentale",
    "SDK",
    "Bayerische Beamtenkrankenkasse",
];
const MAIL_DOMAINS: &[&str] = &["example.de", "example.com", "example.net", "example.org"];

const ANAMNESE: &[&str] = &[
    "Seit {w} Wochen zunehmende Erschöpfung, Schlaf unruhig, Einschlafen erschwert.",
    "Rezidivierende Kopfschmerzen, v. a. nachmittags, Besserung durch Ruhe.",
    "Verdauungsbeschwerden mit Blähungen nach den Mahlzeiten, Stuhl wechselnd.",
    "Rückenschmerzen LWS seit {w} Wochen, Ausstrahlung ins linke Bein verneint.",
    "Häufige Infekte im Winter, derzeit Halskratzen und Schnupfen.",
    "Stressbelastung beruflich hoch, innere Unruhe, Herzklopfen abends.",
    "Hautausschlag an beiden Unterarmen, juckend, seit Frühjahr.",
];
const BEFUND: &[&str] = &[
    "RR {sys}/{dia} mmHg, Puls {p}/min, rhythmisch.",
    "Zunge belegt, Bauchdecke weich, leichte Druckempfindlichkeit im Oberbauch.",
    "Muskulärer Hartspann paravertebral LWS beidseits, Beweglichkeit eingeschränkt.",
    "Haut: erythematöse, schuppende Areale an beiden Unterarmen.",
    "Rachen leicht gerötet, Lymphknoten zervikal nicht vergrößert.",
];
const THERAPIE: &[&str] = &[
    "Akupunktur, {n} Nadeln, 20 Minuten Liegezeit.",
    "Schröpfmassage Rücken, anschließend Wärmeanwendung.",
    "Ausleitende Verfahren besprochen, Ernährungsempfehlungen mitgegeben.",
    "Phytotherapie nach Rücksprache, Einnahmehinweise erläutert.",
    "Entspannungsübungen gezeigt, tägliche Anwendung vereinbart.",
    "Fußreflexzonenbehandlung, 30 Minuten.",
];
const VERLAUF: &[&str] = &[
    "Patientin berichtet deutliche Besserung, Schlaf ruhiger.",
    "Beschwerden unverändert, Therapie wird fortgesetzt.",
    "Leichte Besserung seit der letzten Sitzung, Schmerzintensität {n}/10.",
    "Termin in {w} Wochen vereinbart.",
    "Telefonat: Rückfrage zur Anwendung, alles geklärt.",
    "Verträgt die Behandlung gut, keine Nebenwirkungen berichtet.",
];
const DIAGNOSEN: &[(&str, &str)] = &[
    ("G47.0", "Ein- und Durchschlafstörungen"),
    ("R51", "Kopfschmerz"),
    ("K59.1", "Funktionelle Diarrhoe"),
    ("M54.5", "Kreuzschmerz"),
    (
        "J06.9",
        "Akute Infektion der oberen Atemwege, nicht näher bezeichnet",
    ),
    ("F43.2", "Anpassungsstörungen"),
    ("L30.9", "Dermatitis, nicht näher bezeichnet"),
    ("", "Erschöpfungssyndrom (Freitext)"),
];
const NOTIZEN: &[&str] = &[
    "Rückruf erbeten.",
    "Rechnung an Ehepartner.",
    "Bevorzugt Termine vormittags.",
    "Allergie: Pflaster.",
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[allow(clippy::struct_field_names)] // `patient_no` matches the schema (spec 6.1)
pub struct Patient {
    pub patient_no: u32,
    pub surname: String,
    pub given_names: String,
    pub birth_date: Date,
    pub sex: &'static str,
    pub street: String,
    pub postcode: String,
    pub city: &'static str,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub insurance_kind: &'static str,
    pub insurer: Option<&'static str>,
    pub warning: Option<&'static str>,
    pub first_visit: Date,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Entry {
    pub patient_no: u32,
    pub kind: &'static str,
    pub created_at: Timestamp,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icd_code: Option<&'static str>,
}

/// What an appointment is for.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Who {
    /// A patient of `patients.jsonl`.
    Patient { patient_no: u32 },
    /// Somebody without a record.
    Contact { name: String, phone: String },
    /// A blocked time („Sperrzeit“); the title is what it is for.
    Blocked,
}

/// One appointment of the reference practice (spec phase 5, section 7).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Appointment {
    pub day: Date,
    /// Minutes after midnight, wall-clock time of the practice.
    pub start: u16,
    pub minutes: u16,
    /// 0 to 2.
    pub practitioner: u8,
    /// 0 or 1; none for the third practitioner and for a series.
    pub room: Option<u8>,
    pub who: Who,
    pub title: &'static str,
    pub state: &'static str,
    /// The same number for the dates that were booked together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<u32>,
}

/// Working days of the reference practice: three practitioners with twenty
/// half-hours each from 08:00, two rooms (the third practitioner has none).
const PRACTITIONERS: u8 = 3;
const SLOTS: u16 = 20;
const FIRST_SLOT: u16 = 480;
/// Series begin at 18:00, after the last of the twenty.
const SERIES_START: u16 = 1080;

const BLOCKED_TITLES: &[&str] = &["Fortbildung", "Pause", "Hausbesuche", "Verwaltung"];
const KINDS: &[&str] = &["Erstgespräch", "Folgetermin", "Akupunktur", "Beratung"];

fn working_days(from: Date, n: usize, backwards: bool) -> Vec<Date> {
    let step = if backwards { -1.day() } else { 1.day() };
    let mut out = Vec::with_capacity(n);
    let mut day = from;
    while out.len() < n {
        if !matches!(
            day.weekday(),
            jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
        ) {
            out.push(day);
        }
        day = day.checked_add(step).expect("date in range");
    }
    out.sort();
    out
}

#[derive(Debug)]
pub struct Generator {
    rng: Rng,
    today: Date,
}

impl Generator {
    pub fn new(seed: u64) -> Self {
        // Fixed "today" keeps output independent of the run date.
        Self {
            rng: Rng::new(seed),
            today: date(2026, 11, 1),
        }
    }

    fn day_before_today(&mut self, max_days: i64) -> Date {
        self.today
            .checked_sub(self.rng.range(0, max_days).days())
            .expect("date in range")
    }

    pub fn patients(&mut self, n: u32) -> Vec<Patient> {
        (1..=n).map(|no| self.patient(no)).collect()
    }

    /// The appointments of the reference practice: `kept` working days before
    /// today and `ahead` from today on, each with three practitioners and
    /// twenty half-hours each. Of these, some are blocked times, some for
    /// somebody without a record; the past ones are done, unfinished, missed or
    /// cancelled. 40 series of 26 weekly dates come after the working hours.
    pub fn appointments(
        &mut self,
        patients: &[Patient],
        kept: usize,
        ahead: usize,
    ) -> Vec<Appointment> {
        let past = working_days(self.today - 1.day(), kept, true);
        let future = working_days(self.today, ahead, false);
        let mut out = Vec::new();
        for (days, upcoming) in [(&past, false), (&future, true)] {
            for &day in days {
                for practitioner in 0..PRACTITIONERS {
                    for slot in 0..SLOTS {
                        let a = self.plain(patients, day, practitioner, slot, upcoming);
                        out.push(a);
                    }
                }
            }
        }
        for series in 1..=40u32 {
            let first = self.today.checked_sub(90.days()).expect("date in range");
            let monday = first - i64::from(first.weekday().to_monday_zero_offset()).days();
            let start = monday + i64::from(series % 5).days();
            // Weekday, practitioner and half-hour never repeat between series.
            let practitioner = u8::try_from(series / 5 % 3).expect("fits");
            let begin = SERIES_START + 30 * u16::try_from(series / 15).expect("fits");
            let patient_no =
                patients[usize::try_from(series * 7).expect("fits") % patients.len()].patient_no;
            for week in 0..26i64 {
                out.push(Appointment {
                    day: start + (week * 7).days(),
                    start: begin,
                    minutes: 30,
                    practitioner,
                    room: None,
                    who: Who::Patient { patient_no },
                    title: "Behandlungsreihe",
                    state: if start + (week * 7).days() < self.today {
                        "done"
                    } else {
                        "planned"
                    },
                    series: Some(series),
                });
            }
        }
        out
    }

    fn plain(
        &mut self,
        patients: &[Patient],
        day: Date,
        practitioner: u8,
        slot: u16,
        upcoming: bool,
    ) -> Appointment {
        let r = &mut self.rng;
        let (who, title) = if r.chance(3) {
            (Who::Blocked, *r.pick(BLOCKED_TITLES))
        } else if r.chance(8) {
            let name = format!("{} {}", r.pick(SURNAMES), r.pick(GIVEN_F));
            let phone = format!("0171 555{:04}", r.below(10_000));
            (Who::Contact { name, phone }, *r.pick(KINDS))
        } else {
            let patient = &patients[usize::try_from(r.below(patients.len() as u64)).expect("fits")];
            (
                Who::Patient {
                    patient_no: patient.patient_no,
                },
                *r.pick(KINDS),
            )
        };
        let roll = r.below(100);
        let state = match (&who, upcoming, roll) {
            (Who::Blocked, _, _) | (_, true, 0..=94) | (_, false, 55..=69) => "planned",
            (_, true, _) | (_, false, 83..=92) => "cancelled_patient",
            (_, false, 0..=54) => "done",
            (_, false, 70..=74) => "arrived",
            (_, false, 75..=82) => "missed",
            _ => "cancelled_practice",
        };
        Appointment {
            day,
            start: FIRST_SLOT + 30 * slot,
            minutes: 30,
            practitioner,
            room: (practitioner < 2).then_some(practitioner),
            who,
            title,
            state,
            series: None,
        }
    }

    fn patient(&mut self, patient_no: u32) -> Patient {
        let r = &mut self.rng;
        let female = r.chance(68); // naturopathy patients are mostly women
        let (sex, given_pool) = if female {
            ("w", GIVEN_F)
        } else {
            ("m", GIVEN_M)
        };
        let mut given_names = (*r.pick(given_pool)).to_owned();
        if r.chance(15) {
            given_names.push(' ');
            given_names.push_str(r.pick(given_pool));
        }
        let surname = if r.chance(5) {
            format!("{}-{}", r.pick(SURNAMES), r.pick(SURNAMES))
        } else {
            (*r.pick(SURNAMES)).to_owned()
        };
        let age_days = r.range(1, 92 * 365);
        let birth_date = self
            .today
            .checked_sub(age_days.days())
            .expect("date in range");
        let r = &mut self.rng;
        let (plz, city, area) = *r.pick(CITIES);
        let postcode = format!("{plz}{:03}", r.below(1000));
        let street = format!("{} {}", r.pick(STREETS), r.range(1, 120));
        let phone = r.chance(90).then(|| {
            if r.chance(50) {
                format!(
                    "01{}{} {}",
                    r.range(51, 79),
                    r.below(10),
                    r.range(1_000_000, 9_999_999)
                )
            } else {
                format!("{area} {}", r.range(100_000, 9_999_999))
            }
        });
        let email = r.chance(60).then(|| {
            let local = format!(
                "{}.{}",
                given_names.split(' ').next().unwrap_or("x"),
                surname
            )
            .to_lowercase()
            .replace(['ä'], "ae")
            .replace(['ö'], "oe")
            .replace(['ü'], "ue")
            .replace('ß', "ss");
            let local: String = local.chars().filter(char::is_ascii).collect();
            format!("{local}{}@{}", r.below(100), r.pick(MAIL_DOMAINS))
        });
        let (insurance_kind, insurer) = match r.below(100) {
            0..=44 => ("privat", Some(*r.pick(INSURERS))),
            45..=59 => ("beihilfe", Some(*r.pick(INSURERS))),
            60..=74 => ("gkv_zusatz", Some(*r.pick(INSURERS))),
            _ => ("selbstzahler", None),
        };
        let warning = r.chance(8).then(|| {
            *r.pick(&[
                "Allergie: Pflaster",
                "Unverträglichkeit: Arnika",
                "Allergie: Nickel",
                "Gerinnungshemmer",
            ])
        });
        let first_visit = self.day_before_today(12 * 365);
        Patient {
            patient_no,
            surname,
            given_names,
            birth_date,
            sex,
            street,
            postcode,
            city,
            phone,
            email,
            insurance_kind,
            insurer,
            warning,
            first_visit,
        }
    }

    /// Distributes `n` entries over the patients with a skew: most patients
    /// have few entries, some long-term patients have hundreds.
    pub fn entries(&mut self, patients: &[Patient], n: u32) -> Vec<Entry> {
        if patients.is_empty() {
            return Vec::new();
        }
        let weights: Vec<u64> = patients
            .iter()
            .map(|_| match self.rng.below(100) {
                0..=59 => 1,
                60..=89 => 4,
                90..=98 => 15,
                _ => 80,
            })
            .collect();
        let total: u64 = weights.iter().sum();
        let mut counts: Vec<u32> = weights
            .iter()
            .map(|w| u32::try_from(w * u64::from(n) / total).expect("fits"))
            .collect();
        let mut assigned: u32 = counts.iter().sum();
        while assigned < n {
            let i = usize::try_from(self.rng.below(patients.len() as u64)).expect("fits");
            counts[i] += 1;
            assigned += 1;
        }

        let mut out = Vec::with_capacity(n as usize);
        for (p, &count) in patients.iter().zip(&counts) {
            let mut at = p
                .first_visit
                .to_zoned(jiff::tz::TimeZone::UTC)
                .expect("valid")
                .timestamp()
                + Span::new().hours(self.rng.range(8, 17));
            let span_days = (self.today - p.first_visit).get_days().max(1);
            let step = (i64::from(span_days) / i64::from(count.max(1))).max(1);
            for k in 0..count {
                let kind = if k == 0 {
                    "Anamnese"
                } else {
                    *self.rng.pick(&[
                        "Verlauf", "Verlauf", "Verlauf", "Therapie", "Therapie", "Befund",
                        "Diagnose", "Notiz",
                    ])
                };
                let (body, icd_code) = self.body(kind);
                out.push(Entry {
                    patient_no: p.patient_no,
                    kind,
                    created_at: at,
                    body,
                    icd_code,
                });
                let jump = self.rng.range(step / 2, step * 3 / 2).max(1) * 24;
                at += Span::new().hours(jump);
            }
        }
        out
    }

    fn fill(&mut self, template: &str) -> String {
        let r = &mut self.rng;
        template
            .replace("{w}", &r.range(1, 12).to_string())
            .replace("{sys}", &r.range(105, 165).to_string())
            .replace("{dia}", &r.range(65, 100).to_string())
            .replace("{p}", &r.range(55, 95).to_string())
            .replace("{n}", &r.range(1, 10).to_string())
    }

    fn body(&mut self, kind: &str) -> (String, Option<&'static str>) {
        let template = match kind {
            "Anamnese" => *self.rng.pick(ANAMNESE),
            "Befund" => *self.rng.pick(BEFUND),
            "Therapie" => *self.rng.pick(THERAPIE),
            "Notiz" => *self.rng.pick(NOTIZEN),
            "Diagnose" => {
                let (code, text) = *self.rng.pick(DIAGNOSEN);
                let code = (!code.is_empty()).then_some(code);
                return (text.to_owned(), code);
            }
            _ => *self.rng.pick(VERLAUF),
        };
        let mut body = self.fill(template);
        if kind != "Notiz" && self.rng.chance(30) {
            body.push('\n');
            let extra = *self.rng.pick(VERLAUF);
            body.push_str(&self.fill(extra));
        }
        (body, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_data() {
        let a = Generator::new(7).patients(50);
        let b = Generator::new(7).patients(50);
        let c = Generator::new(8).patients(50);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn patients_are_plausible() {
        let ps = Generator::new(1).patients(2_000);
        let today = date(2026, 11, 1);
        for p in &ps {
            assert_eq!(p.postcode.len(), 5);
            assert!(p.postcode.bytes().all(|b| b.is_ascii_digit()));
            assert!(p.birth_date < today && p.birth_date > date(1930, 1, 1));
            assert!(p.first_visit <= today);
            if let Some(e) = &p.email {
                assert!(e.is_ascii() && e.contains('@'));
            }
        }
        assert!(ps.iter().any(|p| p.surname.contains(['ä', 'ö', 'ü', 'ß'])));
    }

    #[test]
    fn exact_entry_count_and_skew() {
        let mut g = Generator::new(3);
        let ps = g.patients(1_000);
        let es = g.entries(&ps, 20_000);
        assert_eq!(es.len(), 20_000);
        let mut per: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        for e in &es {
            *per.entry(e.patient_no).or_default() += 1;
        }
        let max = per.values().max().copied().unwrap_or(0);
        assert!(max > 100, "some long-term patients expected, max {max}");
        assert!(
            es.iter()
                .all(|e| e.created_at < Timestamp::from_second(2_000_000_000).unwrap())
        );
    }

    #[test]
    fn the_reference_calendar_has_the_size_and_the_mix_of_the_spec() {
        let mut g = Generator::new(5);
        let ps = g.patients(500);
        let all = g.appointments(&ps, 250, 84);
        let mut again = Generator::new(5);
        let ps = again.patients(500);
        assert_eq!(
            all,
            again.appointments(&ps, 250, 84),
            "same seed, same data"
        );
        let plain = all.iter().filter(|a| a.series.is_none()).count();
        assert_eq!(plain, (250 + 84) * 60);
        let series = all.iter().filter(|a| a.series.is_some()).count();
        assert_eq!(series, 40 * 26);
        let today = date(2026, 11, 1);
        let ahead = all
            .iter()
            .filter(|a| a.day >= today && a.series.is_none())
            .count();
        assert!((5_000..5_100).contains(&ahead), "{ahead} ahead");
        let count = |f: &dyn Fn(&Appointment) -> bool| all.iter().filter(|a| f(a)).count();
        assert!(count(&|a| a.who == Who::Blocked) > 300);
        assert!(count(&|a| matches!(a.who, Who::Contact { .. })) > 1_000);
        for state in [
            "done",
            "planned",
            "arrived",
            "missed",
            "cancelled_patient",
            "cancelled_practice",
        ] {
            assert!(count(&|a| a.state == state) > 100, "{state}");
        }
        // A blocked time is never „done“; nothing ahead has happened.
        assert!(
            all.iter()
                .filter(|a| a.who == Who::Blocked)
                .all(|a| a.state == "planned")
        );
        assert!(
            all.iter()
                .filter(|a| a.day >= today && a.series.is_none())
                .all(|a| matches!(a.state, "planned" | "cancelled_patient"))
        );
    }

    #[test]
    fn nobody_is_in_two_places_at_once_and_a_series_is_weekly() {
        let mut g = Generator::new(9);
        let ps = g.patients(200);
        let all = g.appointments(&ps, 20, 10);
        let mut seen = std::collections::HashSet::new();
        for a in &all {
            assert!(seen.insert((a.day, a.start, a.practitioner)), "{a:?}");
            assert!(a.start + a.minutes <= 24 * 60);
            assert!(!matches!(
                a.day.weekday(),
                jiff::civil::Weekday::Saturday | jiff::civil::Weekday::Sunday
            ));
        }
        for n in 1..=40 {
            let days: Vec<_> = all
                .iter()
                .filter(|a| a.series == Some(n))
                .map(|a| a.day)
                .collect();
            assert_eq!(days.len(), 26);
            assert!(days.windows(2).all(|w| w[1] == w[0] + 7.days()), "{n}");
        }
    }

    #[test]
    fn names_of_people_without_a_record_come_from_the_lists() {
        let mut g = Generator::new(2);
        let ps = g.patients(50);
        for a in g.appointments(&ps, 5, 5) {
            if let Who::Contact { name, phone } = a.who {
                let (surname, given) = name.rsplit_once(' ').unwrap();
                assert!(
                    SURNAMES.contains(&surname) && GIVEN_F.contains(&given),
                    "{name}"
                );
                assert!(phone.starts_with("0171 555"));
            }
        }
    }
}
