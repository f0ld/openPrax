//! Prescriptions and recommendations, together „sheets“ (P6-03, spec 8.3,
//! ADR-013).
//!
//! Everything here looks at the sheet and its items. Nothing knows a patient's
//! data, entries or diagnoses, and nothing judges a dose: a program that
//! compared the two would be a medical device (REQ-MDR-2, REQ-RX-5).

use std::fmt::Write as _;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::product::{
    MAX_DETAIL, MAX_NAME, ProductData, Supply, line, parse_pzn, pzn_is_plausible, text,
};

/// More packs than this are a typing error.
pub const MAX_PACKS: u32 = 99;
/// More items than this are no sheet any more.
pub const MAX_ITEMS: usize = 30;

/// Printed below every prescription-only item of an „Empfehlung“. Fixed, so
/// that nobody can leave it out (REQ-RX-4).
pub const RX_SENTENCE: &str = "Verschreibungspflichtig: Dieses Arzneimittel kann nur eine Ärztin \
     oder ein Arzt verordnen. Dieses Blatt ist kein Rezept.";

/// Which sheet it is. They are not the same with other words: for an insurer
/// or the tax office only the first is a „Verordnung“ (legal review L-31).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetKind {
    /// For the pharmacy.
    #[default]
    Prescription,
    /// For the patient.
    Recommendation,
}

impl SheetKind {
    pub const ALL: [SheetKind; 2] = [SheetKind::Prescription, SheetKind::Recommendation];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            SheetKind::Prescription => "prescription",
            SheetKind::Recommendation => "recommendation",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    /// The heading of the sheet, and its name everywhere else. The only place
    /// that has to change if a lawyer objects to the word (assumption A-46).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            SheetKind::Prescription => "Privatrezept",
            SheetKind::Recommendation => "Empfehlung",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Paper {
    A6,
    #[default]
    A5,
    A4,
}

impl Paper {
    pub const ALL: [Paper; 3] = [Paper::A6, Paper::A5, Paper::A4];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Paper::A6 => "a6",
            Paper::A5 => "a5",
            Paper::A4 => "a4",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.code() == code)
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Paper::A6 => "A6",
            Paper::A5 => "A5",
            Paper::A4 => "A4",
        }
    }
}

/// The version of a product an item was taken from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductRef {
    pub id: String,
    pub version: u32,
}

/// One item of a sheet: from the list, as free text, or a Rezeptur.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetItem {
    /// `None` for free text and a Rezeptur.
    pub product: Option<ProductRef>,
    pub name: String,
    pub pzn: String,
    pub maker: String,
    pub form: String,
    pub package: String,
    /// What the pharmacy has to mix, by kind and amount. Makes the item a
    /// Rezeptur; empty otherwise.
    pub composition: String,
    /// Number of packs; may be left open on an „Empfehlung“.
    pub quantity: Option<u32>,
    /// The practitioner's own words, printed as they are (REQ-RX-10).
    pub instructions: String,
    pub supply: Supply,
}

impl SheetItem {
    /// An item as the list has it now, one pack, with its usual text.
    #[must_use]
    pub fn from_product(id: &str, version: u32, data: &ProductData) -> Self {
        Self {
            product: Some(ProductRef {
                id: id.to_owned(),
                version,
            }),
            quantity: Some(1),
            instructions: data.instructions.clone(),
            ..Self::default()
        }
        .with_facts(data)
    }

    /// Takes over what the product is, and leaves alone what was written for
    /// this patient.
    #[must_use]
    fn with_facts(self, data: &ProductData) -> Self {
        Self {
            name: data.name.clone(),
            pzn: data.pzn.clone(),
            maker: data.maker.clone(),
            form: data.form.clone(),
            package: data.package.clone(),
            supply: data.supply,
            ..self
        }
    }

    /// The item with the product as it is now (REQ-RX-9). Quantity and intake
    /// text stay.
    #[must_use]
    pub fn updated(&self, id: &str, version: u32, data: &ProductData) -> Self {
        Self {
            product: Some(ProductRef {
                id: id.to_owned(),
                version,
            }),
            ..self.clone()
        }
        .with_facts(data)
    }

