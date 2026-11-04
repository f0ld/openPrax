use std::path::Path;
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};

use openprax_crypto::{KdfParams, MasterKey, RecoveryKey};
use openprax_domain::{Permission, Role, UserId};
use openprax_store::audit::{Hash, VerifyReport};
use openprax_store::backup::BackupReport;
use openprax_store::users::{User, unlock};
use openprax_store::{DataDir, PracticeInfo, Store, StoreError};

/// Default idle time before auto-lock (spec 7.1).
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("Keine Berechtigung für diese Aktion")]
    Forbidden,
    #[error("Benutzername oder Passwort falsch")]
    BadCredentials,
    #[error("Die Sitzung ist gesperrt")]
    Locked,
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
    store: Store,
    user: User,
    last_activity: Instant,
    idle_timeout: Duration,
}

impl Session {
    fn new(store: Store, user: User) -> Self {
        Self {
            store,
            user,
            last_activity: Instant::now(),
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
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

    fn require(&self, permission: Permission) -> Result<(), AppError> {
        if self.user.role.allows(permission) {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    fn me(&self) -> UserId {
        self.user.id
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
        Ok(self
            .store
            .create_user(Some(self.me()), login, name, role, password)?)
    }

    /// Users change their own password; the Inhaber may reset anyone's.
    pub fn change_password(&mut self, user: UserId, new_password: &str) -> Result<(), AppError> {
        if user != self.me() {
            self.require(Permission::ManageUsers)?;
        }
        Ok(self.store.change_password(self.me(), user, new_password)?)
    }

    pub fn deactivate_user(&mut self, user: UserId) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
        Ok(self.store.set_active(self.me(), user, false, None)?)
    }

    pub fn reactivate_user(&mut self, user: UserId, new_password: &str) -> Result<(), AppError> {
        self.require(Permission::ManageUsers)?;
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

    /// Writes an encrypted, verified backup into `target` and rotates old ones.
    pub fn backup(&mut self, target: &Path) -> Result<BackupReport, AppError> {
        self.require(Permission::RunBackup)?;
        let me = self.me();
        Ok(self.store.backup(Some(me), target)?)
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

/// How often the UI asks for a restore test (spec 9.2).
pub const RESTORE_TEST_INTERVAL: SignedDuration = SignedDuration::from_hours(90 * 24);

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
            owner_password: "ein-langes-passwort".into(),
        };
        let (s, _rk) = setup_practice(&dir, &req, KDF).unwrap();
        (tmp, dir, s)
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
        s.set_idle_timeout(Duration::from_secs(300));
        s.touch(t0);
        assert!(!s.is_idle(t0 + Duration::from_secs(299)));
        assert!(s.is_idle(t0 + Duration::from_secs(300)));
        s.touch(t0 + Duration::from_secs(250));
        assert!(!s.is_idle(t0 + Duration::from_secs(300)));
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
        eva.change_password(me, "eigenes-neues-pw").unwrap();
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
    }
}
