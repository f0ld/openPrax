//! Karteikarte entries (spec 6.1, 7.2).

use serde::{Deserialize, Serialize};

/// The kind of a documented entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum EntryKind {
    Anamnese,
    Befund,
    Diagnose,
    Therapie,
    #[default]
    Verlauf,
    Medikation,
    Aufklaerung,
    Einwilligung,
    Notiz,
    Brief,
}

impl EntryKind {
    pub const ALL: [EntryKind; 10] = [
        EntryKind::Anamnese,
        EntryKind::Befund,
        EntryKind::Diagnose,
        EntryKind::Therapie,
        EntryKind::Verlauf,
        EntryKind::Medikation,
        EntryKind::Aufklaerung,
        EntryKind::Einwilligung,
        EntryKind::Notiz,
        EntryKind::Brief,
    ];

    /// Value stored in the database.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            EntryKind::Anamnese => "Anamnese",
            EntryKind::Befund => "Befund",
            EntryKind::Diagnose => "Diagnose",
            EntryKind::Therapie => "Therapie",
            EntryKind::Verlauf => "Verlauf",
            EntryKind::Medikation => "Medikation",
            EntryKind::Aufklaerung => "Aufklaerung",
            EntryKind::Einwilligung => "Einwilligung",
            EntryKind::Notiz => "Notiz",
            EntryKind::Brief => "Brief",
        }
    }

    /// German label for the UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            EntryKind::Aufklaerung => "Aufklärung",
            other => other.code(),
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }

    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.label() == label)
    }

    /// One-letter prefix for quick entry (spec 7.2), if any.
    #[must_use]
    pub const fn prefix(self) -> Option<char> {
        match self {
            EntryKind::Anamnese => Some('A'),
            EntryKind::Befund => Some('B'),
            EntryKind::Diagnose => Some('D'),
            EntryKind::Therapie => Some('T'),
            EntryKind::Medikation => Some('M'),
            EntryKind::Notiz => Some('N'),
            _ => None,
        }
    }
}

/// Splits quick-entry text into kind and body (spec 7.2): `A: …` is an
/// Anamnese, `B:` Befund, `D:` Diagnose, `T:` Therapie (also `M:`, `N:`);
/// without a prefix it is a Verlauf entry. Prefixes are case-insensitive.
#[must_use]
pub fn parse_quick_entry(text: &str) -> (EntryKind, String) {
    let t = text.trim();
    let mut chars = t.chars();
    if let (Some(c), Some(':')) = (chars.next(), chars.next()) {
        let c = c.to_ascii_uppercase();
        if let Some(kind) = EntryKind::ALL.into_iter().find(|k| k.prefix() == Some(c)) {
            return (kind, chars.as_str().trim().to_owned());
        }
    }
    (EntryKind::Verlauf, t.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_entry_prefixes() {
        assert_eq!(
            parse_quick_entry("A: seit 3 Wochen müde"),
            (EntryKind::Anamnese, "seit 3 Wochen müde".into())
        );
        assert_eq!(
            parse_quick_entry("b:RR 120/80"),
            (EntryKind::Befund, "RR 120/80".into())
        );
        assert_eq!(
            parse_quick_entry("  D: Kreuzschmerz "),
            (EntryKind::Diagnose, "Kreuzschmerz".into())
        );
        assert_eq!(
            parse_quick_entry("T: Akupunktur"),
            (EntryKind::Therapie, "Akupunktur".into())
        );
        assert_eq!(
            parse_quick_entry("Besserung"),
            (EntryKind::Verlauf, "Besserung".into())
        );
        assert_eq!(
            parse_quick_entry("X: unbekannt"),
            (EntryKind::Verlauf, "X: unbekannt".into())
        );
        assert_eq!(
            parse_quick_entry("Ab: kein Präfix"),
            (EntryKind::Verlauf, "Ab: kein Präfix".into())
        );
    }

    #[test]
    fn codes_and_labels_round_trip() {
        for k in EntryKind::ALL {
            assert_eq!(EntryKind::from_code(k.code()), Some(k));
            assert_eq!(EntryKind::from_label(k.label()), Some(k));
        }
        assert_eq!(EntryKind::Aufklaerung.label(), "Aufklärung");
    }
}
