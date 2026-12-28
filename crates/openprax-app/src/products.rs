//! The practice's own list of products (P6-05, P6-08, spec 8.3).
//!
//! Who treats writes the list; who bills sets the prices. The two are separate
//! calls, so that nobody changes an intake text with the right for prices.

use std::io::Read as _;
use std::path::Path;

use openprax_domain::product::{ProductData, SalePrice};
use openprax_domain::{PatientId, Permission};
use openprax_store::StoreError;
use openprax_store::product_use::{BatchHits, Sale};
use openprax_store::products::{Product, ProductVersion};

use crate::billing::write_new;
use crate::csv_import::CsvTable;
use crate::product_csv::{self, Column, ProductPlan};
use crate::{AppError, Session};

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Store(StoreError::Invalid(message.into()))
}

/// Whether the practice sells products: „1“ or nothing.
const SELLING: &str = "sells_products";
const NOT_SELLING: &str = "Der Verkauf von Produkten ist nicht eingeschaltet.";

impl Session {
    /// The list says nothing about patients. Who records services needs it to
    /// record a sale.
    fn may_see_products(&self) -> Result<(), AppError> {
        self.require(Permission::ReadClinical)
            .or_else(|_| self.require(Permission::RecordServices))
    }

    /// The whole list by name.
    pub fn products(&self, with_inactive: bool) -> Result<Vec<Product>, AppError> {
        self.may_see_products()?;
        Ok(self.store.products(with_inactive)?)
    }

    /// Products in use that contain every word of `query`, by name. The same
    /// for every patient (REQ-RX-5, REQ-RX-18).
    pub fn search_products(&self, query: &str, limit: usize) -> Result<Vec<Product>, AppError> {
        self.may_see_products()?;
        Ok(self.store.search_products(query, limit)?)
    }

    pub fn product(&self, id: &str) -> Result<Option<Product>, AppError> {
        self.may_see_products()?;
        Ok(self.store.product(id)?)
    }

    /// Every version of a product, newest first.
    pub fn product_history(&self, id: &str) -> Result<Vec<ProductVersion>, AppError> {
        self.may_see_products()?;
        Ok(self.store.product_history(id)?)
    }

    /// Adds a product, or a version to the one with this id. Everything but
    /// the price; a price that is not allowed any more goes.
    pub fn save_product(
        &mut self,
        id: Option<&str>,
        data: &ProductData,
    ) -> Result<Product, AppError> {
        self.require(Permission::WriteClinical)?;
        let me = self.me();
        Ok(self.store.save_product(me, id, data)?)
    }

    /// Whether the practice sells products (REQ-RX-15); off until somebody
    /// decides it.
    pub fn sells_products(&self) -> Result<bool, AppError> {
        Ok(self.store.details(&[SELLING])?[0] == "1")
    }

    pub fn set_sells_products(&mut self, on: bool) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        Ok(self
            .store
            .set_details(me, &[(SELLING, if on { "1" } else { "" })])?)
    }

    /// Sets the price, gross, or takes it away.
    pub fn set_product_price(
        &mut self,
        id: &str,
        price: Option<SalePrice>,
    ) -> Result<Product, AppError> {
        self.require(Permission::Billing)?;
        if price.is_some() && !self.sells_products()? {
            return Err(invalid(NOT_SELLING));
        }
        let me = self.me();
        Ok(self.store.set_product_price(me, id, price)?)
    }
    // --- Sold and applied (P6-14, P6-15) ---

    /// Records a product sold to a patient, as a service with the price of
    /// today.
    pub fn record_sale(&mut self, patient: PatientId, sale: &Sale) -> Result<(), AppError> {
        self.require(Permission::RecordServices)?;
        self.check_not_blocked(patient)?;
        if !self.sells_products()? {
            return Err(invalid(NOT_SELLING));
        }
        let me = self.me();
        self.store.record_sale(me, patient, sale)?;
        Ok(())
    }

    /// Everybody who got something of a batch (REQ-RX-14). Logged with the
    /// number of people, not with what was typed: that could be anything.
    pub fn batch_search(&mut self, batch: &str) -> Result<BatchHits, AppError> {
        self.require(Permission::ReadClinical)?;
        let found = self.store.batch_search(batch)?;
        let mut people: Vec<PatientId> = found.hits.iter().map(|h| h.patient_id).collect();
        people.dedup(); // sorted by patient
        let me = self.me();
        self.store
            .log_access(me, None, &format!("batch_search: {}", people.len()))?;
        Ok(found)
    }

    // --- The list as a file (P6-13) ---

    pub fn read_product_list(&self, file: &Path) -> Result<CsvTable, AppError> {
        self.require(Permission::ManagePractice)?;
        let mut bytes = Vec::new();
        std::fs::File::open(file)
            .and_then(|f| f.take(product_csv::MAX_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|source| StoreError::Io {
                path: file.to_owned(),
                source,
            })?;
        product_csv::read_list(&bytes).map_err(invalid)
    }

    /// What an import of the file would change. Nothing is written.
    pub fn plan_product_import(
        &self,
        table: &CsvTable,
        columns: &[Column],
    ) -> Result<ProductPlan, AppError> {
        self.require(Permission::ManagePractice)?;
        let known = self.store.products(true)?;
        product_csv::plan(table, columns, &known, self.sells_products()?).map_err(invalid)
    }

    /// Imports the plan with the answers to its questions. Returns how many
    /// products are new and how many changed.
    pub fn import_products(
        &mut self,
        plan: &ProductPlan,
        answers: &[bool],
    ) -> Result<(usize, usize), AppError> {
        self.require(Permission::ManagePractice)?;
        let me = self.me();
        let (new, changed) = self.store.import_products(me, &plan.decided(answers))?;
        self.store.log_access(
            me,
            None,
            &format!("product_import: {new} neu, {changed} geändert"),
        )?;
        Ok((new, changed))
    }

    /// Writes the products in use as CSV; an existing file is never replaced.
    pub fn export_products(&self, dest: &Path) -> Result<usize, AppError> {
        self.require(Permission::ManagePractice)?;
        let list = self.store.products(false)?;
        write_new(dest, &product_csv::write_list(&list)?)?;
        Ok(list.len())
    }
}

