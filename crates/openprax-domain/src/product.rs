//! Products of the practice's own list (P6-02, spec 8.3, ADR-013).
//!
//! openPrax ships no products and knows nothing about them. In particular it
//! never guesses how a product may be supplied: strength and use decide too
//! (§ 5 and Anlage 1 AMVV), so neither the name nor the PZN settles it.

use serde::{Deserialize, Serialize};

use crate::Cents;
use crate::billing::{MAX_FEE, VatKind};

/// The longest name of a product.
pub const MAX_NAME: usize = 500;
/// The longest maker, form or package.
pub const MAX_DETAIL: usize = 200;
/// The longest text of several lines: intake, composition, note.
pub const MAX_TEXT: usize = 2_000;

/// How a product may be supplied („Abgabe“), as set by the practice
/// (REQ-RX-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Supply {
    #[default]
    Unknown,
    /// Supplements, aids and the like.
    NoMedicine,
    /// May be sold outside pharmacies (§ 44 AMG).
    Free,
    /// Only in pharmacies (§ 43 AMG).
    Pharmacy,
    /// Only on the prescription of a doctor, dentist or vet (§ 48 AMG),
    /// narcotics and medical cannabis included.
    Rx,
}

impl Supply {
    pub const ALL: [Supply; 5] = [
        Supply::Unknown,
        Supply::NoMedicine,
        Supply::Free,
        Supply::Pharmacy,
        Supply::Rx,
    ];

    /// Value stored in the database.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Supply::Unknown => "unknown",
            Supply::NoMedicine => "no_medicine",
            Supply::Free => "free",
            Supply::Pharmacy => "pharmacy",
            Supply::Rx => "rx",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.code() == code)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Supply::Unknown => "unbekannt",
            Supply::NoMedicine => "kein Arzneimittel",
            Supply::Free => "freiverkäuflich",
            Supply::Pharmacy => "apothekenpflichtig",
            Supply::Rx => "verschreibungspflichtig",
        }
    }

    /// Whether a practice may sell it at all (§ 43 AMG).
    #[must_use]
    pub const fn sellable(self) -> bool {
        matches!(self, Supply::NoMedicine | Supply::Free)
    }
}

/// One item of the list, without its price: that is changed by other people
/// (spec phase 6, section 6).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProductData {
    pub name: String,
    /// 8 digits, or empty.
    pub pzn: String,
    pub maker: String,
    /// „Tropfen“, with the strength.
    pub form: String,
    /// „50 ml“
    pub package: String,
    pub supply: Supply,
    /// The practice's usual intake text, copied to a sheet unchanged.
    pub instructions: String,
    /// Offered when a sheet is written.
    pub active: bool,
}

/// What the practice charges for a product, tax included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalePrice {
    pub amount: Cents,
    /// Never a healing treatment (REQ-RX-15).
    pub vat: VatKind,
}

impl ProductData {
    /// Tidied and within the limits.
    pub fn checked(&self) -> Result<Self, String> {
        let data = Self {
            name: line(&self.name, MAX_NAME, "Der Name")?,
            pzn: parse_pzn(&self.pzn)?,
            maker: line(&self.maker, MAX_DETAIL, "Der Hersteller")?,
            form: line(&self.form, MAX_DETAIL, "Die Darreichungsform")?,
            package: line(&self.package, MAX_DETAIL, "Die Packung")?,
            instructions: text(&self.instructions, "Der Einnahmetext")?,
            supply: self.supply,
            active: self.active,
        };
        if data.name.is_empty() {
            return Err("Bitte den Namen des Produkts angeben.".into());
        }
        Ok(data)
    }

    /// What differs in `newer`, for people who repeat a sheet (REQ-RX-9).
    #[must_use]
    pub fn changes(&self, newer: &Self) -> Vec<&'static str> {
        [
            ("Name", self.name != newer.name),
            ("PZN", self.pzn != newer.pzn),
            ("Hersteller", self.maker != newer.maker),
            ("Darreichungsform", self.form != newer.form),
            ("Packung", self.package != newer.package),
            ("Abgabe", self.supply != newer.supply),
            ("Einnahmetext", self.instructions != newer.instructions),
        ]
        .into_iter()
        .filter_map(|(label, changed)| changed.then_some(label))
        .collect()
    }
}

