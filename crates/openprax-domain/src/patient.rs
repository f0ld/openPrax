//! Patient master data and its validation (P2-02, spec 6.1).

use jiff::ToSpan;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Sex {
    #[default]
    Unbekannt,
    Weiblich,
    Maennlich,
    Divers,
    /// No entry in the birth register (§ 22 Abs. 3 PStG).
    OhneAngabe,
}

impl Sex {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Sex::Unbekannt => "",
            Sex::Weiblich => "w",
            Sex::Maennlich => "m",
            Sex::Divers => "d",
            Sex::OhneAngabe => "x",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        [
            Sex::Unbekannt,
            Sex::Weiblich,
            Sex::Maennlich,
            Sex::Divers,
            Sex::OhneAngabe,
        ]
        .into_iter()
        .find(|s| s.code() == code)
    }
}

/// What the practice should know before it turns to somebody. Organisational
/// only, and nothing of it is stored but the mark „verstorben“ (A-91).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatientStatus {
    Aktiv,
    Inaktiv,
    Verstorben,
}

impl PatientStatus {
    /// `last_contact` is the day of the last entry or service, `expected`
    /// whether there is an appointment today or later.
    #[must_use]
    pub fn of(deceased: bool, last_contact: Date, expected: bool, today: Date) -> Self {
        if deceased {
            PatientStatus::Verstorben
        } else if !expected && last_contact < Self::active_since(today) {
            PatientStatus::Inaktiv
        } else {
            PatientStatus::Aktiv
        }
    }

    /// The first day of a last contact that still counts as active: the same
    /// day a year before `today` (28 February for 29 February).
    #[must_use]
    pub fn active_since(today: Date) -> Date {
        today.saturating_sub(1.year())
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            PatientStatus::Aktiv => "Aktiv",
            PatientStatus::Inaktiv => "Inaktiv",
            PatientStatus::Verstorben => "Verstorben",
        }
    }

    /// The word next to a name. Somebody active needs none.
    #[must_use]
    pub const fn note(self) -> Option<&'static str> {
        match self {
            PatientStatus::Aktiv => None,
            PatientStatus::Inaktiv => Some("inaktiv"),
            PatientStatus::Verstorben => Some("verstorben"),
        }
    }
}

/// How the patient's treatment is paid for. Heilpraktiker bill privately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum InsuranceKind {
    Privat,
    Beihilfe,
    /// Statutory insurance with a private supplementary policy.
    GkvZusatz,
    #[default]
    Selbstzahler,
    Andere,
}

impl InsuranceKind {
    pub const ALL: [InsuranceKind; 5] = [
        InsuranceKind::Privat,
        InsuranceKind::Beihilfe,
        InsuranceKind::GkvZusatz,
        InsuranceKind::Selbstzahler,
        InsuranceKind::Andere,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            InsuranceKind::Privat => "privat",
            InsuranceKind::Beihilfe => "beihilfe",
            InsuranceKind::GkvZusatz => "gkv_zusatz",
            InsuranceKind::Selbstzahler => "selbstzahler",
            InsuranceKind::Andere => "andere",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            InsuranceKind::Privat => "Privat versichert",
            InsuranceKind::Beihilfe => "Beihilfe",
            InsuranceKind::GkvZusatz => "Gesetzlich + Zusatzversicherung",
            InsuranceKind::Selbstzahler => "Selbstzahler",
            InsuranceKind::Andere => "Andere",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }
}

/// One version of a patient's master data (Stammdaten).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MasterData {
    pub surname: String,
    pub given_names: String,
    /// `None` when it is not known yet, for example after an import from a
    /// program that does not export it. Never a placeholder date.
    pub birth_date: Option<Date>,
    pub sex: Sex,
    pub street: String,
    pub postcode: String,
    pub city: String,
    /// ISO 3166-1 alpha-2, default `DE`.
    pub country: String,
    pub phone: String,
    pub email: String,
    pub insurance_kind: InsuranceKind,
    pub insurer: String,
    /// Allergies and intolerances, shown as a red banner on the card.
    pub warnings: String,
    pub notes: String,
}

