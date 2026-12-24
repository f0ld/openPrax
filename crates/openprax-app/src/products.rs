//! The practice's own list of products (P6-05, P6-08, spec 8.3).
//!
//! Who treats writes the list; who bills sets the prices. The two are separate
//! calls, so that nobody changes an intake text with the right for prices.

use openprax_domain::Permission;
use openprax_domain::product::{ProductData, SalePrice};
use openprax_store::StoreError;
use openprax_store::products::{Product, ProductVersion};

use crate::{AppError, Session};

/// Whether the practice sells products: „1“ or nothing.
const SELLING: &str = "sells_products";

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
            return Err(AppError::Store(StoreError::Invalid(
                "Der Verkauf von Produkten ist nicht eingeschaltet.".into(),
            )));
        }
        let me = self.me();
        Ok(self.store.set_product_price(me, id, price)?)
    }
}
