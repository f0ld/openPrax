//! The practice's own list of products (P6-05, spec 8.3, ADR-013).
//!
//! Versioned like the price list: a change writes a new version, nothing is
//! deleted. Price and everything else are changed by different calls, because
//! different people may do so.

use std::collections::{HashMap, HashSet};

use openprax_domain::patient::search_key;
use openprax_domain::product::{ProductData, SalePrice, Supply};
use openprax_domain::{Cents, UserId};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::audit::{self, Op};
use crate::services::{bad_column, invalid, vat_at};
use crate::{Store, StoreError, now};

/// A product as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: String,
    pub version: u32,
    pub data: ProductData,
    /// `None` if the practice does not sell it.
    pub price: Option<SalePrice>,
}

/// One version of a product, for the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductVersion {
    pub product: Product,
    pub valid_from: String,
    pub author_name: String,
}

/// A line of an imported list, as somebody decided to take it over (P6-13).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductImport {
    /// The product it changes, with the version it was compared to; `None` is
    /// a new one.
    pub id: Option<(String, u32)>,
    pub data: ProductData,
    pub price: Option<SalePrice>,
}

const COLUMNS: &str = "v.product_id, v.version, v.name, v.pzn, v.maker, v.form, v.package, \
     v.supply, v.instructions, v.active, v.price, v.vat";

/// The newest version of each product.
const NEWEST: &str = "v.version = (SELECT max(version) FROM product_version \
     WHERE product_id = v.product_id)";

pub(crate) fn supply_at(r: &Row<'_>, column: usize) -> rusqlite::Result<Supply> {
    let code: String = r.get(column)?;
    Supply::from_code(&code)
        .ok_or_else(|| bad_column(column, std::io::Error::other(format!("supply {code}"))))
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Product> {
    let price = match r.get::<_, Option<i64>>(10)? {
        Some(cents) => Some(SalePrice {
            amount: Cents(cents),
            vat: vat_at(r, 11)?,
        }),
        None => None,
    };
    Ok(Product {
        id: r.get(0)?,
        version: r.get(1)?,
        data: ProductData {
            name: r.get(2)?,
            pzn: r.get(3)?,
            maker: r.get(4)?,
            form: r.get(5)?,
            package: r.get(6)?,
            supply: supply_at(r, 7)?,
            instructions: r.get(8)?,
            active: r.get(9)?,
        },
        price,
    })
}

/// The product as it is now.
pub(crate) fn current(conn: &Connection, id: &str) -> Result<Option<Product>, StoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM product_version v WHERE v.product_id = ?1 \
             ORDER BY v.version DESC LIMIT 1"
        ))?
        .query_row([id], from_row)
        .optional()?)
}

/// Writes `p` as the next version of the product; the first one also
/// creates the product. Everything is checked already.
fn write_version(tx: &Transaction<'_>, actor: UserId, p: &Product) -> Result<(), StoreError> {
    if p.version == 1 {
        tx.execute(
            "INSERT INTO product (id, created_at, author_id) VALUES (?1, ?2, ?3)",
            params![p.id, now(), actor.to_string()],
        )?;
        audit::record_row(tx, Some(actor), "product", &p.id, Op::Insert)?;
    }
    let d = &p.data;
    tx.execute(
        "INSERT INTO product_version (product_id, version, name, pzn, maker, form, package, \
         supply, instructions, price, vat, active, valid_from, author_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            p.id,
            p.version,
            d.name,
            d.pzn,
            d.maker,
            d.form,
            d.package,
            d.supply.code(),
            d.instructions,
            p.price.map(|s| s.amount.0),
            p.price.map(|s| s.vat.code()),
            d.active,
            now(),
            actor.to_string()
        ],
    )?;
    audit::record_row(
        tx,
        Some(actor),
        "product_version",
        &format!("{}:{}", p.id, p.version),
        Op::Insert,
    )?;
    Ok(())
}