impl MasterData {
    /// Minimal record: the three required fields of spec 7.2.
    #[must_use]
    pub fn new(surname: &str, given_names: &str, birth_date: impl Into<Option<Date>>) -> Self {
        Self {
            surname: surname.to_owned(),
            given_names: given_names.to_owned(),
            birth_date: birth_date.into(),
            sex: Sex::Unbekannt,
            street: String::new(),
            postcode: String::new(),
            city: String::new(),
            country: "DE".to_owned(),
            phone: String::new(),
            email: String::new(),
            insurance_kind: InsuranceKind::Selbstzahler,
            insurer: String::new(),
            warnings: String::new(),
            notes: String::new(),
        }
    }

    /// Trims every text field and collapses inner whitespace in names.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        let collapse = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        self.surname = collapse(&self.surname);
        self.given_names = collapse(&self.given_names);
        for f in [
            &mut self.street,
            &mut self.postcode,
            &mut self.city,
            &mut self.phone,
            &mut self.email,
            &mut self.insurer,
            &mut self.warnings,
            &mut self.notes,
        ] {
            *f = f.trim().to_owned();
        }
        self.country = self.country.trim().to_ascii_uppercase();
        if self.country.is_empty() {
            "DE".clone_into(&mut self.country);
        }
        self
    }

    /// Checks the fields. `today` bounds the birth date.
    pub fn validate(&self, today: Date) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        let mut err = |field: &'static str, message: &str| {
            errors.push(FieldError {
                field,
                message: message.to_owned(),
            });
        };
        if self.surname.trim().is_empty() {
            err("surname", "Bitte den Nachnamen angeben.");
        }
        if self.given_names.trim().is_empty() {
            err("given_names", "Bitte den Vornamen angeben.");
        }
        for (field, value) in [
            ("surname", &self.surname),
            ("given_names", &self.given_names),
        ] {
            if value.chars().any(|c| c.is_ascii_digit() || c.is_control()) {
                err(
                    field,
                    "Namen dürfen keine Ziffern oder Steuerzeichen enthalten.",
                );
            }
            if value.chars().count() > 100 {
                err(field, "Der Name ist zu lang (höchstens 100 Zeichen).");
            }
        }
        if self.birth_date.is_some_and(|d| d > today) {
            err("birth_date", "Das Geburtsdatum liegt in der Zukunft.");
        }
        if self
            .birth_date
            .is_some_and(|d| d < jiff::civil::date(1890, 1, 1))
        {
            err("birth_date", "Das Geburtsdatum ist unplausibel.");
        }
        let pc = self.postcode.trim();
        if !pc.is_empty()
            && self.country.trim().eq_ignore_ascii_case("DE")
            && !(pc.len() == 5 && pc.bytes().all(|b| b.is_ascii_digit()))
        {
            err("postcode", "Deutsche Postleitzahlen haben fünf Ziffern.");
        }
        let phone = self.phone.trim();
        if !phone.is_empty()
            && (!phone
                .chars()
                .all(|c| c.is_ascii_digit() || " +-/()".contains(c))
                || phone.chars().filter(char::is_ascii_digit).count() < 5)
        {
            err(
                "phone",
                "Die Telefonnummer enthält ungültige Zeichen oder ist zu kurz.",
            );
        }
        let email = self.email.trim();
        if !email.is_empty() && !is_plausible_email(email) {
            err("email", "Die E-Mail-Adresse ist ungültig.");
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    /// "Nachname, Vorname" as shown in lists.
    #[must_use]
    pub fn display_name(&self) -> String {
        format!("{}, {}", self.surname, self.given_names)
    }

    /// Age in completed years on `today`.
    #[must_use]
    pub fn age_on(&self, today: Date) -> Option<i16> {
        let birth = self.birth_date?;
        let mut age = today.year() - birth.year();
        if (today.month(), today.day()) < (birth.month(), birth.day()) {
            age -= 1;
        }
        Some(age)
    }
}