#[cfg(test)]
mod tests {
    use openprax_domain::billing::VatKind;
    use openprax_domain::entry::EntryKind;
    use openprax_domain::patient::MasterData;
    use openprax_domain::product::Supply;
    use openprax_domain::{Cents, Role};
    use openprax_store::product_use::BatchUse;
    use openprax_store::retention::today;

    use super::*;
    use crate::billing::tests::KDF;
    use crate::prescriptions::tests::{data, setup};

    const PASSWORD: &str = "ein-langes-passwort";
    const PRICE: SalePrice = SalePrice {
        amount: Cents(1_290),
        vat: VatKind::Standard,
    };

    fn forbidden<T>(r: &Result<T, AppError>) -> bool {
        matches!(r, Err(AppError::Forbidden))
    }

    fn sale(p: &Product, batch: &str) -> Sale {
        Sale {
            day: today(),
            product_id: p.id.clone(),
            quantity: 1,
            batch: batch.into(),
        }
    }

    #[test]
    fn req_rx_15_a_sale_goes_on_the_next_invoice_with_its_tax() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = s
            .save_product(None, &data("Tee A", Supply::NoMedicine))
            .unwrap();
        let e = s.record_sale(patient, &sale(&p, "")).unwrap_err();
        assert!(e.to_string().contains("nicht eingeschaltet"), "{e}");
        s.set_sells_products(true).unwrap();
        s.set_product_price(&p.id, Some(PRICE)).unwrap();
        s.record_sale(patient, &sale(&p, "12A34")).unwrap();
        let services = s.performed_services(patient).unwrap();
        assert_eq!(services[0].sold_batch.as_deref(), Some("12A34"));