    /// Whether the item says about the product what the list says.
    #[must_use]
    pub fn matches(&self, data: &ProductData) -> bool {
        self.clone().with_facts(data) == *self
    }

    #[must_use]
    pub fn is_compounded(&self) -> bool {
        !self.composition.trim().is_empty()
    }

    /// „Mittel A, Tropfen, 50 ml“
    #[must_use]
    pub fn title(&self) -> String {
        [&self.name, &self.form, &self.package]
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn checked(&self) -> Result<Self, String> {
        let item = Self {
            name: line(&self.name, MAX_NAME, "Der Name")?,
            pzn: parse_pzn(&self.pzn)?,
            maker: line(&self.maker, MAX_DETAIL, "Der Hersteller")?,
            form: line(&self.form, MAX_DETAIL, "Die Darreichungsform")?,
            package: line(&self.package, MAX_DETAIL, "Die Packung")?,
            composition: text(&self.composition, "Die Zusammensetzung")?,
            instructions: text(&self.instructions, "Der Einnahmetext")?,
            ..self.clone()
        };
        if item.name.is_empty() {
            return Err("Der Name fehlt.".into());
        }
        if item.quantity.is_some_and(|n| n == 0 || n > MAX_PACKS) {
            return Err(format!(
                "Die Anzahl muss zwischen 1 und {MAX_PACKS} liegen."
            ));
        }
        // The list is the only place where the practice sets it.
        if item.product.is_none() && item.supply != Supply::Unknown {
            return Err("Bei freiem Text ist die Abgabe nicht bekannt.".into());
        }
        if item.product.is_some() && item.is_compounded() {
            return Err("Eine Rezeptur steht nicht in der Produktliste.".into());
        }
        Ok(item)
    }

    fn refusal(&self, kind: SheetKind) -> Option<&'static str> {
        match kind {
            SheetKind::Prescription if self.supply == Supply::Rx => {
                Some(Hint::PrescriptionOnly.label())
            }
            SheetKind::Prescription if self.quantity.is_none() => Some("Die Anzahl fehlt."),
            SheetKind::Prescription if self.is_compounded() && self.instructions.is_empty() => {
                Some(
                    "Zu einer Rezeptur gehört eine Gebrauchsanweisung. Die Apotheke muss sie auf \
                     das Gefäß schreiben.",
                )
            }
            SheetKind::Recommendation if self.is_compounded() => {
                Some("Eine Rezeptur braucht ein Privatrezept.")
            }
            _ => None,
        }
    }
}

/// Tidies the items and refuses what cannot be issued (REQ-RX-4). Like
/// [`hints`] it takes nothing but the kind and the items.
pub fn checked_items(kind: SheetKind, items: &[SheetItem]) -> Result<Vec<SheetItem>, String> {
    if items.is_empty() {
        return Err("Bitte mindestens ein Mittel angeben.".into());
    }
    if items.len() > MAX_ITEMS {
        return Err(format!(
            "Auf ein Blatt passen höchstens {MAX_ITEMS} Mittel."
        ));
    }
    (1..)
        .zip(items)
        .map(|(no, item)| {
            let checked = item.checked();
            let refusal = checked.as_ref().ok().and_then(|i| i.refusal(kind));
            refusal
                .map_or(checked, |reason| Err(reason.to_owned()))
                .map_err(|e| format!("Mittel {no}: {e}"))
        })
        .collect()
}

/// What the form shows below an item. About the product, never about the
/// patient (REQ-RX-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hint {
    /// On a „Privatrezept“: cannot be issued.
    PrescriptionOnly,
    /// On an „Empfehlung“: [`RX_SENTENCE`] is printed.
    NeedsDoctor,
    SupplyUnknown,
    Compounded,
    NoInstructions,
    CheckPzn,
}

