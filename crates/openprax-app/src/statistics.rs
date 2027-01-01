//! Statistics on the practice (P7-24, spec 5). Computed when they are opened,
//! never stored.
//!
//! No figure is about a person or an employee (REQ-STAT-2). What goes on paper
//! or into a file comes from the `published` functions only: they hide groups
//! of a few patients (REQ-STAT-3).

use std::collections::HashSet;

use jiff::civil::Date;
use openprax_catalogs::euer;
use openprax_domain::accounting::{Rule, Side};
use openprax_domain::billing::VatKind;
use openprax_domain::statistics::{
    Age, Group, Published, SMALLEST_GROUP, median, most_frequent, paid_on, publish, publish_counts,
};
use openprax_domain::{Cents, Permission};
use openprax_store::invoices::{InvoiceFilter, InvoiceKind};
use openprax_store::ledger::Ledger;
use openprax_store::statistics::Treated;

use crate::bookkeeping::{ById, KINDS, taxed_parts};
use crate::{AppError, Session};

/// Services with a row of their own; the others are summed up.
pub const MOST_FREQUENT: usize = 20;

/// Something of a month, or of an age.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Amount {
    pub count: i64,
    pub amount: Cents,
}

/// Payments of a month by kind of VAT.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Income {
    pub healing: Cents,
    pub small_business: Cents,
    pub standard: Cents,
    pub reduced: Cents,
    /// More than the invoice, for example costs of a reminder.
    pub other: Cents,
}

impl Income {
    fn part(&mut self, kind: VatKind) -> &mut Cents {
        match kind {
            VatKind::Healing => &mut self.healing,
            VatKind::SmallBusiness => &mut self.small_business,
            VatKind::Standard => &mut self.standard,
            VatKind::Reduced => &mut self.reduced,
        }
    }

    #[must_use]
    pub fn total(&self) -> Cents {
        let mut all = *self;
        KINDS
            .iter()
            .fold(self.other, |sum, kind| sum + *all.part(*kind))
    }
}

/// Days from the invoice until it was paid, of the invoices paid off in a
/// quarter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Duration {
    pub invoices: usize,
    /// How many different people they were for.
    pub patients: usize,
    pub median_days: Option<i32>,
}

/// What everybody may see who writes invoices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BillingStatistics {
    pub year: i16,
    pub income: [Income; 12],
    /// Issued less cancelled, each in its own month.
    pub invoices: [Amount; 12],
    /// As of today, whatever the year.
    pub open: [(Age, Amount); 5],
    pub until_paid: [Duration; 4],
}

impl BillingStatistics {
    /// For paper and files: how long it took a few people says something about
    /// them, however many invoices they had.
    #[must_use]
    pub fn published_until_paid(&self) -> [Option<Duration>; 4] {
        self.until_paid
            .map(|d| (d.patients == 0 || d.patients >= SMALLEST_GROUP).then_some(d))
    }
}

/// Number of patients in a month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Patients {
    pub new: usize,
    pub returning: usize,
}

/// Expenses so far, without private parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expenses {
    /// By category, in the order of the form.
    pub categories: Vec<(&'static str, Cents)>,
    /// Of the whole year, with what was left of assets that were given away.
    pub depreciation: Cents,
    /// Income less expenses as on the page of the year. Not the taxable
    /// profit. `None` if a question about the year is open.
    pub result: Option<Cents>,
}

/// What only the Inhaber sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PracticeStatistics {
    pub year: i16,
    /// The most frequent ones, and the sum of the others.
    pub services: (Vec<Group>, Option<Group>),
    /// By the kind of insurance that the patients have today.
    pub insurance: Vec<Group>,
    pub patients: [Patients; 12],
    /// `None` for years without books.
    pub expenses: Option<Expenses>,
}

/// Patients per month for paper and files; `None` stands for „unter 5“.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedPatients {
    pub new: Vec<Option<usize>>,
    /// Of the year. Those who came back are not summed up: they would count
    /// once for every month.
    pub new_total: Option<usize>,
    pub returning: Vec<Option<usize>>,
}