/// „geb. 12.03.1980“, or that the date is missing.
#[must_use]
pub fn born(birth_date: Option<Date>) -> String {
    birth_date.map_or_else(
        || "Geburtsdatum fehlt".to_owned(),
        |d| d.strftime("geb. %d.%m.%Y").to_string(),
    )
}

fn is_plausible_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.chars().any(char::is_whitespace)
}

/// A validation problem with one field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub field: &'static str,
    pub message: String,
}

/// Search key: lowercase, umlauts and common accents folded, everything but
/// letters, digits and spaces removed. „Müller-Lüdenscheidt“ → "muller ludenscheidt".
#[must_use]
pub fn search_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ù' | 'ú' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' | 'ı' => out.push('i'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ñ' | 'ń' => out.push('n'),
            'š' | 'ś' | 'ş' => out.push('s'),
            'ž' | 'ź' | 'ż' => out.push('z'),
            'ł' => out.push('l'),
            'ğ' => out.push('g'),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.push(c),
            _ => {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            }
        }
    }
    out.trim_end().to_owned()
}

/// Sort key for a folded surname: leading name particles are ignored, so
/// „von Weizsäcker“ sorts under W (DIN 5007-2).
#[must_use]
pub fn surname_sort_key(folded: &str) -> &str {
    const PARTICLES: &[&str] = &[
        "von", "vom", "van", "zu", "zum", "zur", "de", "der", "den", "la", "le", "di", "da", "del",
        "ten", "ter",
    ];
    let mut rest = folded;
    while let Some((first, tail)) = rest.split_once(' ') {
        if PARTICLES.contains(&first) && !tail.is_empty() {
            rest = tail;
        } else {
            break;
        }
    }
    rest
}

