//! The product list as CSV: import with a comparison first, and export
//! (P6-13, REQ-RX-13, threats T51, T52, T59).
//!
//! An import only ever adds: products that are missing in the file stay, and
//! an empty cell changes nothing. A new intake text or another „Abgabe“ for a
//! product that is in the list already is taken over only if somebody said yes
//! to it, because both end up on sheets for patients.

use std::collections::{HashMap, HashSet};

use openprax_domain::Cents;
use openprax_domain::billing::VatKind;
use openprax_domain::patient::search_key;
use openprax_domain::product::{ProductData, SalePrice, Supply, parse_pzn, pzn_is_plausible};
use openprax_store::products::{Product, ProductImport};
use openprax_store::retention::today;

use crate::AppError;
use crate::bookkeeping::{plain, sheet};
use crate::csv_import::{CsvTable, read_table};

/// No practice uses more; a wrong file is noticed.
pub const MAX_ROWS: usize = 5_000;
/// Enough for [`MAX_ROWS`] with the longest texts there may be.
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;

/// What a column of the file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Ignore,
    Name,
    Pzn,
    Maker,
    Form,
    Package,
    Supply,
    Instructions,
    Price,
    Vat,
}

impl Column {
    pub const ALL: [Column; 10] = [
        Column::Ignore,
        Column::Name,
        Column::Pzn,
        Column::Maker,
        Column::Form,
        Column::Package,
        Column::Supply,
        Column::Instructions,
        Column::Price,
        Column::Vat,
    ];

    /// Also the heading in an exported file.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Column::Ignore => "– nicht übernehmen –",
            Column::Name => "Name",
            Column::Pzn => "PZN",
            Column::Maker => "Hersteller",
            Column::Form => "Darreichungsform",
            Column::Package => "Packung",
            Column::Supply => "Abgabe",
            Column::Instructions => "Einnahmetext",
            Column::Price => "Preis",
            Column::Vat => "MwSt.",
        }
    }

    /// How a heading begins that means this column, folded.
    const fn hints(self) -> &'static [&'static str] {
        match self {
            Column::Ignore => &[],
            Column::Name => &[
                "name",
                "produkt",
                "artikel",
                "mittel",
                "praparat",
                "bezeichnung",
            ],
            Column::Pzn => &["pzn", "pharmazentralnummer"],
            Column::Maker => &["hersteller", "anbieter", "firma"],
            Column::Form => &["darreichungsform", "form", "darr"],
            Column::Package => &["packung", "menge", "grosse", "inhalt", "pck"],
            Column::Supply => &["abgabe", "status", "verkehrsfahigkeit"],
            Column::Instructions => &["einnahme", "dosierung", "anwendung", "hinweis"],
            Column::Price => &["preis", "verkaufspreis", "vk"],
            Column::Vat => &["mwst", "ust", "umsatzsteuer", "mehrwertsteuer", "steuer"],
        }
    }
}

/// Reads the file and refuses one that is too long.
pub fn read_list(bytes: &[u8]) -> Result<CsvTable, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Die Datei ist zu groß für eine Produktliste.".into());
    }
    let table = read_table(bytes)?;
    if table.rows.len() > MAX_ROWS {
        return Err(format!(
            "Die Datei hat {} Zeilen, möglich sind höchstens {MAX_ROWS}.",
            table.rows.len()
        ));
    }
    Ok(table)
}

/// Proposes what each column is, each kind at most once.
#[must_use]
pub fn guess_columns(headers: &[String]) -> Vec<Column> {
    let keys: Vec<String> = headers
        .iter()
        .map(|h| search_key(&h.replace(['-', '_', '.', '/', '(', ')'], " ")))
        .collect();
    let mut found = vec![Column::Ignore; headers.len()];
    // Whole headings first, so that „Name“ wins over „Name des Herstellers“.
    for exact in [true, false] {
        for column in Column::ALL {
            if column == Column::Ignore || found.contains(&column) {
                continue;
            }
            let fits = |key: &String| {
                column.hints().iter().any(|hint| {
                    if exact {
                        key == hint
                    } else {
                        key.starts_with(hint)
                    }
                })
            };
            let at = (0..keys.len()).find(|&i| found[i] == Column::Ignore && fits(&keys[i]));
            if let Some(at) = at {
                found[at] = column;
            }
        }
    }
    found
}

