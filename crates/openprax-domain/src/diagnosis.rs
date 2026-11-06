//! Structured diagnoses (P2-13, spec 6.1 `diagnosis`).

use serde::{Deserialize, Serialize};

/// Diagnostic certainty as used on German forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Certainty {
    /// No marker.
    Keine,
    /// V – Verdacht auf.
    Verdacht,
    /// G – gesicherte Diagnose.
    #[default]
    Gesichert,
    /// Z – Zustand nach.
    ZustandNach,
    /// A – ausgeschlossen.
    Ausschluss,
}

impl Certainty {
    pub const ALL: [Certainty; 5] = [
        Certainty::Gesichert,
        Certainty::Verdacht,
        Certainty::ZustandNach,
        Certainty::Ausschluss,
        Certainty::Keine,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Certainty::Keine => "",
            Certainty::Verdacht => "V",
            Certainty::Gesichert => "G",
            Certainty::ZustandNach => "Z",
            Certainty::Ausschluss => "A",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Certainty::Keine => "ohne Angabe",
            Certainty::Verdacht => "V – Verdacht",
            Certainty::Gesichert => "G – gesichert",
            Certainty::ZustandNach => "Z – Zustand nach",
            Certainty::Ausschluss => "A – Ausschluss",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.code() == code)
    }
}

/// Body side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Laterality {
    #[default]
    Keine,
    Rechts,
    Links,
    Beidseits,
}

impl Laterality {
    pub const ALL: [Laterality; 4] = [
        Laterality::Keine,
        Laterality::Rechts,
        Laterality::Links,
        Laterality::Beidseits,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Laterality::Keine => "",
            Laterality::Rechts => "R",
            Laterality::Links => "L",
            Laterality::Beidseits => "B",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Laterality::Keine => "–",
            Laterality::Rechts => "rechts",
            Laterality::Links => "links",
            Laterality::Beidseits => "beidseits",
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.code() == code)
    }
}

/// One diagnosis. ICD code and catalogue version are stored together with
/// the text (spec 7.2); free-text diagnoses have no code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnosis {
    pub icd_code: Option<String>,
    pub icd_version: Option<String>,
    pub text: String,
    pub certainty: Certainty,
    pub laterality: Laterality,
}

impl Diagnosis {
    /// One line for the timeline, e.g. `M54.5 G R Kreuzschmerz`.
    #[must_use]
    pub fn render(&self) -> String {
        let parts: Vec<&str> = [
            self.icd_code.as_deref().unwrap_or(""),
            self.certainty.code(),
            self.laterality.code(),
            self.text.as_str(),
        ]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
        parts.join(" ")
    }
}

/// The entry body for a list of diagnoses: one per line.
#[must_use]
pub fn render_all(items: &[Diagnosis]) -> String {
    items
        .iter()
        .map(Diagnosis::render)
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendering() {
        let d = Diagnosis {
            icd_code: Some("M54.5".into()),
            icd_version: Some("ICD-10-GM 2026".into()),
            text: "Kreuzschmerz".into(),
            certainty: Certainty::Gesichert,
            laterality: Laterality::Rechts,
        };
        assert_eq!(d.render(), "M54.5 G R Kreuzschmerz");
        let free = Diagnosis {
            icd_code: None,
            icd_version: None,
            text: "Erschöpfungssyndrom".into(),
            certainty: Certainty::Verdacht,
            laterality: Laterality::Keine,
        };
        assert_eq!(free.render(), "V Erschöpfungssyndrom");
        assert_eq!(
            render_all(&[d, free]),
            "M54.5 G R Kreuzschmerz\nV Erschöpfungssyndrom"
        );
    }

    #[test]
    fn codes_round_trip() {
        for c in Certainty::ALL {
            assert_eq!(Certainty::from_code(c.code()), Some(c));
        }
        for l in Laterality::ALL {
            assert_eq!(Laterality::from_code(l.code()), Some(l));
        }
    }
}