        let proposal = s.invoice_proposal(patient).unwrap();
        let shown = s.preview_invoice(patient, &proposal.draft).unwrap();
        assert_eq!(shown.total, Cents(1_290));
        let invoice = s.issue_invoice(patient, &proposal.draft).unwrap();
        let lines = s.invoice(&invoice.id).unwrap().lines;
        assert_eq!(lines[0].vat, VatKind::Standard);
        assert_eq!(lines[0].title, "Tee A, Tropfen, 50 ml");
        // A sale is not repeated like a treatment: the batch would be wrong.
        let later = today().tomorrow().unwrap();
        assert_eq!(s.services_of_last_visit(patient, later).unwrap(), []);
    }

    #[test]
    fn req_rx_14_a_batch_names_everybody_who_got_it_and_is_logged() {
        let (_tmp, dir, mut s, first) = setup();
        let born = jiff::civil::date(1960, 5, 5);
        let [second, third] = ["Conrad", "Zander"].map(|name| {
            s.create_patient(&MasterData::new(name, "Max", born))
                .unwrap()
                .id
        });
        for (patient, text) in [
            (first, "Mittel I, 2 ml i.m., Ch.-B. 12A34"),
            (second, "Mittel I, Ch.-B. 12a 34"),
        ] {
            s.add_entry(patient, EntryKind::Medikation, text, None)
                .unwrap();
        }
        let p = s
            .save_product(None, &data("Tee A", Supply::NoMedicine))
            .unwrap();
        s.set_sells_products(true).unwrap();
        s.set_product_price(&p.id, Some(PRICE)).unwrap();
        s.record_sale(third, &sale(&p, "12A34")).unwrap();

        let found = s.batch_search("12A34").unwrap().hits;
        let who: Vec<_> = found.iter().map(|h| (h.patient_id, h.how)).collect();
        assert_eq!(
            who,
            [
                (second, BatchUse::Applied),
                (first, BatchUse::Applied),
                (third, BatchUse::Sold)
            ]
        );
        let log = s.access_log(None, None, 10).unwrap();
        assert!(log.iter().any(|l| l.action == "batch_search: 3"), "{log:?}");
        assert!(!log.iter().any(|l| l.action.contains("12A34")));

        // Names of patients with what they got: not for the front desk or
        // the billing office.
        for (login, role) in [("mia", Role::Empfang), ("ben", Role::Abrechnung)] {
            s.create_user(login, login, role, PASSWORD).unwrap();
        }
        drop(s);
        for login in ["mia", "ben"] {
            let mut s = Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
            assert!(forbidden(&s.batch_search("12A34")), "{login}");
        }
    }

    #[test]
    fn a_blocked_record_gets_no_sale() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = s
            .save_product(None, &data("Tee A", Supply::NoMedicine))
            .unwrap();
        s.set_sells_products(true).unwrap();
        s.set_product_price(&p.id, Some(PRICE)).unwrap();
        s.set_blocked(patient, true, "Widerspruch").unwrap();
        assert!(matches!(
            s.record_sale(patient, &sale(&p, "1")),
            Err(AppError::RecordBlocked)
        ));
    }

    #[test]
    fn req_rx_13_the_list_goes_out_and_comes_back() {
        let (tmp, _dir, mut s, _) = setup();
        let mut d = data("Mittel A", Supply::Pharmacy);
        d.pzn = "01234562".into();
        let p = s.save_product(None, &d).unwrap();
        let file = tmp.path().join("produkte.csv");
        assert_eq!(s.export_products(&file).unwrap(), 1);
        assert!(s.export_products(&file).is_err(), "never replaced");

        let read = |s: &Session| {
            let table = s.read_product_list(&file).unwrap();
            let columns = product_csv::guess_columns(&table.headers);
            s.plan_product_import(&table, &columns).unwrap()
        };
        let plan = read(&s);
        assert_eq!((plan.unchanged, plan.questions.len()), (1, 0));
        assert_eq!(s.import_products(&plan, &[]).unwrap(), (0, 0));
        assert_eq!(s.product_history(&p.id).unwrap().len(), 1);

        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("20 Tropfen", "200 Tropfen")).unwrap();
        let plan = read(&s);
        // Nobody said yes: the text stays.
        assert_eq!(s.import_products(&plan, &[]).unwrap(), (0, 0));
        assert_eq!(s.import_products(&plan, &[true]).unwrap(), (0, 1));
        let now = s.product(&p.id).unwrap().unwrap();
        assert_eq!(now.data.instructions, "3 x täglich 200 Tropfen");
        let log = s.access_log(None, None, 10).unwrap();
        assert!(
            log.iter()
                .any(|l| l.action == "product_import: 0 neu, 1 geändert"),
            "{log:?}"
        );
        // The same plan again: the list has changed since.
        assert!(matches!(
            s.import_products(&plan, &[true]),
            Err(AppError::Store(StoreError::PreviewOutdated))
        ));
    }

    #[test]
    fn req_rx_16_rights_for_sales_and_files() {
        let (tmp, dir, mut s, patient) = setup();
        let p = s
            .save_product(None, &data("Tee A", Supply::NoMedicine))
            .unwrap();
        s.set_sells_products(true).unwrap();
        s.set_product_price(&p.id, Some(PRICE)).unwrap();
        let file = tmp.path().join("produkte.csv");
        s.export_products(&file).unwrap();
        for role in [Role::Therapeut, Role::Empfang, Role::Abrechnung] {
            s.create_user(role.as_str(), role.as_str(), role, PASSWORD)
                .unwrap();
        }
        drop(s);
        for role in [Role::Therapeut, Role::Empfang, Role::Abrechnung] {
            let mut s = Session::unlock_with_kdf(&dir, role.as_str(), PASSWORD, KDF).unwrap();
            let sold = s.record_sale(patient, &sale(&p, "1"));
            assert_eq!(forbidden(&sold), role == Role::Empfang, "{role:?}");
            assert!(forbidden(&s.read_product_list(&file)), "{role:?}");
            assert!(forbidden(&s.export_products(&tmp.path().join("x"))));
            assert!(forbidden(&s.import_products(&ProductPlan::default(), &[])));
            let table = CsvTable {
                headers: vec!["Name".into()],
                rows: Vec::new(),
                lines: Vec::new(),
                encoding: "UTF-8",
                delimiter: ';',
            };
            assert!(forbidden(&s.plan_product_import(&table, &[Column::Name])));
        }
    }
}