/// Something of a known product that is only changed if somebody agrees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// Line of the file.
    pub line: usize,
    pub product: String,
    /// „Einnahmetext“ or „Abgabe“.
    pub field: &'static str,
    pub old: String,
    pub new: String,
    /// The product would not be „verschreibungspflichtig“ any more (T51).
    pub lowers_rx: bool,
}

/// A line of the file that can be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    old: Option<Product>,
    new: ProductData,
    /// As in the file; checked against „Abgabe“ in the end.
    price: Option<SalePrice>,
    /// Indexes into [`ProductPlan::questions`].
    supply: Option<usize>,
    instructions: Option<usize>,
}

/// What an import would do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProductPlan {
    lines: Vec<Line>,
    pub questions: Vec<Question>,
    /// „Zeile 12: …“. These lines are left out.
    pub errors: Vec<String>,
    /// What else is good to know before.
    pub notes: Vec<String>,
    /// Names of the products that would be added.
    pub new: Vec<String>,
    /// Known products and what would change without a question.
    pub changed: Vec<String>,
    pub unchanged: usize,
}

impl ProductPlan {
    /// What to write, with the answers to the questions; a missing answer is
    /// a no.
    #[must_use]
    pub fn decided(&self, answers: &[bool]) -> Vec<ProductImport> {
        let yes = |question: Option<usize>| {
            question.is_none_or(|q| answers.get(q).copied().unwrap_or_default())
        };
        self.lines
            .iter()
            .map(|line| {
                let mut data = line.new.clone();
                if let Some(old) = &line.old {
                    if !yes(line.supply) {
                        data.supply = old.data.supply;
                    }
                    if !yes(line.instructions) {
                        data.instructions.clone_from(&old.data.instructions);
                    }
                }
                ProductImport {
                    id: line.old.as_ref().map(|p| (p.id.clone(), p.version)),
                    price: line.price.filter(|_| data.supply.sellable()),
                    data,
                }
            })
            .collect()
    }
}

/// The words for „Abgabe“ that leave no doubt. Everything else is counted and
/// stays „unbekannt“: „rezeptfrei“, for example, says nothing about pharmacies.
fn parse_supply(text: &str) -> Option<Supply> {
    let supply = match search_key(text).as_str() {
        "kein arzneimittel" | "nahrungserganzungsmittel" | "nem" => Supply::NoMedicine,
        "freiverkauflich" | "frei verkauflich" => Supply::Free,
        "apothekenpflichtig" => Supply::Pharmacy,
        "verschreibungspflichtig" | "rezeptpflichtig" | "rx" | "betaubungsmittel" | "btm" => {
            Supply::Rx
        }
        "unbekannt" => Supply::Unknown,
        _ => return None,
    };
    Some(supply)
}

/// „19 %“, „7“, „ermäßigt“
fn parse_vat(text: &str) -> Option<VatKind> {
    let text = text.trim_end_matches('%').trim();
    let text = text
        .split_once([',', '.'])
        .filter(|(_, rest)| rest.bytes().all(|b| b == b'0'))
        .map_or(text, |(whole, _)| whole);
    [VatKind::Standard, VatKind::Reduced]
        .into_iter()
        .find(|kind| {
            text == kind.percent(today()).to_string()
                || search_key(text) == search_key(kind.label())
        })
}

/// Spreadsheets take leading zeros away. They are put back if the check digit
/// says that this is right.
fn csv_pzn(text: &str) -> Result<String, String> {
    parse_pzn(text).or_else(|e| {
        let padded = format!("{text:0>8}");
        let numeric = text.bytes().all(|b| b.is_ascii_digit());
        if numeric && padded.len() == 8 && pzn_is_plausible(&padded) {
            Ok(padded)
        } else {
            Err(e)
        }
    })
}