impl Hint {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Hint::PrescriptionOnly => {
                "Verschreibungspflichtig. Heilpraktiker dürfen dieses Arzneimittel nicht \
                 verordnen (§ 48 AMG)."
            }
            Hint::NeedsDoctor => {
                "Verschreibungspflichtig. Auf dem Blatt steht, dass nur eine Ärztin oder ein Arzt \
                 es verordnen kann."
            }
            Hint::SupplyUnknown => "Abgabe unbekannt. Bitte auf der Packung prüfen.",
            Hint::Compounded => {
                "Rezeptur: Verschreibungspflichtige Stoffe dürfen Heilpraktiker nicht verordnen \
                 (§ 48 AMG). openPrax prüft die Zusammensetzung nicht."
            }
            Hint::NoInstructions => "Der Einnahmetext fehlt.",
            Hint::CheckPzn => {
                "Die Prüfziffer der PZN passt nicht. Bitte mit der Packung vergleichen."
            }
        }
    }

    /// Nothing can be issued until this is gone.
    #[must_use]
    pub const fn blocks(self) -> bool {
        matches!(self, Hint::PrescriptionOnly)
    }
}

/// The hints for the items of a sheet, with the index of the item.
#[must_use]
pub fn hints(kind: SheetKind, items: &[SheetItem]) -> Vec<(usize, Hint)> {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let compounded = item.is_compounded();
        for (hint, applies) in [
            (
                Hint::PrescriptionOnly,
                item.supply == Supply::Rx && kind == SheetKind::Prescription,
            ),
            (
                Hint::NeedsDoctor,
                item.supply == Supply::Rx && kind == SheetKind::Recommendation,
            ),
            (
                Hint::SupplyUnknown,
                item.supply == Supply::Unknown && !compounded,
            ),
            (Hint::Compounded, compounded),
            (Hint::NoInstructions, item.instructions.trim().is_empty()),
            (
                Hint::CheckPzn,
                parse_pzn(&item.pzn).is_ok_and(|pzn| !pzn_is_plausible(&pzn)),
            ),
        ] {
            if applies {
                out.push((i, hint));
            }
        }
    }
    out
}

/// A sheet in preparation: everything that can still be changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SheetDraft {
    pub kind: SheetKind,
    pub paper: Paper,
    /// Printed in the corner of an A4 page with marks to cut along, for
    /// printers that take nothing smaller.
    pub on_a4: bool,
    /// The address of the patient; only on a „Privatrezept“, off by default.
    pub with_address: bool,
    pub items: Vec<SheetItem>,
    /// „Hinweis der Praxis auf dem Blatt“
    pub note: String,
    /// The earlier sheet this one was taken from.
    pub repeats: Option<String>,
}

impl SheetDraft {
    /// Whether there is nothing worth keeping.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.note.trim().is_empty()
    }

    /// Tidied, or the reason why it cannot be issued.
    pub fn checked(&self) -> Result<Self, String> {
        Ok(Self {
            items: checked_items(self.kind, &self.items)?,
            note: text(&self.note, "Der Hinweis")?,
            on_a4: self.on_a4 && self.paper != Paper::A4,
            with_address: self.with_address && self.kind == SheetKind::Prescription,
            ..self.clone()
        })
    }
}

/// Who writes to whom, as printed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parties {
    pub practice: String,
    /// The person who signs.
    pub signer: String,
    pub profession: String,
    pub address: String,
    pub phone: String,
    /// First and last name.
    pub patient: String,
    pub birth_date: String,
    /// Only if it is to be printed.
    pub patient_address: Option<String>,
}

impl Parties {
    /// What § 2 Abs. 1 AMVV asks for and is not there (REQ-RX-6, assumption
    /// A-40).
    #[must_use]
    pub fn missing(&self) -> Vec<&'static str> {
        [
            ("Name der Praxis", self.practice.as_str()),
            ("Name der ausstellenden Person", &self.signer),
            ("Berufsbezeichnung", &self.profession),
            ("Anschrift der Praxis", &self.address),
            ("Telefonnummer der Praxis", &self.phone),
            ("Name der Patientin oder des Patienten", &self.patient),
            ("Geburtsdatum", &self.birth_date),
            (
                "Anschrift der Patientin oder des Patienten",
                self.patient_address.as_deref().unwrap_or("-"),
            ),
        ]
        .into_iter()
        .filter_map(|(label, value)| value.trim().is_empty().then_some(label))
        .collect()
    }
}

