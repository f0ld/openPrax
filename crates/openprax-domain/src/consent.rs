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
    /// Receipt of the information on the expected costs (§ 630c Abs. 3 BGB).
    Kosteninformation,
    /// The treatment contract (§ 630a BGB), signed. The law asks for no form;
    /// many practices have one signed all the same.
    Behandlungsvertrag,
}

impl ConsentKind {
    pub const ALL: [ConsentKind; 7] = [
        ConsentKind::Datenschutzhinweis,
        ConsentKind::Behandlungsvertrag,
        ConsentKind::Kosteninformation,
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
            ConsentKind::Kosteninformation => "cost_information",
            ConsentKind::Behandlungsvertrag => "treatment_contract",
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
            ConsentKind::Kosteninformation => "Kosteninformation erhalten",
            ConsentKind::Behandlungsvertrag => "Behandlungsvertrag unterschrieben",
        }
    }

    /// What the date stands for: a consent is given, a notice handed out, a
    /// contract signed.
    #[must_use]
    pub const fn date_label(self) -> &'static str {
        match self {
            ConsentKind::Datenschutzhinweis | ConsentKind::Kosteninformation => "ausgehändigt am",
            ConsentKind::Behandlungsvertrag => "unterschrieben am",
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
            ConsentKind::Kosteninformation => {
                "Der Erhalt der Kosteninformation gilt als nicht mehr dokumentiert."
            }
            ConsentKind::Behandlungsvertrag => {
                "Der Behandlungsvertrag gilt als beendet. Der Eintrag bleibt mit dem heutigen Datum erhalten."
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
