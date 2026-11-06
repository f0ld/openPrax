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
}
