//! User roles and their permissions (spec 6.1, REQ-DS-2).

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// The four roles of a practice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// Practice owner. Full access, including blocked records and deletion.
    Inhaber,
    /// Practitioner. Reads and writes clinical records.
    Therapeut,
    /// Reception. Master data and appointments, no clinical entries.
    Empfang,
    /// Billing. Master data and invoices, no clinical entries.
    Abrechnung,
}

/// An action that needs authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    ManageUsers,
    ManagePractice,
    ReadMasterData,
    WriteMasterData,
    ReadClinical,
    WriteClinical,
    ExportRecords,
    /// Read records in state *Gesperrt* (spec 6.3).
    ReadBlocked,
    /// Confirm deletion of records past retention (spec 6.3).
    DeleteRecords,
    /// Block (*Sperrung*) and unblock records (spec 6.3, REQ-DS-4).
    BlockRecords,
    ViewAccessLog,
    RunBackup,
    /// See and record what was done for a patient, with fees (P4-06).
    RecordServices,
    /// Invoices, payments, reminders and the price list.
    Billing,
    /// See appointments, with the names of the patients (P5-01).
    ReadCalendar,
    /// Book, move and cancel appointments.
    WriteAppointments,
    /// Receipts, expenses and the debits of a bank statement (P7-05). What
    /// concerns wages and the owner needs [`Self::Accounting`] as well.
    RecordExpenses,
    /// Assets, the year for the tax return, closing and deleting it.
    Accounting,
    /// Statistics beyond the figures of the invoices.
    Statistics,
}

impl Role {
    pub const ALL: [Role; 4] = [
        Role::Inhaber,
        Role::Therapeut,
        Role::Empfang,
        Role::Abrechnung,
    ];

    #[must_use]
    pub fn allows(self, permission: Permission) -> bool {
        use Permission as P;
        match self {
            Role::Inhaber => true,
            Role::Therapeut => matches!(
                permission,
                P::ReadMasterData
                    | P::WriteMasterData
                    | P::ReadClinical
                    | P::WriteClinical
                    | P::ExportRecords
                    | P::RunBackup
                    | P::RecordServices
                    | P::ReadCalendar
                    | P::WriteAppointments
            ),
            Role::Empfang => matches!(
                permission,
                P::ReadMasterData | P::WriteMasterData | P::ReadCalendar | P::WriteAppointments
            ),
            Role::Abrechnung => {
                matches!(
                    permission,
                    P::ReadMasterData
                        | P::WriteMasterData
                        | P::RecordServices
                        | P::Billing
                        | P::RecordExpenses
                )
            }
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Inhaber => "Inhaber",
            Role::Therapeut => "Therapeut",
            Role::Empfang => "Empfang",
            Role::Abrechnung => "Abrechnung",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("unknown role: {0}")]
pub struct UnknownRole(String);

impl FromStr for Role {
    type Err = UnknownRole;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Role::ALL
            .into_iter()
            .find(|r| r.as_str() == s)
            .ok_or_else(|| UnknownRole(s.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_inhaber_reads_blocked_records() {
        for role in Role::ALL {
            assert_eq!(role.allows(Permission::ReadBlocked), role == Role::Inhaber);
            assert_eq!(
                role.allows(Permission::DeleteRecords),
                role == Role::Inhaber
            );
            assert_eq!(role.allows(Permission::BlockRecords), role == Role::Inhaber);
        }
    }

    #[test]
    fn reception_cannot_read_clinical_data() {
        assert!(!Role::Empfang.allows(Permission::ReadClinical));
        assert!(!Role::Abrechnung.allows(Permission::ReadClinical));
    }

    #[test]
    fn everyone_but_billing_uses_the_calendar() {
        for role in Role::ALL {
            let expected = role != Role::Abrechnung;
            assert_eq!(role.allows(Permission::ReadCalendar), expected);
            assert_eq!(role.allows(Permission::WriteAppointments), expected);
        }
    }

    #[test]
    fn accounting_is_for_the_owner() {
        for role in Role::ALL {
            assert_eq!(
                role.allows(Permission::RecordExpenses),
                matches!(role, Role::Inhaber | Role::Abrechnung)
            );
            for permission in [Permission::Accounting, Permission::Statistics] {
                assert_eq!(role.allows(permission), role == Role::Inhaber);
            }
        }
    }

    #[test]
    fn role_round_trips() {
        for role in Role::ALL {
            assert_eq!(role.as_str().parse::<Role>().unwrap(), role);
        }
    }
}