/// The products of the list, to look them up.
struct Known<'a> {
    products: &'a [Product],
    by_pzn: HashMap<&'a str, Vec<usize>>,
    by_name: HashMap<(String, String, String), Vec<usize>>,
}

fn name_key(d: &ProductData) -> (String, String, String) {
    (
        search_key(&d.name),
        search_key(&d.maker),
        search_key(&d.package),
    )
}

impl<'a> Known<'a> {
    fn new(products: &'a [Product]) -> Self {
        let mut by_pzn: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut by_name: HashMap<_, Vec<usize>> = HashMap::new();
        for (i, p) in products.iter().enumerate() {
            if !p.data.pzn.is_empty() {
                by_pzn.entry(&p.data.pzn).or_default().push(i);
            }
            by_name.entry(name_key(&p.data)).or_default().push(i);
        }
        Self {
            products,
            by_pzn,
            by_name,
        }
    }

    /// The product a line means: by PZN, else by name, maker and package. One
    /// that is in use wins over one that was switched off.
    fn find(&self, d: &ProductData) -> Result<Option<&'a Product>, String> {
        let other = |a: &str, b: &str| {
            let (a, b) = (search_key(a), search_key(b));
            !a.is_empty() && !b.is_empty() && a != b
        };
        let mut found: Vec<&Product> = self
            .by_pzn
            .get(d.pzn.as_str())
            .into_iter()
            .flatten()
            .map(|&i| &self.products[i])
            .collect();
        if found.is_empty() {
            found = self
                .by_name
                .get(&name_key(d))
                .into_iter()
                .flatten()
                .map(|&i| &self.products[i])
                .filter(|p| !other(&p.data.form, &d.form) && !other(&p.data.pzn, &d.pzn))
                .collect();
        }
        if found.iter().any(|p| p.data.active) {
            found.retain(|p| p.data.active);
        }
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(one)),
            many => Err(format!(
                "„{}“ passt zu {} Produkten der Liste. Bitte dort ändern.",
                d.name,
                many.len()
            )),
        }
    }
}

/// „Mittel A, Tropfen, 50 ml“
fn title(d: &ProductData) -> String {
    [&d.name, &d.form, &d.package]
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The cells of one line, by what they are.
struct Cells<'a> {
    columns: &'a [Column],
    row: &'a [String],
}

impl Cells<'_> {
    /// Empty if there is no such column or nothing in it.
    fn get(&self, column: Column) -> &str {
        let text = self
            .columns
            .iter()
            .position(|c| *c == column)
            .and_then(|i| self.row.get(i))
            .map_or("", |s| s.trim());
        // Put there by the export, so that no spreadsheet takes it for a
        // formula.
        match text.strip_prefix('\'') {
            Some(rest) if plain(rest) != rest => rest,
            _ => text,
        }
    }

    /// What the line says about the product; empty cells stay empty.
    fn data(&self) -> Result<ProductData, String> {
        let text = |c| self.get(c).to_owned();
        ProductData {
            name: text(Column::Name),
            pzn: csv_pzn(self.get(Column::Pzn))?,
            maker: text(Column::Maker),
            form: text(Column::Form),
            package: text(Column::Package),
            supply: parse_supply(self.get(Column::Supply)).unwrap_or_default(),
            instructions: text(Column::Instructions),
            active: true,
        }
        .checked()
    }

    fn price(&self, old: Option<SalePrice>) -> Result<Option<SalePrice>, String> {
        let (amount, vat) = (self.get(Column::Price), self.get(Column::Vat));
        let amount = match amount {
            "" => old.map(|p| p.amount),
            text => Some(
                Cents::parse_german(text)
                    .filter(|a| *a >= Cents::ZERO)
                    .ok_or_else(|| format!("„{text}“ ist kein Preis."))?,
            ),
        };
        let Some(amount) = amount else {
            return Ok(None);
        };
        let vat = match vat {
            "" => old.map(|p| p.vat).ok_or("Zum Preis fehlt die MwSt.")?,
            text => parse_vat(text)
                .ok_or_else(|| format!("„{text}“ ist kein Steuersatz für einen Verkauf."))?,
        };
        let price = SalePrice { amount, vat };
        // Only the amount and the rate here: whether the product may be sold
        // depends on the answers, see `ProductPlan::decided`.
        price.check(Supply::Free)?;
        Ok(Some(price))
    }
}

