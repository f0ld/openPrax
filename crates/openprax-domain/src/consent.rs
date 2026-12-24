//! Patient consents (P2-15, spec 6.1 `consent`): what the patient agreed to,
//! when, and whether it was revoked. Revocation never deletes the record.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConsentKind {
    /// Contact by e-mail (documents only as encrypted PDF, REQ-SEC-2).
    EmailKontakt,
    /// Appointment reminders by e-mail or SMS (Phase 5b).
    Terminerinnerung,
    /// Passing data to other practitioners or labs.
    Datenweitergabe,
    /// Photo documentation.
    Fotodokumentation,
    /// Receipt of the data-protection notice (Art. 13 DSGVO).
    Datenschutzhinweis,
}

impl ConsentKind {
    pub const ALL: [ConsentKind; 5] = [
        ConsentKind::Datenschutzhinweis,
        ConsentKind::EmailKontakt,
        ConsentKind::Terminerinnerung,
        ConsentKind::Datenweitergabe,
        ConsentKind::Fotodokumentation,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            ConsentKind::EmailKontakt => "email",
            ConsentKind::Terminerinnerung => "reminder",
            ConsentKind::Datenweitergabe => "data_sharing",
            ConsentKind::Fotodokumentation => "photos",
            ConsentKind::Datenschutzhinweis => "privacy_notice",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            ConsentKind::EmailKontakt => "Kontakt per E-Mail",
            ConsentKind::Terminerinnerung => "Terminerinnerungen",
            ConsentKind::Datenweitergabe => "Datenweitergabe an Mitbehandelnde",
            ConsentKind::Fotodokumentation => "Fotodokumentation",
            ConsentKind::Datenschutzhinweis => "Datenschutzhinweis erhalten",
        }
    }

    /// What the date stands for: a consent is given, a notice handed out.
    #[must_use]
    pub const fn date_label(self) -> &'static str {
        match self {
            ConsentKind::Datenschutzhinweis => "ausgehändigt am",
            _ => "erteilt am",
        }
    }

    /// What revoking means in practice; shown in the confirmation (spec 4, UX 5).
    #[must_use]
    pub const fn revoke_consequence(self) -> &'static str {
        match self {
            ConsentKind::EmailKontakt => {
                "openPrax bietet für diese Person keinen E-Mail-Versand mehr an."
            }
            ConsentKind::Terminerinnerung => "Es werden keine Terminerinnerungen mehr verschickt.",
            ConsentKind::Datenweitergabe => {
                "Daten dürfen nicht mehr an Mitbehandelnde weitergegeben werden."
            }
            ConsentKind::Fotodokumentation => {
                "Es dürfen keine neuen Fotos mehr aufgenommen werden."
            }
            ConsentKind::Datenschutzhinweis => {
                "Der Erhalt des Datenschutzhinweises gilt als nicht mehr dokumentiert."
            }
        }
    }

    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.code() == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for k in ConsentKind::ALL {
            assert_eq!(ConsentKind::from_code(k.code()), Some(k));
            assert!(!k.revoke_consequence().is_empty());
        }
    }
}
