//! The practice's own documents: patient information, records of processing,
//! measures, impact assessment, Verfahrensdokumentation (P3-22 to P3-24).
//!
//! The patient information is handed out, so it stays a marked draft until
//! the Inhaber has approved the text. The approval holds for exactly that
//! wording: changing an answer it contains, or a new version of the template,
//! makes it a draft again.

use std::path::Path;

use jiff::civil::Date;
use openprax_docs::compliance::{self, Account, ComplianceData, ComplianceDoc, Practice};
use openprax_domain::Permission;
use openprax_store::details::PracticeDetails;
use openprax_store::{PracticeInfo, SCHEMA_VERSION, StoreError};
use sha2::{Digest, Sha256};

use crate::{AppError, Session};

/// What the documents say about this workstation; the UI knows it.
#[derive(Debug, Clone, Default)]
pub struct Workstation {
    pub backup_dir: String,
    pub backup_hour: u32,
    pub idle_minutes: u64,
    /// openPrax looks for new versions by itself (P3-19).
    pub update_check: bool,
    pub version: String,
}

/// Whether the patient information may be handed out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeStatus {
    /// Answers without which the text would be wrong or incomplete.
    Incomplete(Vec<&'static str>),
    /// Complete, but nobody has approved it.
    Draft,
    /// Approved once, but the text has changed since.
    Changed,
    Approved(Date),
}

fn german(d: Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Store(StoreError::Invalid(message.into()))
}

/// What an approval holds for: the wording of the template, the answers that
/// are printed in it, and the period after which appointments are deleted.
fn fingerprint(
    source: &str,
    practice: &PracticeInfo,
    details: &PracticeDetails,
    months: u8,
) -> String {
    let mut h = Sha256::new();
    let months = months.to_string();
    for part in [
        source,
        &months,
        &practice.name,
        &practice.owner,
        &practice.address,
        &details.phone,
        &details.email,
        &details.officer,
        &details.authority,
        &details.recipients,
    ] {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part.as_bytes());
    }
    hex::encode(h.finalize())
}

fn notice_status(practice: &PracticeInfo, details: &PracticeDetails, months: u8) -> NoticeStatus {
    notice_status_of(
        &ComplianceDoc::PatientNotice.source(),
        practice,
        details,
        months,
    )
}

fn notice_status_of(
    source: &str,
    practice: &PracticeInfo,
    details: &PracticeDetails,
    months: u8,
) -> NoticeStatus {
    let missing: Vec<&'static str> = [
        ("Name der Praxis", practice.name.is_empty()),
        ("Inhaber", practice.owner.is_empty()),
        ("Anschrift", practice.address.is_empty()),
        (
            "Telefon oder E-Mail",
            details.phone.is_empty() && details.email.is_empty(),
        ),
        ("Aufsichtsbehörde", details.authority.is_empty()),
        ("Empfänger", details.recipients.is_empty()),
    ]
    .into_iter()
    .filter_map(|(label, missing)| missing.then_some(label))
    .collect();
    if !missing.is_empty() {
        return NoticeStatus::Incomplete(missing);
    }
    match details.notice_approval.split_once(' ') {
        Some((date, print)) if print == fingerprint(source, practice, details, months) => date
            .parse()
            .map_or(NoticeStatus::Changed, NoticeStatus::Approved),
        Some(_) => NoticeStatus::Changed,
        None => NoticeStatus::Draft,
    }
}

impl Session {
    /// Answers for the documents. Inhaber only.
    pub fn practice_details(&self) -> Result<PracticeDetails, AppError> {
        self.require(Permission::ManagePractice)?;
        Ok(self.store.practice_details()?)
    }

