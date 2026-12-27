//! Bookings and the answers about a year (P7-08).
//!
//! Who records expenses sees all bookings, except those with wages or with
//! money for the owner: of these only number and day (assumption A-52).

use jiff::civil::Date;
use openprax_catalogs::euer;
use openprax_domain::Permission;
use openprax_domain::accounting::Category;
use openprax_domain::booking::{BookingData, BookingError, BookingNumber};
use openprax_domain::tax_year::YearAnswers;
use openprax_store::StoreError;
use openprax_store::bookings::{BookedAsset, BookingDraft, NewBooking, StoredBooking};
use openprax_store::retention::today;

use crate::calendar::invalid;
use crate::receipts::owner_only;
use crate::{AppError, Session};

/// A booking in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookingView {
    Visible(Box<StoredBooking>),
    /// Only for the Inhaber. Listed, so that no number seems to be missing.
    Hidden {
        number: BookingNumber,
        day: Date,
    },
}

/// Why [`BookingData::check`] stopped.
enum Stop {
    Booking(BookingError),
    Store(StoreError),
}

impl From<BookingError> for Stop {
    fn from(e: BookingError) -> Self {
        Self::Booking(e)
    }
}

impl Session {
    fn sees_all_bookings(&self) -> bool {
        self.require(Permission::Accounting).is_ok()
    }

    fn may_see(&self, data: &BookingData) -> bool {
        self.sees_all_bookings() || !owner_only(data.lines.iter().map(|l| &l.category))
    }

    /// What the practice has answered about a year. Whoever records expenses
    /// needs it, because it decides about VAT and small assets.
    pub fn year_answers(&self, year: i16) -> Result<YearAnswers, AppError> {
        self.require(Permission::RecordExpenses)?;
        Ok(self.store.year_answers(year)?)
    }

    pub fn save_year_answers(&mut self, year: i16, answers: &YearAnswers) -> Result<(), AppError> {
        self.require(Permission::Accounting)?;
        let me = self.me();
        Ok(self.store.save_year_answers(me, year, answers)?)
    }

