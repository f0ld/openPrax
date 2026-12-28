//! User accounts (P1-06). A user's password wraps a copy of the master key;
//! changing it rewraps and never re-encrypts data (spec 9.1).

use openprax_crypto::{MasterKey, WrappedKey};
use openprax_domain::{Role, UserId};
use rusqlite::{OptionalExtension, Row, params};

use crate::audit::{self, Op};
use crate::keyslots::{KeySlot, SlotKind};
use crate::retention::today;
use crate::{Store, StoreError, details, now};

pub const MIN_PASSWORD_LEN: usize = 10;
/// It has to fit on a sheet and an invoice.
const MAX_NAME_LEN: usize = 200;
/// Key of the former names in `practice_detail`, followed by the account.
const FORMER_NAMES: &str = "former_names:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: UserId,
    pub login: String,
    pub display_name: String,
    pub role: Role,
    pub active: bool,
    pub created_at: String,
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<User> {
    let id: String = r.get(0)?;
    let role: String = r.get(3)?;
    let conv = |e: Box<dyn std::error::Error + Send + Sync>| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, e)
    };
    Ok(User {
        id: id.parse().map_err(|e| conv(Box::new(e)))?,
        login: r.get(1)?,
        display_name: r.get(2)?,
        role: role.parse().map_err(|e| conv(Box::new(e)))?,
        active: r.get(4)?,
        created_at: r.get(5)?,
    })
}

const COLUMNS: &str = "id, login, display_name, role, active, created_at";

fn check_password(password: &str) -> Result<(), StoreError> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(StoreError::Invalid(format!(
            "Das Passwort muss mindestens {MIN_PASSWORD_LEN} Zeichen lang sein"
        )));
    }
    Ok(())
}

impl Store {
    pub fn users(&self) -> Result<Vec<User>, StoreError> {
        let mut stmt = self
            .conn()
            .prepare(&format!("SELECT {COLUMNS} FROM user ORDER BY display_name"))?;
        Ok(stmt.query_map([], from_row)?.collect::<Result<_, _>>()?)
    }