impl PracticeStatistics {
    #[must_use]
    pub fn published_services(&self) -> Option<Published> {
        let (most, others) = &self.services;
        publish(most, others.clone())
    }

    /// Kinds without a payment are left out.
    #[must_use]
    pub fn published_insurance(&self) -> Option<Published> {
        let used: Vec<Group> = self
            .insurance
            .iter()
            .filter(|g| !g.patients.is_empty())
            .cloned()
            .collect();
        publish(&used, None)
    }

    #[must_use]
    pub fn published_patients(&self) -> PublishedPatients {
        let (new, new_total) = publish_counts(&self.patients.map(|p| p.new));
        let (returning, _) = publish_counts(&self.patients.map(|p| p.returning));
        PublishedPatients {
            new,
            new_total,
            returning,
        }
    }
}

fn month_of(day: Date) -> usize {
    usize::try_from(day.month() - 1).expect("a month")
}

impl Session {
    /// Years for which there is something to show, the newest first.
    pub fn years_of_statistics(&self) -> Result<Vec<i16>, AppError> {
        self.require(Permission::Billing)?;
        Ok(self.store.years_of_statistics()?)
    }

    pub fn billing_statistics(
        &self,
        year: i16,
        today: Date,
    ) -> Result<BillingStatistics, AppError> {
        self.require(Permission::Billing)?;
        self.billing_of(year, &self.ledger_of(year)?, self.open_by_age(today)?)
    }

    /// From the ledger of the year and the open invoices of today, which do not
    /// depend on the year.
    pub(crate) fn billing_of(
        &self,
        year: i16,
        ledger: &Ledger,
        open: [(Age, Amount); 5],
    ) -> Result<BillingStatistics, AppError> {
        self.require(Permission::Billing)?;
        let by_id: ById<'_> = ledger
            .invoices
            .iter()
            .map(|l| (l.invoice.id.as_str(), l))
            .collect();
        let mut income = [Income::default(); 12];
        for p in &ledger.payments {
            let month = &mut income[month_of(p.day)];
            let (parts, excess) = taxed_parts(p, &by_id[p.invoice_id.as_str()].totals);
            for part in parts {
                let sum = month.part(part.kind);
                *sum = *sum + part.gross;
            }
            month.other = month.other + excess;
        }
        let mut invoices = [Amount::default(); 12];
        // The ledger also has older invoices that were paid in this year.
        let issued = ledger.invoices.iter().map(|l| &l.invoice);
        for i in issued.filter(|i| i.issued_on.year() == year) {
            let month = &mut invoices[month_of(i.issued_on)];
            month.count += match i.kind {
                InvoiceKind::Invoice => 1,
                InvoiceKind::Cancellation => -1,
            };
            month.amount = month.amount + i.gross;
        }
        Ok(BillingStatistics {
            year,
            income,
            invoices,
            open,
            until_paid: self.until_paid(year)?,
        })
    }

    pub(crate) fn open_by_age(&self, today: Date) -> Result<[(Age, Amount); 5], AppError> {
        self.require(Permission::Billing)?;
        let mut ages = Age::ALL.map(|age| (age, Amount::default()));
        let only_open = InvoiceFilter {
            only_open: true,
            ..InvoiceFilter::default()
        };
        for i in self.store.invoices(&only_open)? {
            // Money that must go back is nothing anybody owes the practice.
            if i.open() <= Cents::ZERO {
                continue;
            }
            let age = Age::of(i.due(), today);
            for (_, sum) in ages.iter_mut().filter(|(a, _)| *a == age) {
                sum.count += 1;
                sum.amount = sum.amount + i.open();
            }
        }
        Ok(ages)
    }

    fn until_paid(&self, year: i16) -> Result<[Duration; 4], AppError> {
        let mut quarters: [(Vec<i32>, HashSet<i64>); 4] = Default::default();
        for i in self.store.paid_invoices(year)? {
            if let Some(paid) = paid_on(i.gross, &i.payments).filter(|day| day.year() == year) {
                let (days, patients) = &mut quarters[month_of(paid) / 3];
                days.push((paid - i.issued_on).get_days());
                patients.insert(i.patient);
            }
        }
        Ok(quarters.map(|(days, patients)| Duration {
            invoices: days.len(),
            patients: patients.len(),
            median_days: median(days),
        }))
    }