    /// Saves the letterhead and the answers. The approval of the patient
    /// information is not taken from `details`; see [`Self::approve_notice`].
    pub fn set_practice_details(
        &mut self,
        practice: &PracticeInfo,
        details: &PracticeDetails,
    ) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        if practice.name.trim().is_empty() || practice.owner.trim().is_empty() {
            return Err(invalid("Bitte Name und Inhaber der Praxis angeben."));
        }
        if self.store.practice()? != *practice {
            self.update_practice(practice)?;
        }
        let details = PracticeDetails {
            notice_approval: self.store.practice_details()?.notice_approval,
            ..details.clone()
        };
        let me = self.me();
        Ok(self.store.set_practice_details(me, &details)?)
    }

    /// Every role may know whether there is something to hand out.
    pub fn notice_status(&self) -> Result<NoticeStatus, AppError> {
        Ok(notice_status(
            &self.store.practice()?,
            &self.store.practice_details()?,
            self.calendar_values()?.delete_after_months,
        ))
    }

    /// The Inhaber has checked the patient information; from now on it is
    /// printed without the draft mark.
    pub fn approve_notice(&mut self, today: Date) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let practice = self.store.practice()?;
        let mut details = self.store.practice_details()?;
        let months = self.calendar_values()?.delete_after_months;
        if let NoticeStatus::Incomplete(missing) = notice_status(&practice, &details, months) {
            return Err(invalid(format!("Es fehlt noch: {}.", missing.join(", "))));
        }
        let print = fingerprint(
            &ComplianceDoc::PatientNotice.source(),
            &practice,
            &details,
            months,
        );
        details.notice_approval = format!("{today} {print}");
        let me = self.me();
        Ok(self.store.set_practice_details(me, &details)?)
    }

    /// One document as PDF. The patient information is for everyone who may
    /// hand it out, the others are for the Inhaber.
    pub fn compliance_pdf(
        &self,
        doc: ComplianceDoc,
        workstation: &Workstation,
        today: Date,
    ) -> Result<Vec<u8>, AppError> {
        self.require(if doc == ComplianceDoc::PatientNotice {
            Permission::WriteMasterData
        } else {
            Permission::ManagePractice
        })?;
        let practice = self.store.practice()?;
        let details = self.store.practice_details()?;
        let months = self.calendar_values()?.delete_after_months;
        let approved = match notice_status(&practice, &details, months) {
            NoticeStatus::Approved(date) => german(date),
            _ => String::new(),
        };
        let users = if doc == ComplianceDoc::ProcedureDocumentation {
            self.users()?
                .into_iter()
                .map(|u| Account {
                    name: u.display_name,
                    role: u.role.as_str().to_owned(),
                    active: u.active,
                })
                .collect()
        } else {
            Vec::new()
        };
        let time = |t: Option<jiff::Timestamp>| {
            t.map_or_else(
                || "noch nie".to_owned(),
                |t| {
                    t.to_zoned(jiff::tz::TimeZone::system())
                        .strftime("%d.%m.%Y, %H:%M Uhr")
                        .to_string()
                },
            )
        };
        let status = self.backup_status(jiff::Timestamp::now())?;
        let data = ComplianceData {
            practice: Practice {
                name: practice.name,
                owner: practice.owner,
                address: practice.address,
                tax_number: practice.tax_number,
                permit_authority: practice.permit_authority,
            },
            phone: details.phone,
            email: details.email,
            officer: details.officer,
            authority: details.authority,
            recipients: details.recipients,
            backup_place: details.backup_place,
            it_support: details.it_support,
            users,
            data_dir: self.data_dir().root().display().to_string(),
            backup_dir: workstation.backup_dir.clone(),
            backup_hour: workstation.backup_hour,
            idle_minutes: workstation.idle_minutes,
            update_check: workstation.update_check,
            last_backup: time(status.last_backup),
            last_test: time(status.last_restore_test),
            version: workstation.version.clone(),
            schema: SCHEMA_VERSION,
            date: german(today),
            appointment_months: months,
            therapists_own_only: !self.calendar_values()?.therapists_see_all,
            books: !(self.store.receipt_years()?.is_empty() && self.store.book_years()?.is_empty()),
            calendars: self.calendars_at_providers()?,
            approved,
        };
        Ok(compliance::pdf(doc, &data)?)
    }

    /// Writes one document to `dest`, never overwriting a file.
    pub fn save_compliance_pdf(
        &self,
        doc: ComplianceDoc,
        workstation: &Workstation,
        today: Date,
        dest: &Path,
    ) -> Result<(), AppError> {
        if dest.exists() {
            return Err(invalid(format!("{} existiert bereits", dest.display())));
        }
        let pdf = self.compliance_pdf(doc, workstation, today)?;
        std::fs::write(dest, pdf).map_err(|e| invalid(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_crypto::KdfParams;
    use openprax_domain::Role;
    use openprax_store::DataDir;
    use tempfile::TempDir;

    use super::*;
    use crate::{SetupRequest, setup_practice};

    const KDF: KdfParams = KdfParams::insecure_for_tests();
    const DAY: Date = date(2026, 12, 23);

    fn setup() -> (TempDir, DataDir, Session) {
        let tmp = TempDir::new().unwrap();
        let dir = DataDir::new(tmp.path().join("p"));
        let req = SetupRequest {
            practice: PracticeInfo {
                name: "Praxis".into(),
                owner: "Erika Musterfrau".into(),
                ..Default::default()
            },
            owner_login: "erika".into(),
            owner_name: "Erika".into(),
            owner_password: "ein-langes-passwort".into(),
        };
        let (s, _) = setup_practice(&dir, &req, KDF).unwrap();
        (tmp, dir, s)
    }

    fn answers() -> (PracticeInfo, PracticeDetails) {
        (
            PracticeInfo {
                name: "Praxis".into(),
                owner: "Erika Musterfrau".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
                ..Default::default()
            },
            PracticeDetails {
                phone: "0761 123456".into(),
                authority: "Aufsicht, www.example.org".into(),
                recipients: "Labor Muster".into(),
                ..Default::default()
            },
        )
    }

    /// A text nobody has checked, or that has changed since, is a draft.
    #[test]
    fn req_ds_5_notice_needs_the_owners_approval() {
        let (_t, _d, mut s) = setup();
        let NoticeStatus::Incomplete(missing) = s.notice_status().unwrap() else {
            panic!("nothing answered yet");
        };
        assert_eq!(missing.len(), 4, "{missing:?}");
        assert!(s.approve_notice(DAY).is_err());

        let (mut practice, mut details) = answers();
        s.set_practice_details(&practice, &details).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Draft);
        s.approve_notice(DAY).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Approved(DAY));

        // Not part of the text: still approved. An approval cannot be typed in.
        details.backup_place = "Tresor".into();
        details.notice_approval = "2020-01-01 abc".into();
        s.set_practice_details(&practice, &details).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Approved(DAY));

        practice.address = "Birkenweg 2, 12345 Musterstadt".into();
        s.set_practice_details(&practice, &details).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Changed);
        assert_eq!(s.practice().unwrap(), practice);
        assert_eq!(s.practice_details().unwrap().backup_place, "Tresor");
        let (report, _) = s.verify(None).unwrap();
        assert!(report.is_ok(), "{:?}", report.problems);
    }

    /// An approval holds for one wording: another template text is another
    /// fingerprint. Tested on the function itself, so that no template has to
    /// change for it.
    #[test]
    fn a_changed_template_text_turns_an_approval_into_a_draft() {
        let (practice, details) = answers();
        let approved = |source: &str, months| PracticeDetails {
            notice_approval: format!("{DAY} {}", fingerprint(source, &practice, &details, months)),
            ..details.clone()
        };
        let status = |source: &str, months| {
            notice_status_of(source, &practice, &approved("Text eins", 3), months)
        };
        assert_eq!(status("Text eins", 3), NoticeStatus::Approved(DAY));
        assert_eq!(status("Text zwei", 3), NoticeStatus::Changed);
        assert_ne!(
            fingerprint("Text eins", &practice, &details, 3),
            fingerprint("Text zwei", &practice, &details, 3)
        );
        // The real template is part of it.
        let real = fingerprint(
            &ComplianceDoc::PatientNotice.source(),
            &practice,
            &details,
            3,
        );
        assert_ne!(real, fingerprint("", &practice, &details, 3));
        // The period is printed in the notice: another one is another text.
        assert_eq!(status("Text eins", 4), NoticeStatus::Changed);
    }

    /// The notice says after how many months appointments are deleted; if the
    /// practice sets another period, the approved text is a draft again.
    #[test]
    fn a_changed_deletion_period_turns_an_approval_into_a_draft() {
        let (_t, _d, mut s) = setup();
        let (practice, details) = answers();
        s.set_practice_details(&practice, &details).unwrap();
        s.approve_notice(DAY).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Approved(DAY));
        let mut settings = s.calendar_settings().unwrap();
        settings.delete_after_months = 6;
        s.set_calendar_settings(&settings).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Changed);
        s.approve_notice(DAY).unwrap();
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Approved(DAY));
    }

    /// The records of processing follow the setting of who sees whose
    /// appointments (E-18). The patient information does not mention it, so
    /// its approval holds.
    #[test]
    fn the_records_of_processing_follow_the_calendar_rights() {
        let (_t, _d, mut s) = setup();
        let (practice, details) = answers();
        s.set_practice_details(&practice, &details).unwrap();
        s.approve_notice(DAY).unwrap();
        let w = Workstation::default();
        let records = |s: &Session| {
            s.compliance_pdf(ComplianceDoc::ProcessingRecords, &w, DAY)
                .unwrap()
        };
        let before = records(&s);
        assert!(before == records(&s), "nothing else differs");
        let mut settings = s.calendar_settings().unwrap();
        settings.therapists_see_all = false;
        s.set_calendar_settings(&settings).unwrap();
        assert!(before != records(&s));
        assert_eq!(s.notice_status().unwrap(), NoticeStatus::Approved(DAY));
    }

    #[test]
    fn documents_are_for_the_owner_except_the_notice() {
        let (t, dir, mut s) = setup();
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let w = Workstation::default();
        let file = t.path().join("tom.pdf");
        s.save_compliance_pdf(ComplianceDoc::Measures, &w, DAY, &file)
            .unwrap();
        assert!(
            s.save_compliance_pdf(ComplianceDoc::Measures, &w, DAY, &file)
                .is_err(),
            "never overwrites"
        );
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        for doc in ComplianceDoc::ALL {
            let allowed = eva.compliance_pdf(doc, &w, DAY).is_ok();
            assert_eq!(allowed, doc == ComplianceDoc::PatientNotice, "{doc:?}");
        }
        let (practice, details) = answers();
        assert!(matches!(
            eva.set_practice_details(&practice, &details),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(eva.approve_notice(DAY), Err(AppError::Forbidden)));
        assert!(eva.practice_details().is_err());
    }
}