impl SalePrice {
    /// Whether a product with this status may have this price.
    pub fn check(self, supply: Supply) -> Result<(), String> {
        if !supply.sellable() {
            return Err(format!(
                "Abgabe „{}“: Ein Preis ist nur bei „{}“ und „{}“ möglich. Apothekenpflichtige \
                 Arzneimittel dürfen nur Apotheken verkaufen (§ 43 AMG).",
                supply.label(),
                Supply::NoMedicine.label(),
                Supply::Free.label()
            ));
        }
        if !matches!(self.vat, VatKind::Standard | VatKind::Reduced) {
            return Err(
                "Ein Verkauf ist keine Heilbehandlung. Bitte einen Umsatzsteuersatz wählen.".into(),
            );
        }
        if self.amount < Cents::ZERO || self.amount > MAX_FEE {
            return Err(format!("Der Preis muss zwischen 0 € und {MAX_FEE} liegen."));
        }
        Ok(())
    }
}

/// A PZN in the form it is stored in: 8 digits, or empty. Older packs have 7
/// digits, which get a leading zero. „PZN-“ in front is accepted, because
/// that is how packs show it. A wrong check digit is no error, see
/// [`pzn_is_plausible`].
pub fn parse_pzn(text: &str) -> Result<String, String> {
    let text = text.trim();
    let digits: String = text
        .get(..3)
        .filter(|start| start.eq_ignore_ascii_case("pzn"))
        .map_or(text, |start| &text[start.len()..])
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '–' | ':'))
        .collect();
    let numeric = digits.bytes().all(|b| b.is_ascii_digit());
    match digits.len() {
        0 if text.is_empty() => Ok(digits),
        7 if numeric => Ok(format!("0{digits}")),
        8 if numeric => Ok(digits),
        _ => Err("Die PZN besteht aus 8 Ziffern (auf älteren Packungen 7).".into()),
    }
}

/// Whether the check digit fits, or there is no PZN. The digits are weighted
/// 1 to 7; the remainder by 11 is the check digit, and 10 is never given out
/// (IFA, „Technische Hinweise zur PZN-Codierung“, 26 January 2024).
#[must_use]
pub fn pzn_is_plausible(pzn: &str) -> bool {
    let digits: Vec<u32> = pzn.chars().filter_map(|c| c.to_digit(10)).collect();
    if pzn.is_empty() {
        return true;
    }
    let [first @ .., check] = digits.as_slice() else {
        return false;
    };
    let sum: u32 = (1..).zip(first).map(|(weight, digit)| weight * digit).sum();
    pzn.len() == 8 && first.len() == 7 && sum % 11 == *check
}

/// One line without control characters and doubled spaces.
pub(crate) fn line(s: &str, max: usize, what: &str) -> Result<String, String> {
    // Line breaks count as white space and separate words.
    let s: String = s
        .chars()
        .filter(|c| c.is_whitespace() || !c.is_control())
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    limit(s, max, what)
}

/// Several lines, kept as typed: only what cannot be printed is taken out
/// (REQ-RX-10). Nothing but white space counts as empty.
pub(crate) fn text(s: &str, what: &str) -> Result<String, String> {
    let s: String = s
        .replace("\r\n", "\n")
        .replace('\t', " ")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    // Only now: what cannot be printed may have stood around a space.
    if s.trim().is_empty() {
        return Ok(String::new());
    }
    limit(s, MAX_TEXT, what)
}