    pub fn practice_statistics(
        &self,
        year: i16,
        today: Date,
    ) -> Result<PracticeStatistics, AppError> {
        self.require(Permission::Statistics)?;
        self.practice_of(year, &self.ledger_of(year)?, today)
    }

    pub(crate) fn practice_of(
        &self,
        year: i16,
        ledger: &Ledger,
        today: Date,
    ) -> Result<PracticeStatistics, AppError> {
        self.require(Permission::Statistics)?;
        let count = |t: Treated| Patients {
            new: t.new.len(),
            returning: t.returning.len(),
        };
        Ok(PracticeStatistics {
            year,
            services: most_frequent(self.store.billed_services(year)?, MOST_FREQUENT),
            insurance: self.store.income_by_insurance(year)?,
            patients: self.store.treated_patients(year)?.map(count),
            expenses: self.expenses(year, ledger, today)?,
        })
    }

    fn expenses(
        &self,
        year: i16,
        ledger: &Ledger,
        today: Date,
    ) -> Result<Option<Expenses>, AppError> {
        if year < openprax_domain::tax_year::FIRST_YEAR || year > today.year() {
            return Ok(None);
        }
        let bookings = self.store.year_bookings(year)?;
        let spent = |key: &str| {
            let lines = bookings.iter().flat_map(|b| &b.data.lines);
            lines
                .filter(|l| l.category == key)
                .fold(Cents::ZERO, |sum, l| sum + l.gross - l.private)
        };
        let categories = euer::categories()
            // Assets count by their depreciation.
            .filter(|c| c.side == Side::Expense && !matches!(c.rule, Rule::Asset | Rule::Pool))
            .map(|c| (c.label.as_str(), spent(&c.key)))
            .filter(|(_, sum)| *sum != Cents::ZERO)
            .collect();
        let mut depreciation = Cents::ZERO;
        for a in self.store.assets(false)? {
            if let Some(y) = a.schedule()?.as_ref().and_then(|s| s.year(year)) {
                depreciation = depreciation + y.regular + y.special + y.disposed;
            }
        }
        Ok(Some(Expenses {
            categories,
            depreciation,
            result: self.year_sheet_from(ledger, year, today)?.profit(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use jiff::ToSpan;
    use jiff::civil::date;
    use openprax_domain::accounting::{AssetKind, VatRegime};
    use openprax_domain::assets::{AssetData, DisposalKind};
    use openprax_domain::billing::PaymentWay;
    use openprax_domain::booking::{BookingData, BookingWay, LineData};
    use openprax_domain::depreciation::Method;
    use openprax_domain::patient::{InsuranceKind, MasterData};
    use openprax_domain::product::{ProductData, SalePrice, Supply};
    use openprax_domain::statistics::Shown;
    use openprax_domain::tax_year::YearAnswers;
    use openprax_domain::{PatientId, Role};
    use openprax_store::bookings::{BookedAsset, NewBooking};
    use openprax_store::invoices::NewPayment;
    use openprax_store::product_use::Sale;
    use openprax_store::retention::today;

    use super::*;
    use crate::billing::tests::{KDF, issue, old_invoice, service, setup};

    fn pay(s: &mut Session, invoice: &str, day: Date, cents: i64) -> String {
        let payment = NewPayment {
            day,
            amount: Cents(cents),
            way: PaymentWay::Transfer,
            reference: String::new(),
            bank_key: String::new(),
        };
        s.add_payment(invoice, &payment).unwrap();
        s.invoice(invoice).unwrap().payments.pop().unwrap().id
    }

    fn patient(s: &mut Session, name: &str, kind: InsuranceKind) -> PatientId {
        let mut data = MasterData::new("Beispiel", name, date(1980, 1, 1));
        data.street = "Weg 1".into();
        data.postcode = "12345".into();
        data.city = "Musterstadt".into();
        data.insurance_kind = kind;
        s.create_patient(&data).unwrap().id
    }

    fn bill(s: &mut Session, p: PatientId, title: &str, cents: i64, vat: VatKind) -> String {
        s.record_services(p, &[service(title, cents, vat)]).unwrap();
        issue(s, p).id
    }

    #[test]
    fn income_and_invoices_by_month() {
        let (_tmp, _dir, mut s, p) = setup();
        let day = today();
        let month = month_of(day);
        s.record_services(
            p,
            &[
                service("Akupunktur", 10_000, VatKind::Healing),
                service("Massage", 11_900, VatKind::Standard),
            ],
        )
        .unwrap();
        let both = issue(&mut s, p).id;
        pay(&mut s, &both, day, 22_000);
        let undone = bill(&mut s, p, "Beratung", 7_000, VatKind::Healing);
        let id = pay(&mut s, &undone, day, 7_000);
        s.reverse_payment(&id).unwrap();
        // Last, because its services can be billed again.
        let wrong = bill(&mut s, p, "Beratung", 5_000, VatKind::Healing);
        s.cancel_invoice(&wrong, false).unwrap();

        let b = s.billing_statistics(day.year(), day).unwrap();
        let m = b.income[month];
        assert_eq!(
            (m.healing, m.standard, m.other),
            (Cents(10_000), Cents(11_900), Cents(100))
        );
        assert_eq!(m.total(), Cents(22_000));
        let all: Cents = b.income.iter().fold(Cents::ZERO, |s, m| s + m.total());
        assert_eq!(all, Cents(22_000), "nothing in another month");
        let issued = Amount {
            count: 2,
            amount: Cents(28_900),
        };
        assert_eq!(b.invoices[month], issued);
        assert_eq!(
            b.open[0],
            (
                Age::NotDue,
                Amount {
                    count: 1,
                    amount: Cents(7_000)
                }
            )
        );
        let paid = b.until_paid[month / 3];
        assert_eq!((paid.invoices, paid.median_days), (1, Some(0)));
        assert_eq!(b.published_until_paid()[month / 3], None, "one invoice");

        let later = day.checked_add(75.days()).unwrap();
        let open = s.billing_statistics(day.year(), later).unwrap().open;
        // Due after 14 days.
        assert_eq!(open[3], (Age::Days90, b.open[0].1));
        let before = s.billing_statistics(day.year() - 1, day).unwrap();
        assert_eq!(before.income, [Income::default(); 12]);
        assert_eq!(before.invoices, [Amount::default(); 12]);
    }

    /// REQ-STAT-3 from the invoices to what is printed.
    #[test]
    fn req_stat_3_a_rare_service_is_not_published() {
        let (_tmp, _dir, mut s, first) = setup();
        let day = today();
        let mut all = vec![first];
        for name in ["Ada", "Ben", "Cleo", "Dora", "Emil", "Fritz"] {
            all.push(patient(&mut s, name, InsuranceKind::Beihilfe));
        }
        for p in &all {
            let id = bill(&mut s, *p, "Akupunktur", 5_000, VatKind::Healing);
            pay(&mut s, &id, day, 5_000);
        }
        let rare = bill(&mut s, first, "Seltenes", 12_300, VatKind::Healing);
        pay(&mut s, &rare, day, 12_300);
        let gone = bill(&mut s, first, "Storniertes", 100, VatKind::Healing);
        s.cancel_invoice(&gone, false).unwrap();

        let p = s.practice_statistics(day.year(), day).unwrap();
        let services: Vec<_> = p
            .services
            .0
            .iter()
            .map(|g| (g.label.as_str(), g.count, g.amount.0, g.patients.len()))
            .collect();
        assert_eq!(
            services,
            [("Akupunktur", 7, 35_000, 7), ("Seltenes", 1, 12_300, 1)]
        );
        let shown = p.published_services().unwrap();
        assert_eq!(shown.rows[0].1, Shown::WithOthers);
        assert_eq!(shown.rows[1].1, Shown::Small);
        assert_eq!(shown.others.unwrap().amount, Cents(47_300));

        let insurance: Vec<_> = p
            .insurance
            .iter()
            .map(|g| (g.label.as_str(), g.count, g.amount.0, g.patients.len()))
            .filter(|(_, count, ..)| *count > 0)
            .collect();
        assert_eq!(
            insurance,
            [
                (InsuranceKind::Privat.label(), 2, 17_300, 1),
                (InsuranceKind::Beihilfe.label(), 6, 30_000, 6)
            ]
        );
        assert_eq!(p.insurance.len(), InsuranceKind::ALL.len());
        let shown = p.published_insurance().unwrap();
        assert_eq!((shown.rows.len(), shown.others.unwrap().patients), (2, 7));

        let month = month_of(day);
        let seven = Patients {
            new: 7,
            returning: 0,
        };
        assert_eq!(p.patients[month], seven);
        assert_eq!(p.published_patients().new_total, Some(7));
        assert!(p.expenses.unwrap().categories.is_empty());
    }

    #[test]
    fn a_patient_is_new_only_once() {
        let (_tmp, _dir, mut s, p) = setup();
        let day = today();
        let old = day.checked_sub(400.days()).unwrap();
        let mut before = service("Akupunktur", 5_000, VatKind::Healing);
        before.day = old;
        s.record_services(p, &[before]).unwrap();
        s.record_services(p, &[service("Akupunktur", 5_000, VatKind::Healing)])
            .unwrap();
        let at = |s: &Session, day: Date| {
            let p = s.practice_statistics(day.year(), today()).unwrap();
            (p.patients[month_of(day)], p.published_patients())
        };
        assert_eq!(
            at(&s, old).0,
            Patients {
                new: 1,
                returning: 0
            }
        );
        assert_eq!(
            at(&s, day).0,
            Patients {
                new: 0,
                returning: 1
            }
        );
        let (_, shown) = at(&s, old);
        assert_eq!((shown.new[month_of(old)], shown.new_total), (None, None));
        assert_eq!(s.years_of_statistics().unwrap().len(), {
            let years = [old.year(), day.year()];
            if years[0] == years[1] { 1 } else { 2 }
        });
    }

    /// REQ-STAT-1: without the clinical tables the figures are the same.
    #[test]
    fn req_stat_1_nothing_clinical_is_read() {
        let (_tmp, _dir, mut s, p) = setup();
        s.add_quick_entry(p, "A: Kreuzschmerz").unwrap();
        s.add_attachment(p, "Befund.txt", b"x").unwrap();
        let id = bill(&mut s, p, "Akupunktur", 5_000, VatKind::Healing);
        pay(&mut s, &id, today(), 5_000);
        let year = today().year();
        let all = |s: &Session| {
            (
                s.billing_statistics(year, today()).unwrap(),
                s.practice_statistics(year, today()).unwrap(),
            )
        };
        let before = all(&s);
        // Not only empty: a query that names one of them fails.
        s.store
            .conn()
            .execute_batch(
                "PRAGMA foreign_keys = OFF; DROP TABLE entry_version; DROP TABLE entry; \
                 DROP TABLE diagnosis; DROP TABLE attachment; DROP TABLE draft;",
            )
            .unwrap();
        assert_eq!(all(&s), before);
    }

    #[test]
    fn who_sees_which_figures() {
        let (_tmp, dir, mut s, _) = setup();
        for (name, role) in [("tom", Role::Abrechnung), ("eva", Role::Empfang)] {
            s.create_user(name, name, role, "ein-passwort-1").unwrap();
        }
        let _ = s.lock();
        let year = today().year();
        let open = |name| Session::unlock_with_kdf(&dir, name, "ein-passwort-1", KDF).unwrap();
        let tom = open("tom");
        assert!(tom.billing_statistics(year, today()).is_ok());
        let more = tom.practice_statistics(year, today());
        assert!(matches!(more, Err(AppError::Forbidden)));
        let _ = tom.lock();
        let eva = open("eva");
        let none = eva.billing_statistics(year, today());
        assert!(matches!(none, Err(AppError::Forbidden)));
        assert!(matches!(
            eva.years_of_statistics(),
            Err(AppError::Forbidden)
        ));
    }

    /// An invoice of last year, paid now: not an invoice of this year.
    #[test]
    fn older_invoices_count_when_they_are_paid() {
        let (_tmp, _dir, mut s, p) = setup();
        let old = old_invoice(&mut s, p, 40, 5_200);
        let day = today();
        pay(&mut s, &old, day, 5_200);
        let b = s.billing_statistics(day.year(), day).unwrap();
        assert_eq!(b.income[month_of(day)].healing, Cents(5_200));
        let paid = b.until_paid[month_of(day) / 3];
        assert_eq!((paid.invoices, paid.median_days), (1, Some(40)));
        let of_year: i64 = b.invoices.iter().map(|a| a.count).sum();
        let issued = day.checked_sub(40.days()).unwrap();
        assert_eq!(of_year, i64::from(issued.year() == day.year()));
    }

    /// A wrong day, a service taken back, and somebody who only bought
    /// something.
    #[test]
    fn only_treatments_that_took_place_count() {
        let (_tmp, _dir, mut s, p) = setup();
        let day = today();
        let old = day.checked_sub(400.days()).unwrap();
        let mut wrong = service("Akupunktur", 5_000, VatKind::Healing);
        wrong.day = old;
        s.record_services(p, &[wrong]).unwrap();
        let id = s.performed_services(p).unwrap()[0].id.clone();
        let right = service("Akupunktur", 5_000, VatKind::Healing);
        s.change_service(&id, &right, false).unwrap();
        let at = |s: &Session, day: Date| {
            s.practice_statistics(day.year(), today()).unwrap().patients[month_of(day)]
        };
        let one = Patients {
            new: 1,
            returning: 0,
        };
        assert_eq!((at(&s, old), at(&s, day)), (Patients::default(), one));
        s.change_service(&id, &right, true).unwrap();
        assert_eq!(at(&s, day), Patients::default());

        s.set_sells_products(true).unwrap();
        let product = ProductData {
            name: "Zinkpastillen".into(),
            supply: Supply::NoMedicine,
            active: true,
            ..ProductData::default()
        };
        let product = s.save_product(None, &product).unwrap().id;
        let price = SalePrice {
            amount: Cents(1_290),
            vat: VatKind::Reduced,
        };
        s.set_product_price(&product, Some(price)).unwrap();
        let sale = Sale {
            day,
            product_id: product,
            quantity: 1,
            batch: String::new(),
        };
        s.record_sale(p, &sale).unwrap();
        assert_eq!(at(&s, day), Patients::default());
    }

    /// The kind of insurance is the one of today, and an undone payment is no
    /// payment.
    #[test]
    fn insurance_as_it_is_today() {
        let (_tmp, _dir, mut s, p) = setup();
        let day = today();
        let old = old_invoice(&mut s, p, 800, 5_200);
        pay(&mut s, &old, day.checked_sub(790.days()).unwrap(), 5_200);
        let id = bill(&mut s, p, "Akupunktur", 6_000, VatKind::Healing);
        let undone = pay(&mut s, &id, day, 6_000);
        s.reverse_payment(&undone).unwrap();
        pay(&mut s, &id, day, 4_000);
        let mut data = s.open_patient(p, None).unwrap().data;
        data.insurance_kind = InsuranceKind::Beihilfe;
        s.update_patient(p, &data, "neue Versicherung").unwrap();
        let stats = s.practice_statistics(day.year(), day).unwrap();
        let used: Vec<_> = stats
            .insurance
            .iter()
            .filter(|g| g.count > 0)
            .map(|g| (g.label.as_str(), g.count, g.amount.0))
            .collect();
        assert_eq!(used, [(InsuranceKind::Beihilfe.label(), 1, 4_000)]);
        // Only what was issued in the year.
        let billed: Vec<_> = stats.services.0.iter().map(|g| g.amount.0).collect();
        assert_eq!(billed, [6_000]);
    }

    /// Paid in full two years ago, and something more now; and one that was
    /// cancelled after it had been paid.
    #[test]
    fn an_invoice_is_paid_off_once() {
        let (_tmp, _dir, mut s, p) = setup();
        let day = today();
        let old = old_invoice(&mut s, p, 800, 5_200);
        let then = day.checked_sub(790.days()).unwrap();
        pay(&mut s, &old, then, 5_200);
        pay(&mut s, &old, day, 300);
        let gone = bill(&mut s, p, "Beratung", 5_000, VatKind::Healing);
        pay(&mut s, &gone, day, 5_000);
        s.cancel_invoice(&gone, false).unwrap();
        let paid = |s: &Session, year| s.billing_statistics(year, day).unwrap().until_paid;
        assert_eq!(paid(&s, day.year()), [Duration::default(); 4]);
        let before = paid(&s, then.year())[month_of(then) / 3];
        assert_eq!((before.invoices, before.median_days), (1, Some(10)));
        // The old invoice is not one of this year.
        let now = s.billing_statistics(day.year(), day).unwrap();
        let count: i64 = now.invoices.iter().map(|a| a.count).sum();
        assert_eq!(count, 0, "issued and cancelled");
    }

    #[test]
    fn expenses_by_category() {
        let (_tmp, _dir, mut s, _) = setup();
        let year = today().year();
        let first = date(year, 1, 1);
        let answers = YearAnswers {
            vat_regime: Some(VatRegime::SmallBusiness),
            input_tax: Some(false),
            ..YearAnswers::default()
        };
        s.save_year_answers(year, &answers).unwrap();
        let line = |key: &str, cents, private| {
            let category = euer::category(key).unwrap();
            LineData::new(category, Cents(cents), 0, private, &answers)
        };
        let lines = [
            line("telecom", 10_000, 20),
            line("rent", 60_000, 0),
            line("asset", 120_000, 0),
            line("income_exempt", -700, 0),
        ];
        for (n, l) in lines.into_iter().enumerate() {
            let data = BookingData {
                day: first,
                recurrence: None,
                party: "Muster GmbH".into(),
                text: String::new(),
                way: BookingWay::Transfer,
                bank: None,
                lines: vec![l],
            };
            let couch = AssetData {
                name: "Liege".into(),
                note: String::new(),
                kind: AssetKind::Other,
                electric: false,
                acquired_on: first,
                cost: Cents(120_000),
                net: Cents(120_000),
                pieces: 1,
                method: Method::Linear { months: 120 },
                opening: None,
            };
            let assets = [(0, BookedAsset::New(couch))];
            let new = NewBooking {
                data: &data,
                receipts: &[],
                assets: if n == 2 { &assets } else { &[] },
                draft: None,
            };
            s.add_booking(&new).unwrap();
        }
        let of = |s: &Session, year| {
            let p = s.practice_statistics(year, today()).unwrap();
            p.expenses
        };
        let e = of(&s, year).unwrap();
        let label = |key| euer::category(key).unwrap().label.as_str();
        assert_eq!(
            e.categories,
            [
                (label("rent"), Cents(60_000)),
                (label("telecom"), Cents(8_000))
            ]
        );
        assert_eq!(e.depreciation, Cents(12_000));
        let sheet = s.year_sheet(year, today()).unwrap();
        assert_eq!(e.result, sheet.profit());
        assert_eq!(e.result, Some(Cents(700 - 60_000 - 8_000 - 12_000)));
        assert_eq!(of(&s, 2024), None);

        // Given away: the rest of the value counts, too.
        let id = s.store.assets(false).unwrap()[0].id.clone();
        let me = s.me();
        s.store
            .dispose_asset(me, &id, first, DisposalKind::Scrapped, "")
            .unwrap();
        assert_eq!(of(&s, year).unwrap().depreciation, Cents(120_000));
    }
}
