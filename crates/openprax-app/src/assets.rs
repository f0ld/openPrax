//! Assets of the practice (P7-16). Only the Inhaber sees and changes them;
//! they belong to the yearly figures.

use jiff::civil::Date;
use openprax_domain::assets::{AssetData, DisposalKind};
use openprax_domain::{Cents, Permission};
use openprax_store::assets::{AssetPayment, AssetVersion, StoredAsset};

use crate::{AppError, Session};

impl Session {
    /// In the order of purchase, also those that are gone. `with_void` adds
    /// those entered by mistake. The depreciation is computed by
    /// [`StoredAsset::schedule`].
    pub fn assets(&self, with_void: bool) -> Result<Vec<StoredAsset>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.assets(with_void)?)
    }

    pub fn asset(&self, id: &str) -> Result<StoredAsset, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.asset(id)?)
    }

    /// Whether an asset still counts. Also for those who only enter expenses:
    /// they enter a booking again that bought one.
    pub fn asset_exists(&self, id: &str) -> Result<bool, AppError> {
        self.require(Permission::RecordExpenses)?;
        Ok(self.store.asset(id)?.void.is_none())
    }

    /// The bookings that paid for an asset or its sale.
    pub fn asset_payments(&self, id: &str) -> Result<Vec<AssetPayment>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.asset_payments(id)?)
    }

    /// Every version, newest first.
    pub fn asset_history(&self, id: &str) -> Result<Vec<AssetVersion>, AppError> {
        self.require(Permission::Accounting)?;
        Ok(self.store.asset_history(id)?)
    }

    /// Adds an asset without a booking: from earlier books, or delivered in
    /// another year than it is paid.
    pub fn add_asset(&mut self, data: &AssetData) -> Result<StoredAsset, AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.add_asset(me, data)?)
    }

    pub fn change_asset(&mut self, id: &str, data: &AssetData) -> Result<StoredAsset, AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.change_asset(me, id, data)?)
    }

    /// Takes an asset out that was entered by mistake.
    pub fn void_asset(&mut self, id: &str, reason: &str) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.void_asset(me, id, reason)?)
    }

    /// The interface asks first whether the profit of the year before was at
    /// most 200,000 € and the asset is used at least 90 % for the practice
    /// (§ 7g EStG): openPrax cannot know it.
    pub fn add_special_depreciation(
        &mut self,
        id: &str,
        year: i16,
        amount: Cents,
    ) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.add_special_depreciation(me, id, year, amount)?)
    }

    pub fn undo_special_depreciation(&mut self, id: &str, special: &str) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.undo_special_depreciation(me, id, special)?)
    }

    pub fn dispose_asset(
        &mut self,
        id: &str,
        day: Date,
        kind: DisposalKind,
        note: &str,
    ) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.dispose_asset(me, id, day, kind, note)?)
    }

    pub fn undo_disposal(&mut self, id: &str) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.undo_disposal(me, id)?)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_domain::Role;
    use openprax_domain::accounting::AssetKind;
    use openprax_domain::depreciation::Method;

    use super::*;
    use crate::billing::tests::{KDF, setup};

    #[test]
    fn assets_are_for_the_owner() {
        const PASSWORD: &str = "ein-langes-passwort";
        let couch = AssetData {
            name: "Behandlungsliege".into(),
            note: String::new(),
            kind: AssetKind::Other,
            electric: false,
            acquired_on: date(2026, 4, 15),
            cost: Cents(120_000),
            net: Cents(120_000),
            pieces: 1,
            method: Method::Linear { months: 120 },
            opening: None,
        };
        let (_tmp, dir, mut s, _) = setup();
        let id = s.add_asset(&couch).unwrap().id;
        for role in [Role::Therapeut, Role::Empfang, Role::Abrechnung] {
            s.create_user(role.as_str(), role.as_str(), role, PASSWORD)
                .unwrap();
        }
        drop(s);
        for (login, allowed) in [
            ("Abrechnung", false),
            ("Therapeut", false),
            ("Empfang", false),
            ("erika", true),
        ] {
            let mut s = Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
            let check = |what: &str, r: Result<(), AppError>| {
                let forbidden = matches!(r, Err(AppError::Forbidden));
                assert_eq!(!forbidden, allowed, "{login}: {what}: {r:?}");
            };
            check("list", s.assets(true).map(drop));
            check("one", s.asset(&id).map(drop));
            check("history", s.asset_history(&id).map(drop));
            check("payments", s.asset_payments(&id).map(drop));
            check("add", s.add_asset(&couch).map(drop));
            check("change", s.change_asset(&id, &couch).map(drop));
            check("special", s.add_special_depreciation(&id, 2026, Cents(1)));
            check("undo", s.undo_special_depreciation(&id, "x"));
            check(
                "dispose",
                s.dispose_asset(&id, date(2026, 8, 1), DisposalKind::Sold, ""),
            );
            check("back", s.undo_disposal(&id));
            check("void", s.void_asset(&id, "Irrtum"));
        }
    }
}