    pub fn user(&self, id: UserId) -> Result<Option<User>, StoreError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM user WHERE id = ?1"),
                [id.to_string()],
                from_row,
            )
            .optional()?)
    }

    /// Creates a user and their key slot. `actor` is `None` only in the setup
    /// wizard, when the first Inhaber is created.
    pub fn create_user(
        &mut self,
        actor: Option<UserId>,
        login: &str,
        display_name: &str,
        role: Role,
        password: &str,
    ) -> Result<User, StoreError> {
        let login = login.trim();
        if login.is_empty() || display_name.trim().is_empty() {
            return Err(StoreError::Invalid(
                "Benutzername und Name sind Pflichtfelder".into(),
            ));
        }
        check_password(password)?;
        let id = UserId::new();
        let wrapped = WrappedKey::wrap(self.master_key(), password.as_bytes(), self.kdf())?;
        self.write(actor, |tx| {
            tx.execute(
                "INSERT INTO user (id, login, display_name, role, active, created_at) VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                params![id.to_string(), login, display_name.trim(), role.as_str(), now()],
            )
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(f, _)
                    if f.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    StoreError::Invalid(format!("Der Benutzername „{login}“ ist schon vergeben"))
                }
                e => e.into(),
            })?;
            audit::record_row(tx, actor, "user", &id.to_string(), Op::Insert)?;
            Ok(())
        })?;
        let mut slots = self.key_slots()?;
        slots.put(KeySlot {
            kind: SlotKind::User {
                user_id: id.to_string(),
                login: login.to_owned(),
            },
            created_at: now(),
            wrapped,
        });
        self.save_key_slots(&slots)?;
        Ok(self.user(id)?.expect("just inserted"))
    }

    /// Sets a new password for `user`. The master key is rewrapped only.
    pub fn change_password(
        &mut self,
        actor: UserId,
        user: UserId,
        new_password: &str,
    ) -> Result<(), StoreError> {
        check_password(new_password)?;
        let u = self
            .user(user)?
            .ok_or_else(|| StoreError::UnknownUser(user.to_string()))?;
        if !u.active {
            return Err(StoreError::UnknownUser(u.login));
        }
        let wrapped = WrappedKey::wrap(self.master_key(), new_password.as_bytes(), self.kdf())?;
        let mut slots = self.key_slots()?;
        slots.put(KeySlot {
            kind: SlotKind::User {
                user_id: user.to_string(),
                login: u.login.clone(),
            },
            created_at: now(),
            wrapped,
        });
        self.save_key_slots(&slots)?;
        self.write(Some(actor), |tx| {
            audit::record_system(
                tx,
                Some(actor),
                "key_slot",
                &user.to_string(),
                b"password changed",
            )?;
            Ok(())
        })
    }

    /// Changes a user's role (P3-07). The last active Inhaber keeps the role,
    /// so the practice can always be administered.
    pub fn set_role(&mut self, actor: UserId, user: UserId, role: Role) -> Result<(), StoreError> {
        let u = self
            .user(user)?
            .ok_or_else(|| StoreError::UnknownUser(user.to_string()))?;
        if u.role == role {
            return Ok(());
        }
        if u.role == Role::Inhaber && u.active && self.is_last_owner(user)? {
            return Err(StoreError::Invalid(
                "Der letzte aktive Inhaber muss Inhaber bleiben".into(),
            ));
        }
        self.write(Some(actor), |tx| {
            tx.execute(
                "UPDATE user SET role = ?1 WHERE id = ?2",
                params![role.as_str(), user.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "user", &user.to_string(), Op::Update)?;
            Ok(())
        })
    }

    /// Corrects the name of an account. Entries show the name of today, so the
    /// former ones are kept beside it, with the day of the change.
    pub fn rename_user(
        &mut self,
        actor: UserId,
        user: UserId,
        name: &str,
    ) -> Result<(), StoreError> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(StoreError::Invalid("Bitte den Namen angeben.".into()));
        }
        if name.chars().count() > MAX_NAME_LEN || name.chars().any(char::is_control) {
            return Err(StoreError::Invalid(format!(
                "Der Name darf höchstens {MAX_NAME_LEN} Zeichen lang sein."
            )));
        }
        let u = self
            .user(user)?
            .ok_or_else(|| StoreError::UnknownUser(user.to_string()))?;
        if u.display_name == name {
            return Ok(());
        }
        let key = format!("{FORMER_NAMES}{user}");
        let day = today().strftime("%d.%m.%Y");
        let mut former = self.details(&[&key])?;
        former.retain(|names| !names.is_empty());
        former.push(format!("{} (bis {day})", u.display_name));
        let former = former.join("\n");
        self.write(Some(actor), |tx| {
            tx.execute(
                "UPDATE user SET display_name = ?1 WHERE id = ?2",
                params![name, user.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "user", &user.to_string(), Op::Update)?;
            details::put(tx, actor, &key, &former)
        })
    }

    /// Names the account had before, one per line, the oldest first.
    pub fn former_names(&self, user: UserId) -> Result<String, StoreError> {
        Ok(self.details(&[&format!("{FORMER_NAMES}{user}")])?.remove(0))
    }

    /// Whether `user` is the only active Inhaber.
    fn is_last_owner(&self, user: UserId) -> Result<bool, StoreError> {
        let others: i64 = self.conn().query_row(
            "SELECT count(*) FROM user WHERE role = 'Inhaber' AND active = 1 AND id != ?1",
            [user.to_string()],
            |r| r.get(0),
        )?;
        Ok(others == 0)
    }

    /// Deactivates or reactivates a user. Deactivation removes the key slot,
    /// so reactivating requires a new password.
    pub fn set_active(
        &mut self,
        actor: UserId,
        user: UserId,
        active: bool,
        new_password: Option<&str>,
    ) -> Result<(), StoreError> {
        let u = self
            .user(user)?
            .ok_or_else(|| StoreError::UnknownUser(user.to_string()))?;
        if !active && u.role == Role::Inhaber && self.is_last_owner(user)? {
            return Err(StoreError::Invalid(
                "Der letzte aktive Inhaber kann nicht deaktiviert werden".into(),
            ));
        }
        let wrapped = match (active, new_password) {
            (true, Some(pw)) => {
                check_password(pw)?;
                Some(WrappedKey::wrap(
                    self.master_key(),
                    pw.as_bytes(),
                    self.kdf(),
                )?)
            }
            (true, None) => {
                return Err(StoreError::Invalid(
                    "Zum Reaktivieren ist ein neues Passwort nötig".into(),
                ));
            }
            (false, _) => None,
        };
        self.write(Some(actor), |tx| {
            tx.execute(
                "UPDATE user SET active = ?1 WHERE id = ?2",
                params![active, user.to_string()],
            )?;
            audit::record_row(tx, Some(actor), "user", &user.to_string(), Op::Update)?;
            Ok(())
        })?;
        let mut slots = self.key_slots()?;
        match wrapped {
            Some(wrapped) => slots.put(KeySlot {
                kind: SlotKind::User {
                    user_id: user.to_string(),
                    login: u.login,
                },
                created_at: now(),
                wrapped,
            }),
            None => slots.remove_user(&user.to_string()),
        }
        self.save_key_slots(&slots)
    }
}

impl Store {
    /// Whether this is the password of the account, for asking again before
    /// something important. Takes as long as signing in.
    pub fn is_password_of(&self, login: &str, password: &str) -> Result<bool, StoreError> {
        match self.key_slots()?.unlock_user(login, password) {
            Ok(_) => Ok(true),
            Err(StoreError::Crypto(_)) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

/// Unlocks a practice with login and password. Returns the user's ID and the
/// master key; the caller then opens the [`Store`] and checks the account is active.
pub fn unlock(
    dir: &crate::DataDir,
    login: &str,
    password: &str,
) -> Result<(UserId, MasterKey), StoreError> {
    let slots = crate::keyslots::KeySlots::load(&dir.keyslots())?;
    let (id, key) = slots.unlock_user(login, password)?;
    let id = id
        .parse()
        .map_err(|_| StoreError::KeySlots("ungültige Benutzer-ID".into()))?;
    Ok((id, key))
}