/// By name, then form and package. The only order there is, apart from the
/// sheets of a patient (REQ-RX-18).
fn sort_key(p: &Product) -> (String, String, String, String) {
    let d = &p.data;
    (
        search_key(&d.name),
        search_key(&d.form),
        search_key(&d.package),
        p.id.clone(),
    )
}

/// 0 if the name begins with the words as typed, 1 if every one of them begins
/// a word of the name, 2 if they are somewhere in it, 3 if they are not.
fn rank(words: &[&str], name: &str) -> u8 {
    if name.starts_with(&words.join(" ")) {
        0
    } else if words
        .iter()
        .all(|w| name.split(' ').any(|n| n.starts_with(w)))
    {
        1
    } else if words.iter().all(|w| name.contains(w)) {
        2
    } else {
        3
    }
}

impl Store {
    /// The list by name.
    pub fn products(&self, with_inactive: bool) -> Result<Vec<Product>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT {COLUMNS} FROM product_version v WHERE {NEWEST} AND (?1 OR v.active)"
        ))?;
        let mut list = stmt
            .query_map([with_inactive], from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        list.sort_by_cached_key(sort_key);
        Ok(list)
    }

    /// Products in use that contain every word of `query` in name, maker, form
    /// or package, or whose PZN begins with it. Names come first, as Enter
    /// takes the first hit: „mus“ means „Musterkraut“ and not everything of
    /// the maker „Musterfirma“. Within that by name. An empty query finds all.
    /// Knows no patient, so the answer is the same for everybody (REQ-RX-5).
    pub fn search_products(&self, query: &str, limit: usize) -> Result<Vec<Product>, StoreError> {
        let words = search_key(query);
        let words: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).collect();
        let mut list = self.products(false)?;
        list.retain(|p| {
            let d = &p.data;
            let text = search_key(&format!("{} {} {} {}", d.name, d.maker, d.form, d.package));
            // Older packs show the PZN without its leading zero.
            let short = d.pzn.trim_start_matches('0');
            words
                .iter()
                .all(|w| text.contains(w) || d.pzn.starts_with(w) || short.starts_with(w))
        });
        // Stable: products of the same rank stay sorted by name.
        list.sort_by_cached_key(|p| rank(&words, &search_key(&p.data.name)));
        list.truncate(limit);
        Ok(list)
    }

    pub fn product(&self, id: &str) -> Result<Option<Product>, StoreError> {
        current(self.conn(), id)
    }

    /// Every version, newest first.
    pub fn product_history(&self, id: &str) -> Result<Vec<ProductVersion>, StoreError> {
        let mut stmt = self.conn().prepare_cached(&format!(
            "SELECT {COLUMNS}, v.valid_from, u.display_name FROM product_version v \
             JOIN user u ON u.id = v.author_id WHERE v.product_id = ?1 ORDER BY v.version DESC"
        ))?;
        Ok(stmt
            .query_map([id], |r| {
                Ok(ProductVersion {
                    product: from_row(r)?,
                    valid_from: r.get(12)?,
                    author_name: r.get(13)?,
                })
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Adds a product (`id` is `None`) or saves a new version of it. The price
    /// stays as it was, unless the product may no longer be sold: then it goes,
    /// because nobody should hesitate to mark a product as prescription-only.
    /// Unchanged data writes nothing.
    pub fn save_product(
        &mut self,
        actor: UserId,
        id: Option<&str>,
        data: &ProductData,
    ) -> Result<Product, StoreError> {
        let data = data.checked().map_err(invalid)?;
        let old = id.map(|id| self.known_product(id)).transpose()?;
        if let Some(old) = &old
            && old.data == data
        {
            return Ok(old.clone());
        }
        if data.active {
            self.refuse_duplicate(id, &data)?;
        }
        let new = match old {
            Some(old) => Product {
                version: old.version + 1,
                price: old.price.filter(|_| data.supply.sellable()),
                data,
                ..old
            },
            None => Product {
                id: uuid::Uuid::now_v7().to_string(),
                version: 1,
                data,
                price: None,
            },
        };
        self.write(Some(actor), |tx| write_version(tx, actor, &new))?;
        Ok(new)
    }

    /// Sets or removes the price, and nothing else.
    pub fn set_product_price(
        &mut self,
        actor: UserId,
        id: &str,
        price: Option<SalePrice>,
    ) -> Result<Product, StoreError> {
        let old = self.known_product(id)?;
        if old.price == price {
            return Ok(old);
        }
        if let Some(price) = price {
            price.check(old.data.supply).map_err(invalid)?;
        }
        let new = Product {
            version: old.version + 1,
            price,
            ..old
        };
        self.write(Some(actor), |tx| write_version(tx, actor, &new))?;
        Ok(new)
    }

    /// Takes over an imported list, all or nothing. Adds versions only where
    /// something changed and deletes nothing (REQ-RX-13). Returns how many
    /// products are new and how many changed.
    pub fn import_products(
        &mut self,
        actor: UserId,
        list: &[ProductImport],
    ) -> Result<(usize, usize), StoreError> {
        let mut known: HashMap<String, Product> = self
            .products(true)?
            .into_iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let mut changed = Vec::new();
        for line in list {
            let data = line.data.checked().map_err(invalid)?;
            if let Some(price) = line.price {
                price
                    .check(data.supply)
                    .map_err(|e| invalid(format!("„{}“: {e}", data.name)))?;
            }
            let new = match &line.id {
                Some((id, version)) => {
                    // Changed since the list was compared: nobody has seen
                    // what would be overwritten.
                    let old = known
                        .get(id)
                        .filter(|p| p.version == *version)
                        .ok_or(StoreError::PreviewOutdated)?;
                    if (&old.data, old.price) == (&data, line.price) {
                        continue;
                    }
                    Product {
                        id: id.clone(),
                        version: version + 1,
                        data,
                        price: line.price,
                    }
                }
                None => Product {
                    id: uuid::Uuid::now_v7().to_string(),
                    version: 1,
                    data,
                    price: line.price,
                },
            };
            known.insert(new.id.clone(), new.clone());
            changed.push(new);
        }
        refuse_doubles(known.values())?;
        self.write(Some(actor), |tx| {
            changed.iter().try_for_each(|p| write_version(tx, actor, p))
        })?;
        let new = changed.iter().filter(|p| p.version == 1).count();
        Ok((new, changed.len() - new))
    }

    fn known_product(&self, id: &str) -> Result<Product, StoreError> {
        self.product(id)?
            .ok_or_else(|| invalid("Produkt nicht gefunden"))
    }

    /// Two entries for the same pack would sooner or later say different
    /// things about it.
    fn refuse_duplicate(&self, id: Option<&str>, new: &ProductData) -> Result<(), StoreError> {
        let new = Product {
            id: id.unwrap_or_default().to_owned(),
            version: 0,
            data: new.clone(),
            price: None,
        };
        let mut list = self.products(false)?;
        list.retain(|p| p.id != new.id);
        refuse_doubles(list.iter().chain([&new]))
    }
}

/// Refuses a list in which two products in use are the same pack.
fn refuse_doubles<'a>(list: impl Iterator<Item = &'a Product>) -> Result<(), StoreError> {
    let mut by_pzn = HashMap::new();
    let mut packs = HashSet::new();
    for p in list.filter(|p| p.data.active) {
        let d = &p.data;
        if !d.pzn.is_empty()
            && let Some(other) = by_pzn.insert(&d.pzn, &d.name)
        {
            return Err(invalid(format!(
                "Diese PZN steht schon in der Liste: „{other}“."
            )));
        }
        if !packs.insert((&d.name, &d.maker, &d.form, &d.package)) {
            return Err(invalid(format!(
                "„{}“ steht mit gleichem Hersteller, gleicher Form und gleicher Packung schon in \
                 der Liste.",
                d.name
            )));
        }
    }
    Ok(())
}