fn german(day: Date) -> String {
    day.strftime("%d.%m.%Y").to_string()
}

/// The text of the entry on the card (REQ-RX-11): everything a reader needs
/// without the sheet.
#[must_use]
pub fn entry_text(kind: SheetKind, day: Date, items: &[SheetItem], note: &str) -> String {
    let mut out = format!("{} vom {}", kind.label(), german(day));
    for (no, item) in (1..).zip(items) {
        let _ = write!(out, "\n{no}. {}", item.title());
        if !item.maker.is_empty() {
            let _ = write!(out, ", {}", item.maker);
        }
        if !item.pzn.is_empty() {
            let _ = write!(out, ", PZN {}", item.pzn);
        }
        if let Some(n) = item.quantity {
            let _ = write!(out, ", Anzahl {n}");
        }
        if item.supply == Supply::Rx {
            let _ = write!(out, " ({})", Supply::Rx.label());
        }
        if item.is_compounded() {
            let _ = write!(out, "\nRezeptur: {}", item.composition);
        }
        if !item.instructions.is_empty() {
            let _ = write!(out, "\nAnwendung: {}", item.instructions);
        }
    }
    if !note.is_empty() {
        let _ = write!(out, "\nHinweis: {note}");
    }
    out
}

/// The new version of that entry once the sheet was withdrawn. `body` may have
/// been corrected since, so it is kept as it is.
#[must_use]
pub fn withdrawn_text(day: Date, reason: &str, body: &str) -> String {
    format!("Zurückgezogen am {}: {reason}\n{body}", german(day))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn item(supply: Supply) -> SheetItem {
        let data = ProductData {
            name: "Mittel A".into(),
            pzn: "01234562".into(),
            maker: "Beispiel GmbH".into(),
            form: "Tropfen".into(),
            package: "50 ml".into(),
            supply,
            instructions: "3 x täglich 20 Tropfen".into(),
            active: true,
        };
        SheetItem::from_product("p1", 1, &data)
    }

    fn free_text() -> SheetItem {
        SheetItem {
            name: "Kamillentee".into(),
            quantity: Some(1),
            instructions: "abends eine Tasse".into(),
            ..SheetItem::default()
        }
    }

    fn compounded() -> SheetItem {
        SheetItem {
            name: "Salbe zum Einreiben".into(),
            composition: "Stoff X 5,0\nGrundlage ad 100,0".into(),
            ..free_text()
        }
    }

    type Field = fn(&mut Parties) -> &mut String;
    type Hints = fn(SheetKind, &[SheetItem]) -> Vec<(usize, Hint)>;
    type Check = fn(SheetKind, &[SheetItem]) -> Result<Vec<SheetItem>, String>;

    const RX: SheetKind = SheetKind::Prescription;
    const REC: SheetKind = SheetKind::Recommendation;

    #[test]
    fn req_rx_4_prescription_only_items_are_refused_on_a_privatrezept() {
        for supply in Supply::ALL {
            let sheet = [item(Supply::Free), item(supply)];
            let refused = checked_items(RX, &sheet);
            if supply == Supply::Rx {
                let e = refused.unwrap_err();
                assert!(e.contains("Mittel 2") && e.contains("§ 48 AMG"), "{e}");
                assert!(hints(RX, &sheet).contains(&(1, Hint::PrescriptionOnly)));
            } else {
                assert!(refused.is_ok(), "{supply:?}");
                assert!(hints(RX, &sheet).iter().all(|(_, h)| !h.blocks()));
            }
            assert!(checked_items(REC, &sheet).is_ok());
        }
        assert_eq!(hints(REC, &[item(Supply::Rx)]), [(0, Hint::NeedsDoctor)]);
    }

    #[test]
    fn req_rx_4_unknown_items_and_free_text_get_a_neutral_hint() {
        assert_eq!(hints(RX, &[item(Supply::Pharmacy)]), []);
        for i in [item(Supply::Unknown), free_text()] {
            assert_eq!(hints(RX, &[i]), [(0, Hint::SupplyUnknown)]);
        }
        assert_eq!(hints(RX, &[compounded()]), [(0, Hint::Compounded)]);
        // Nobody can declare free text harmless, or a product something else.
        let mut declared = free_text();
        declared.supply = Supply::Free;
        assert!(checked_items(RX, &[declared]).is_err());
    }

    /// The signatures know no patient, entry or diagnosis; this pins them.
    #[test]
    fn req_rx_5_the_check_takes_products_only() {
        let _: Hints = hints;
        let _: Check = checked_items;
        // Whatever the intake text says, nobody reads it.
        let mut much = item(Supply::Pharmacy);
        much.instructions = "stündlich 500 Tabletten".into();
        assert_eq!(hints(RX, &[much, item(Supply::Pharmacy)]), []);
    }

    #[test]
    fn hints_for_missing_texts_and_a_mistyped_pzn() {
        let mut i = item(Supply::Free);
        i.instructions = "  ".into();
        i.pzn = "01243562".into();
        assert_eq!(
            hints(RX, std::slice::from_ref(&i)),
            [(0, Hint::NoInstructions), (0, Hint::CheckPzn)]
        );
        assert!(checked_items(RX, &[i]).is_ok(), "hints do not block");
    }

    #[test]
    fn a_sheet_has_items_with_plausible_numbers() {
        assert!(checked_items(RX, &[]).is_err());
        assert!(checked_items(RX, &vec![item(Supply::Free); 30]).is_ok());
        assert!(checked_items(RX, &vec![item(Supply::Free); 31]).is_err());
        let with = |quantity| SheetItem {
            quantity,
            ..item(Supply::Free)
        };
        for n in [0, 100] {
            assert!(checked_items(REC, &[with(Some(n))]).is_err());
        }
        assert!(checked_items(RX, &[with(Some(99))]).is_ok());
        // Only a recommendation may leave it open.
        assert!(checked_items(RX, &[with(None)]).is_err());
        assert!(checked_items(REC, &[with(None)]).is_ok());
        let nameless = SheetItem {
            name: " ".into(),
            ..free_text()
        };
        assert!(checked_items(RX, &[nameless]).is_err());
    }

    /// § 2 Abs. 1 Nr. 4a AMVV, § 14 Abs. 1 Nr. 4 `ApBetrO`.
    #[test]
    fn a_rezeptur_needs_a_privatrezept_and_directions() {
        assert!(checked_items(RX, &[compounded()]).is_ok());
        assert!(checked_items(REC, &[compounded()]).is_err());
        let silent = SheetItem {
            instructions: String::new(),
            ..compounded()
        };
        assert!(checked_items(RX, &[silent]).is_err());
        let listed = SheetItem {
            composition: "Stoff X".into(),
            ..item(Supply::Free)
        };
        assert!(checked_items(RX, &[listed]).is_err());
    }

    #[test]
    fn req_rx_10_texts_stay_as_they_were_typed() {
        let typed = "  1-0-1  (n. d. Essen)\n\n½ Tbl. – „bei Bedarf“ #unbekannt ";
        let i = SheetItem {
            instructions: typed.into(),
            ..item(Supply::Free)
        };
        assert_eq!(checked_items(RX, &[i]).unwrap()[0].instructions, typed);
    }

    #[test]
    fn req_rx_6_missing_fields_are_named() {
        let full = Parties {
            practice: "Praxis".into(),
            signer: "Erika Musterfrau".into(),
            profession: "Heilpraktikerin".into(),
            address: "Weg 1, 12345 Ort".into(),
            phone: "0123 45678".into(),
            patient: "Anna Müller".into(),
            birth_date: "12.03.1980".into(),
            patient_address: None,
        };
        assert_eq!(full.missing(), Vec::<&str>::new());
        let fields: [(Field, &str); 7] = [
            (|p| &mut p.practice, "Name der Praxis"),
            (|p| &mut p.signer, "Name der ausstellenden Person"),
            (|p| &mut p.profession, "Berufsbezeichnung"),
            (|p| &mut p.address, "Anschrift der Praxis"),
            (|p| &mut p.phone, "Telefonnummer der Praxis"),
            (|p| &mut p.patient, "Name der Patientin oder des Patienten"),
            (|p| &mut p.birth_date, "Geburtsdatum"),
        ];
        for (field, label) in fields {
            let mut p = full.clone();
            *field(&mut p) = "  ".into();
            assert_eq!(p.missing(), [label]);
        }
        // The address counts only where it is wanted.
        let wanted = Parties {
            patient_address: Some(String::new()),
            ..full
        };
        assert_eq!(
            wanted.missing(),
            ["Anschrift der Patientin oder des Patienten"]
        );
    }

    #[test]
    fn req_rx_11_the_entry_repeats_the_sheet() {
        let mut second = compounded();
        second.quantity = Some(2);
        let text = entry_text(
            RX,
            date(2026, 12, 24),
            &[item(Supply::Pharmacy), second],
            "Kühl lagern",
        );
        assert_eq!(
            text,
            "Privatrezept vom 24.12.2026\n\
             1. Mittel A, Tropfen, 50 ml, Beispiel GmbH, PZN 01234562, Anzahl 1\n\
             Anwendung: 3 x täglich 20 Tropfen\n\
             2. Salbe zum Einreiben, Anzahl 2\n\
             Rezeptur: Stoff X 5,0\nGrundlage ad 100,0\n\
             Anwendung: abends eine Tasse\n\
             Hinweis: Kühl lagern"
        );
        let bare = SheetItem {
            quantity: None,
            instructions: String::new(),
            ..item(Supply::Rx)
        };
        assert_eq!(
            entry_text(REC, date(2026, 1, 2), &[bare], ""),
            "Empfehlung vom 02.01.2026\n\
             1. Mittel A, Tropfen, 50 ml, Beispiel GmbH, PZN 01234562 (verschreibungspflichtig)"
        );
        assert_eq!(
            withdrawn_text(date(2026, 12, 27), "verwechselt", "Text"),
            "Zurückgezogen am 27.12.2026: verwechselt\nText"
        );
    }

    #[test]
    fn req_rx_9_a_repeated_item_takes_the_product_as_it_is_now() {
        let mut old = item(Supply::Pharmacy);
        old.quantity = Some(3);
        old.instructions = "nur abends".into();
        let now = ProductData {
            name: "Mittel A neu".into(),
            supply: Supply::Rx,
            instructions: "neuer Text".into(),
            ..ProductData::default()
        };
        assert!(!old.matches(&now));
        let new = old.updated("p1", 4, &now);
        assert!(new.matches(&now));
        assert_eq!(
            (new.name.as_str(), new.supply),
            ("Mittel A neu", Supply::Rx)
        );
        assert_eq!(
            (new.quantity, new.instructions.as_str()),
            (Some(3), "nur abends")
        );
        assert_eq!(new.product.unwrap().version, 4);
    }

    #[test]
    fn a_draft_drops_what_does_not_apply() {
        let draft = SheetDraft {
            kind: REC,
            paper: Paper::A4,
            on_a4: true,
            with_address: true,
            items: vec![item(Supply::Free)],
            ..SheetDraft::default()
        };
        let checked = draft.checked().unwrap();
        assert!(!checked.on_a4 && !checked.with_address);
        let small = SheetDraft {
            kind: RX,
            paper: Paper::A6,
            ..draft
        };
        let checked = small.checked().unwrap();
        assert!(checked.on_a4 && checked.with_address);
        assert!(SheetDraft::default().is_empty());
        assert_eq!(SheetDraft::default().paper, Paper::A5);
        for p in Paper::ALL {
            assert_eq!(Paper::from_code(p.code()), Some(p));
        }
        for k in SheetKind::ALL {
            assert_eq!(SheetKind::from_code(k.code()), Some(k));
        }
    }
}