/// `new` with what `old` says where the file says nothing.
fn completed(old: &ProductData, new: ProductData, has_supply: bool) -> ProductData {
    let or = |new: String, old: &String| if new.is_empty() { old.clone() } else { new };
    ProductData {
        name: or(new.name, &old.name),
        pzn: or(new.pzn, &old.pzn),
        maker: or(new.maker, &old.maker),
        form: or(new.form, &old.form),
        package: or(new.package, &old.package),
        instructions: or(new.instructions, &old.instructions),
        supply: if has_supply { new.supply } else { old.supply },
        active: old.active,
    }
}

/// What must not be twice in the list, see `Store::save_product`.
fn pack(d: &ProductData) -> [String; 4] {
    [&d.name, &d.maker, &d.form, &d.package].map(Clone::clone)
}

/// Collects the plan line by line.
struct Planner<'a> {
    known: Known<'a>,
    selling: bool,
    plan: ProductPlan,
    /// Products the file has named already, with their line.
    seen: HashMap<String, usize>,
    /// Every pack in use, to notice one with another PZN.
    packs: HashSet<[String; 4]>,
    off: usize,
    unknown_supply: usize,
    prices_left: usize,
}

impl Planner<'_> {
    fn question(&mut self, q: Question) -> usize {
        self.plan.questions.push(q);
        self.plan.questions.len() - 1
    }

    fn line(&mut self, line: usize, cells: &Cells<'_>) -> Result<(), String> {
        let raw = cells.data()?;
        let has_supply = parse_supply(cells.get(Column::Supply)).is_some();
        if !has_supply && !cells.get(Column::Supply).is_empty() {
            self.unknown_supply += 1;
        }
        let old = self.known.find(&raw)?.cloned();
        let key = old.as_ref().map_or_else(
            || {
                if raw.pzn.is_empty() {
                    let (name, maker, package) = name_key(&raw);
                    format!("{name}|{maker}|{package}|{}", search_key(&raw.form))
                } else {
                    raw.pzn.clone()
                }
            },
            |p| p.id.clone(),
        );
        if let Some(first) = self.seen.insert(key, line) {
            return Err(format!("dasselbe Produkt wie in Zeile {first}."));
        }
        let mut price = old.as_ref().and_then(|p| p.price);
        if self.selling {
            price = cells.price(price)?;
        } else if !cells.get(Column::Price).is_empty() {
            self.prices_left += 1;
        }
        let Some(old) = old else {
            self.claim(None, &raw)?;
            self.plan.new.push(title(&raw));
            self.add(None, raw, price);
            return Ok(());
        };
        if !old.data.active {
            self.off += 1;
            return Ok(());
        }
        let new = completed(&old.data, raw, has_supply);
        self.claim(Some(&old.data), &new)?;
        self.compare(line, old, new, price);
        Ok(())
    }

    /// Refuses a pack that is in the list under another PZN.
    fn claim(&mut self, old: Option<&ProductData>, new: &ProductData) -> Result<(), String> {
        let pack_now = pack(new);
        if old.is_none_or(|old| pack(old) != pack_now) && !self.packs.insert(pack_now) {
            return Err(format!(
                "„{}“ steht schon mit einer anderen PZN in der Liste.",
                title(new)
            ));
        }
        Ok(())
    }

    fn add(&mut self, old: Option<Product>, new: ProductData, price: Option<SalePrice>) {
        if price.is_some() && !new.supply.sellable() {
            self.prices_left += 1;
        }
        self.plan.lines.push(Line {
            old,
            new,
            price,
            supply: None,
            instructions: None,
        });
    }

    fn compare(&mut self, line: usize, old: Product, new: ProductData, price: Option<SalePrice>) {
        if (&old.data, old.price) == (&new, price) {
            self.plan.unchanged += 1;
            return;
        }
        let name = title(&old.data);
        let ask = |field, old: String, new: String, lowers_rx| Question {
            line,
            product: name.clone(),
            field,
            old,
            new,
            lowers_rx,
        };
        let was = &old.data;
        let supply = (was.supply != new.supply).then(|| {
            ask(
                "Abgabe",
                was.supply.label().into(),
                new.supply.label().into(),
                was.supply == Supply::Rx,
            )
        });
        let instructions = (was.instructions != new.instructions).then(|| {
            ask(
                "Einnahmetext",
                was.instructions.clone(),
                new.instructions.clone(),
                false,
            )
        });
        let mut fields = was.changes(&new);
        fields.retain(|f| !matches!(*f, "Abgabe" | "Einnahmetext"));
        if old.price != price {
            fields.push("Preis");
        }
        if !fields.is_empty() {
            self.plan
                .changed
                .push(format!("{name}: {}", fields.join(", ")));
        }
        let supply = supply.map(|q| self.question(q));
        let instructions = instructions.map(|q| self.question(q));
        self.add(Some(old), new, price);
        if let Some(line) = self.plan.lines.last_mut() {
            line.supply = supply;
            line.instructions = instructions;
        }
    }

    fn finish(mut self) -> ProductPlan {
        let mut note = |n: usize, one: &str, many: &str| match n {
            0 => {}
            1 => self.plan.notes.push(one.to_owned()),
            n => self.plan.notes.push(many.replace("{n}", &n.to_string())),
        };
        note(
            self.unknown_supply,
            "Bei einer Zeile sagt die Spalte „Abgabe“ nichts Bekanntes. Neue Produkte bekommen \
             „unbekannt“.",
            "Bei {n} Zeilen sagt die Spalte „Abgabe“ nichts Bekanntes. Neue Produkte bekommen \
             „unbekannt“.",
        );
        note(
            self.off,
            "Ein Produkt der Datei ist in Ihrer Liste abgeschaltet. Es bleibt, wie es ist.",
            "{n} Produkte der Datei sind in Ihrer Liste abgeschaltet. Sie bleiben, wie sie sind.",
        );
        let why = if self.selling {
            "die „Abgabe“ lässt keinen Verkauf zu"
        } else {
            "der Verkauf ist nicht eingeschaltet"
        };
        note(
            self.prices_left,
            &format!("Ein Preis wird nicht übernommen: {why}."),
            &format!("{{n}} Preise werden nicht übernommen: {why}."),
        );
        self.plan
    }
}

