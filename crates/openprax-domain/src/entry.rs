//! Karteikarte entries (spec 6.1, 7.2).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::patient::search_key;

/// The kind of a documented entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum EntryKind {
    Anamnese,
    /// What patients say of their own accord.
    Spontanbericht,
    Befund,
    Diagnose,
    /// What the practitioner thinks about it, not a finding.
    Ueberlegungen,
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
    /// In the order in which they are offered.
    pub const ALL: [EntryKind; 12] = [
        EntryKind::Anamnese,
        EntryKind::Spontanbericht,
        EntryKind::Befund,
        EntryKind::Diagnose,
        EntryKind::Ueberlegungen,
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
            EntryKind::Spontanbericht => "Spontanbericht",
            EntryKind::Befund => "Befund",
            EntryKind::Diagnose => "Diagnose",
            EntryKind::Ueberlegungen => "Ueberlegungen",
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
            EntryKind::Ueberlegungen => "Überlegungen",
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
            EntryKind::Spontanbericht => Some('S'),
            EntryKind::Befund => Some('B'),
            EntryKind::Diagnose => Some('D'),
            EntryKind::Ueberlegungen => Some('Ü'),
            EntryKind::Therapie => Some('T'),
            EntryKind::Medikation => Some('M'),
            EntryKind::Notiz => Some('N'),
            _ => None,
        }
    }
}

/// Splits quick-entry text into kind and body (spec 7.2): `A: …` is an
/// Anamnese, `S:` Spontanbericht, `B:` Befund, `D:` Diagnose, `Ü:`
/// Überlegungen, `T:` Therapie (also `M:`, `N:`).
/// Every kind can be written out, too: `Befund: …`. Without either it is a
/// Verlauf entry. Upper and lower case are the same.
#[must_use]
pub fn parse_quick_entry(text: &str) -> (EntryKind, String) {
    let t = text.trim();
    let mut chars = t.chars();
    if let (Some(c), Some(':')) = (chars.next(), chars.next()) {
        let c = c.to_uppercase().next().unwrap_or(c);
        if let Some(kind) = EntryKind::ALL.into_iter().find(|k| k.prefix() == Some(c)) {
            return (kind, chars.as_str().trim().to_owned());
        }
    }
    if let Some((word, body)) = t.split_once(':') {
        let word = search_key(word);
        let named = EntryKind::ALL
            .into_iter()
            // „Aufklaerung“ for a keyboard without umlauts.
            .find(|k| [k.label(), k.code()].iter().any(|n| search_key(n) == word));
        if let Some(kind) = named {
            return (kind, body.trim().to_owned());
        }
    }
    (EntryKind::Verlauf, t.to_owned())
}

/// Stands before and after the time in a stored draft. Nobody types it.
const DRAFT_MARK: char = '\u{1f}';

/// An entry that is not saved yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryDraft {
    pub text: String,
    /// What it is about, if that is not today. Without it, an entry about
    /// Friday would be one about today after the screen was locked.
    pub at: Option<Timestamp>,
}

impl EntryDraft {
    /// The one text that is kept of it; empty if nothing was written.
    #[must_use]
    pub fn stored(&self) -> String {
        match self.at {
            _ if self.text.trim().is_empty() => String::new(),
            Some(at) => format!("{DRAFT_MARK}{at}{DRAFT_MARK}{}", self.text),
            None => self.text.clone(),
        }
    }

    #[must_use]
    pub fn from_stored(stored: &str) -> Self {
        let marked = stored
            .strip_prefix(DRAFT_MARK)
            .and_then(|rest| rest.split_once(DRAFT_MARK))
            .and_then(|(at, text)| Some((at.parse().ok()?, text)));
        match marked {
            Some((at, text)) => Self {
                text: text.to_owned(),
                at: Some(at),
            },
            None => Self {
                text: stored.to_owned(),
                at: None,
            },
        }
    }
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
            parse_quick_entry("s: schläft schlecht"),
            (EntryKind::Spontanbericht, "schläft schlecht".into())
        );
        for text in ["Ü: eher muskulär", "ü:eher muskulär"] {
            assert_eq!(
                parse_quick_entry(text),
                (EntryKind::Ueberlegungen, "eher muskulär".into())
            );
        }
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

    /// Asked for by practitioners: the word instead of its letter.
    #[test]
    fn quick_entry_kinds_written_out() {
        for kind in EntryKind::ALL {
            for name in [
                kind.label().to_owned(),
                kind.code().to_lowercase(),
                kind.label().to_uppercase(),
                format!("{} ", kind.label()),
            ] {
                assert_eq!(
                    parse_quick_entry(&format!(" {name}: Text: mehr ")),
                    (kind, "Text: mehr".into()),
                    "{name}"
                );
            }
        }
        for text in [
            "Befund vom Hausarzt: unauffällig",
            "Befund unauffällig",
            "Puls: 72",
            ": leer",
        ] {
            assert_eq!(
                parse_quick_entry(text),
                (EntryKind::Verlauf, text.into()),
                "{text}"
            );
        }
        assert_eq!(parse_quick_entry("Befund:").1, "", "nothing to save");
    }

    #[test]
    fn a_draft_keeps_what_it_is_about() {
        let at: Timestamp = "2026-12-24T11:00:00Z".parse().unwrap();
        for at in [None, Some(at)] {
            let draft = EntryDraft {
                text: "B: Nacken\nweicher".into(),
                at,
            };
            assert_eq!(EntryDraft::from_stored(&draft.stored()), draft);
        }
        // Nothing written: nothing to keep.
        let empty = EntryDraft {
            text: " \n".into(),
            at: Some(at),
        };
        assert_eq!(empty.stored(), "");
        // Drafts of earlier versions, and text that only looks like one.
        for text in ["", "N: alt", "\u{1f}kein Datum\u{1f}x", "\u{1f}"] {
            let draft = EntryDraft::from_stored(text);
            assert_eq!((draft.text.as_str(), draft.at), (text, None));
        }
    }

    #[test]
    fn codes_and_labels_round_trip() {
        for k in EntryKind::ALL {
            assert_eq!(EntryKind::from_code(k.code()), Some(k));
            assert_eq!(EntryKind::from_label(k.label()), Some(k));
        }
        assert_eq!(EntryKind::Aufklaerung.label(), "Aufklärung");
        assert_eq!(EntryKind::Ueberlegungen.label(), "Überlegungen");
        let letters: std::collections::BTreeSet<char> =
            EntryKind::ALL.iter().filter_map(|k| k.prefix()).collect();
        assert_eq!(letters.len(), 8, "no letter stands for two kinds");
    }
}
