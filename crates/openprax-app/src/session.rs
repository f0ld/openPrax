use std::path::Path;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, Zoned};

use openprax_crypto::{KdfParams, MasterKey, RecoveryKey};
use openprax_domain::consent::ConsentKind;
use openprax_domain::diagnosis::Diagnosis;
use openprax_domain::entry::{EntryDraft, EntryKind, parse_quick_entry};
use openprax_domain::patient::MasterData;
use openprax_domain::patient::PatientStatus;
use openprax_domain::search::PatientQuery;
use openprax_domain::snippet;
use openprax_domain::{EntryId, PatientId};
use openprax_domain::{Permission, Role, UserId};
use openprax_store::access::{AccessQuery, AccessRecord};
use openprax_store::audit::{Hash, VerifyReport};
use openprax_store::backup::{AnchorReport, BackupJob, BackupReport};
use openprax_store::book_purge::{BookPurgeReport, BookYear, DeletedBookYear};
use openprax_store::consents::Consent;
use openprax_store::entries::{EntryVersion, TimelineEntry};
use openprax_store::fulltext::FulltextHit;
use openprax_store::icd::IcdHit;
use openprax_store::invoices::InvoiceFilter;
use openprax_store::job::{Cancel, CheckJob, CheckReport};
use openprax_store::patient_files::Attachment;
use openprax_store::patients::{PatientHit, PatientList, PatientRecord, SearchResult};
use openprax_store::purge::{DeletionLogEntry, PurgeReport};
use openprax_store::retention::{BlockedItem, RetentionInfo, ReviewItem};
use openprax_store::snippets::Snippet;
use openprax_store::users::{User, unlock};
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};

/// It is printed in one line below the name.
const MAX_PROFESSION: usize = 200;

fn checked_profession(text: &str) -> Result<String, AppError> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > MAX_PROFESSION {
        return Err(AppError::Store(StoreError::Invalid(format!(
            "Die Berufsbezeichnung darf höchstens {MAX_PROFESSION} Zeichen lang sein."
        ))));
    }
    Ok(text)
}

/// Key of an account's own profession in the details of the practice.
fn profession_key(user: UserId) -> String {
    format!("profession:{user}")
}