/// Compares the file with the list. Nothing is written.
pub fn plan(
    table: &CsvTable,
    columns: &[Column],
    products: &[Product],
    selling: bool,
) -> Result<ProductPlan, String> {
    if !columns.contains(&Column::Name) {
        return Err("Bitte wählen, in welcher Spalte der Name steht.".into());
    }
    for c in Column::ALL {
        if c != Column::Ignore && columns.iter().filter(|x| **x == c).count() > 1 {
            return Err(format!(
                "„{}“ ist zwei Spalten zugeordnet. Bitte nur einer.",
                c.label()
            ));
        }
    }
    let mut planner = Planner {
        known: Known::new(products),
        selling,
        plan: ProductPlan::default(),
        seen: HashMap::new(),
        packs: products
            .iter()
            .filter(|p| p.data.active)
            .map(|p| pack(&p.data))
            .collect(),
        off: 0,
        unknown_supply: 0,
        prices_left: 0,
    };
    for (row, &line) in table.rows.iter().zip(&table.lines) {
        if let Err(e) = planner.line(line, &Cells { columns, row }) {
            planner.plan.errors.push(format!("Zeile {line}: {e}"));
        }
    }
    Ok(planner.finish())
}

/// The products in use, in the form [`read_list`] reads.
pub fn write_list(products: &[Product]) -> Result<Vec<u8>, AppError> {
    let header: Vec<&str> = Column::ALL[1..].iter().map(|c| c.label()).collect();
    let rows: Vec<Vec<String>> = products
        .iter()
        .filter(|p| p.data.active)
        .map(|p| {
            let d = &p.data;
            let mut row: Vec<String> = [&d.name, &d.pzn, &d.maker, &d.form, &d.package]
                .into_iter()
                .map(|s| plain(s))
                .collect();
            row.push(d.supply.label().into());
            row.push(plain(&d.instructions));
            row.push(p.price.map(|s| s.amount.plain()).unwrap_or_default());
            row.push(
                p.price
                    .map(|s| format!("{} %", s.vat.percent(today())))
                    .unwrap_or_default(),
            );
            row
        })
        .collect();
    sheet(&header, &rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(n: u32, name: &str, pzn: &str, supply: Supply) -> Product {
        Product {
            id: format!("p{n}"),
            version: 1,
            data: ProductData {
                name: name.into(),
                pzn: pzn.into(),
                maker: "Beispiel GmbH".into(),
                form: "Tropfen".into(),
                package: "50 ml".into(),
                supply,
                instructions: "3 x täglich 20 Tropfen".into(),
                active: true,
            },
            price: None,
        }
    }

    fn plan_of(csv: &str, products: &[Product], selling: bool) -> ProductPlan {
        let table = read_list(csv.as_bytes()).unwrap();
        plan(&table, &guess_columns(&table.headers), products, selling).unwrap()
    }

    #[test]
    fn columns_are_found_by_their_heading() {
        let guess = |header: &str| {
            let headers: Vec<String> = header.split(';').map(str::to_owned).collect();
            guess_columns(&headers)
        };
        assert_eq!(
            guess("Hersteller-Name;Artikelname;PZN;Darr.-Form;Packungsgröße;VK brutto;MwSt.-Satz"),
            [
                Column::Maker,
                Column::Name,
                Column::Pzn,
                Column::Form,
                Column::Package,
                Column::Price,
                Column::Vat
            ]
        );
        assert_eq!(
            guess("Name;Produktgruppe;Lagerort"),
            [Column::Name, Column::Ignore, Column::Ignore]
        );
        let table = read_list(&write_list(&[]).unwrap()).unwrap();
        assert_eq!(guess_columns(&table.headers), Column::ALL[1..]);
    }

    #[test]
    fn req_rx_13_the_same_file_twice_adds_nothing() {
        let mut list = [
            known(1, "=Mittel A", "01234562", Supply::Pharmacy),
            known(2, "Mittel B", "", Supply::NoMedicine),
        ];
        list[0].data.instructions = "- morgens\n\"nüchtern\"; mit Wasser".into();
        list[1].price = Some(SalePrice {
            amount: Cents(1_290),
            vat: VatKind::Reduced,
        });
        let csv = write_list(&list).unwrap();
        let text = String::from_utf8(csv.clone()).unwrap();
        // Threat T59: nothing that a spreadsheet would calculate.
        assert!(
            text.contains(";'- morgens") || text.contains(";\"'- morgens"),
            "{text}"
        );
        assert!(text.contains("\r\n'=Mittel A;"), "{text}");
        let table = read_list(&csv).unwrap();
        let columns = guess_columns(&table.headers);
        let again = plan(&table, &columns, &list, true).unwrap();
        assert_eq!((again.unchanged, again.lines.len()), (2, 0), "{again:?}");

        let first = plan(&table, &columns, &[], true).unwrap();
        assert_eq!(
            first.new,
            ["=Mittel A, Tropfen, 50 ml", "Mittel B, Tropfen, 50 ml"]
        );
        let taken = first.decided(&[]);
        assert_eq!(taken[0].data, list[0].data);
        assert_eq!((taken[1].id.clone(), taken[1].price), (None, list[1].price));
    }

    #[test]
    fn req_rx_13_too_many_lines_are_refused() {
        let line = "Mittel;\n";
        let csv = format!("Name;PZN\n{}", line.repeat(MAX_ROWS));
        assert_eq!(read_list(csv.as_bytes()).unwrap().rows.len(), MAX_ROWS);
        let e = read_list(format!("{csv}{line}").as_bytes()).unwrap_err();
        assert!(e.contains("5001") && e.contains("5000"), "{e}");
    }

    /// Threats T51 and T52.
    #[test]
    fn req_rx_13_a_new_text_or_status_needs_a_yes() {
        let list = [
            known(1, "Mittel A", "", Supply::Rx),
            known(2, "Mittel B", "", Supply::Pharmacy),
        ];
        let csv = "Name;Hersteller;Packung;Abgabe;Einnahme;Form\n\
                   mittel a;Beispiel GmbH;50 ml;freiverkäuflich;;Tropfen forte\n\
                   Mittel B;Beispiel GmbH;50 ml;apothekenpflichtig;10 x täglich 20 Tropfen;\n";
        // Another form is another product.
        let p = plan_of(csv, &list, false);
        assert_eq!(p.new, ["mittel a, Tropfen forte, 50 ml"]);
        let p = plan_of(&csv.replace(" forte", ""), &list, false);
        assert_eq!(p.new.len(), 0);
        assert_eq!(p.changed, ["Mittel A, Tropfen, 50 ml: Name"]);
        let asked: Vec<_> = p
            .questions
            .iter()
            .map(|q| (q.line, q.field, q.old.as_str(), q.new.as_str(), q.lowers_rx))
            .collect();
        assert_eq!(
            asked,
            [
                (
                    2,
                    "Abgabe",
                    "verschreibungspflichtig",
                    "freiverkäuflich",
                    true
                ),
                (
                    3,
                    "Einnahmetext",
                    "3 x täglich 20 Tropfen",
                    "10 x täglich 20 Tropfen",
                    false
                ),
            ]
        );
        let no = p.decided(&[]);
        assert_eq!(
            (no[0].data.name.as_str(), no[0].data.supply),
            ("mittel a", Supply::Rx)
        );
        assert_eq!(no[1].data, list[1].data);
        let yes = p.decided(&[true, true]);
        assert_eq!(yes[0].data.supply, Supply::Free);
        assert_eq!(yes[1].data.instructions, "10 x täglich 20 Tropfen");
    }

    /// REQ-RX-3: nothing but the column decides about „Abgabe“.
    #[test]
    fn unknown_words_for_the_supply_are_counted() {
        let csv = "Name;Abgabe\nMittel A;rezeptfrei\nMittel B;Apotheke\nMittel C;\nMittel D;Rx\n";
        let p = plan_of(csv, &[], false);
        let got: Vec<Supply> = p.decided(&[]).iter().map(|l| l.data.supply).collect();
        assert_eq!(got[..3], [Supply::Unknown; 3]);
        assert_eq!(got[3], Supply::Rx);
        assert!(p.notes[0].starts_with("Bei 2 Zeilen"), "{:?}", p.notes);
        // It does not touch what somebody has decided.
        let a = Product {
            data: ProductData {
                name: "Mittel A".into(),
                supply: Supply::Free,
                active: true,
                ..ProductData::default()
            },
            ..known(1, "", "", Supply::Free)
        };
        assert_eq!(plan_of(csv, &[a], false).unchanged, 1);
    }

    #[test]
    fn wrong_lines_are_named_and_left_out() {
        let mut off = known(3, "Mittel aus", "", Supply::Free);
        off.data.active = false;
        let list = [
            known(1, "Mittel A", "01234562", Supply::Free),
            known(2, "Mittel A", "", Supply::Free),
            known(4, "Mittel Z", "01234562", Supply::Free),
            off,
        ];
        let csv = "Name;PZN;Hersteller;Packung;Preis;MwSt;Form\n\
                   ;;;;;;\n\
                   ;1234562;;;;;\n\
                   Mittel C;12AB;;;;;\n\
                   Mittel A;;Beispiel GmbH;50 ml;;;\n\
                   Mittel D;;;;teuer;19;\n\
                   Mittel E;;;;12,90;;\n\
                   Mittel F;;;;12,90;0;\n\
                   Mittel G;;;;12,90;19 %;\n\
                   Mittel G;;;;12,90;19 %;\n\
                   Mittel Z;87654321;Beispiel GmbH;50 ml;;;Tropfen\n\
                   Mittel aus;;Beispiel GmbH;50 ml;;;\n";
        let p = plan_of(csv, &list, true);
        let errors: Vec<&str> = p.errors.iter().map(String::as_str).collect();
        let expected = [
            // The empty line counts, as in every editor.
            ("Zeile 3: ", "Namen des Produkts"),
            ("Zeile 4: ", "PZN besteht aus 8 Ziffern"),
            ("Zeile 5: ", "passt zu 2 Produkten"),
            ("Zeile 6: ", "ist kein Preis"),
            ("Zeile 7: ", "fehlt die MwSt."),
            ("Zeile 8: ", "kein Steuersatz"),
            ("Zeile 10: ", "wie in Zeile 9"),
            ("Zeile 11: ", "mit einer anderen PZN"),
        ];
        assert_eq!(errors.len(), expected.len(), "{errors:#?}");
        for (e, (line, what)) in errors.iter().zip(expected) {
            assert!(e.starts_with(line) && e.contains(what), "{e}");
        }
        assert_eq!(p.new, ["Mittel G"]);
        assert!(
            p.notes.iter().any(|n| n.contains("abgeschaltet")),
            "{:?}",
            p.notes
        );
        // „unbekannt“ cannot be sold.
        assert!(p.notes.iter().any(|n| n.contains("Preis")), "{:?}", p.notes);
        assert_eq!(p.decided(&[])[0].price, None);
    }

    /// Found by fuzzing: such a price came through the comparison, and the
    /// import then failed as a whole without naming the line.
    #[test]
    fn a_price_above_the_limit_is_named_before_the_import() {
        let list = [known(1, "Mittel B", "", Supply::Free)];
        let csv = "Name;Hersteller;Darreichungsform;Packung;Abgabe;Preis;MwSt\n\
                   Mittel A;;;;freiverkäuflich;10000,00;19\n\
                   Mittel B;Beispiel GmbH;Tropfen;50 ml;;10000,01;19\n\
                   Mittel C;;;;freiverkäuflich;121234562;7\n";
        let p = plan_of(csv, &list, true);
        assert_eq!(p.new, ["Mittel A"]);
        assert!(p.changed.is_empty(), "{:?}", p.changed);
        assert_eq!(p.errors.len(), 2, "{:?}", p.errors);
        for (e, line) in p.errors.iter().zip(["Zeile 3: ", "Zeile 4: "]) {
            assert!(e.starts_with(line) && e.contains("zwischen 0 €"), "{e}");
        }
        for line in p.decided(&[]) {
            assert!(line.price.unwrap().check(line.data.supply).is_ok());
        }
    }

    #[test]
    fn leading_zeros_lost_in_a_spreadsheet_come_back() {
        assert_eq!(csv_pzn("1234562").unwrap(), "01234562");
        // 0012347: 0·1+0·2+1·3+2·4+3·5+4·6 = 50, 50 mod 11 = 6
        assert_eq!(csv_pzn("12346").as_deref().ok(), None);
        let padded = (0..10).find_map(|c| csv_pzn(&format!("12345{c}")).ok());
        assert!(padded.is_some_and(|p| p.starts_with("0012345") && pzn_is_plausible(&p)));
    }

    #[test]
    fn a_column_has_one_meaning() {
        let table = read_list(b"Name;Name 2\nA;B\n").unwrap();
        for columns in [
            vec![Column::Ignore, Column::Maker],
            vec![Column::Name, Column::Name],
        ] {
            assert!(plan(&table, &columns, &[], false).is_err());
        }
    }

    #[test]
    fn control_characters_do_not_get_through() {
        let p = plan_of(
            "Name;Einnahme\nMit\u{7}tel A;1 x\u{0} täglich\n",
            &[],
            false,
        );
        let d = &p.decided(&[])[0].data;
        assert_eq!(
            (d.name.as_str(), d.instructions.as_str()),
            ("Mittel A", "1 x täglich")
        );
    }
}