/// Digits of a phone number, with a leading +49 turned into 0.
#[must_use]
pub fn phone_digits(s: &str) -> String {
    let t = s.trim();
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    if t.starts_with("+49") || t.starts_with("0049") {
        let rest = digits
            .strip_prefix("0049")
            .or_else(|| digits.strip_prefix("49"))
            .unwrap_or(&digits);
        format!("0{rest}")
    } else {
        digits
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use proptest::prelude::*;

    use super::*;

    const TODAY: Date = date(2026, 11, 4);

    fn valid() -> MasterData {
        let mut m = MasterData::new("Müller", "Anna Maria", date(1980, 3, 12));
        m.postcode = "79098".into();
        m.city = "Freiburg".into();
        m.phone = "+49 761 123456".into();
        m.email = "anna@example.de".into();
        m
    }

    #[test]
    fn a_year_without_contact_makes_inactive() {
        use PatientStatus::{Aktiv, Inaktiv, Verstorben};
        let of = |last: Date, today: Date| PatientStatus::of(false, last, false, today);
        let today = date(2026, 12, 31);
        assert_eq!(of(today, today), Aktiv);
        assert_eq!(of(date(2025, 12, 31), today), Aktiv, "same day last year");
        assert_eq!(of(date(2025, 12, 30), today), Inaktiv);
        // Whoever is expected is active, however long ago the last visit was.
        let long_ago = date(2000, 1, 1);
        assert_eq!(PatientStatus::of(false, long_ago, true, today), Aktiv);
        for (last, expected) in [(today, false), (long_ago, false), (long_ago, true)] {
            assert_eq!(PatientStatus::of(true, last, expected, today), Verstorben);
        }
        // 29 February as today, and as the day of the last contact.
        assert_eq!(of(date(2027, 2, 28), date(2028, 2, 29)), Aktiv);
        assert_eq!(of(date(2027, 2, 27), date(2028, 2, 29)), Inaktiv);
        assert_eq!(of(date(2028, 2, 29), date(2029, 2, 28)), Aktiv);
        assert_eq!(of(date(2028, 2, 29), date(2029, 3, 1)), Inaktiv);
    }

    #[test]
    fn valid_record_passes() {
        assert_eq!(valid().validate(TODAY), Ok(()));
    }

    #[test]
    fn required_fields() {
        let m = MasterData::new(" ", "", date(1980, 1, 1));
        let fields: Vec<_> = m
            .validate(TODAY)
            .unwrap_err()
            .into_iter()
            .map(|e| e.field)
            .collect();
        assert_eq!(fields, vec!["surname", "given_names"]);
    }

    #[test]
    fn plausibility_checks() {
        let check = |f: fn(&mut MasterData), field: &str| {
            let mut m = valid();
            f(&mut m);
            let errs = m.validate(TODAY).unwrap_err();
            assert!(errs.iter().any(|e| e.field == field), "{field}: {errs:?}");
        };
        check(|m| m.birth_date = Some(date(2027, 1, 1)), "birth_date");
        check(|m| m.birth_date = Some(date(1800, 1, 1)), "birth_date");
        check(|m| m.postcode = "7909".into(), "postcode");
        check(|m| m.phone = "abc".into(), "phone");
        check(|m| m.email = "anna@".into(), "email");
        check(|m| m.surname = "Müller2".into(), "surname");
    }

    #[test]
    fn foreign_postcodes_are_free_form() {
        let mut m = valid();
        m.country = "AT".into();
        m.postcode = "1010".into();
        assert!(m.validate(TODAY).is_ok());
    }

    #[test]
    fn normalization() {
        let mut m = MasterData::new("  von   Weizsäcker ", " Anna  ", date(1980, 1, 1));
        m.country = " at ".into();
        let n = m.normalized();
        assert_eq!(n.surname, "von Weizsäcker");
        assert_eq!(n.given_names, "Anna");
        assert_eq!(n.country, "AT");
    }

    #[test]
    fn age() {
        let m = MasterData::new("A", "B", date(1980, 11, 5));
        assert_eq!(m.age_on(date(2026, 11, 4)), Some(45));
        assert_eq!(m.age_on(date(2026, 11, 5)), Some(46));
        assert_eq!(born(m.birth_date), "geb. 05.11.1980");
        let unknown = MasterData::new("Muster", "Erika", None::<Date>);
        assert_eq!(unknown.age_on(date(2026, 11, 5)), None);
        assert_eq!(born(unknown.birth_date), "Geburtsdatum fehlt");
        assert!(unknown.validate(date(2026, 11, 5)).is_ok());
    }

    #[test]
    fn search_keys_fold_umlauts_and_accents() {
        assert_eq!(search_key("Müller-Lüdenscheidt"), "muller ludenscheidt");
        assert_eq!(search_key("Weiß"), "weiss");
        assert_eq!(search_key("Öztürk"), "ozturk");
        assert_eq!(search_key("Popović"), "popovic");
        assert_eq!(search_key("Yılmaz"), "yilmaz");
        assert_eq!(search_key("  O'Brien "), "o brien");
    }

    #[test]
    fn particles_are_ignored_for_sorting() {
        assert_eq!(surname_sort_key("von weizsacker"), "weizsacker");
        assert_eq!(surname_sort_key("van der berg"), "berg");
        assert_eq!(surname_sort_key("de"), "de");
        assert_eq!(surname_sort_key("muller"), "muller");
    }

    #[test]
    fn phone_digit_normalization() {
        assert_eq!(phone_digits("+49 (761) 12 34-56"), "0761123456");
        assert_eq!(phone_digits("0049 761 123456"), "0761123456");
        assert_eq!(phone_digits("0761/123456"), "0761123456");
    }

    #[test]
    fn codes_round_trip() {
        for k in InsuranceKind::ALL {
            assert_eq!(InsuranceKind::from_code(k.code()), Some(k));
        }
        for s in [
            Sex::Unbekannt,
            Sex::Weiblich,
            Sex::Maennlich,
            Sex::Divers,
            Sex::OhneAngabe,
        ] {
            assert_eq!(Sex::from_code(s.code()), Some(s));
        }
    }

    proptest! {
        #[test]
        fn search_key_is_idempotent_and_ascii_for_latin(s in "[A-Za-zÄÖÜäöüß' -]{0,30}") {
            let k = search_key(&s);
            prop_assert_eq!(search_key(&k), k.clone());
            prop_assert!(k.is_ascii());
        }
    }
}