/// Default idle time before auto-lock (spec 7.1).
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_mins(5);

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("Keine Berechtigung für diese Aktion")]
    Forbidden,
    #[error("Anmeldename oder Passwort falsch")]
    BadCredentials,
    /// Bank details and access for an Inhaber: see [`Session::with_password`].
    #[error("Bitte bestätigen Sie die Änderung mit Ihrem eigenen Passwort.")]
    PasswordNeeded,
    #[error("Das Passwort ist falsch. Es wurde nichts geändert.")]
    WrongPassword,
    #[error("Die Sitzung ist gesperrt")]
    Locked,
    #[error(
        "Dieser Datensatz ist gesperrt. Öffnen nur durch die Praxisinhaberin bzw. den Praxisinhaber mit Angabe eines Grundes."
    )]
    RecordBlocked,
    #[error("Patient nicht gefunden")]
    NotFound,
    #[error(transparent)]
    Document(#[from] openprax_docs::DocError),
    #[error(transparent)]
    Statement(#[from] crate::camt::CamtError),
    #[error(transparent)]
    EInvoice(#[from] crate::einvoice::EInvoiceError),
}

/// What the setup wizard collects (spec 7.1, screen 1).
#[derive(Debug, Clone)]
pub struct SetupRequest {
    pub practice: PracticeInfo,
    pub owner_login: String,
    pub owner_name: String,
    pub owner_password: String,
}

/// Creates a new practice with its Inhaber account and recovery key. The
/// returned recovery key must be shown and printed once, then dropped.
pub fn setup_practice(
    dir: &DataDir,
    req: &SetupRequest,
    kdf: KdfParams,
) -> Result<(Session, RecoveryKey), AppError> {
    let key = MasterKey::generate();
    let mut store = Store::create(dir, &key, &req.practice)?.with_kdf(kdf);
    let owner = store.create_user(
        None,
        &req.owner_login,
        &req.owner_name,
        Role::Inhaber,
        &req.owner_password,
    )?;
    let recovery = RecoveryKey::generate();
    store.set_recovery_key(Some(owner.id), &recovery)?;
    tracing::info!("Einrichtung abgeschlossen");
    Ok((Session::new(store, owner), recovery))
}

/// An unlocked practice with a signed-in user.
#[derive(Debug)]
pub struct Session {
    pub(crate) store: Store,
    user: User,
    last_activity: Instant,
    idle_timeout: Duration,
    /// The blocked record the Inhaber opened with a logged reason; it stays
    /// readable (not writable) until another record is opened.
    blocked_open: Option<PatientId>,
    /// Only while [`Session::with_password`] runs.
    confirmed: bool,
}

/// An entry is about something that has happened.
fn check_past(at: Timestamp, now: Timestamp) -> Result<(), AppError> {
    if at <= now {
        return Ok(());
    }
    Err(AppError::Store(StoreError::Invalid(
        "Ein Eintrag kann nicht in der Zukunft liegen.".into(),
    )))
}

impl Session {
    fn new(store: Store, user: User) -> Self {
        Self {
            store,
            user,
            last_activity: Instant::now(),
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            blocked_open: None,
            confirmed: false,
        }
    }

    /// Signs in with login and password (P1-07).
    pub fn unlock(dir: &DataDir, login: &str, password: &str) -> Result<Self, AppError> {
        Self::unlock_with_kdf(dir, login, password, KdfParams::default())
    }

    pub fn unlock_with_kdf(
        dir: &DataDir,
        login: &str,
        password: &str,
        kdf: KdfParams,
    ) -> Result<Self, AppError> {
        let (user_id, key) = match unlock(dir, login, password) {
            Ok(v) => v,
            Err(StoreError::UnknownUser(_) | StoreError::Crypto(_)) => {
                return Err(AppError::BadCredentials);
            }
            Err(e) => return Err(e.into()),
        };
        let store = Store::open(dir, &key)?.with_kdf(kdf);
        let user = store
            .user(user_id)?
            .filter(|u| u.active)
            .ok_or(AppError::BadCredentials)?;
        tracing::info!("Anmeldung");
        Ok(Self::new(store, user))
    }

    #[must_use]
    pub fn user(&self) -> &User {
        &self.user
    }

    #[must_use]
    pub fn data_dir(&self) -> &DataDir {
        self.store.data_dir()
    }

    pub fn set_idle_timeout(&mut self, timeout: Duration) {
        self.idle_timeout = timeout;
    }

    /// Call on every user interaction.
    pub fn touch(&mut self, now: Instant) {
        self.last_activity = now;
    }

    /// Whether the session should auto-lock. The UI checks this on a timer
    /// and on OS sleep, then calls [`Session::lock`].
    #[must_use]
    pub fn is_idle(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_activity) >= self.idle_timeout
    }

    /// Locks: closes the database and wipes the key from memory. Returns the
    /// data directory for the unlock screen.
    #[must_use]
    pub fn lock(self) -> DataDir {
        let dir = self.store.data_dir().clone();
        drop(self.store);
        tracing::info!("Sitzung gesperrt");
        dir
    }

    pub(crate) fn require(&self, permission: Permission) -> Result<(), AppError> {
        if self.user.role.allows(permission) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    pub(crate) fn me(&self) -> UserId {
        self.user.id
    }

    /// Does one thing for which the password is asked again: somebody at an
    /// unlocked screen must not send the money of the patients elsewhere (threat
    /// T30), nor get around that with a password or an account of their own.
    /// Nothing stays allowed afterwards. Takes as long as signing in.
    pub fn with_password<R>(
        &mut self,
        password: &str,
        act: impl FnOnce(&mut Self) -> Result<R, AppError>,
    ) -> Result<R, AppError> {
        if !self.store.is_password_of(&self.user.login, password)? {
            tracing::warn!("Falsches Passwort bei einer Bestätigung");
            return Err(AppError::WrongPassword);
        }
        self.confirmed = true;
        let result = act(self);
        self.confirmed = false;
        result
    }

    /// For what is only done within [`Session::with_password`].
    pub(crate) fn require_password(&self) -> Result<(), AppError> {
        if self.confirmed {
            Ok(())
        } else {
            Err(AppError::PasswordNeeded)
        }
    }

    fn is_inhaber(&self, user: UserId) -> Result<bool, AppError> {
        Ok(self
            .store
            .user(user)?
            .is_some_and(|u| u.role == Role::Inhaber))
    }

    // --- Practice ---

    pub fn practice(&self) -> Result<PracticeInfo, AppError> {
        Ok(self.store.practice()?)
    }

    pub fn update_practice(&mut self, p: &PracticeInfo) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        Ok(self.store.update_practice(self.me(), p)?)
    }

    // --- Users (P1-06) ---

    pub fn users(&self) -> Result<Vec<User>, AppError> {
        self.require(Permission::ManageUsers)?;
        Ok(self.store.users()?)
    }

    pub fn create_user(
        &mut self,
        login: &str,
        name: &str,
        role: Role,
        password: &str,
    ) -> Result<User, AppError> {
        self.require(Permission::ManageUsers)?;
        if role == Role::Inhaber {
            self.require_password()?;
        }
        Ok(self
            .store
            .create_user(Some(self.me()), login, name, role, password)?)
    }

    /// Users change their own password; the Inhaber may reset anyone's. One's
    /// own and that of an Inhaber only [with the password](Self::with_password).
    pub fn change_password(&mut self, user: UserId, new_password: &str) -> Result<(), AppError> {
        if user != self.me() {
            self.require(Permission::ManageUsers)?;
        }
        if user == self.me() || self.is_inhaber(user)? {
            self.require_password()?;
        }
        Ok(self.store.change_password(self.me(), user, new_password)?)
    }

    pub fn set_role(&mut self, user: UserId, role: Role) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        if role == Role::Inhaber && !self.is_inhaber(user)? {
            self.require_password()?;
        }
        Ok(self.store.set_role(self.me(), user, role)?)
    }

    /// Corrects the name shown and printed for an account.
    pub fn rename_user(&mut self, user: UserId, name: &str) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        self.store.rename_user(self.me(), user, name)?;
        if user == self.me()
            && let Some(me) = self.store.user(user)?
        {
            self.user = me;
        }
        Ok(())
    }

    /// Names the account had before, one per line.
    pub fn former_names(&self, user: UserId) -> Result<String, AppError> {
        self.require(Permission::ManageUsers)?;
        Ok(self.store.former_names(user)?)
    }

    /// What is printed as profession below the name of this account; empty if
    /// it is the one of the practice.
    pub fn user_profession(&self, user: UserId) -> Result<String, AppError> {
        self.require(Permission::ManageUsers)?;
        Ok(self.store.details(&[&profession_key(user)])?.remove(0))
    }

    /// Sheets issued before stay as they were printed.
    pub fn set_user_profession(&mut self, user: UserId, text: &str) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        if self.store.user(user)?.is_none() {
            return Err(AppError::NotFound);
        }
        let text = checked_profession(text)?;
        let me = self.me();
        Ok(self
            .store
            .set_details(me, &[(&profession_key(user), &text)])?)
    }

    /// Both at once, as the form shows them: if one is refused, the other is
    /// not changed either.
    pub fn set_name_and_profession(
        &mut self,
        user: UserId,
        name: &str,
        profession: &str,
    ) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        checked_profession(profession)?;
        self.rename_user(user, name)?;
        self.set_user_profession(user, profession)
    }

    /// The profession of who is logged in, or the one of the practice.
    pub(crate) fn my_profession(&self) -> Result<String, AppError> {
        let mut found = self
            .store
            .details(&[&profession_key(self.me()), "profession"])?;
        let practice = found.pop().unwrap_or_default();
        Ok(found.pop().filter(|p| !p.is_empty()).unwrap_or(practice))
    }

    pub fn deactivate_user(&mut self, user: UserId) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        Ok(self.store.set_active(self.me(), user, false, None)?)
    }

    pub fn reactivate_user(&mut self, user: UserId, new_password: &str) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        if self.is_inhaber(user)? {
            self.require_password()?;
        }
        Ok(self
            .store
            .set_active(self.me(), user, true, Some(new_password))?)
    }

    pub fn set_recovery_key(&mut self) -> Result<RecoveryKey, AppError> {
        self.require(Permission::ManageUsers)?;
        let rk = RecoveryKey::generate();
        self.store.set_recovery_key(Some(self.me()), &rk)?;
        Ok(rk)
    }

    // --- Patients (P2-03, P2-04, P2-20) ---

    /// Searches patients by the text typed into the search field.
    pub fn search_patients(&self, query: &str, limit: usize) -> Result<SearchResult, AppError> {
        self.list_patients(query, &PatientList::everybody(), limit)
    }

    /// The same, narrowed to a status and in a chosen order.
    pub fn list_patients(
        &self,
        query: &str,
        list: &PatientList,
        limit: usize,
    ) -> Result<SearchResult, AppError> {
        self.require(Permission::ReadMasterData)?;
        Ok(self
            .store
            .search_patients(&PatientQuery::parse(query), list, limit, false)?)
    }

    /// The status of a patient, and the day of the last contact.
    pub fn patient_status(
        &self,
        id: PatientId,
        today: Date,
    ) -> Result<(PatientStatus, Date), AppError> {
        self.require(Permission::ReadMasterData)?;
        self.store
            .patient_status(id, today)?
            .ok_or(AppError::NotFound)
    }

    /// Whether somebody has marked the patient as deceased.
    pub fn is_deceased(&self, id: PatientId) -> Result<bool, AppError> {
        self.require(Permission::ReadMasterData)?;
        Ok(self.store.is_deceased(id)?)
    }

    /// Marks a patient as deceased, or takes the mark back. It changes nothing
    /// else: the record is kept as long as before (A-91).
    pub fn set_deceased(&mut self, id: PatientId, dead: bool) -> Result<(), AppError> {
        self.require(Permission::WriteMasterData)?;
        self.check_not_blocked(id)?;
        let me = self.me();
        Ok(self.store.set_deceased(me, id, dead)?)
    }

    /// The master data of patients found by a search.
    pub fn patients_of_hits(&self, hits: &[PatientHit]) -> Result<Vec<PatientRecord>, AppError> {
        self.require(Permission::ReadMasterData)?;
        let records = hits.iter().map(|h| self.store.patient(h.id));
        Ok(records
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect())
    }

    /// Patients that look like the same person (spec 7.2 duplicate warning).
    pub fn find_duplicates(&self, data: &MasterData) -> Result<Vec<PatientHit>, AppError> {
        self.require(Permission::ReadMasterData)?;
        Ok(self.store.find_duplicates(data)?)
    }

    pub fn create_patient(&mut self, data: &MasterData) -> Result<PatientRecord, AppError> {
        self.require(Permission::WriteMasterData)?;
        let me = self.me();
        Ok(self.store.create_patient(me, data)?)
    }

    pub fn update_patient(
        &mut self,
        id: PatientId,
        data: &MasterData,
        reason: &str,
    ) -> Result<PatientRecord, AppError> {
        self.require(Permission::WriteMasterData)?;
        self.check_not_blocked(id)?;
        let me = self.me();
        Ok(self.store.update_patient(me, id, data, reason)?)
    }

    /// Opens a patient's record and writes the access log (REQ-DS-2). A
    /// blocked record opens only for the Inhaber with a reason, which is logged.
    pub fn open_patient(
        &mut self,
        id: PatientId,
        blocked_reason: Option<&str>,
    ) -> Result<PatientRecord, AppError> {
        self.require(Permission::ReadMasterData)?;
        // A deleted record has no master data left: not found, not blocked.
        let record = self.store.patient(id)?.ok_or(AppError::NotFound)?;
        let blocked = self.store.is_blocked(id)?;
        let action = match (blocked, blocked_reason.map(str::trim)) {
            (false, _) => "open".to_owned(),
            (true, Some(reason))
                if !reason.is_empty() && self.user.role.allows(Permission::ReadBlocked) =>
            {
                format!("open_blocked: {reason}")
            }
            (true, _) => return Err(AppError::RecordBlocked),
        };
        let me = self.me();
        self.store.log_access(me, Some(&id.to_string()), &action)?;
        self.blocked_open = blocked.then_some(id);
        Ok(record)
    }

    /// Every version of the master data (spec 7.1 screen 7). Logged like an open.
    pub fn patient_history(&mut self, id: PatientId) -> Result<Vec<PatientRecord>, AppError> {
        self.require(Permission::ReadMasterData)?;
        self.check_readable(id)?;
        let me = self.me();
        self.store
            .log_access(me, Some(&id.to_string()), "history")?;
        Ok(self.store.patient_history(id)?)
    }

    /// Blocks or unblocks a record (*Sperrung*, REQ-DS-4). Inhaber only.
    pub fn set_blocked(
        &mut self,
        id: PatientId,
        blocked: bool,
        reason: &str,
    ) -> Result<(), AppError> {
        self.require(Permission::BlockRecords)?;
        let me = self.me();
        self.store.set_blocked(me, id, blocked, reason)?;
        // The Inhaber who blocks a record may keep reading it.
        self.blocked_open = blocked.then_some(id);
        Ok(())
    }

    /// For changes: a blocked record is restricted (Art. 18 DSGVO).
    pub(crate) fn check_not_blocked(&self, id: PatientId) -> Result<(), AppError> {
        if self.store.is_blocked(id)? {
            Err(AppError::RecordBlocked)
        } else {
            Ok(())
        }
    }

    /// For reading: a blocked record only after it was opened with a reason.
    pub(crate) fn check_readable(&self, id: PatientId) -> Result<(), AppError> {
        if self.blocked_open == Some(id) {
            Ok(())
        } else {
            self.check_not_blocked(id)
        }
    }

    // --- Karteikarte entries (P2-07, P2-08, P2-10) ---

    /// Saves quick-entry text: a prefix like `A:` sets the kind (spec 7.2).
    pub fn add_quick_entry(
        &mut self,
        patient: PatientId,
        text: &str,
    ) -> Result<TimelineEntry, AppError> {
        let (kind, body) = parse_quick_entry(&self.expand_snippets(text));
        self.add_entry(patient, kind, &body, None)
    }

    /// The same about something that happened before, such as an appointment
    /// yesterday. When it was written stays visible (§ 630f BGB).
    pub fn add_quick_entry_about(
        &mut self,
        patient: PatientId,
        text: &str,
        at: Timestamp,
        now: Timestamp,
    ) -> Result<TimelineEntry, AppError> {
        check_past(at, now)?;
        let (kind, body) = parse_quick_entry(&self.expand_snippets(text));
        self.add_entry(patient, kind, &body, Some(at))
    }

    pub fn add_entry(
        &mut self,
        patient: PatientId,
        kind: EntryKind,
        body: &str,
        created_at: Option<Timestamp>,
    ) -> Result<TimelineEntry, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self.store.add_entry(me, patient, kind, body, created_at)?)
    }

    /// Corrects an entry by writing a new version (REQ-DOC-2).
    pub fn correct_entry(
        &mut self,
        id: EntryId,
        body: &str,
        reason: &str,
    ) -> Result<TimelineEntry, AppError> {
        self.require(Permission::WriteClinical)?;
        let patient = self.store.entry_patient(id)?.ok_or(AppError::NotFound)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self.store.correct_entry(me, id, body, reason)?)
    }

    /// A page of the timeline; see [`Store::timeline`].
    pub fn timeline(
        &self,
        patient: PatientId,
        limit: usize,
        before: Option<&TimelineEntry>,
    ) -> Result<Vec<TimelineEntry>, AppError> {
        self.require(Permission::ReadClinical)?;
        self.check_readable(patient)?;
        Ok(self.store.timeline(patient, limit, before)?)
    }

    pub fn entry_count(&self, patient: PatientId) -> Result<usize, AppError> {
        self.require(Permission::ReadClinical)?;
        Ok(self.store.entry_count(patient)?)
    }

    /// Every version of an entry (history view).
    pub fn entry_history(&mut self, id: EntryId) -> Result<Vec<EntryVersion>, AppError> {
        self.require(Permission::ReadClinical)?;
        let patient = self.store.entry_patient(id)?.ok_or(AppError::NotFound)?;
        self.check_readable(patient)?;
        let me = self.me();
        self.store
            .log_access(me, Some(&patient.to_string()), "entry_history")?;
        Ok(self.store.entry_history(id)?)
    }

    /// Autosaves the unsaved entry text for a patient (P2-09). Empty text removes it.
    pub fn save_draft(&mut self, patient: PatientId, draft: &EntryDraft) -> Result<(), AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self.store.save_draft(me, patient, &draft.stored())?)
    }

    /// The current user's draft for a patient.
    pub fn draft(&self, patient: PatientId) -> Result<Option<EntryDraft>, AppError> {
        self.require(Permission::WriteClinical)?;
        let stored = self.store.draft(self.me(), patient)?;
        Ok(stored.as_deref().map(EntryDraft::from_stored))
    }

    // --- Textbausteine (P2-11) ---

    pub fn snippets(&self) -> Result<Vec<Snippet>, AppError> {
        self.require(Permission::WriteClinical)?;
        Ok(self.store.snippets()?)
    }

    pub fn save_snippet(&mut self, shortcut: &str, text: &str) -> Result<Snippet, AppError> {
        self.require(Permission::WriteClinical)?;
        let me = self.me();
        Ok(self.store.save_snippet(me, shortcut, text)?)
    }

    pub fn delete_snippet(&mut self, shortcut: &str) -> Result<(), AppError> {
        self.require(Permission::WriteClinical)?;
        let me = self.me();
        Ok(self.store.delete_snippet(me, shortcut)?)
    }

    /// Live expansion while typing: see [`snippet::expand_last`].
    #[must_use]
    pub fn expand_snippet_while_typing(&self, text: &str) -> Option<String> {
        snippet::expand_last(text, |k| self.store.snippet_text(k).ok().flatten())
    }

    /// Expands every `#kürzel` in `text`.
    #[must_use]
    pub fn expand_snippets(&self, text: &str) -> String {
        snippet::expand_all(text, |k| self.store.snippet_text(k).ok().flatten())
    }

    // --- Diagnoses and ICD-10-GM (P2-12, P2-13) ---

    /// Searches the imported ICD-10-GM catalogue.
    pub fn search_icd(&self, query: &str, limit: usize) -> Result<Vec<IcdHit>, AppError> {
        self.require(Permission::ReadClinical)?;
        Ok(self.store.search_icd(query, limit)?)
    }

    /// The newest imported catalogue version, if any.
    pub fn icd_version(&self) -> Result<Option<String>, AppError> {
        Ok(self.store.icd_versions()?.into_iter().next())
    }

    /// Imports a BfArM ICD-10-GM download (ClaML) or a `code;title` list.
    pub fn import_icd(
        &mut self,
        bytes: &[u8],
        fallback_version: &str,
    ) -> Result<(String, usize), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        openprax_catalogs::icd::import(&mut self.store, me, bytes, fallback_version).map_err(|e| {
            match e {
                openprax_catalogs::icd::ImportError::Store(s) => AppError::Store(s),
                openprax_catalogs::icd::ImportError::Parse(p) => {
                    AppError::Store(StoreError::Invalid(p.to_string()))
                }
            }
        })
    }

    /// Saves a Diagnose entry with structured diagnoses.
    pub fn add_diagnoses(
        &mut self,
        patient: PatientId,
        items: &[Diagnosis],
    ) -> Result<TimelineEntry, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self.store.add_diagnoses(me, patient, items, None)?)
    }

    /// The same made on an earlier day, see [`Session::add_quick_entry_about`].
    pub fn add_diagnoses_about(
        &mut self,
        patient: PatientId,
        items: &[Diagnosis],
        at: Timestamp,
        now: Timestamp,
    ) -> Result<TimelineEntry, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        check_past(at, now)?;
        let me = self.me();
        Ok(self.store.add_diagnoses(me, patient, items, Some(at))?)
    }

    // --- Attachments (P2-14) ---

    /// Attaches a file to a patient's record; it is stored encrypted.
    pub fn add_attachment(
        &mut self,
        patient: PatientId,
        filename: &str,
        data: &[u8],
    ) -> Result<Attachment, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self
            .store
            .add_attachment(me, patient, None, filename, data)?)
    }

    pub fn attachments(&self, patient: PatientId) -> Result<Vec<Attachment>, AppError> {
        self.require(Permission::ReadClinical)?;
        self.check_readable(patient)?;
        Ok(self.store.attachments(patient)?)
    }

    /// Decrypts an attachment for viewing inside openPrax. Access-logged.
    pub fn open_attachment(&mut self, id: &str) -> Result<(Attachment, Vec<u8>), AppError> {
        self.require(Permission::ReadClinical)?;
        let (a, data) = self.store.attachment_data(id)?;
        self.check_readable(a.patient_id)?;
        let me = self.me();
        self.store.log_access(
            me,
            Some(&a.patient_id.to_string()),
            &format!("attachment_open: {}", a.id),
        )?;
        Ok((a, data))
    }

    /// Decrypts an attachment for the system's PDF viewer, to print it.
    /// Access-logged.
    pub fn print_attachment(&mut self, id: &str) -> Result<Vec<u8>, AppError> {
        self.require(Permission::ExportRecords)?;
        let (a, data) = self.store.attachment_data(id)?;
        self.check_readable(a.patient_id)?;
        let me = self.me();
        self.store.log_access(
            me,
            Some(&a.patient_id.to_string()),
            &format!("attachment_print: {}", a.id),
        )?;
        Ok(data)
    }

    /// Writes an attachment *decrypted* to `dest` (the UI confirms first:
    /// the copy leaves openPrax's protection, REQ-SEC-1). Access-logged, and
    /// before the file exists: better an entry too many than a copy without one.
    pub fn export_attachment(&mut self, id: &str, dest: &Path) -> Result<(), AppError> {
        self.require(Permission::ExportRecords)?;
        let (a, data) = self.store.attachment_data(id)?;
        self.check_readable(a.patient_id)?;
        if dest.exists() {
            return Err(AppError::Store(StoreError::Invalid(format!(
                "{} existiert bereits",
                dest.display()
            ))));
        }
        let me = self.me();
        self.store.log_access(
            me,
            Some(&a.patient_id.to_string()),
            &format!("attachment_export: {}", a.id),
        )?;
        crate::billing::write_new(dest, &data)
    }

    // --- Consents (P2-15) ---

    pub fn consents(&self, patient: PatientId) -> Result<Vec<Consent>, AppError> {
        self.require(Permission::ReadMasterData)?;
        self.check_readable(patient)?;
        Ok(self.store.consents(patient)?)
    }

    /// Records a consent. Linking a signed scan needs clinical access,
    /// because the scan is an attachment.
    pub fn add_consent(
        &mut self,
        patient: PatientId,
        kind: ConsentKind,
        granted_at: jiff::civil::Date,
        document_id: Option<&str>,
    ) -> Result<Consent, AppError> {
        self.require(Permission::WriteMasterData)?;
        if document_id.is_some() {
            self.require(Permission::ReadClinical)?;
        }
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self
            .store
            .add_consent(me, patient, kind, granted_at, document_id)?)
    }

    pub fn revoke_consent(
        &mut self,
        id: &str,
        revoked_at: jiff::civil::Date,
    ) -> Result<Consent, AppError> {
        self.require(Permission::WriteMasterData)?;
        let c = self.store.consent(id)?.ok_or(AppError::NotFound)?;
        self.check_not_blocked(c.patient_id)?;
        let me = self.me();
        Ok(self.store.revoke_consent(me, id, revoked_at)?)
    }

    pub fn has_consent(&self, patient: PatientId, kind: ConsentKind) -> Result<bool, AppError> {
        self.require(Permission::ReadMasterData)?;
        Ok(self.store.has_consent(patient, kind)?)
    }

    // --- Full-text search (P2-16) ---

    /// Searches all entries. Logged as a search (without the query text);
    /// opening a hit is logged as an open.
    pub fn fulltext_search(
        &mut self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<FulltextHit>, AppError> {
        self.require(Permission::ReadClinical)?;
        let hits = self.store.fulltext_search(query, limit)?;
        let me = self.me();
        self.store.log_access(me, None, "fulltext_search")?;
        Ok(hits)
    }

    /// The timeline from a search hit to the newest entry.
    pub fn timeline_since(
        &self,
        patient: PatientId,
        from: EntryId,
    ) -> Result<Vec<TimelineEntry>, AppError> {
        self.require(Permission::ReadClinical)?;
        self.check_readable(patient)?;
        Ok(self.store.timeline_since(patient, from)?)
    }

    // --- Retention (P2-18, spec 6.3) ---

    /// Treatment end, retention deadline and blocking state of a record.
    /// The reason for an extension may say something about the treatment, so
    /// only roles that may read entries see it.
    pub fn retention(&self, patient: PatientId) -> Result<RetentionInfo, AppError> {
        self.require(Permission::ReadMasterData)?;
        let mut info = self.store.retention(patient)?.ok_or(AppError::NotFound)?;
        if !self.user.role.allows(Permission::ReadClinical)
            && let Some(e) = &mut info.extension
        {
            e.reason.clear();
        }
        Ok(info)
    }

    /// Keeps one record longer than the law requires, or takes that back
    /// (`None`); always with a reason (P3-30). Whoever decides about deleting
    /// decides this too: Inhaber only.
    pub fn extend_retention(
        &mut self,
        patient: PatientId,
        until: Option<Date>,
        reason: &str,
    ) -> Result<RetentionInfo, AppError> {
        self.require(Permission::DeleteRecords)?;
        let me = self.me();
        Ok(self.store.extend_retention(me, patient, until, reason)?)
    }

    /// Sets the Behandlungsende (`Some`) or reopens the treatment (`None`).
    /// For a blocked record only the Inhaber may do this.
    pub fn set_treatment_end(
        &mut self,
        patient: PatientId,
        end: Option<Date>,
    ) -> Result<RetentionInfo, AppError> {
        self.require(Permission::WriteClinical)?;
        if !self.user.role.allows(Permission::BlockRecords) {
            self.check_not_blocked(patient)?;
        }
        let me = self.me();
        Ok(self.store.set_treatment_end(me, patient, end)?)
    }

    /// The yearly review list: records past their retention deadline
    /// (*Löschbar*). Inhaber only; the review itself is logged.
    pub fn retention_review(&mut self, today: Date) -> Result<Vec<ReviewItem>, AppError> {
        self.require(Permission::DeleteRecords)?;
        let items = self.store.retention_review(today)?;
        let me = self.me();
        self.store.log_access(me, None, RETENTION_REVIEW_ACTION)?;
        Ok(items)
    }

    /// Whether to remind the Inhaber of the yearly review: records are
    /// waiting and the last review is more than a year ago.
    pub fn retention_review_due(&self, today: Date) -> Result<bool, AppError> {
        if !self.user.role.allows(Permission::DeleteRecords) {
            return Ok(false);
        }
        let last = self.store.last_logged(RETENTION_REVIEW_ACTION)?;
        let year_ago = today
            .checked_sub(jiff::Span::new().years(1))
            .expect("date in range");
        let recent = last
            .and_then(|t| t.parse::<Timestamp>().ok())
            .is_some_and(|t| t.to_zoned(jiff::tz::TimeZone::system()).date() > year_ago);
        Ok(!recent && !self.store.retention_review(today)?.is_empty())
    }

    /// Blocked records (Gesperrt), for the Inhaber's list.
    pub fn blocked_records(&self) -> Result<Vec<BlockedItem>, AppError> {
        self.require(Permission::ReadBlocked)?;
        Ok(self.store.blocked_records()?)
    }

    /// Deletes a record whose retention ended (spec 6.3 *Löschbar*,
    /// REQ-DS-4). Inhaber only; the UI asks for explicit confirmation first.
    pub fn delete_record(
        &mut self,
        patient: PatientId,
        today: Date,
    ) -> Result<PurgeReport, AppError> {
        self.require(Permission::DeleteRecords)?;
        let me = self.me();
        let report = self.store.purge_patient(me, patient, today)?;
        if self.blocked_open == Some(patient) {
            self.blocked_open = None;
        }
        Ok(report)
    }

    /// Every deleted record: number, time, user. No personal data.
    pub fn deletion_log(&self) -> Result<Vec<DeletionLogEntry>, AppError> {
        self.require(Permission::DeleteRecords)?;
        Ok(self.store.deletion_log()?)
    }

    /// Every year with books and until when they must be kept (REQ-ACC-20).
    pub fn book_years(&self) -> Result<Vec<BookYear>, AppError> {
        self.require(Permission::DeleteRecords)?;
        self.require(Permission::Accounting)?;
        Ok(self.store.book_years()?)
    }

    /// Deletes the books of a year whose retention ended. Inhaber only; the UI
    /// asks for explicit confirmation first and says that an open tax
    /// assessment extends the period.
    pub fn delete_book_year(
        &mut self,
        year: i16,
        today: Date,
    ) -> Result<BookPurgeReport, AppError> {
        self.require(Permission::DeleteRecords)?;
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.purge_book_year(me, year, today)?)
    }

    pub fn deleted_book_years(&self) -> Result<Vec<DeletedBookYear>, AppError> {
        self.require(Permission::DeleteRecords)?;
        Ok(self.store.deleted_book_years()?)
    }

    // --- Documents (P2-21) ---

    /// Writes the Karteikarte PDF to `dest`, never overwriting a file. The
    /// UI confirms first: the copy is not encrypted (REQ-SEC-1).
    pub fn save_card_pdf(
        &mut self,
        patient: PatientId,
        with_billing: bool,
        dest: &Path,
    ) -> Result<(), AppError> {
        if dest.exists() {
            return Err(AppError::Store(StoreError::Invalid(format!(
                "{} existiert bereits",
                dest.display()
            ))));
        }
        let pdf = self.card_pdf(patient, with_billing)?;
        std::fs::write(dest, pdf).map_err(|e| AppError::Store(StoreError::Invalid(e.to_string())))
    }

    /// The whole Karteikarte as PDF: master data, status, consents, the current
    /// version of every entry and the prescriptions; if wanted also services and invoices,
    /// which are nobody's business when the card goes to someone else who
    /// treats the patient. Logged as an export.
    pub fn card_pdf(
        &mut self,
        patient: PatientId,
        with_billing: bool,
    ) -> Result<Vec<u8>, AppError> {
        if with_billing {
            self.require(Permission::Billing)?;
        }
        self.render_card(patient, with_billing)
    }

    fn render_card(&mut self, patient: PatientId, with_billing: bool) -> Result<Vec<u8>, AppError> {
        self.require(Permission::ExportRecords)?;
        self.require(Permission::ReadClinical)?;
        self.check_readable(patient)?;
        let record = self.store.patient(patient)?.ok_or(AppError::NotFound)?;
        let retention = self.store.retention(patient)?.ok_or(AppError::NotFound)?;
        let consents = self.store.consents(patient)?;
        let count = self.store.entry_count(patient)?;
        let entries = self.store.timeline(patient, count.max(1), None)?;
        let sheets = self.store.sheets(patient, None)?;
        let (services, invoices) = if with_billing {
            let filter = InvoiceFilter {
                patient: Some(patient),
                ..InvoiceFilter::default()
            };
            (
                self.store.performed_services(patient)?,
                self.store.invoices(&filter)?,
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let practice = self.store.practice()?;
        let doc = crate::export::card_doc(&crate::export::CardParts {
            practice: &practice,
            record: &record,
            retention: &retention,
            consents: &consents,
            entries: &entries,
            sheets: &sheets,
            services: &services,
            invoices: &invoices,
            printed_by: &self.user.display_name,
            now: jiff::Zoned::now(),
            chain_head: self.store.chain_head()?,
        });
        let pdf = openprax_docs::card_pdf(&doc)?;
        let me = self.me();
        self.store
            .log_access(me, Some(&patient.to_string()), "export_pdf")?;
        Ok(pdf)
    }

    /// Datenauskunft (Art. 15 DSGVO, P2-22): one ZIP with the Karteikarte
    /// PDF, `patient.json` with every stored version (schema v3), the schema
    /// itself, all attachments, invoices and prescriptions decrypted. Always complete, also
    /// for a role that does not work with invoices. Never overwrites; logged.
    pub fn export_patient(&mut self, patient: PatientId, dest: &Path) -> Result<(), AppError> {
        self.require(Permission::ExportRecords)?;
        self.require(Permission::ReadClinical)?;
        self.check_readable(patient)?;
        let io = |e: std::io::Error| AppError::Store(StoreError::Invalid(e.to_string()));
        if dest.exists() {
            return Err(AppError::Store(StoreError::Invalid(format!(
                "{} existiert bereits",
                dest.display()
            ))));
        }
        let mut export = self
            .store
            .patient_export(patient, &self.user.display_name)?
            .ok_or(AppError::NotFound)?;
        crate::export::complete(&mut export);
        let mut files = Vec::new();
        for a in &export.attachments {
            files.push((a.file.clone(), self.store.attachment_data(&a.id)?.1));
        }
        for i in &export.invoices {
            files.push((i.file.clone(), self.store.get_blob(&i.pdf)?));
            for r in &i.reminders {
                files.push((r.file.clone(), self.store.get_blob(&r.pdf)?));
            }
        }
        for s in &export.prescriptions {
            files.push((s.file.clone(), self.store.get_blob(&s.pdf)?));
        }
        let pdf = self.render_card(patient, true)?;
        // Write next to the target, then rename: no half-written exports.
        let part = dest.with_extension("zip.part");
        let file = std::fs::File::create(&part).map_err(io)?;
        // Logged before it gets its name: no copy without an entry.
        let me = self.me();
        let written =
            crate::export::write_zip(std::io::BufWriter::new(file), &export, &pdf, &files)
                .map_err(|e| io(std::io::Error::other(e)))
                .and_then(|()| {
                    let id = patient.to_string();
                    Ok(self.store.log_access(me, Some(&id), "export_art15")?)
                })
                .and_then(|()| std::fs::rename(&part, dest).map_err(io));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        written
    }

    // --- CSV import (P2-23) ---

    /// Maps and checks CSV rows before an import: invalid rows carry the
    /// reason, possible duplicates (in the practice or earlier in the file)
    /// the name found. Inhaber only.
    pub fn check_import(
        &self,
        table: &crate::csv_import::CsvTable,
        mapping: &[crate::csv_import::Target],
        today: Date,
    ) -> Result<Vec<ImportRow>, AppError> {
        self.check_rows(crate::csv_import::map_rows(table, mapping, today))
    }

    /// The same for rows that are master data already.
    pub fn check_rows(
        &self,
        rows: Vec<crate::csv_import::MappedRow>,
    ) -> Result<Vec<ImportRow>, AppError> {
        self.require(Permission::ManagePractice)?;
        let mut seen: Vec<(String, String, Option<Date>)> = Vec::new();
        rows.into_iter()
            .map(|row| {
                let duplicate = match &row.data {
                    Ok(d) => {
                        let key = (
                            openprax_domain::patient::search_key(&d.surname),
                            openprax_domain::patient::search_key(&d.given_names),
                            d.birth_date,
                        );
                        let in_file = seen.contains(&key);
                        seen.push(key);
                        if in_file {
                            Some("doppelt in der Datei".to_owned())
                        } else {
                            self.store.find_duplicates(d)?.first().map(|h| {
                                format!(
                                    "schon vorhanden: {} (Nr. {})",
                                    h.display_name, h.patient_no
                                )
                            })
                        }
                    }
                    Err(_) => None,
                };
                Ok(ImportRow {
                    line: row.line,
                    data: row.data,
                    duplicate,
                    hint: row.hint,
                })
            })
            .collect()
    }

    /// Creates the patients in one transaction: all or none. Inhaber only.
    pub fn import_patients(&mut self, records: &[MasterData]) -> Result<usize, AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        let ids = self.store.import_patients(me, records)?;
        self.store
            .log_access(me, None, &format!("csv_import: {}", ids.len()))?;
        Ok(ids.len())
    }

    // --- Access log (P2-20, REQ-DS-2) ---

    /// Who opened or exported which record, newest first; optionally only
    /// one user or one patient number. Inhaber only; viewing is logged too.
    pub fn access_log(
        &mut self,
        user: Option<UserId>,
        patient_no: Option<u32>,
        limit: usize,
    ) -> Result<Vec<AccessRecord>, AppError> {
        self.require(Permission::ViewAccessLog)?;
        let me = self.me();
        self.store
            .log_access(me, None, crate::access::VIEW_ACTION)?;
        Ok(self.store.access_log(AccessQuery {
            user,
            patient_no,
            limit,
        })?)
    }

    // --- Integrity and backup ---

    pub fn verify(
        &self,
        expected_head: Option<Hash>,
    ) -> Result<(VerifyReport, Vec<String>), AppError> {
        self.require(Permission::RunBackup)?;
        Ok((
            self.store.verify_chain(expected_head)?,
            self.store.integrity_check()?,
        ))
    }

    /// Checks that the chain heads recorded in the backups in `target` are
    /// still part of the audit chain (P3-29).
    pub fn check_anchors(&self, target: &Path) -> Result<AnchorReport, AppError> {
        self.require(Permission::RunBackup)?;
        Ok(self.store.check_anchors(target)?)
    }

    /// Writes an encrypted, verified backup into `target` and rotates old ones.
    pub fn backup(&mut self, target: &Path) -> Result<BackupReport, AppError> {
        self.require(Permission::RunBackup)?;
        let me = self.me();
        Ok(self.store.backup(Some(me), target)?)
    }

    /// Prepares a backup to run on another thread (P3-32). Automatic ones run
    /// for every role: the practice must not go without a backup because only
    /// the reception is signed in, and the file is encrypted anyway. They are
    /// logged without a user.
    ///
    /// Once there has been a backup, a missing target is an error, because it
    /// is probably a drive that is not connected.
    pub fn prepare_backup(
        &mut self,
        trigger: BackupTrigger,
        target: &Path,
        cancel: &Cancel,
    ) -> Result<BackupJob, AppError> {
        let actor = self.backup_actor(trigger)?;
        let first = self.store.backup_status()?.0.is_none();
        let job = self.store.prepare_backup(actor, target, cancel)?;
        Ok(if first { job } else { job.require_target() })
    }

    /// Logs the result of a prepared backup.
    pub fn record_backup(
        &mut self,
        trigger: BackupTrigger,
        report: &BackupReport,
    ) -> Result<(), AppError> {
        let actor = self.backup_actor(trigger)?;
        Ok(self.store.record_backup(actor, report)?)
    }

    fn backup_actor(&self, trigger: BackupTrigger) -> Result<Option<UserId>, AppError> {
        match trigger {
            BackupTrigger::Manual => {
                self.require(Permission::RunBackup)?;
                Ok(Some(self.me()))
            }
            BackupTrigger::Automatic => Ok(None),
        }
    }

    /// Prepares the check of database and audit log that follows every start
    /// (P3-31, spec 4). It runs for every role and reads no contents out.
    pub fn prepare_check(&self, cancel: &Cancel) -> Result<CheckJob, AppError> {
        Ok(self.store.prepare_check(cancel)?)
    }

    pub fn record_check(&mut self, report: &CheckReport) -> Result<(), AppError> {
        Ok(self.store.record_check(None, report)?)
    }

    /// „Wiederherstellung testen“: restores `backup` into a temporary
    /// directory and verifies it. Empty result means the test passed.
    pub fn test_restore(&mut self, backup: &Path) -> Result<Vec<String>, AppError> {
        self.require(Permission::RunBackup)?;
        let me = self.me();
        Ok(self.store.test_restore(Some(me), backup)?)
    }

    /// For the status bar: when the last backup and the last successful
    /// restore test ran, and whether a restore test is overdue (spec 9.2).
    pub fn backup_status(&self, now: Timestamp) -> Result<BackupStatus, AppError> {
        let (last_backup, last_restore_test) = self.store.backup_status()?;
        let restore_test_due =
            last_restore_test.is_none_or(|t| now.duration_since(t) > RESTORE_TEST_INTERVAL);
        Ok(BackupStatus {
            last_backup,
            last_restore_test,
            restore_test_due,
        })
    }
}