fn limit(s: String, max: usize, what: &str) -> Result<String, String> {
    if s.chars().count() > max {
        return Err(format!("{what} ist zu lang (höchstens {max} Zeichen)."));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn drops() -> ProductData {
        ProductData {
            name: "Mittel A".into(),
            active: true,
            ..ProductData::default()
        }
    }

    /// The first two are the examples of the note by IFA.
    #[test]
    fn req_rx_2_the_check_digit_of_a_pzn() {
        for good in ["27580899", "03752864", "01234562", ""] {
            assert!(pzn_is_plausible(good), "{good}");
        }
        for bad in ["27580898", "72580899", "01243562", "1234562", "0123456a"] {
            assert!(!pzn_is_plausible(bad), "{bad}");
        }
    }

    #[test]
    fn req_rx_2_seven_digits_get_a_zero_and_letters_are_refused() {
        assert_eq!(parse_pzn("1234562").unwrap(), "01234562");
        assert_eq!(parse_pzn(" PZN - 01234562 ").unwrap(), "01234562");
        assert_eq!(parse_pzn("pzn1234562").unwrap(), "01234562");
        assert_eq!(parse_pzn("  ").unwrap(), "");
        // A wrong check digit is for the user to look at, not to refuse.
        assert_eq!(parse_pzn("01243562").unwrap(), "01243562");
        for bad in ["0123456X", "123456", "012345678", "PZN", "ÄÖ", "١٢٣٤٥٦٧٨"] {
            assert!(parse_pzn(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn req_rx_3_the_status_is_unknown_until_somebody_sets_it() {
        assert_eq!(ProductData::default().supply, Supply::Unknown);
        // Neither the name nor the PZN says anything about it.
        let telling = ProductData {
            name: "Rezeptpflichtig 100 mg".into(),
            pzn: "01234562".into(),
            ..ProductData::default()
        };
        assert_eq!(telling.checked().unwrap().supply, Supply::Unknown);
        for s in Supply::ALL {
            assert_eq!(Supply::from_code(s.code()), Some(s));
        }
        assert_eq!(Supply::from_code("free "), None);
    }

    /// Found by the fuzzer: white space left behind by what stood between it
    /// was a name.
    #[test]
    fn a_name_of_control_characters_is_no_name() {
        let p = ProductData {
            name: "\u{1}\u{b}\u{1} \u{1}".into(),
            ..drops()
        };
        assert!(p.checked().is_err());
    }

    /// Found by the fuzz target of the product list.
    #[test]
    fn an_intake_text_of_control_characters_and_a_space_is_empty() {
        let data = ProductData {
            instructions: "\u{1} \u{1}".into(),
            ..drops()
        };
        assert_eq!(data.checked().unwrap().instructions, "");
    }

    #[test]
    fn products_are_tidied_and_limited() {
        let p = ProductData {
            name: "  Mittel \n A\u{0} ".into(),
            pzn: "1234562".into(),
            instructions: "3 x täglich,\r\n  vor dem Essen \u{7}".into(),
            ..drops()
        }
        .checked()
        .unwrap();
        assert_eq!(p.name, "Mittel A");
        assert_eq!(p.pzn, "01234562");
        assert_eq!(p.instructions, "3 x täglich,\n  vor dem Essen ");
        let bad = |change: fn(&mut ProductData)| {
            let mut p = drops();
            change(&mut p);
            p.checked().unwrap_err()
        };
        assert!(bad(|p| p.name = " \t".into()).contains("Namen"));
        assert!(bad(|p| p.name = "x".repeat(501)).contains("Name"));
        assert!(bad(|p| p.maker = "x".repeat(201)).contains("Hersteller"));
        assert!(bad(|p| p.form = "x".repeat(201)).contains("Darreichungsform"));
        assert!(bad(|p| p.package = "x".repeat(201)).contains("Packung"));
        assert!(bad(|p| p.instructions = "x".repeat(2001)).contains("Einnahmetext"));
        assert!(bad(|p| p.pzn = "12".into()).contains("PZN"));
        let long = ProductData {
            name: "ä".repeat(500),
            ..drops()
        };
        assert!(long.checked().is_ok());
    }

    #[test]
    fn req_rx_15_only_what_practices_may_sell_has_a_price() {
        let price = |vat| SalePrice {
            amount: Cents(1_290),
            vat,
        };
        for supply in Supply::ALL {
            let ok = matches!(supply, Supply::NoMedicine | Supply::Free);
            assert_eq!(price(VatKind::Reduced).check(supply).is_ok(), ok);
        }
        for vat in [VatKind::Healing, VatKind::SmallBusiness] {
            assert!(price(vat).check(Supply::Free).is_err());
        }
        for amount in [Cents(-1), Cents(MAX_FEE.0 + 1)] {
            let p = SalePrice {
                amount,
                vat: VatKind::Standard,
            };
            assert!(p.check(Supply::Free).is_err());
        }
    }

    #[test]
    fn changes_are_named() {
        let old = drops();
        assert_eq!(old.changes(&old), Vec::<&str>::new());
        let new = ProductData {
            package: "100 ml".into(),
            supply: Supply::Rx,
            active: false,
            ..old.clone()
        };
        assert_eq!(old.changes(&new), ["Packung", "Abgabe"]);
    }

    proptest! {
        #[test]
        fn a_swap_of_neighbours_is_noticed(digits in "[0-9]{7}", at in 0usize..7) {
            let sum: u32 = (1..).zip(digits.bytes()).map(|(w, b)| w * u32::from(b - b'0')).sum();
            prop_assume!(sum % 11 < 10);
            let pzn = format!("{digits}{}", sum % 11);
            prop_assert!(pzn_is_plausible(&pzn));
            let mut b = pzn.clone().into_bytes();
            b.swap(at, at + 1);
            let swapped = String::from_utf8(b).unwrap();
            // The last pair is the check digit itself: 8 a + b, not always caught.
            if at < 6 && swapped != pzn {
                prop_assert!(!pzn_is_plausible(&swapped));
            }
        }

        #[test]
        fn parsing_never_panics(s in "\\PC{0,12}") {
            if let Ok(pzn) = parse_pzn(&s) {
                prop_assert!(pzn.is_empty() || pzn.len() == 8);
                let _ = pzn_is_plausible(&pzn);
            }
        }
    }
}
