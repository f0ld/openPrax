//! Consents (P2-15). Recording and revoking are audited; a revoked consent
//! stays in the record with its revocation date. Giving it again creates a
//! new consent.

use jiff::civil::Date;
use openprax_domain::consent::ConsentKind;
use openprax_domain::{PatientId, UserId};
use rusqlite::{OptionalExtension, Row, params};

use crate::audit::{self, Op};
use crate::{Store, StoreError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consent {
    pub id: String,
    pub patient_id: PatientId,
    pub kind: ConsentKind,
    pub granted_at: Date,
    pub revoked_at: Option<Date>,
    /// Signed scan, an attachment of the same patient.
    pub document_id: Option<String>,
}

impl Consent {
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.revoked_at.is_none()
    }
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Consent> {
    let conv = |e: Box<dyn std::error::Error + Send + Sync>| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e)
    };
    let patient: String = r.get(1)?;
    let kind: String = r.get(2)?;
    let granted: String = r.get(3)?;
    let revoked: Option<String> = r.get(4)?;
    Ok(Consent {
        id: r.get(0)?,
        patient_id: patient.parse().map_err(|e| conv(Box::new(e)))?,
        kind: ConsentKind::from_code(&kind).ok_or_else(|| {
            conv(Box::new(std::io::Error::other(format!(
                "unknown consent kind {kind}"
            ))))
        })?,
        granted_at: granted.parse().map_err(|e| conv(Box::new(e)))?,
        revoked_at: revoked
            .map(|d| d.parse().map_err(|e| conv(Box::new(e))))
            .transpose()?,
        document_id: r.get(5)?,
    })
}

const COLUMNS: &str = "id, patient_id, kind, granted_at, revoked_at, document_id";

impl Store {
    /// Records a consent given on `granted_at` (not in the future).
    pub fn add_consent(
        &mut self,
        actor: UserId,
        patient: PatientId,
        kind: ConsentKind,
        granted_at: Date,
        document_id: Option<&str>,
    ) -> Result<Consent, StoreError> {
        if granted_at > jiff::Zoned::now().date() {
            return Err(StoreError::Invalid(
                "Das Datum der Einwilligung liegt in der Zukunft.".into(),
            ));
        }
        if self.patient(patient)?.is_none() {
            return Err(StoreError::Invalid("Patient nicht gefunden".into()));
        }
        if let Some(doc) = document_id {
            let owner: Option<String> = self
                .conn()
                .query_row(
                    "SELECT patient_id FROM attachment WHERE id = ?1",
                    [doc],
                    |r| r.get(0),
                )
                .optional()?;
            if owner.as_deref() != Some(patient.to_string().as_str()) {
                return Err(StoreError::Invalid(
                    "Das Dokument gehört nicht zu diesem Patienten.".into(),
                ));
            }
        }
        let id = uuid::Uuid::now_v7().to_string();
        self.write(Some(actor), |tx| {
            tx.execute(
                "INSERT INTO consent (id, patient_id, kind, granted_at, revoked_at, document_id, author_id) \
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6)",
                params![id, patient.to_string(), kind.code(), granted_at.to_string(), document_id, actor.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "consent", &id, Op::Insert)
        })?;
        Ok(self.consent(&id)?.expect("just inserted"))
    }

    /// Records the revocation on `revoked_at`. A consent is revoked only once.
    pub fn revoke_consent(
        &mut self,
        actor: UserId,
        id: &str,
        revoked_at: Date,
    ) -> Result<Consent, StoreError> {
        let c = self
            .consent(id)?
            .ok_or_else(|| StoreError::Invalid("Einwilligung nicht gefunden".into()))?;
        if !c.is_active() {
            return Err(StoreError::Invalid(
                "Diese Einwilligung ist bereits widerrufen.".into(),
            ));
        }
        if revoked_at < c.granted_at || revoked_at > jiff::Zoned::now().date() {
            return Err(StoreError::Invalid(
                "Das Widerrufsdatum ist ungültig.".into(),
            ));
        }
        self.write(Some(actor), |tx| {
            tx.execute(
                "UPDATE consent SET revoked_at = ?1 WHERE id = ?2",
                params![revoked_at.to_string(), id],
            )?;
            audit::record_row(tx, Some(actor), "consent", id, Op::Update)
        })?;
        Ok(self.consent(id)?.expect("exists"))
    }

    pub fn consent(&self, id: &str) -> Result<Option<Consent>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM consent WHERE id = ?1"),
                [id],
                from_row,
            )
            .optional()?)
    }

    /// All consents of a patient: active first, then by date, newest first.
    pub fn consents(&self, patient: PatientId) -> Result<Vec<Consent>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT {COLUMNS} FROM consent WHERE patient_id = ?1 \
             ORDER BY revoked_at IS NOT NULL, granted_at DESC, id DESC"
        ))?;
        Ok(stmt
            .query_map([patient.to_string()], from_row)?
            .collect::<Result<_, _>>()?)
    }

    /// Whether the patient currently consents to `kind` (for e-mail and
    /// reminders in later phases).
    pub fn has_consent(&self, patient: PatientId, kind: ConsentKind) -> Result<bool, StoreError> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM consent WHERE patient_id = ?1 AND kind = ?2 AND revoked_at IS NULL)",
            params![patient.to_string(), kind.code()],
            |r| r.get(0),
        )?)
    }
}