/// The Notfallschlüssel sheet to print during setup (spec 7.1 screen 1).
pub fn recovery_sheet_pdf(practice: &str, key: &RecoveryKey) -> Result<Vec<u8>, AppError> {
    Ok(openprax_docs::recovery_pdf(&openprax_docs::RecoveryDoc {
        practice: practice.to_owned(),
        key: key.display_grouped(),
        created: format!("Erstellt am {}", jiff::Zoned::now().strftime("%d.%m.%Y")),
    })?)
}

/// One CSV row checked for import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRow {
    pub line: usize,
    pub data: Result<MasterData, String>,
    /// Why this may be a duplicate, if it may be one.
    pub duplicate: Option<String>,
    /// What the user should check.
    pub hint: Option<String>,
}

/// Access-log action written when the Inhaber opens the review list.
const RETENTION_REVIEW_ACTION: &str = "retention_review";

/// How often the UI asks for a restore test (spec 9.2).
pub const RESTORE_TEST_INTERVAL: SignedDuration = SignedDuration::from_hours(90 * 24);

/// Who asked for a backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupTrigger {
    Manual,
    /// Daily or when the app closes.
    Automatic,
}

/// Whether the daily backup is due: none was made since the last time the
/// clock passed `hour`. After a weekend that is right after signing in.
#[must_use]
pub fn daily_backup_due(last: Option<Timestamp>, now: &Zoned, hour: i8) -> bool {
    let at = |day: Date| {
        day.at(hour.clamp(0, 23), 0, 0, 0)
            .to_zoned(now.time_zone().clone())
            .ok()
    };
    let slot = at(now.date())
        .filter(|t| t <= now)
        .or_else(|| at(now.date().yesterday().ok()?));
    match (last, slot) {
        (Some(last), Some(slot)) => last < slot.timestamp(),
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupStatus {
    pub last_backup: Option<Timestamp>,
    pub last_restore_test: Option<Timestamp>,
    pub restore_test_due: bool,
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const KDF: KdfParams = KdfParams::insecure_for_tests();
    const OWNER_PASSWORD: &str = "ein-langes-passwort";

    fn setup() -> (TempDir, DataDir, Session) {
        let tmp = TempDir::new().unwrap();
        let dir = DataDir::new(tmp.path().join("p"));
        let req = SetupRequest {
            practice: PracticeInfo {
                name: "Praxis".into(),
                owner: "E".into(),
                ..Default::default()
            },
            owner_login: "erika".into(),
            owner_name: "Erika".into(),
            owner_password: OWNER_PASSWORD.into(),
        };
        let (s, _rk) = setup_practice(&dir, &req, KDF).unwrap();
        (tmp, dir, s)
    }

    #[test]
    fn every_role_may_mark_somebody_as_deceased_but_not_a_blocked_record() {
        let (_t, dir, mut s) = setup();
        let data = MasterData::new("Probe", "Toni", jiff::civil::date(1970, 1, 2));
        let p = s.create_patient(&data).unwrap().id;
        let today = jiff::Zoned::now().date();
        for (n, role) in Role::ALL.into_iter().enumerate() {
            s.with_password(OWNER_PASSWORD, |s| {
                s.create_user(&format!("rolle{n}"), "R", role, "noch-ein-passwort")
            })
            .unwrap();
        }
        let _ = s.lock();
        for (n, role) in Role::ALL.into_iter().enumerate() {
            let login = format!("rolle{n}");
            let mut s = Session::unlock_with_kdf(&dir, &login, "noch-ein-passwort", KDF).unwrap();
            let allowed = role.allows(Permission::WriteMasterData);
            assert_eq!(s.set_deceased(p, true).is_ok(), allowed, "{role:?}");
            let (status, _) = s.patient_status(p, today).unwrap();
            assert_eq!(status == PatientStatus::Verstorben, allowed);
            s.set_deceased(p, false).unwrap();
            let _ = s.lock();
        }
        let mut s = Session::unlock_with_kdf(&dir, "erika", OWNER_PASSWORD, KDF).unwrap();
        s.set_blocked(p, true, "Frist").unwrap();
        assert!(s.set_deceased(p, true).is_err());
        assert!(!s.is_deceased(p).unwrap());
    }

    #[test]
    fn lock_and_unlock() {
        let (_t, dir, s) = setup();
        let dir2 = s.lock();
        assert_eq!(dir2.root(), dir.root());
        assert!(matches!(
            Session::unlock_with_kdf(&dir, "erika", "falsch-falsch", KDF),
            Err(AppError::BadCredentials)
        ));
        assert!(matches!(
            Session::unlock_with_kdf(&dir, "niemand", "egal-egal-egal", KDF),
            Err(AppError::BadCredentials)
        ));
        let s = Session::unlock_with_kdf(&dir, "erika", "ein-langes-passwort", KDF).unwrap();
        assert_eq!(s.user().role, Role::Inhaber);
    }

    #[test]
    fn auto_lock_after_idle_timeout() {
        let (_t, _d, mut s) = setup();
        let t0 = Instant::now();
        s.set_idle_timeout(Duration::from_mins(5));
        s.touch(t0);
        assert!(!s.is_idle(t0 + Duration::from_secs(299)));
        assert!(s.is_idle(t0 + Duration::from_mins(5)));
        s.touch(t0 + Duration::from_secs(250));
        assert!(!s.is_idle(t0 + Duration::from_mins(5)));
    }

    #[test]
    fn req_ds_2_permissions_are_enforced() {
        let (_t, dir, mut s) = setup();
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let owner = s.user().id;
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(eva.users(), Err(AppError::Forbidden)));
        assert!(matches!(
            eva.create_user("x", "X", Role::Inhaber, "xxxxxxxxxxxx"),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(
            eva.change_password(owner, "uebernommen!!"),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(
            eva.update_practice(&PracticeInfo::default()),
            Err(AppError::Forbidden)
        ));
        let me = eva.user().id;
        assert!(matches!(
            eva.change_password(me, "eigenes-neues-pw"),
            Err(AppError::PasswordNeeded)
        ));
        eva.with_password("noch-ein-passwort", |s| {
            s.change_password(me, "eigenes-neues-pw")
        })
        .unwrap();
    }

    /// Threat T30: an unlocked screen is not enough for an account that could
    /// change the bank details.
    #[test]
    fn e14_access_of_an_inhaber_needs_the_password() {
        let needed = |r: Result<(), AppError>| {
            assert!(matches!(r, Err(AppError::PasswordNeeded)), "{r:?}");
        };
        let (_t, dir, mut s) = setup();
        let me = s.user().id;
        let new = "ein-anderes-passwort";
        let add = |s: &mut Session, login: &str, role| s.create_user(login, login, role, new);

        needed(s.change_password(me, new));
        needed(add(&mut s, "zwei", Role::Inhaber).map(drop));
        let tom = add(&mut s, "tom", Role::Therapeut).unwrap().id;
        s.change_password(tom, new).unwrap();
        s.set_role(tom, Role::Empfang).unwrap();
        needed(s.set_role(tom, Role::Inhaber));

        // The wrong password: nothing is even tried.
        let wrong = s.with_password("falsches-passwort", |_| -> Result<(), _> {
            panic!("must not run")
        });
        assert!(matches!(wrong, Err(AppError::WrongPassword)));
        // That of somebody else does not count either.
        let other = s.with_password(new, |s| s.set_role(tom, Role::Inhaber));
        assert!(matches!(other, Err(AppError::WrongPassword)));

        s.with_password(OWNER_PASSWORD, |s| s.set_role(tom, Role::Inhaber))
            .unwrap();
        // Good for one thing only, also if that failed.
        needed(s.change_password(tom, new));
        let short = s.with_password(OWNER_PASSWORD, |s| s.change_password(tom, "kurz"));
        assert!(matches!(short, Err(AppError::Store(_))));
        needed(s.change_password(tom, new));
        s.set_role(tom, Role::Inhaber).unwrap(); // which they are

        s.deactivate_user(tom).unwrap();
        needed(s.reactivate_user(tom, new));
        s.with_password(OWNER_PASSWORD, |s| {
            s.reactivate_user(tom, new)?;
            s.change_password(me, new)?;
            add(s, "zwei", Role::Inhaber)
        })
        .unwrap();
        let _ = s.lock();
        for login in ["erika", "tom", "zwei"] {
            Session::unlock_with_kdf(&dir, login, new, KDF).unwrap();
        }
    }

    #[test]
    fn deactivated_user_cannot_sign_in() {
        let (_t, dir, mut s) = setup();
        let t = s
            .create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap();
        s.deactivate_user(t.id).unwrap();
        let _ = s.lock();
        assert!(matches!(
            Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF),
            Err(AppError::BadCredentials)
        ));
    }

    #[test]
    fn backup_and_restore_test_update_status() {
        let (t, _d, mut s) = setup();
        let now = Timestamp::now();
        let st = s.backup_status(now).unwrap();
        assert!(st.last_backup.is_none() && st.restore_test_due);

        let report = s.backup(&t.path().join("usb")).unwrap();
        assert!(report.is_ok(), "{:?}", report.problems);
        assert_eq!(s.test_restore(&report.path).unwrap(), Vec::<String>::new());
        let st = s.backup_status(Timestamp::now()).unwrap();
        assert!(st.last_backup.is_some() && !st.restore_test_due);
        let later = Timestamp::now() + SignedDuration::from_hours(91 * 24);
        assert!(s.backup_status(later).unwrap().restore_test_due);
    }

    /// P3-30: only the Inhaber keeps a record longer, and only roles that may
    /// read entries see why.
    #[test]
    fn retention_extension_needs_the_owner() {
        let (_t, dir, mut s) = setup();
        for (login, role) in [("eva", Role::Empfang), ("tom", Role::Therapeut)] {
            s.create_user(login, login, role, "noch-ein-passwort")
                .unwrap();
        }
        let p = s
            .create_patient(&MasterData::new(
                "Muster",
                "Max",
                jiff::civil::date(1970, 1, 1),
            ))
            .unwrap()
            .id;
        let until = openprax_store::retention::today()
            .checked_add(jiff::Span::new().years(11))
            .unwrap();
        s.extend_retention(p, Some(until), "laufendes Verfahren")
            .unwrap();
        let _ = s.lock();
        for (login, reason) in [("eva", ""), ("tom", "laufendes Verfahren")] {
            let mut u = Session::unlock_with_kdf(&dir, login, "noch-ein-passwort", KDF).unwrap();
            assert!(matches!(
                u.extend_retention(p, None, "erledigt"),
                Err(AppError::Forbidden)
            ));
            let e = u.retention(p).unwrap().extension.unwrap();
            assert_eq!((e.until, e.reason.as_str()), (until, reason), "{login}");
            let _ = u.lock();
        }
    }

    #[test]
    fn reception_cannot_run_backups() {
        let (t, dir, mut s) = setup();
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            eva.backup(&t.path().join("usb")),
            Err(AppError::Forbidden)
        ));
        // The automatic ones run whoever is signed in.
        let target = t.path().join("usb");
        let cancel = Cancel::default();
        assert!(matches!(
            eva.prepare_backup(BackupTrigger::Manual, &target, &cancel),
            Err(AppError::Forbidden)
        ));
        let report = eva
            .prepare_backup(BackupTrigger::Automatic, &target, &cancel)
            .unwrap()
            .run()
            .unwrap();
        eva.record_backup(BackupTrigger::Automatic, &report)
            .unwrap();
        assert!(
            eva.backup_status(Timestamp::now())
                .unwrap()
                .last_backup
                .is_some()
        );
        // From now on a missing target is a drive that is not connected.
        std::fs::remove_dir_all(&target).unwrap();
        let job = eva
            .prepare_backup(BackupTrigger::Automatic, &target, &cancel)
            .unwrap();
        assert!(matches!(job.run(), Err(StoreError::TargetMissing(_))));
    }

    #[test]
    fn when_the_daily_backup_is_due() {
        let at = |s: &str| -> Zoned { format!("{s}[Europe/Berlin]").parse().unwrap() };
        let due =
            |last: &str, now: &str| daily_backup_due(Some(at(last).timestamp()), &at(now), 12);
        assert!(daily_backup_due(None, &at("2026-12-23T08:00"), 12));
        // Backed up yesterday evening: due from noon.
        assert!(!due("2026-12-22T18:00", "2026-12-23T11:59"));
        assert!(due("2026-12-22T18:00", "2026-12-23T12:00"));
        assert!(!due("2026-12-23T12:01", "2026-12-23T18:00"));
        // After the weekend: right away in the morning.
        assert!(due("2026-12-18T18:00", "2026-12-21T08:00"));
        // The hour that summer time skips.
        assert!(daily_backup_due(
            Some(at("2027-03-27T18:00").timestamp()),
            &at("2027-03-28T04:00"),
            2
        ));
    }

    #[test]
    fn req_ds_2_opening_a_patient_is_logged_and_blocking_restricts_access() {
        let (_t, dir, mut s) = setup();
        let p = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        s.open_patient(p.id, None).unwrap();
        s.create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap();
        s.set_blocked(p.id, true, "Löschwunsch").unwrap();
        assert!(matches!(
            s.open_patient(p.id, None),
            Err(AppError::RecordBlocked)
        ));
        assert!(s.open_patient(p.id, Some("Anfrage Finanzamt")).is_ok());
        assert_eq!(s.search_patients("müller", 10).unwrap().total, 0);
        let _ = s.lock();

        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        assert!(matches!(
            tom.open_patient(p.id, Some("neugierig")),
            Err(AppError::RecordBlocked)
        ));
        assert!(matches!(
            tom.set_blocked(p.id, false, ""),
            Err(AppError::Forbidden)
        ));
        let mut m = MasterData::new("Müller", "Anna", jiff::civil::date(1980, 3, 12));
        m.city = "Freiburg".into();
        assert!(matches!(
            tom.update_patient(p.id, &m, ""),
            Err(AppError::RecordBlocked)
        ));

        let log: Vec<String> = tom
            .store
            .conn()
            .prepare("SELECT action FROM access_log WHERE patient_id = ?1 ORDER BY at")
            .unwrap()
            .query_map([p.id.to_string()], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(log, vec!["open", "open_blocked: Anfrage Finanzamt"]);
    }

    #[test]
    fn reception_manages_master_data_but_cannot_block() {
        let (_t, dir, mut s) = setup();
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        let p = eva
            .create_patient(&MasterData::new(
                "Weiß",
                "Hannah",
                jiff::civil::date(1990, 1, 1),
            ))
            .unwrap();
        assert_eq!(eva.search_patients("weiss", 10).unwrap().total, 1);
        assert!(matches!(
            eva.set_blocked(p.id, true, "x"),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn quick_entry_and_clinical_permissions() {
        let (_t, dir, mut s) = setup();
        let p = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let e = s.add_quick_entry(p.id, "B: RR 120/80").unwrap();
        assert_eq!((e.kind, e.body.as_str()), (EntryKind::Befund, "RR 120/80"));
        s.correct_entry(e.id, "RR 125/80", "Messfehler").unwrap();
        assert_eq!(s.entry_history(e.id).unwrap().len(), 2);
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();

        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            eva.timeline(p.id, 50, None),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(
            eva.add_quick_entry(p.id, "x"),
            Err(AppError::Forbidden)
        ));
    }

    /// REQ-DOC-2: an entry about yesterday has that date, and says when it was
    /// written.
    #[test]
    fn an_entry_about_an_earlier_day_says_when_it_was_written() {
        let (_t, _d, mut s) = setup();
        let anna = MasterData::new("Müller", "Anna", jiff::civil::date(1980, 3, 12));
        let p = s.create_patient(&anna).unwrap();
        let first = s.add_quick_entry(p.id, "heute").unwrap();
        assert_eq!(crate::entry_note(&first), "");
        let before = Timestamp::now() - jiff::Span::new().hours(72);
        let e = s
            .add_quick_entry_about(p.id, "N: nicht erschienen", before, Timestamp::now())
            .unwrap();
        assert_eq!(
            (e.kind, e.created_at.as_str()),
            (EntryKind::Notiz, before.to_string().as_str())
        );
        let today = Timestamp::now()
            .to_zoned(jiff::tz::TimeZone::system())
            .strftime("%d.%m.%Y");
        assert_eq!(crate::entry_note(&e), format!("eingetragen am {today}"));
        // It stands before what was written about today.
        let bodies: Vec<String> = s
            .timeline(p.id, 10, None)
            .unwrap()
            .into_iter()
            .map(|e| e.body)
            .collect();
        assert_eq!(bodies, ["nicht erschienen", "heute"]);
        // Corrected later: both can be read.
        let e = s.correct_entry(e.id, "kam zu spät", "").unwrap();
        let note = crate::entry_note(&e);
        assert!(
            note.starts_with(&format!("eingetragen am {today} · geändert am")),
            "{note}"
        );
        let tomorrow = Timestamp::now() + jiff::Span::new().hours(24);
        let now = Timestamp::now();
        assert!(s.add_quick_entry_about(p.id, "x", tomorrow, now).is_err());
        let back = openprax_domain::diagnosis::Diagnosis {
            icd_code: None,
            icd_version: None,
            text: "Kreuzschmerz".into(),
            certainty: openprax_domain::diagnosis::Certainty::Keine,
            laterality: openprax_domain::diagnosis::Laterality::Keine,
        };
        let items = [back];
        assert!(s.add_diagnoses_about(p.id, &items, tomorrow, now).is_err());
        let e = s.add_diagnoses_about(p.id, &items, before, now).unwrap();
        assert_eq!(e.created_at, before.to_string());
    }

    #[test]
    fn snippets_expand_in_quick_entries() {
        let (_t, _d, mut s) = setup();
        s.save_snippet("aku", "Akupunktur, 20 Minuten").unwrap();
        assert_eq!(
            s.expand_snippet_while_typing("T: #aku ").as_deref(),
            Some("T: Akupunktur, 20 Minuten ")
        );
        let p = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let e = s.add_quick_entry(p.id, "T: #aku, gut vertragen").unwrap();
        assert_eq!(
            (e.kind, e.body.as_str()),
            (EntryKind::Therapie, "Akupunktur, 20 Minuten, gut vertragen")
        );
    }

    #[test]
    fn icd_import_is_inhaber_only_and_diagnoses_are_saved() {
        use openprax_domain::diagnosis::{Certainty, Laterality};
        let (_t, dir, mut s) = setup();
        assert_eq!(s.icd_version().unwrap(), None);
        let (version, count) = s
            .import_icd(b"M54.5;Kreuzschmerz\nR51;Kopfschmerz\n", "Test 2026")
            .unwrap();
        assert_eq!((version.as_str(), count), ("Test 2026", 2));
        let hit = &s.search_icd("kreuz", 5).unwrap()[0];
        let patient = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let e = s
            .add_diagnoses(
                patient.id,
                &[Diagnosis {
                    icd_code: Some(hit.entry.code.clone()),
                    icd_version: Some(hit.version.clone()),
                    text: hit.entry.title.clone(),
                    certainty: Certainty::Gesichert,
                    laterality: Laterality::Links,
                }],
            )
            .unwrap();
        assert_eq!(e.body, "M54.5 G L Kreuzschmerz");
        s.create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        assert!(matches!(
            tom.import_icd(b"R51;x\n", "v"),
            Err(AppError::Forbidden)
        ));
        assert_eq!(tom.search_icd("m54", 5).unwrap().len(), 1);
    }

    #[test]
    fn attachments_are_logged_and_export_needs_permission() {
        let (t, dir, mut s) = setup();
        let patient = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let a = s
            .add_attachment(patient.id, "befund.pdf", b"%PDF-1.7 test")
            .unwrap();
        let (_, data) = s.open_attachment(&a.id).unwrap();
        assert_eq!(data, b"%PDF-1.7 test");
        let dest = t.path().join("export.pdf");
        s.export_attachment(&a.id, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"%PDF-1.7 test");
        assert!(
            s.export_attachment(&a.id, &dest).is_err(),
            "never overwrites"
        );
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            eva.open_attachment(&a.id),
            Err(AppError::Forbidden)
        ));
        let log: Vec<String> = eva
            .store
            .conn()
            .prepare("SELECT action FROM access_log WHERE patient_id = ?1 ORDER BY at")
            .unwrap()
            .query_map([patient.id.to_string()], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            log,
            vec![
                format!("attachment_open: {}", a.id),
                format!("attachment_export: {}", a.id)
            ]
        );
    }

    #[test]
    fn reception_records_consents_but_cannot_link_scans() {
        let (_t, dir, mut s) = setup();
        let patient = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let scan = s
            .add_attachment(patient.id, "einwilligung.pdf", b"%PDF-1.4 x")
            .unwrap();
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        let today = jiff::Zoned::now().date();
        let c = eva
            .add_consent(patient.id, ConsentKind::Terminerinnerung, today, None)
            .unwrap();
        assert!(
            eva.has_consent(patient.id, ConsentKind::Terminerinnerung)
                .unwrap()
        );
        assert!(matches!(
            eva.add_consent(patient.id, ConsentKind::EmailKontakt, today, Some(&scan.id)),
            Err(AppError::Forbidden)
        ));
        eva.revoke_consent(&c.id, today).unwrap();
        assert!(
            !eva.has_consent(patient.id, ConsentKind::Terminerinnerung)
                .unwrap()
        );
        assert_eq!(eva.consents(patient.id).unwrap().len(), 1);
    }

    #[test]
    fn fulltext_needs_clinical_access_and_opens_at_hit() {
        let (_t, dir, mut s) = setup();
        let patient = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let hit = s
            .add_quick_entry(patient.id, "A: Kopfschmerzen seit Wochen")
            .unwrap();
        s.add_quick_entry(patient.id, "Besserung").unwrap();
        let hits = s.fulltext_search("schmerz", 10).unwrap();
        assert_eq!(hits[0].entry_id, hit.id);
        let from = s.timeline_since(patient.id, hit.id).unwrap();
        assert_eq!(from.len(), 2);
        assert_eq!(from[0].id, hit.id);
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            eva.fulltext_search("schmerz", 10),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn retention_review_is_inhaber_only_and_yearly() {
        let (_t, dir, mut s) = setup();
        let today = openprax_store::retention::today();
        let p = s
            .create_patient(&MasterData::new(
                "Alt",
                "Anna",
                jiff::civil::date(1950, 1, 1),
            ))
            .unwrap();
        assert!(!s.retention_review_due(today).unwrap(), "nothing to review");
        let r = s
            .set_treatment_end(p.id, Some(jiff::civil::date(2010, 6, 30)))
            .unwrap();
        assert_eq!(r.retain_until, Some(jiff::civil::date(2020, 6, 30)));
        assert!(s.retention_review_due(today).unwrap());
        assert_eq!(s.retention_review(today).unwrap().len(), 1);
        assert!(!s.retention_review_due(today).unwrap(), "reviewed today");
        let next_year = today.checked_add(jiff::Span::new().years(1)).unwrap();
        assert!(s.retention_review_due(next_year).unwrap());

        s.create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        assert!(matches!(
            tom.retention_review(today),
            Err(AppError::Forbidden)
        ));
        assert!(!tom.retention_review_due(today).unwrap());
        // The Therapeut may close and reopen treatments.
        assert_eq!(
            tom.set_treatment_end(p.id, None).unwrap().treatment_end,
            None
        );
    }

    #[test]
    fn req_ds_4_blocked_records_are_readable_only_by_the_inhaber_with_reason() {
        let (_t, dir, mut s) = setup();
        let p = s
            .create_patient(&MasterData::new(
                "Gesperrt",
                "Gina",
                jiff::civil::date(1960, 1, 1),
            ))
            .unwrap();
        s.add_quick_entry(p.id, "A: Rückenschmerzen").unwrap();
        s.set_blocked(p.id, true, "Widerspruch der Patientin")
            .unwrap();
        // The Inhaber who blocked it keeps reading, but cannot write.
        assert_eq!(s.timeline(p.id, 10, None).unwrap().len(), 1);
        assert!(matches!(
            s.add_quick_entry(p.id, "N: weiter"),
            Err(AppError::RecordBlocked)
        ));
        assert_eq!(s.blocked_records().unwrap().len(), 1);
        assert!(s.search_patients("gesperrt", 10).unwrap().hits.is_empty());

        // After opening another record, reading needs a reason again.
        let q = s
            .create_patient(&MasterData::new(
                "Offen",
                "Otto",
                jiff::civil::date(1961, 1, 1),
            ))
            .unwrap();
        s.open_patient(q.id, None).unwrap();
        assert!(matches!(
            s.timeline(p.id, 10, None),
            Err(AppError::RecordBlocked)
        ));
        assert!(matches!(
            s.open_patient(p.id, None),
            Err(AppError::RecordBlocked)
        ));
        s.open_patient(p.id, Some("Auskunftsersuchen")).unwrap();
        assert_eq!(s.timeline(p.id, 10, None).unwrap().len(), 1);

        s.create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        assert!(matches!(
            tom.open_patient(p.id, Some("neugierig")),
            Err(AppError::RecordBlocked)
        ));
        assert!(matches!(
            tom.timeline(p.id, 10, None),
            Err(AppError::RecordBlocked)
        ));
        assert!(matches!(tom.blocked_records(), Err(AppError::Forbidden)));
        assert!(matches!(
            tom.set_blocked(p.id, false, ""),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn req_ds_4_only_the_inhaber_deletes_and_only_after_retention() {
        let (_t, dir, mut s) = setup();
        let today = openprax_store::retention::today();
        let later = today.checked_add(jiff::Span::new().years(11)).unwrap();
        let p = s
            .create_patient(&MasterData::new(
                "Alt",
                "Anna",
                jiff::civil::date(1940, 1, 1),
            ))
            .unwrap();
        s.add_quick_entry(p.id, "A: Erstgespräch").unwrap();
        s.set_treatment_end(p.id, Some(today)).unwrap();
        assert!(s.delete_record(p.id, today).is_err(), "retention running");

        s.create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap();
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        assert!(matches!(
            tom.delete_record(p.id, later),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(tom.deletion_log(), Err(AppError::Forbidden)));
        assert!(matches!(tom.book_years(), Err(AppError::Forbidden)));
        assert!(matches!(tom.deleted_book_years(), Err(AppError::Forbidden)));
        assert!(matches!(
            tom.delete_book_year(2025, later),
            Err(AppError::Forbidden)
        ));
        let _ = tom.lock();

        let mut s = Session::unlock_with_kdf(&dir, "erika", "ein-langes-passwort", KDF).unwrap();
        let report = s.delete_record(p.id, later).unwrap();
        assert_eq!(report.entries, 1);
        assert!(matches!(
            s.open_patient(p.id, None),
            Err(AppError::NotFound)
        ));
        let log = s.deletion_log().unwrap();
        assert_eq!((log.len(), log[0].patient_no), (1, 1));
        assert!(s.verify(None).unwrap().0.is_ok());
    }

    #[test]
    fn req_ds_2_access_log_shows_who_opened_what_to_the_inhaber_only() {
        let (_t, dir, mut s) = setup();
        let p = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        let q = s
            .create_patient(&MasterData::new(
                "Schmidt",
                "Peter",
                jiff::civil::date(1975, 1, 2),
            ))
            .unwrap();
        let tom_id = s
            .create_user("tom", "Tom", Role::Therapeut, "tom-passwort-1")
            .unwrap()
            .id;
        let _ = s.lock();
        let mut tom = Session::unlock_with_kdf(&dir, "tom", "tom-passwort-1", KDF).unwrap();
        tom.open_patient(p.id, None).unwrap();
        tom.open_patient(q.id, None).unwrap();
        tom.fulltext_search("kopf", 10).unwrap();
        assert!(matches!(
            tom.access_log(None, None, 100),
            Err(AppError::Forbidden)
        ));
        let _ = tom.lock();

        let mut s = Session::unlock_with_kdf(&dir, "erika", "ein-langes-passwort", KDF).unwrap();
        let all = s.access_log(Some(tom_id), None, 100).unwrap();
        let shown: Vec<(Option<u32>, &str, &str)> = all
            .iter()
            .map(|r| (r.patient_no, r.patient_name.as_str(), r.action.as_str()))
            .collect();
        assert_eq!(
            shown,
            vec![
                (None, "", "fulltext_search"),
                (Some(2), "Schmidt, Peter", "open"),
                (Some(1), "Müller, Anna", "open"),
            ]
        );
        assert!(all.iter().all(|r| r.user_name == "Tom"));
        let one = s.access_log(None, Some(1), 100).unwrap();
        assert_eq!(one.len(), 1);
        // Viewing the log is itself logged.
        let mine = s.access_log(Some(s.user().id), None, 100).unwrap();
        assert_eq!(mine.len(), 3);
        assert!(mine.iter().all(|r| r.action == "access_log_view"));
    }

    #[test]
    fn card_pdf_is_logged_and_needs_clinical_rights() {
        let (_t, dir, mut s) = setup();
        let p = s
            .create_patient(&MasterData::new(
                "Müller",
                "Anna",
                jiff::civil::date(1980, 3, 12),
            ))
            .unwrap();
        s.add_quick_entry(p.id, "A: Kopfschmerz seit Montag")
            .unwrap();
        let pdf = s.card_pdf(p.id, false).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let log = s.store.access_log(openprax_store::access::AccessQuery {
            limit: 10,
            ..Default::default()
        });
        assert_eq!(log.unwrap()[0].action, "export_pdf");

        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            eva.card_pdf(p.id, false),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn art15_export_is_complete_and_matches_the_published_schema() {
        let (tmp, _dir, mut s) = setup();
        let mut data = MasterData::new("Müller", "Anna", jiff::civil::date(1980, 3, 12));
        let p = s.create_patient(&data).unwrap();
        data.city = "Freiburg".into();
        s.update_patient(p.id, &data, "Umzug").unwrap();
        let e = s.add_quick_entry(p.id, "A: Kopfschmerz").unwrap();
        s.correct_entry(e.id, "Kopfschmerzen seit Montag", "präzisiert")
            .unwrap();
        s.add_diagnoses(
            p.id,
            &[Diagnosis {
                icd_code: Some("R51".into()),
                icd_version: Some("2026".into()),
                text: "Kopfschmerz".into(),
                certainty: openprax_domain::diagnosis::Certainty::Gesichert,
                laterality: openprax_domain::diagnosis::Laterality::Keine,
            }],
        )
        .unwrap();
        let a = s
            .add_attachment(p.id, "Labor/befund?.txt", b"Leukozyten normal")
            .unwrap();
        s.add_consent(
            p.id,
            ConsentKind::ALL[0],
            jiff::Zoned::now().date(),
            Some(&a.id),
        )
        .unwrap();
        s.set_treatment_end(p.id, Some(jiff::Zoned::now().date()))
            .unwrap();

        let dest = tmp.path().join("auskunft.zip");
        s.export_patient(p.id, &dest).unwrap();
        assert!(s.export_patient(p.id, &dest).is_err(), "never overwrites");

        let mut archive = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
        let mut names: Vec<String> = archive
            .file_names()
            .map(|n| n.unwrap().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "LIESMICH.txt",
                "anhaenge/01-befund_.txt",
                "karteikarte.pdf",
                "patient.json",
                "schema/patient-export-v5.json"
            ]
        );
        let mut read = |n: &str| {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut archive.by_name(n).unwrap(), &mut buf).unwrap();
            buf
        };
        assert_eq!(read("anhaenge/01-befund_.txt"), b"Leukozyten normal");
        assert!(read("karteikarte.pdf").starts_with(b"%PDF-"));
        let json: serde_json::Value = serde_json::from_slice(&read("patient.json")).unwrap();

        let schema: serde_json::Value = serde_json::from_str(crate::export::EXPORT_SCHEMA).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let errors: Vec<String> = validator
            .iter_errors(&json)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");

        // Every version is there, not only the current one.
        assert_eq!(json["master_data"].as_array().unwrap().len(), 2);
        assert_eq!(json["master_data"][0]["city"], "");
        assert_eq!(json["master_data"][1]["reason"], "Umzug");
        let entries = json["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["versions"][0]["body"], "Kopfschmerz");
        assert_eq!(
            entries[0]["versions"][1]["body"],
            "Kopfschmerzen seit Montag"
        );
        assert_eq!(entries[1]["versions"][0]["diagnoses"][0]["icd_code"], "R51");
        assert_eq!(json["consents"][0]["document_attachment_id"], a.id.as_str());
        assert_eq!(json["attachments"][0]["file"], "anhaenge/01-befund_.txt");

        let log = s
            .store
            .access_log(openprax_store::access::AccessQuery {
                limit: 1,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(log[0].action, "export_art15");
    }

    #[test]
    fn csv_import_flags_duplicates_and_is_inhaber_only() {
        use crate::csv_import::{Target, read_table};
        let (_t, dir, mut s) = setup();
        s.create_patient(&MasterData::new(
            "Weiß",
            "Anna",
            jiff::civil::date(1980, 3, 12),
        ))
        .unwrap();
        let table = read_table(
            "Nachname;Vorname;Geburtsdatum
             Weiss;Anna;12.03.1980
             Neu;Nora;01.01.2000
             Neu;Nora;01.01.2000
             Kaputt;Karl;gestern
"
            .as_bytes(),
        )
        .unwrap();
        let mapping = [Target::Surname, Target::GivenNames, Target::BirthDate];
        let today = jiff::Zoned::now().date();
        let rows = s.check_import(&table, &mapping, today).unwrap();
        assert!(rows[0].duplicate.as_deref().unwrap().contains("Nr. 1"));
        assert_eq!(rows[1].duplicate, None);
        assert_eq!(rows[2].duplicate.as_deref(), Some("doppelt in der Datei"));
        assert!(rows[3].data.is_err());

        let ok: Vec<MasterData> = rows
            .iter()
            .filter(|r| r.duplicate.is_none())
            .filter_map(|r| r.data.clone().ok())
            .collect();
        assert_eq!(s.import_patients(&ok).unwrap(), 1);
        assert_eq!(s.search_patients("", 10).unwrap().total, 2);

        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        let _ = s.lock();
        let mut eva = Session::unlock_with_kdf(&dir, "eva", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            eva.check_import(&table, &mapping, today),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(eva.import_patients(&ok), Err(AppError::Forbidden)));
    }
}