    /// The categories this person can book, in the order of the form.
    pub fn booking_categories(&self) -> Result<Vec<&'static Category>, AppError> {
        self.require(Permission::RecordExpenses)?;
        let all = self.sees_all_bookings();
        Ok(euer::categories()
            .filter(|c| all || !c.owner_only)
            .collect())
    }

    /// What is still missing, for the form while it is filled in. Whether the
    /// period is locked, the entry of the statement is booked and the asset
    /// fits is checked by [`Self::add_booking`].
    pub fn check_booking(
        &self,
        data: &BookingData,
        has_receipt: bool,
    ) -> Result<Option<BookingError>, AppError> {
        self.require(Permission::RecordExpenses)?;
        let answers = |year| self.store.year_answers(year).map_err(Stop::Store);
        match data.check(euer::category, answers, has_receipt, today()) {
            Ok(_) => Ok(None),
            Err(Stop::Booking(e)) => Ok(Some(e)),
            Err(Stop::Store(e)) => Err(e.into()),
        }
    }

    /// Books a payment with its receipts and assets.
    pub fn add_booking(&mut self, new: &NewBooking<'_>) -> Result<StoredBooking, AppError> {
        self.require(Permission::RecordExpenses)?;
        if !self.may_see(new.data) {
            return Err(AppError::Forbidden);
        }
        if !self.sees_all_bookings() {
            // Neither a hidden receipt nor any asset by its id.
            for id in new.receipts {
                let r = self.store.receipt(id)?.ok_or(AppError::NotFound)?;
                if owner_only(&r.categories) {
                    return Err(AppError::Forbidden);
                }
            }
            for (_, asset) in new.assets {
                if let BookedAsset::Known(id) = asset
                    && !self.store.asset_awaits_booking(id)?
                {
                    return Err(AppError::Forbidden);
                }
            }
        }
        let me = self.me();
        Ok(self.store.add_booking(me, new, euer::category)?)
    }

    /// Undoes a booking; the interface asks first. `void_assets` also takes
    /// out what was bought with it. Without it the asset stays for the
    /// corrected booking.
    ///
    /// Without the right to the assets a person takes out only what they
    /// entered themselves, and only as long as the Inhaber did nothing to it.
    pub fn reverse_booking(
        &mut self,
        id: &str,
        reason: &str,
        void_assets: bool,
    ) -> Result<StoredBooking, AppError> {
        let booking = self.booking(id)?;
        let me = self.me();
        if void_assets && !self.sees_all_bookings() {
            for (_, asset) in &booking.assets {
                if !self.store.asset_is_as_entered_by(me, asset)? {
                    return Err(invalid(
                        "Diese Anlage kann nur der Inhaber als Irrtum kennzeichnen. Die Buchung \
                         lässt sich zurücknehmen, wenn die Anlage bleibt.",
                    ));
                }
            }
        }
        Ok(self.store.reverse_booking(me, id, reason, void_assets)?)
    }

    /// The bookings of a tax year by day.
    pub fn year_bookings(&self, tax_year: i16) -> Result<Vec<BookingView>, AppError> {
        self.require(Permission::RecordExpenses)?;
        let list = self.store.year_bookings(tax_year)?.into_iter();
        Ok(list
            .map(|b| {
                if self.may_see(&b.data) {
                    BookingView::Visible(Box::new(b))
                } else {
                    BookingView::Hidden {
                        number: b.number,
                        day: b.data.day,
                    }
                }
            })
            .collect())
    }

    pub fn booking(&self, id: &str) -> Result<StoredBooking, AppError> {
        self.require(Permission::RecordExpenses)?;
        let b = self.store.booking(id)?;
        if self.may_see(&b.data) {
            Ok(b)
        } else {
            Err(AppError::Forbidden)
        }
    }

    pub fn booking_years(&self) -> Result<Vec<i16>, AppError> {
        self.require(Permission::RecordExpenses)?;
        Ok(self.store.booking_years()?)
    }

    /// The last booking for this name, to propose category and private share.
    pub fn last_booking_with(&self, name: &str) -> Result<Option<StoredBooking>, AppError> {
        self.require(Permission::RecordExpenses)?;
        let last = self.store.last_booking_with(name)?;
        Ok(last.filter(|b| self.may_see(&b.data)))
    }

    /// Saves what this person is typing. Returns the id of the draft.
    pub fn save_booking_draft(
        &mut self,
        id: Option<&str>,
        receipt: Option<&str>,
        content: &str,
    ) -> Result<String, AppError> {
        self.require(Permission::RecordExpenses)?;
        let me = self.me();
        Ok(self.store.save_booking_draft(me, id, receipt, content)?)
    }

    /// The drafts of this person. Nobody sees those of others.
    pub fn booking_drafts(&self) -> Result<Vec<BookingDraft>, AppError> {
        self.require(Permission::RecordExpenses)?;
        Ok(self.store.booking_drafts(self.me())?)
    }

    pub fn delete_booking_draft(&mut self, id: &str) -> Result<(), AppError> {
        self.require(Permission::RecordExpenses)?;
        let me = self.me();
        Ok(self.store.delete_booking_draft(me, id)?)
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use openprax_domain::accounting::AssetKind;
    use openprax_domain::assets::{AssetData, DisposalKind};
    use openprax_domain::booking::{BookingWay, LineData};
    use openprax_domain::depreciation::Method;
    use openprax_domain::{Cents, Role};
    use openprax_store::receipts::{Added, ReceiptFilter};

    use super::*;
    use crate::billing::tests::{KDF, setup};
    use crate::receipts::HIDDEN;

    const PASSWORD: &str = "ein-langes-passwort";

    fn booking(key: &str, cents: i64) -> BookingData {
        let category = euer::category(key).unwrap();
        let answers = YearAnswers::default();
        BookingData {
            day: date(2026, 5, 4),
            recurrence: None,
            party: "Anna Angestellt".into(),
            text: "Mai".into(),
            way: BookingWay::Transfer,
            bank: None,
            lines: vec![LineData::new(category, Cents(cents), 0, 0, &answers)],
        }
    }

    fn couch() -> AssetData {
        AssetData {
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
        }
    }

    fn add(
        s: &mut Session,
        data: &BookingData,
        receipts: &[String],
        assets: &[(usize, BookedAsset)],
    ) -> Result<StoredBooking, AppError> {
        s.add_booking(&NewBooking {
            data,
            receipts,
            assets,
            draft: None,
        })
    }

    #[test]
    fn bookings_need_their_right() {
        let (_tmp, dir, mut s, _) = setup();
        let rent = booking("rent", 100);
        for role in [Role::Therapeut, Role::Empfang, Role::Abrechnung] {
            s.create_user(role.as_str(), role.as_str(), role, PASSWORD)
                .unwrap();
        }
        drop(s);
        for (login, records, owner) in [
            ("erika", true, true),
            ("Abrechnung", true, false),
            ("Therapeut", false, false),
            ("Empfang", false, false),
        ] {
            let mut s = Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
            let check = |what: &str, r: Result<(), AppError>, allowed: bool| {
                let forbidden = matches!(r, Err(AppError::Forbidden));
                assert_eq!(!forbidden, allowed, "{login}: {what}: {r:?}");
            };
            check("categories", s.booking_categories().map(drop), records);
            check("check", s.check_booking(&rent, false).map(drop), records);
            check("add", add(&mut s, &rent, &[], &[]).map(drop), records);
            check("one", s.booking("x").map(drop), records);
            check(
                "undo",
                s.reverse_booking("x", "x", false).map(drop),
                records,
            );
            check("list", s.year_bookings(2026).map(drop), records);
            check("years", s.booking_years().map(drop), records);
            check("last", s.last_booking_with("x").map(drop), records);
            check(
                "draft",
                s.save_booking_draft(None, None, "{}").map(drop),
                records,
            );
            check("drafts", s.booking_drafts().map(drop), records);
            check("no draft", s.delete_booking_draft("x"), records);
            check("answers", s.year_answers(2026).map(drop), records);
            let answers = YearAnswers {
                input_tax: Some(false),
                ..YearAnswers::default()
            };
            check("answer", s.save_year_answers(2026, &answers), owner);
        }
    }

    /// Assumption A-52: wages and money for the owner.
    #[test]
    fn wages_are_only_for_the_owner() {
        let (_tmp, dir, mut s, _) = setup();
        s.create_user("ben", "Ben", Role::Abrechnung, PASSWORD)
            .unwrap();
        let bill = |s: &mut Session, name: &str, data: &[u8]| {
            let added = s.add_receipt(name, data, false, today());
            let Added::New(r) = added.unwrap() else {
                panic!("new")
            };
            [r.id]
        };
        let slip = bill(&mut s, "lohn-angestellt.pdf", b"%PDF-1.7 Lohn");
        let mixed = BookingData {
            lines: [booking("rent", 100).lines, booking("staff", 200).lines].concat(),
            ..booking("rent", 1)
        };
        let wages = add(&mut s, &mixed, &slip, &[]).unwrap();
        add(&mut s, &booking("withdrawal", 500), &[], &[]).unwrap();
        let rent = add(&mut s, &booking("rent", 100), &[], &[]).unwrap();
        s.save_booking_draft(None, None, "Lohn").unwrap();
        assert_eq!(s.booking_drafts().unwrap().len(), 1);
        let of_owner = |s: &Session| {
            let list = s.booking_categories().unwrap();
            list.iter().filter(|c| c.owner_only).count()
        };
        assert_eq!(of_owner(&s), 3);
        assert!(s.open_receipt(&slip[0]).is_ok());
        drop(s);

        let mut s = Session::unlock_with_kdf(&dir, "ben", PASSWORD, KDF).unwrap();
        assert_eq!(of_owner(&s), 0);
        assert_eq!(s.booking_drafts().unwrap(), []);
        let list = s.year_bookings(2026).unwrap();
        let day = date(2026, 5, 4);
        let hidden = |no| BookingView::Hidden {
            number: BookingNumber { year: 2026, no },
            day,
        };
        assert_eq!(list[..2], [hidden(1), hidden(2)]);
        assert!(matches!(&list[2], BookingView::Visible(b) if b.id == rent.id));
        // By no other way either: not the receipt, not the proposal, not undone.
        let year = ReceiptFilter::Year(today().year());
        let receipts = s.receipts(year).unwrap();
        assert_eq!(receipts[0].name, HIDDEN);
        for refused in [
            s.booking(&wages.id).map(drop),
            s.reverse_booking(&wages.id, "x", false).map(drop),
            s.open_receipt(&slip[0]).map(drop),
            s.discard_receipt(&slip[0], "x"),
            s.restore_receipt(&slip[0]),
            add(&mut s, &booking("staff", 100), &[], &[]).map(drop),
            add(&mut s, &booking("deposit", -100), &[], &[]).map(drop),
            add(&mut s, &booking("rent", 100), &slip, &[]).map(drop),
        ] {
            assert!(matches!(refused, Err(AppError::Forbidden)), "{refused:?}");
        }
        s.reverse_booking(&rent.id, "falsch", false).unwrap();
        assert_eq!(s.last_booking_with("Anna Angestellt").unwrap(), None);
    }

    /// The receipt of wages stays out of reach when the booking was undone:
    /// then nothing but this rule protects it.
    #[test]
    fn the_receipt_of_undone_wages_stays_with_the_owner() {
        let (_tmp, dir, mut s, _) = setup();
        s.create_user("ben", "Ben", Role::Abrechnung, PASSWORD)
            .unwrap();
        let added = s.add_receipt("lohn.pdf", b"%PDF-1.7 Lohn", false, today());
        let Added::New(slip) = added.unwrap() else {
            panic!("new")
        };
        let slip = [slip.id];
        let wages = add(&mut s, &booking("staff", 100), &slip, &[]).unwrap();
        s.reverse_booking(&wages.id, "falsch", false).unwrap();
        let state = |s: &Session| s.store.receipt(&slip[0]).unwrap().unwrap().state;
        let ben = |change: fn(&mut Session, &str) -> Result<(), AppError>| {
            let mut s = Session::unlock_with_kdf(&dir, "ben", PASSWORD, KDF).unwrap();
            let before = state(&s);
            let done = change(&mut s, &slip[0]);
            assert!(matches!(done, Err(AppError::Forbidden)), "{done:?}");
            assert_eq!(state(&s), before);
        };
        drop(s);
        ben(|s, id| s.discard_receipt(id, "x"));
        let mut s = Session::unlock_with_kdf(&dir, "erika", PASSWORD, KDF).unwrap();
        s.discard_receipt(&slip[0], "doppelt").unwrap();
        drop(s);
        ben(Session::restore_receipt);
        let mut s = Session::unlock_with_kdf(&dir, "erika", PASSWORD, KDF).unwrap();
        s.restore_receipt(&slip[0]).unwrap();
    }

    /// The Abrechnung buys an asset and corrects its own booking, but reaches
    /// no other asset.
    #[test]
    fn an_asset_is_bought_without_the_right_to_the_list() {
        let (_tmp, dir, mut s, _) = setup();
        s.create_user("ben", "Ben", Role::Abrechnung, PASSWORD)
            .unwrap();
        let couch = couch();
        let other = s.add_asset(&couch).unwrap().id;
        drop(s);
        let mut s = Session::unlock_with_kdf(&dir, "ben", PASSWORD, KDF).unwrap();
        let buy = booking("asset", 120_000);
        let known = |id: &str| [(0, BookedAsset::Known(id.to_owned()))];
        let done = add(&mut s, &buy, &[], &known(&other));
        assert!(matches!(done, Err(AppError::Forbidden)), "{done:?}");
        let b = add(&mut s, &buy, &[], &[(0, BookedAsset::New(couch))]).unwrap();
        let mine = b.assets[0].1.clone();
        let done = add(&mut s, &buy, &[], &known(&mine));
        assert!(matches!(done, Err(AppError::Forbidden)), "{done:?}");
        s.reverse_booking(&b.id, "falscher Tag", false).unwrap();
        add(&mut s, &buy, &[], &known(&mine)).unwrap();
    }

    /// Undoing a booking never becomes a way around the right to the assets.
    #[test]
    fn only_an_untouched_asset_goes_with_its_booking() {
        type Change = fn(&mut Session, &str);
        let owner: [(&str, Change, bool); 5] = [
            ("nothing", |_, _| {}, true),
            (
                "special",
                |s, id| {
                    s.add_special_depreciation(id, 2026, Cents(10_000)).unwrap();
                },
                false,
            ),
            (
                "undone",
                |s, id| {
                    s.add_special_depreciation(id, 2026, Cents(10_000)).unwrap();
                    let special = s.asset(id).unwrap().specials[0].id.clone();
                    s.undo_special_depreciation(id, &special).unwrap();
                },
                false,
            ),
            (
                "sold",
                |s, id| {
                    s.dispose_asset(id, date(2026, 6, 1), DisposalKind::Sold, "")
                        .unwrap();
                },
                false,
            ),
            (
                "changed",
                |s, id| {
                    let mut data = s.asset(id).unwrap().data;
                    data.method = Method::Linear { months: 60 };
                    s.change_asset(id, &data).unwrap();
                },
                false,
            ),
        ];
        let (_tmp, dir, mut s, _) = setup();
        s.create_user("ben", "Ben", Role::Abrechnung, PASSWORD)
            .unwrap();
        let buy = booking("asset", 120_000);
        let new = [(0, BookedAsset::New(couch()))];
        let of_owner = add(&mut s, &buy, &[], &new).unwrap();
        drop(s);
        let open = |login: &str| Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
        let undo = |b: &StoredBooking, what: &str, allowed: bool| {
            let mut s = open("ben");
            let done = s.reverse_booking(&b.id, "Irrtum", true);
            assert_eq!(done.is_ok(), allowed, "{what}: {done:?}");
            drop(s);
            let s = open("erika");
            let asset = s.asset(&b.assets[0].1).unwrap();
            assert_eq!(asset.void.is_some(), allowed, "{what}");
            let undone = s.booking(&b.id).unwrap().reversed_by.is_some();
            assert_eq!(undone, allowed, "{what}: all or nothing");
        };
        undo(&of_owner, "entered by the owner", false);
        for (what, change, allowed) in owner {
            let mut s = open("ben");
            let b = add(&mut s, &buy, &[], &new).unwrap();
            drop(s);
            change(&mut open("erika"), &b.assets[0].1);
            undo(&b, what, allowed);
        }
        // Without the asset everybody can correct the booking.
        let mut s = open("ben");
        s.reverse_booking(&of_owner.id, "Irrtum", false).unwrap();
    }

    #[test]
    fn the_form_hears_what_is_missing() {
        let (_tmp, _dir, mut s, _) = setup();
        let mut b = booking("entertainment", 5_000);
        let e = s.check_booking(&b, true).unwrap().unwrap();
        assert_eq!(e.line, Some(0));
        assert!(e.message.contains("Teilnehmer"), "{e}");
        b.party.clear();
        let e = s.check_booking(&b, true).unwrap().unwrap();
        assert_eq!(e.line, None);
        assert_eq!(s.check_booking(&booking("rent", 1), false).unwrap(), None);
        // The answers of the year are asked for.
        let regular = YearAnswers {
            vat_regime: Some(openprax_domain::accounting::VatRegime::Regular),
            input_tax: Some(true),
            ..YearAnswers::default()
        };
        let mut b = booking("rent", 0);
        let rent = euer::category("rent").unwrap();
        b.lines = vec![LineData::new(rent, Cents(11_900), 19, 0, &regular)];
        assert!(s.check_booking(&b, false).unwrap().is_some());
        s.save_year_answers(2026, &regular).unwrap();
        assert_eq!(s.check_booking(&b, false).unwrap(), None);
    }

    /// Every shipped category can be booked with what the form proposes, once
    /// the required details are there.
    #[test]
    fn every_category_works() {
        use openprax_domain::accounting::{Rule, Side};
        use openprax_domain::booking::{Entertainment, GiftTo};
        let (_tmp, _dir, mut s, _) = setup();
        let answers = YearAnswers {
            vat_regime: Some(openprax_domain::accounting::VatRegime::Regular),
            input_tax: Some(true),
            small_assets: Some(openprax_domain::tax_year::SmallAssets::Pool),
            ..YearAnswers::default()
        };
        s.save_year_answers(2026, &answers).unwrap();
        for c in euer::categories() {
            let paid = c.side == Side::Expense || c.rule == Rule::Withdrawal;
            let gross = Cents(if paid { 11_900 } else { -11_900 });
            let mut l = LineData::new(c, gross, 19, 0, &answers);
            l.details.entertainment = Some(Entertainment {
                participants: "A".into(),
                occasion: "B".into(),
                place: "C".into(),
                day: Some(date(2026, 5, 1)),
                restaurant: false,
            });
            l.details.gifts = vec![GiftTo {
                recipient: "A".into(),
                amount: gross,
            }];
            let b = BookingData {
                lines: vec![l],
                ..booking("rent", 1)
            };
            assert_eq!(s.check_booking(&b, false).unwrap(), None, "{}", c.key);
        }
    }
}
