//! Price list, services, invoices, payments and reminders (phase 4, spec 8.1,
//! ADR-011).
//!
//! Who may do what: the Inhaber and the role Abrechnung write invoices, a
//! Therapeut records services. The role Abrechnung reads no entries, so no
//! diagnoses are proposed to it (assumption A-15). Invoices of a blocked record
//! can still be settled (A-14), but nothing new is recorded for it.

use std::path::Path;

use jiff::ToSpan;
use jiff::civil::Date;
use openprax_catalogs::beihilfe;
use openprax_docs::invoice::{
    InvoiceDoc, InvoiceRow, LetterHead, ReminderDoc, SumRow, invoice_pdf, reminder_pdf,
};
use openprax_domain::bank::{Iban, is_bic, payment_code};
use openprax_domain::billing::{FeeItem, InvoiceNumber, Totals, VatKind};
use openprax_domain::diagnosis::Certainty;
use openprax_domain::interest::default_interest;
use openprax_domain::patient::{InsuranceKind, MasterData};
use openprax_domain::{Cents, PatientId, Permission};
use openprax_store::StoreError;
use openprax_store::attachments::ContentHash;
use openprax_store::invoices::{
    Closing, Invoice, InvoiceFilter, InvoiceLine, NewInvoice, NewPayment, NewReminder, Payment,
    Reminder, Rendered, Unbilled, line_totals,
};
use openprax_store::retention::today;
use openprax_store::services::{PerformedData, PerformedService, Service, ServiceData};
use serde::{Deserialize, Serialize};

use crate::fee_csv::parse_fee_list;
use crate::{AppError, Session};
use crate::{FeeList, FeeListInfo};

/// The notice without which a consumer is not in default after 30 days
/// (§ 286 Abs. 3 BGB, legal review L-25).
const DEFAULT_NOTICE: &str = "Sie kommen in Verzug, wenn Sie nicht innerhalb von 30 Tagen nach \
     Fälligkeit und Zugang dieser Rechnung zahlen (§ 286 Abs. 3 BGB).";

pub(crate) fn german(d: Date) -> String {
    d.strftime("%d.%m.%Y").to_string()
}

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Store(StoreError::Invalid(message.into()))
}

fn in_store(e: impl std::fmt::Display) -> StoreError {
    StoreError::Invalid(e.to_string())
}

// --- Settings ---------------------------------------------------------------

/// What the practice sets once for all invoices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BillingSettings {
    /// Printed under the name, e.g. „Heilpraktikerin“.
    pub profession: String,
    pub iban: String,
    pub bic: String,
    pub bank: String,
    /// § 19 UStG
    pub small_business: bool,
    /// The first and the last day it applies to; `None` is open. The day of
    /// the service counts, not the day of the invoice.
    pub small_business_from: Option<Date>,
    pub small_business_until: Option<Date>,
    pub payment_days: u16,
    /// Sentence above and below the services.
    pub intro: String,
    pub closing: String,
    /// Days to pay after a reminder.
    pub reminder_days: u16,
    /// Costs of the second and third reminder.
    pub reminder_fee: Cents,
}

impl Default for BillingSettings {
    fn default() -> Self {
        Self {
            profession: String::new(),
            iban: String::new(),
            bic: String::new(),
            bank: String::new(),
            small_business: false,
            small_business_from: None,
            small_business_until: None,
            payment_days: 14,
            intro: "Für die Behandlung berechnen wir Ihnen:".into(),
            closing: String::new(),
            reminder_days: 14,
            reminder_fee: Cents::ZERO,
        }
    }
}

const KEYS: [&str; 12] = [
    "profession",
    "iban",
    "bic",
    "bank",
    "small_business",
    "payment_days",
    "invoice_intro",
    "invoice_closing",
    "reminder_days",
    "reminder_fee",
    "small_business_from",
    "small_business_until",
];

/// So many days without an invoice are worth a question about the clock.
const LONG_AGO: i32 = 60;

/// Stored for a text that was deliberately left empty; nothing stored means
/// the default.
const EMPTY: &str = "-";

impl BillingSettings {
    fn from_values(values: Vec<String>) -> Self {
        let d = Self::default();
        let mut v = values.into_iter();
        let mut next = || v.next().unwrap_or_default();
        let (profession, iban, bic, bank) = (next(), next(), next(), next());
        let small_business = next() == "1";
        let payment_days = next().parse().unwrap_or(d.payment_days);
        let mut text = |default: String| match next().as_str() {
            "" => default,
            EMPTY => String::new(),
            text => text.to_owned(),
        };
        let (intro, closing) = (text(d.intro), text(d.closing));
        Self {
            profession,
            iban,
            bic,
            bank,
            small_business,
            small_business_from: None,
            small_business_until: None,
            payment_days,
            intro,
            closing,
            reminder_days: next().parse().unwrap_or(d.reminder_days),
            reminder_fee: next().parse().map_or(d.reminder_fee, Cents),
        }
        .with_dates(next().parse().ok(), next().parse().ok())
    }

    fn with_dates(self, from: Option<Date>, until: Option<Date>) -> Self {
        Self {
            small_business_from: from,
            small_business_until: until,
            ..self
        }
    }

    /// Whether § 19 UStG applies to a service given on `day`.
    #[must_use]
    pub fn is_small_business(&self, day: Date) -> bool {
        self.small_business
            && self.small_business_from.is_none_or(|from| day >= from)
            && self.small_business_until.is_none_or(|until| day <= until)
    }

    fn values(&self) -> [String; 12] {
        let text = |s: &str| {
            let s = s.trim();
            if s.is_empty() { EMPTY } else { s }.to_owned()
        };
        let date = |d: Option<Date>| d.map_or(String::new(), |d| d.to_string());
        [
            self.profession.clone(),
            self.iban.clone(),
            self.bic.clone(),
            self.bank.clone(),
            if self.small_business { "1" } else { "" }.to_owned(),
            self.payment_days.to_string(),
            text(&self.intro),
            text(&self.closing),
            self.reminder_days.to_string(),
            self.reminder_fee.0.to_string(),
            date(self.small_business_from),
            date(self.small_business_until),
        ]
    }

    /// Checked and in the form they are stored in.
    fn checked(&self) -> Result<Self, AppError> {
        let mut s = self.clone();
        if !s.iban.trim().is_empty() {
            let iban: Iban = s.iban.parse().map_err(|e| invalid(format!("{e}")))?;
            s.iban = iban.to_string();
        }
        s.bic = s.bic.trim().to_ascii_uppercase();
        if !s.bic.is_empty() && !is_bic(&s.bic) {
            return Err(invalid(
                "Die BIC hat 8 oder 11 Zeichen, zum Beispiel COBADEFFXXX.",
            ));
        }
        if !(1..=90).contains(&s.payment_days) || !(1..=90).contains(&s.reminder_days) {
            return Err(invalid(
                "Die Zahlungsfrist muss zwischen 1 und 90 Tagen liegen.",
            ));
        }
        // Only paper and postage may be charged (BGH VIII ZR 95/18).
        if s.reminder_fee < Cents::ZERO || s.reminder_fee > Cents(500) {
            return Err(invalid(
                "Als Mahnkosten sind nur Papier, Druck und Porto erlaubt, also höchstens wenige Euro.",
            ));
        }
        if !s.small_business {
            s = s.with_dates(None, None);
        }
        if let (Some(from), Some(until)) = (s.small_business_from, s.small_business_until)
            && from > until
        {
            return Err(invalid("Kleinunternehmer: Das Ende liegt vor dem Beginn."));
        }
        Ok(s)
    }
}

// --- Drafts -----------------------------------------------------------------

/// An invoice in preparation: everything that can still be changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceDraft {
    /// Name and address, one line each.
    pub recipient: String,
    /// The chosen services.
    pub services: Vec<String>,
    /// The chosen diagnoses as printed.
    pub diagnoses: Vec<String>,
    pub payment_days: u16,
    pub intro: String,
    pub closing: String,
}

/// What the page „Rechnung schreiben“ starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceProposal {
    pub draft: InvoiceDraft,
    /// Continues a draft saved earlier.
    pub resumed: bool,
    /// Everything not on an invoice yet, oldest first.
    pub services: Vec<PerformedService>,
    /// Diagnoses of the record; empty for roles that may not read them.
    pub diagnoses: Vec<String>,
    /// What to look at before issuing.
    pub hints: Vec<String>,
    /// The bank account is not the one of the last invoice; or empty.
    pub iban_warning: String,
}

/// An invoice as it will look, marked as a draft and without a number.
/// Rendering takes a moment and can happen on another thread.
#[derive(Debug, Clone)]
pub struct InvoicePreview {
    doc: InvoiceDoc,
    pub total: Cents,
}

impl InvoicePreview {
    pub fn pdf(&self) -> Result<Vec<u8>, AppError> {
        Ok(invoice_pdf(&self.doc)?)
    }
}

/// An invoice with everything that followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceView {
    pub invoice: Invoice,
    pub lines: Vec<InvoiceLine>,
    pub payments: Vec<Payment>,
    pub reminders: Vec<Reminder>,
}

/// A reminder in preparation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderProposal {
    pub level: u8,
    pub due_on: Date,
    pub fee: Cents,
    /// Default interest so far, if it can be claimed and the rate is known.
    pub interest: Option<Cents>,
    /// The bank account is not the one on the invoice; or empty.
    pub iban_warning: String,
}

/// More would not be a choice any more.
pub const MAX_FEE_LISTS: usize = 50;
/// Lists named in the hints of one fee; the rest is only counted.
const HINTED_LISTS: usize = 3;

pub(crate) fn recipient_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(crate) fn address_of(d: &MasterData) -> String {
    let mut lines = vec![
        format!("{} {}", d.given_names, d.surname),
        d.street.clone(),
        format!("{} {}", d.postcode, d.city),
    ];
    if d.country != "DE" {
        lines.push(d.country.clone());
    }
    recipient_lines(&lines.join("\n")).join("\n")
}

/// "Anna Müller, geboren am 12.03.1980"
pub(crate) fn patient_line(d: &MasterData) -> String {
    let name = format!("{} {}", d.given_names, d.surname);
    match d.birth_date {
        Some(birth) => format!("{name}, geboren am {}", german(birth)),
        None => name,
    }
}

pub(crate) fn is_minor(birth: Date, day: Date) -> bool {
    birth
        .checked_add(18.years())
        .is_ok_and(|grown_up| grown_up > day)
}

/// How exempt lines are marked. If there are two reasons on one invoice, the
/// mark has to tell which one it is (§ 14 Abs. 4 Nr. 8 UStG).
fn exempt_mark(kind: VatKind, two_reasons: bool) -> &'static str {
    match kind {
        VatKind::Healing if two_reasons => "frei ¹",
        VatKind::SmallBusiness if two_reasons => "frei ²",
        _ => "frei",
    }
}

fn two_reasons(kinds: &[VatKind]) -> bool {
    let has = |kind| kinds.contains(&kind);
    has(VatKind::Healing) && has(VatKind::SmallBusiness)
}

fn vat_label(l: &InvoiceLine, two_reasons: bool) -> String {
    if l.vat.exemption_note().is_some() {
        exempt_mark(l.vat, two_reasons).into()
    } else {
        format!("{} %", l.percent)
    }
}

fn invoice_rows(lines: &[InvoiceLine]) -> Vec<InvoiceRow> {
    let two = two_reasons(&lines.iter().map(|l| l.vat).collect::<Vec<_>>());
    lines
        .iter()
        .map(|l| InvoiceRow {
            day: german(l.day),
            number: l.number.clone(),
            title: l.title.clone(),
            by_analogy: l.by_analogy,
            quantity: l.quantity,
            fee: l.fee.to_string(),
            vat: vat_label(l, two),
            amount: l.amount().unwrap_or(Cents::ZERO).to_string(),
        })
        .collect()
}

fn period(lines: &[InvoiceLine]) -> String {
    let days = || lines.iter().map(|l| l.day);
    match (days().min(), days().max()) {
        (Some(a), Some(b)) if a == b => german(a),
        (Some(a), Some(b)) => format!("{} bis {}", german(a), german(b)),
        _ => String::new(),
    }
}

/// Net and tax per rate. Nothing to say if everything is exempt.
fn sums(totals: &Totals) -> Vec<SumRow> {
    if totals.groups.iter().all(|g| g.percent == 0) {
        return Vec::new();
    }
    let row = |label: String, amount: Cents| SumRow {
        label,
        amount: amount.to_string(),
    };
    totals
        .groups
        .iter()
        .flat_map(|g| {
            if g.percent == 0 {
                vec![row("Steuerfrei".into(), g.net)]
            } else {
                vec![
                    row(format!("Netto zu {} %", g.percent), g.net),
                    row(format!("Umsatzsteuer {} %", g.percent), g.tax),
                ]
            }
        })
        .collect()
}

fn exemption_notes(totals: &Totals) -> Vec<String> {
    let mixed = totals.groups.len() > 1;
    let two = two_reasons(&totals.groups.iter().map(|g| g.kind).collect::<Vec<_>>());
    totals
        .groups
        .iter()
        .filter_map(|g| Some((g.kind, g.kind.exemption_note()?)))
        .map(|(kind, note)| {
            if mixed {
                format!("Mit „{}“ bezeichnet: {note}", exempt_mark(kind, two))
            } else {
                note.to_owned()
            }
        })
        .collect()
}

pub(crate) fn write_new(dest: &Path, data: &[u8]) -> Result<(), AppError> {
    use std::io::Write;
    let mut file = std::fs::File::create_new(dest).map_err(|e| {
        invalid(if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!("{} existiert bereits", dest.display())
        } else {
            e.to_string()
        })
    })?;
    file.write_all(data).map_err(|e| invalid(e.to_string()))
}

impl Session {
    // --- Settings ----------------------------------------------------------

    pub fn billing_settings(&self) -> Result<BillingSettings, AppError> {
        self.require(Permission::RecordServices)?;
        Ok(BillingSettings::from_values(self.store.details(&KEYS)?))
    }

    /// Other bank details only [with the password](Self::with_password), the
    /// first ones too (threat T30).
    pub fn set_billing_settings(&mut self, settings: &BillingSettings) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let settings = settings.checked()?;
        let old = self.billing_settings()?;
        if (&old.iban, &old.bic, &old.bank) != (&settings.iban, &settings.bic, &settings.bank) {
            self.require_password()?;
        }
        let values = settings.values();
        let pairs: Vec<(&str, &str)> = KEYS
            .into_iter()
            .zip(values.iter().map(String::as_str))
            .collect();
        let me = self.me();
        Ok(self.store.set_details(me, &pairs)?)
    }

    /// What has to be filled in before the first invoice (REQ-INV-1).
    pub fn missing_for_invoices(&self) -> Result<Vec<&'static str>, AppError> {
        let p = self.store.practice()?;
        Ok([
            ("Name der Praxis", p.name.trim().is_empty()),
            ("Anschrift", p.address.trim().is_empty()),
            ("Steuernummer", p.tax_number.trim().is_empty()),
        ]
        .into_iter()
        .filter_map(|(label, missing)| missing.then_some(label))
        .collect())
    }

    pub fn next_invoice_number(&self) -> Result<InvoiceNumber, AppError> {
        self.require(Permission::Billing)?;
        Ok(self.store.next_invoice_number(today().year())?)
    }

    /// Lets the numbers of this year go on from `no`, never back; see
    /// [`openprax_store::Store::set_next_invoice_number`]. Inhaber only.
    pub fn set_next_invoice_number(&mut self, no: u32, reason: &str) -> Result<(), AppError> {
        self.require(Permission::ManagePractice)?;
        let next = InvoiceNumber {
            year: today().year(),
            no,
        };
        let me = self.me();
        Ok(self.store.set_next_invoice_number(me, next, reason)?)
    }

    /// What to think of before the next invoice gets its number and date, both
    /// of which are final.
    pub fn number_hints(&self) -> Result<Vec<String>, AppError> {
        self.require(Permission::Billing)?;
        let mut hints = Vec::new();
        if let Some(at) = self.store.numbers_doubtful_since_restore()? {
            let day = at.to_zoned(jiff::tz::TimeZone::system()).date();
            hints.push(format!(
                "Diese Praxis wurde am {} aus einer Sicherung wiederhergestellt. Rechnungen, die \
                 nach dieser Sicherung verschickt wurden, fehlen hier, und ihre Nummern würden \
                 noch einmal vergeben. Gab es solche Rechnungen, setzt die Inhaberin oder der \
                 Inhaber die nächste Nummer unter „Rechnungen“, „Angaben“ höher.",
                german(day)
            ));
        }
        let now = today();
        if let Some(last) = self.store.last_invoice_day()?
            && last.checked_add(LONG_AGO.days()).is_ok_and(|d| d < now)
        {
            hints.push(format!(
                "Die letzte Rechnung ist vom {}, heute ist laut Rechner der {}. Bitte prüfen, ob \
                 das stimmt: Das Rechnungsdatum lässt sich später nicht ändern.",
                german(last),
                german(now)
            ));
        }
        Ok(hints)
    }

    pub(crate) fn letterhead(&self, s: &BillingSettings) -> Result<LetterHead, AppError> {
        let p = self.store.practice()?;
        let d = self.store.practice_details()?;
        Ok(LetterHead {
            name: p.name,
            owner: p.owner,
            profession: s.profession.clone(),
            address: p.address,
            phone: d.phone,
            email: d.email,
            tax_number: p.tax_number,
            iban: s.iban.clone(),
            bic: s.bic.clone(),
            bank: s.bank.clone(),
        })
    }

    // --- Price list --------------------------------------------------------

    pub fn services(&self, with_inactive: bool) -> Result<Vec<Service>, AppError> {
        self.require(Permission::RecordServices)?;
        Ok(self.store.services(with_inactive)?)
    }

    pub fn save_service(
        &mut self,
        id: Option<&str>,
        data: &ServiceData,
    ) -> Result<Service, AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.save_service(me, id, data)?)
    }

    pub fn fee_list(&self, list: &FeeList) -> Result<Vec<FeeItem>, AppError> {
        self.require(Permission::RecordServices)?;
        Ok(match list {
            FeeList::Beihilfe => beihilfe::list(),
            FeeList::Imported(id) => self.store.fee_list_items(id)?,
        })
    }

    /// The lists the practice has read in, ordered by name.
    pub fn fee_lists(&self) -> Result<Vec<FeeListInfo>, AppError> {
        self.require(Permission::RecordServices)?;
        Ok(self.store.fee_lists()?)
    }

    /// The imported list that has this name, in whatever case.
    pub fn fee_list_named(&self, name: &str) -> Result<Option<FeeListInfo>, AppError> {
        self.require(Permission::RecordServices)?;
        Ok(self.store.fee_list_named(name)?)
    }

    /// Reads a CSV file in as a new list with this name; returns its length.
    pub fn import_fee_list(&mut self, name: &str, file: &[u8]) -> Result<usize, AppError> {
        self.require(Permission::Billing)?;
        if self.store.fee_lists()?.len() >= MAX_FEE_LISTS {
            return Err(invalid(format!(
                "Es sind höchstens {MAX_FEE_LISTS} Verzeichnisse möglich. Bitte zuerst eines löschen."
            )));
        }
        let items = parse_fee_list(file).map_err(invalid)?;
        let me = self.me();
        self.store.add_fee_list(me, name, &items)?;
        Ok(items.len())
    }

    /// Replaces the content of a list with a CSV file; returns its length.
    pub fn replace_fee_list(&mut self, id: &str, file: &[u8]) -> Result<usize, AppError> {
        self.require(Permission::Billing)?;
        let items = parse_fee_list(file).map_err(invalid)?;
        let me = self.me();
        self.store.replace_fee_list(me, id, &items)?;
        Ok(items.len())
    }

    pub fn rename_fee_list(&mut self, id: &str, name: &str) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.rename_fee_list(me, id, name)?)
    }

    pub fn delete_fee_list(&mut self, id: &str) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.delete_fee_list(me, id)?)
    }

    /// Lists in which the highest amount for this number is below the fee
    /// (REQ-INV-5). Not an error: the practice sets its own fees. A service
    /// taken from a list (`source`) is only compared with that one: the other
    /// lists are about other insurances.
    pub fn fee_hints(
        &self,
        source: Option<&FeeList>,
        number: &str,
        fee: Cents,
    ) -> Result<Vec<String>, AppError> {
        self.require(Permission::RecordServices)?;
        if number.is_empty() {
            return Ok(Vec::new());
        }
        let mut over = Vec::new();
        let wanted = |list: &FeeList| source.is_none_or(|s| s == list);
        if wanted(&FeeList::Beihilfe) {
            let max = beihilfe::list()
                .into_iter()
                .filter(|i| i.number == number)
                .filter_map(|i| i.max.or(i.min))
                .max();
            if let Some(max) = max.filter(|max| fee > *max) {
                over.push(format!(
                    "Über dem Höchstbetrag der Beihilfe des Bundes ({max})."
                ));
            }
        }
        for list in self.store.fee_list_maxima(number)? {
            if fee > list.max && wanted(&FeeList::Imported(list.id)) {
                over.push(format!(
                    "Über dem Höchstbetrag in „{}“ ({}).",
                    list.name, list.max
                ));
            }
        }
        let more = over.len().saturating_sub(HINTED_LISTS);
        over.truncate(HINTED_LISTS);
        match more {
            0 => {}
            1 => over.push("Auch in einem weiteren Verzeichnis darüber.".into()),
            n => over.push(format!("Auch in {n} weiteren Verzeichnissen darüber.")),
        }
        Ok(over)
    }

    // --- Services on the card ----------------------------------------------

    /// Services recorded for a patient, newest first, without those taken
    /// back.
    pub fn performed_services(
        &self,
        patient: PatientId,
    ) -> Result<Vec<PerformedService>, AppError> {
        self.require(Permission::RecordServices)?;
        self.check_readable(patient)?;
        let mut list = self.store.performed_services(patient)?;
        list.retain(|p| !p.withdrawn);
        Ok(list)
    }

    pub fn record_services(
        &mut self,
        patient: PatientId,
        services: &[PerformedData],
    ) -> Result<(), AppError> {
        self.require(Permission::RecordServices)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        self.store.record_services(me, patient, services)?;
        Ok(())
    }

    /// Records services and remembers the list the prices were looked up in
    /// (`None`: the price list), to propose it the next time.
    pub fn record_services_from(
        &mut self,
        patient: PatientId,
        services: &[PerformedData],
        list: Option<&FeeList>,
    ) -> Result<(), AppError> {
        self.record_services(patient, services)?;
        // The services are recorded: an error here must not look as if they
        // were not, or somebody records them twice.
        if let Err(e) = self.store.remember_fee_list(patient, list) {
            tracing::warn!(error = %e, "Verzeichnis nicht gemerkt");
        }
        Ok(())
    }

    /// The list of fees to propose for a patient; `None` is the price list.
    pub fn proposed_fee_list(&self, patient: PatientId) -> Result<Option<FeeList>, AppError> {
        self.require(Permission::RecordServices)?;
        // Its name may tell the insurer.
        self.check_readable(patient)?;
        Ok(self.store.proposed_fee_list(patient)?)
    }

    /// Corrects a recorded service, or takes it back.
    pub fn change_service(
        &mut self,
        id: &str,
        data: &PerformedData,
        withdrawn: bool,
    ) -> Result<(), AppError> {
        self.require(Permission::RecordServices)?;
        let old = self
            .store
            .performed_service(id)?
            .ok_or(AppError::NotFound)?;
        self.check_not_blocked(old.patient_id)?;
        let me = self.me();
        Ok(self
            .store
            .change_performed_service(me, id, data, withdrawn)?)
    }

    /// The services of the last day with any before `day`, to repeat them.
    /// What is still in the price list gets the current fee.
    pub fn services_of_last_visit(
        &self,
        patient: PatientId,
        day: Date,
    ) -> Result<Vec<PerformedData>, AppError> {
        // A sale has a batch, which nobody can repeat without looking.
        let mut recorded = self.performed_services(patient)?;
        recorded.retain(|p| p.sold_batch.is_none());
        let Some(visit) = recorded
            .iter()
            .map(|p| p.data.day)
            .filter(|d| *d < day)
            .max()
        else {
            return Ok(Vec::new());
        };
        let prices = self.store.services(false)?;
        Ok(recorded
            .into_iter()
            .map(|p| p.data)
            .filter(|d| d.day == visit)
            .map(|d| {
                let price = prices
                    .iter()
                    .find(|s| Some(&s.id) == d.service_id.as_ref())
                    .map(|s| &s.data);
                PerformedData {
                    day,
                    fee: price.map_or(d.fee, |s| s.fee),
                    vat: price.map_or(d.vat, |s| s.vat),
                    ..d
                }
            })
            .collect())
    }

    // --- Writing invoices --------------------------------------------------

    /// The name of a patient, for the page an invoice is written on.
    pub fn patient_name(&self, patient: PatientId) -> Result<String, AppError> {
        self.require(Permission::ReadMasterData)?;
        self.check_readable(patient)?;
        let record = self.store.patient(patient)?.ok_or(AppError::NotFound)?;
        Ok(record.data.display_name())
    }

    /// Patients with services that are not on an invoice yet.
    pub fn unbilled(&self) -> Result<Vec<Unbilled>, AppError> {
        self.require(Permission::Billing)?;
        Ok(self.store.unbilled()?)
    }

    /// A draft saved earlier, or a new one with everything not billed yet. It
    /// shows what was done for the patient, so it is logged.
    pub fn invoice_proposal(&mut self, patient: PatientId) -> Result<InvoiceProposal, AppError> {
        let proposal = self.proposal(patient)?;
        let me = self.me();
        self.store
            .log_access(me, Some(&patient.to_string()), "invoice_write")?;
        Ok(proposal)
    }

    fn proposal(&self, patient: PatientId) -> Result<InvoiceProposal, AppError> {
        self.require(Permission::Billing)?;
        self.check_not_blocked(patient)?;
        let data = self.store.patient(patient)?.ok_or(AppError::NotFound)?.data;
        let settings = self.billing_settings()?;
        let mut services = self.performed_services(patient)?;
        services.retain(|p| p.invoice.is_none());
        services.sort_by_key(|p| p.data.day); // stable: order of entry within a day

        let mut diagnoses: Vec<String> = Vec::new();
        let mut confirmed = Vec::new();
        if self.user().role.allows(Permission::ReadClinical) {
            for (entry, items) in self.store.diagnosis_entries(patient)? {
                let texts: Vec<(String, bool)> = if items.is_empty() {
                    entry
                        .body
                        .lines()
                        .map(|l| (l.trim().to_owned(), true))
                        .collect()
                } else {
                    items
                        .iter()
                        .map(|d| {
                            let sure =
                                !matches!(d.certainty, Certainty::Verdacht | Certainty::Ausschluss);
                            (d.render(), sure)
                        })
                        .collect()
                };
                for (text, sure) in texts {
                    if text.is_empty() || diagnoses.contains(&text) {
                        continue;
                    }
                    if sure {
                        confirmed.push(text.clone());
                    }
                    diagnoses.push(text);
                }
            }
        }

        let saved: Option<InvoiceDraft> = self
            .store
            .invoice_draft(patient)?
            .and_then(|json| serde_json::from_str(&json).ok());
        let resumed = saved.is_some();
        let draft = if let Some(mut draft) = saved {
            draft
                .services
                .retain(|id| services.iter().any(|p| p.id == *id));
            draft
        } else {
            // Insurers need a diagnosis; someone who pays alone does not have
            // to find it on the invoice.
            let insured = data.insurance_kind != InsuranceKind::Selbstzahler;
            InvoiceDraft {
                recipient: address_of(&data),
                services: services.iter().map(|p| p.id.clone()).collect(),
                diagnoses: if insured { confirmed } else { Vec::new() },
                payment_days: settings.payment_days,
                intro: settings.intro.clone(),
                closing: settings.closing.clone(),
            }
        };

        let mut hints = self.number_hints()?;
        if data.birth_date.is_none() {
            hints.push(
                "In den Stammdaten fehlt das Geburtsdatum. Es steht dann nicht auf der Rechnung; \
                 Versicherungen und Beihilfestellen fragen oft danach."
                    .into(),
            );
        }
        if data.birth_date.is_some_and(|b| is_minor(b, today())) {
            hints.push(
                "Die behandelte Person ist minderjährig. Bitte als Empfänger die Eltern oder \
                 andere Sorgeberechtigte eintragen."
                    .into(),
            );
        }
        if data.street.is_empty() || data.postcode.is_empty() || data.city.is_empty() {
            hints.push("In den Stammdaten fehlt die vollständige Anschrift.".into());
        }
        if settings.iban.is_empty() {
            hints.push(
                "In den Einstellungen fehlt die IBAN: Die Rechnung nennt kein Konto und enthält \
                 keinen QR-Code für die Überweisung."
                    .into(),
            );
        }
        let iban_warning = match self.store.last_invoice()? {
            Some((id, number)) => self.iban_warning(&settings, &id, number)?,
            None => String::new(),
        };
        Ok(InvoiceProposal {
            draft,
            resumed,
            services,
            diagnoses,
            hints,
            iban_warning,
        })
    }

    /// Whoever changes the bank account unnoticed gets the money of every
    /// invoice from then on (threat model T30). So the first document with
    /// another account than before says so, with the name and the time.
    fn iban_warning(
        &self,
        settings: &BillingSettings,
        invoice: &str,
        number: InvoiceNumber,
    ) -> Result<String, AppError> {
        let old: InvoiceDoc = serde_json::from_str(&self.store.invoice_content(invoice)?)
            .map_err(|e| invalid(format!("Rechnung {number}: {e}")))?;
        let old = old.practice.iban;
        if old.is_empty() || old == settings.iban {
            return Ok(String::new());
        }
        let changed = self
            .store
            .detail_changed("iban")?
            .map(|(at, name)| {
                format!(
                    ", geändert am {} von {name}",
                    crate::export::local(&at, "%d.%m.%Y um %H:%M Uhr")
                )
            })
            .unwrap_or_default();
        let new = if settings.iban.is_empty() {
            "keine"
        } else {
            &settings.iban
        };
        Ok(format!(
            "Achtung, andere Bankverbindung als auf Rechnung {number}: jetzt {new}, vorher \
             {old}{changed}. Bitte prüfen, ob das stimmt."
        ))
    }

    pub fn save_invoice_draft(
        &mut self,
        patient: PatientId,
        draft: &InvoiceDraft,
    ) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        self.check_not_blocked(patient)?;
        let json = serde_json::to_string(draft).expect("plain data");
        let me = self.me();
        Ok(self.store.save_invoice_draft(me, patient, &json)?)
    }

    pub fn delete_invoice_draft(&mut self, patient: PatientId) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.delete_invoice_draft(me, patient)?)
    }

    fn draft_lines(
        &self,
        patient: PatientId,
        draft: &InvoiceDraft,
        settings: &BillingSettings,
    ) -> Result<Vec<InvoiceLine>, AppError> {
        let mut lines = draft
            .services
            .iter()
            .map(|id| {
                let p = self
                    .store
                    .performed_service(id)?
                    .filter(|p| p.patient_id == patient && !p.withdrawn)
                    .ok_or_else(|| {
                        invalid("Eine Leistung wurde inzwischen gelöscht. Bitte den Entwurf neu öffnen.")
                    })?;
                let vat = p
                    .data
                    .vat
                    .for_practice(settings.is_small_business(p.data.day));
                Ok(InvoiceLine {
                    percent: vat.percent(p.data.day),
                    performed_id: p.id,
                    day: p.data.day,
                    number: p.data.number,
                    title: p.data.title,
                    by_analogy: p.data.by_analogy,
                    quantity: p.data.quantity,
                    fee: p.data.fee,
                    vat,
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?;
        lines.sort_by_key(|l| l.day);
        Ok(lines)
    }

    /// Everything on the page except the number.
    fn invoice_doc(
        &self,
        patient: PatientId,
        draft: &InvoiceDraft,
    ) -> Result<(InvoiceDoc, NewInvoice, Totals), AppError> {
        let missing = self.missing_for_invoices()?;
        if !missing.is_empty() {
            return Err(invalid(format!(
                "Für Rechnungen fehlt noch: {}. Bitte in den Einstellungen ergänzen.",
                missing.join(", ")
            )));
        }
        let data = self.store.patient(patient)?.ok_or(AppError::NotFound)?.data;
        let settings = self.billing_settings()?;
        let lines = self.draft_lines(patient, draft, &settings)?;
        if lines.is_empty() {
            return Err(invalid("Bitte mindestens eine Leistung auswählen."));
        }
        let recipient = recipient_lines(&draft.recipient);
        if recipient.is_empty() {
            return Err(invalid("Bitte den Empfänger der Rechnung angeben."));
        }
        if recipient.len() > 6 {
            return Err(invalid(
                "Der Empfänger hat mehr als 6 Zeilen und passt nicht in das Briefumschlagfenster.",
            ));
        }
        if !(1..=90).contains(&draft.payment_days) {
            return Err(invalid(
                "Die Zahlungsfrist muss zwischen 1 und 90 Tagen liegen.",
            ));
        }
        let totals =
            line_totals(&lines).ok_or_else(|| invalid("Der Rechnungsbetrag ist zu groß."))?;
        let issued_on = today();
        let due_on = issued_on
            .checked_add(i32::from(draft.payment_days).days())
            .map_err(|e| invalid(e.to_string()))?;
        let doc = InvoiceDoc {
            practice: self.letterhead(&settings)?,
            date: german(issued_on),
            period: period(&lines),
            recipient: recipient.clone(),
            patient: patient_line(&data),
            diagnoses: draft.diagnoses.clone(),
            intro: draft.intro.trim().to_owned(),
            lines: invoice_rows(&lines),
            groups: totals
                .groups
                .iter()
                .map(|g| format!("{}:{}", g.kind.code(), g.percent))
                .collect(),
            sums: sums(&totals),
            total_label: "Rechnungsbetrag".into(),
            total: totals.gross.to_string(),
            notes: exemption_notes(&totals),
            default_notice: DEFAULT_NOTICE.into(),
            closing: draft.closing.trim().to_owned(),
            ..InvoiceDoc::default()
        };
        let new = NewInvoice {
            patient,
            issued_on,
            due_on,
            recipient: recipient[0].clone(),
            lines,
        };
        Ok((doc, new, totals))
    }

    /// Checks the draft and prepares the preview.
    pub fn preview_invoice(
        &self,
        patient: PatientId,
        draft: &InvoiceDraft,
    ) -> Result<InvoicePreview, AppError> {
        self.require(Permission::Billing)?;
        self.check_not_blocked(patient)?;
        let (mut doc, new, totals) = self.invoice_doc(patient, draft)?;
        finish(&mut doc, None, &new, &totals);
        Ok(InvoicePreview {
            doc,
            total: totals.gross,
        })
    }

    /// Issues the invoice. From now on it cannot be changed, only cancelled.
    pub fn issue_invoice(
        &mut self,
        patient: PatientId,
        draft: &InvoiceDraft,
    ) -> Result<Invoice, AppError> {
        self.require(Permission::Billing)?;
        self.check_not_blocked(patient)?;
        let (mut doc, new, _) = self.invoice_doc(patient, draft)?;
        let me = self.me();
        Ok(self.store.issue_invoice(me, &new, |number, totals| {
            finish(&mut doc, Some(number), &new, totals);
            render(&doc)
        })?)
    }

    /// `count` invoices over the last ten years, nearly all of them paid: the
    /// large dataset of the benchmarks. Not in any release. The PDFs are
    /// copies of one real invoice, `pdfs` different ones.
    #[cfg(feature = "demo")]
    pub fn demo_invoices(
        &mut self,
        patients: &[PatientId],
        count: usize,
        pdfs: usize,
    ) -> Result<(), AppError> {
        use openprax_domain::billing::PaymentWay;
        use openprax_store::invoices::PastInvoice;

        const DAYS: usize = 3_650;
        const SERVICES: [(&str, &str, i64); 3] = [
            ("21.1", "Akupunktur einschließlich Pulsdiagnose", 5_200),
            ("5", "Beratung, auch mittels Fernsprecher", 2_050),
            ("20.1", "Atemtherapeutische Behandlung", 3_800),
        ];
        let template = self.demo_invoice(patients[0], 3_651, Cents(5_200))?;
        let template = self.store.invoice(&template)?.ok_or(AppError::NotFound)?;
        let content = self.store.invoice_content(&template.id)?;
        let pdf = self.store.get_blob(&template.pdf)?;
        let names = patients
            .iter()
            .map(|p| self.patient_name(*p))
            .collect::<Result<Vec<_>, _>>()?;
        let ago = |days: usize| {
            let days = i64::try_from(days).expect("a few years");
            today().checked_sub(days.days()).expect("in range")
        };
        let me = self.me();
        let mut batch = Vec::with_capacity(5_000);
        for i in 0..count {
            // The first patient comes every other week, the others now and then.
            let p = if i % 400 == 0 { 0 } else { i % patients.len() };
            let days = DAYS - i * DAYS / count;
            let lines: Vec<_> = SERVICES
                .iter()
                .take(1 + i % SERVICES.len())
                .map(|(number, title, fee)| InvoiceLine {
                    performed_id: String::new(),
                    day: ago(days),
                    number: (*number).into(),
                    title: (*title).into(),
                    by_analogy: false,
                    quantity: 1,
                    fee: Cents(*fee),
                    vat: VatKind::Healing,
                    percent: 0,
                })
                .collect();
            let gross = lines.iter().fold(Cents::ZERO, |sum, l| sum + l.fee);
            let payment = (days > 45 && i % 997 != 0).then(|| NewPayment {
                day: ago(days - 14),
                amount: if i % 1_999 == 0 { Cents(1_000) } else { gross },
                way: PaymentWay::Transfer,
                reference: format!("Rechnung vom {}", german(ago(days))),
                bank_key: format!("demo-{i}"),
            });
            let mut pdf = pdf.clone();
            pdf.extend_from_slice(format!("\n% {}\n", i % pdfs).as_bytes());
            batch.push(PastInvoice {
                invoice: NewInvoice {
                    patient: patients[p],
                    issued_on: ago(days),
                    due_on: ago(days)
                        .checked_add(14.days())
                        .map_err(|e| invalid(e.to_string()))?,
                    recipient: names[p].clone(),
                    lines,
                },
                document: Rendered {
                    content: content.clone(),
                    pdf,
                },
                payment,
            });
            if batch.len() == batch.capacity() || i + 1 == count {
                self.store.issue_past_invoices(me, &batch)?;
                batch.clear();
            }
        }
        Ok(())
    }

    /// An invoice from `days` ago with one service, for the tests and the
    /// demo. Not in any release: an invoice is always dated today.
    #[cfg(any(test, feature = "demo"))]
    pub fn demo_invoice(
        &mut self,
        patient: PatientId,
        days: i64,
        fee: Cents,
    ) -> Result<String, AppError> {
        let day = today()
            .checked_sub(days.days())
            .map_err(|e| invalid(e.to_string()))?;
        self.record_services(
            patient,
            &[PerformedData {
                day,
                service_id: None,
                number: "21.1".into(),
                title: "Akupunktur".into(),
                by_analogy: false,
                quantity: 1,
                fee,
                vat: openprax_domain::billing::VatKind::Healing,
            }],
        )?;
        let mut draft = self.proposal(patient)?.draft;
        let services = self.performed_services(patient)?;
        draft.services.retain(|id| {
            services
                .iter()
                .any(|s| s.id == *id && s.data.day == day && s.data.fee == fee)
        });
        let (mut doc, mut new, _) = self.invoice_doc(patient, &draft)?;
        new.issued_on = day;
        new.due_on = day
            .checked_add(14.days())
            .map_err(|e| invalid(e.to_string()))?;
        doc.date = german(new.issued_on);
        let me = self.me();
        Ok(self
            .store
            .issue_invoice(me, &new, |number, totals| {
                finish(&mut doc, Some(number), &new, totals);
                render(&doc)
            })?
            .id)
    }

    /// Cancels an invoice with a document of its own (Storno). The services
    /// are free again; with `again`, a new draft like the old invoice is
    /// prepared.
    pub fn cancel_invoice(&mut self, id: &str, again: bool) -> Result<Invoice, AppError> {
        self.require(Permission::Billing)?;
        let old = self.store.invoice(id)?.ok_or(AppError::NotFound)?;
        let mut doc: InvoiceDoc = serde_json::from_str(&self.store.invoice_content(id)?)
            .map_err(|e| invalid(format!("Rechnung {}: {e}", old.number)))?;
        let settings = self.billing_settings()?;
        let draft = InvoiceDraft {
            recipient: doc.recipient.join("\n"),
            services: self
                .store
                .invoice_lines(id)?
                .into_iter()
                .map(|l| l.performed_id)
                .collect(),
            diagnoses: doc.diagnoses.clone(),
            payment_days: settings.payment_days,
            intro: doc.intro.clone(),
            closing: doc.closing.clone(),
        };
        doc.practice = self.letterhead(&settings)?;
        let day = today();
        let me = self.me();
        let cancellation =
            self.store
                .cancel_invoice(me, id, day, |number, old, lines, totals| {
                    doc.title = format!("Stornorechnung {number}");
                    doc.number = number.to_string();
                    doc.date = german(day);
                    doc.cancels = format!("Rechnung {} vom {}", old.number, german(old.issued_on));
                    doc.lines = invoice_rows(lines);
                    doc.sums = sums(totals);
                    doc.total_label = "Stornobetrag".into();
                    doc.total = totals.gross.to_string();
                    doc.intro.clear();
                    doc.pay_text.clear();
                    doc.default_notice.clear();
                    doc.closing.clear();
                    doc.payment_code.clear();
                    render(&doc)
                })?;
        if again && !self.store.is_blocked(old.patient_id)? {
            self.add_to_draft(old.patient_id, draft)?;
        }
        Ok(cancellation)
    }

    /// Saves a draft; one already begun for this patient only gets the
    /// services added.
    fn add_to_draft(&mut self, patient: PatientId, new: InvoiceDraft) -> Result<(), AppError> {
        let begun: Option<InvoiceDraft> = self
            .store
            .invoice_draft(patient)?
            .and_then(|json| serde_json::from_str(&json).ok());
        let draft = if let Some(mut draft) = begun {
            for id in new.services {
                if !draft.services.contains(&id) {
                    draft.services.push(id);
                }
            }
            draft
        } else {
            new
        };
        self.save_invoice_draft(patient, &draft)
    }

    // --- Reading invoices --------------------------------------------------

    pub fn invoices(&self, filter: &InvoiceFilter) -> Result<Vec<Invoice>, AppError> {
        self.require(Permission::Billing)?;
        Ok(self.store.invoices(filter)?)
    }

    /// The years with invoices, newest first.
    pub fn invoice_years(&self) -> Result<Vec<i16>, AppError> {
        self.require(Permission::Billing)?;
        Ok(self.store.invoice_years()?)
    }

    pub fn invoice(&self, id: &str) -> Result<InvoiceView, AppError> {
        self.require(Permission::Billing)?;
        Ok(InvoiceView {
            invoice: self.store.invoice(id)?.ok_or(AppError::NotFound)?,
            lines: self.store.invoice_lines(id)?,
            payments: self.store.payments(id)?,
            reminders: self.store.reminders(id)?,
        })
    }

    /// A stored document, exactly as it was issued. It may name diagnoses, so
    /// reading it is logged.
    fn issued_document(
        &mut self,
        invoice: &Invoice,
        pdf: &ContentHash,
        action: &str,
    ) -> Result<Vec<u8>, AppError> {
        let data = self.store.get_blob(pdf)?;
        let me = self.me();
        self.store.log_access(
            me,
            Some(&invoice.patient_id.to_string()),
            &format!("{action}: {}", invoice.number),
        )?;
        Ok(data)
    }

    pub fn invoice_document(&mut self, id: &str) -> Result<Vec<u8>, AppError> {
        self.require(Permission::Billing)?;
        let i = self.store.invoice(id)?.ok_or(AppError::NotFound)?;
        let pdf = i.pdf.clone();
        self.issued_document(&i, &pdf, "invoice_open")
    }

    pub fn save_invoice_document(&mut self, id: &str, dest: &Path) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let i = self.store.invoice(id)?.ok_or(AppError::NotFound)?;
        let pdf = i.pdf.clone();
        let data = self.issued_document(&i, &pdf, "invoice_export")?;
        write_new(dest, &data)
    }

    pub fn reminder_document(&mut self, invoice: &str, level: u8) -> Result<Vec<u8>, AppError> {
        self.issued_reminder(invoice, level, "reminder_open")
    }

    pub fn save_reminder_document(
        &mut self,
        invoice: &str,
        level: u8,
        dest: &Path,
    ) -> Result<(), AppError> {
        let data = self.issued_reminder(invoice, level, "reminder_export")?;
        write_new(dest, &data)
    }

    fn issued_reminder(
        &mut self,
        invoice: &str,
        level: u8,
        action: &str,
    ) -> Result<Vec<u8>, AppError> {
        self.require(Permission::Billing)?;
        let i = self.store.invoice(invoice)?.ok_or(AppError::NotFound)?;
        let r = self
            .store
            .reminders(invoice)?
            .into_iter()
            .find(|r| r.level == level)
            .ok_or(AppError::NotFound)?;
        self.issued_document(&i, &r.pdf, action)
    }

    // --- Payments ----------------------------------------------------------

    pub fn add_payment(&mut self, invoice: &str, payment: &NewPayment) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        self.store.add_payment(me, invoice, payment)?;
        Ok(())
    }

    pub fn reverse_payment(&mut self, payment: &str) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.reverse_payment(me, payment)?)
    }

    pub fn move_payment(&mut self, payment: &str, to_invoice: &str) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.move_payment(me, payment, to_invoice)?)
    }

    pub fn set_closing(
        &mut self,
        invoice: &str,
        closing: Option<&Closing>,
    ) -> Result<(), AppError> {
        self.require(Permission::Billing)?;
        let me = self.me();
        Ok(self.store.set_closing(me, invoice, closing)?)
    }

    // --- Reminders ---------------------------------------------------------

    /// The next reminder for an invoice with the usual values.
    pub fn reminder_proposal(&self, invoice: &str) -> Result<ReminderProposal, AppError> {
        let v = self.invoice(invoice)?;
        let i = &v.invoice;
        let day = today();
        if !i.is_open(day) {
            return Err(invalid("Auf dieser Rechnung ist nichts mehr offen."));
        }
        if i.due() >= day {
            return Err(invalid(format!(
                "Die Rechnung ist erst am {} fällig.",
                german(i.due())
            )));
        }
        let settings = self.billing_settings()?;
        let level = i.reminder.map_or(1, |(level, _)| level + 1);
        // In default at the latest 30 days after the invoice was due and had
        // arrived (§ 286 Abs. 3 BGB). An earlier reminder may have done it
        // sooner; openPrax claims only what is certain.
        let since = i
            .due_on
            .checked_add(30.days())
            .map_err(|e| invalid(e.to_string()))?;
        let owed = |on: Date| {
            let paid = v
                .payments
                .iter()
                .filter(|p| p.day <= on)
                .fold(Cents::ZERO, |sum, p| sum + p.amount);
            i.gross - paid
        };
        Ok(ReminderProposal {
            level,
            due_on: day
                .checked_add(i32::from(settings.reminder_days).days())
                .map_err(|e| invalid(e.to_string()))?,
            fee: if level == 1 {
                Cents::ZERO
            } else {
                settings.reminder_fee
            },
            interest: default_interest(since, day, owed),
            iban_warning: self.iban_warning(&settings, &i.id, i.number)?,
        })
    }

    fn reminder_doc(
        &self,
        i: &Invoice,
        new: &NewReminder,
        level: u8,
    ) -> Result<ReminderDoc, AppError> {
        let settings = self.billing_settings()?;
        let practice = self.letterhead(&settings)?;
        let old: InvoiceDoc = serde_json::from_str(&self.store.invoice_content(&i.id)?)
            .map_err(|e| invalid(format!("Rechnung {}: {e}", i.number)))?;
        let reminders = self.store.reminders(&i.id)?;
        let costs = reminders.iter().fold(new.fee, |sum, r| sum + r.fee);
        let total = i.open() + costs + new.interest;
        let mut sums = vec![SumRow {
            label: format!("Rechnung {} vom {}", i.number, german(i.issued_on)),
            amount: i.gross.to_string(),
        }];
        for (label, amount) in [
            ("Bezahlt", Cents::ZERO - i.paid),
            ("Mahnkosten (Papier und Porto)", costs),
            ("Verzugszinsen (§ 288 Abs. 1 BGB)", new.interest),
        ] {
            if amount != Cents::ZERO {
                sums.push(SumRow {
                    label: label.into(),
                    amount: amount.to_string(),
                });
            }
        }
        let issued = german(i.issued_on);
        let last = reminders.last().map(|r| german(r.issued_on));
        let last = last.unwrap_or_default();
        let (title, text) = match level {
            1 => (
                "Zahlungserinnerung",
                format!(
                    "sicher ist es Ihnen nur entgangen: Unsere Rechnung {} vom {issued} war am {} \
                     fällig und ist noch nicht vollständig bezahlt.",
                    i.number,
                    german(i.due_on)
                ),
            ),
            2 => (
                "Mahnung",
                format!(
                    "auf unsere Zahlungserinnerung vom {last} ist noch keine vollständige Zahlung \
                     eingegangen. Bitte gleichen Sie den offenen Betrag jetzt aus. Können Sie \
                     gerade nicht zahlen, sprechen Sie uns bitte an."
                ),
            ),
            _ => (
                "Letzte Mahnung",
                format!(
                    "trotz unserer Schreiben, zuletzt vom {last}, ist der Betrag noch offen. Geht \
                     er nicht bis zum {} ein, behalten wir uns vor, die Forderung gerichtlich \
                     geltend zu machen.",
                    german(new.due_on)
                ),
            ),
        };
        let reference = format!("Rechnung {}", i.number);
        Ok(ReminderDoc {
            title: format!("{title} zur Rechnung {}", i.number),
            date: german(new.issued_on),
            recipient: old.recipient,
            invoice_number: i.number.to_string(),
            text: vec!["Guten Tag,".into(), text],
            sums,
            total_label: "Offener Betrag".into(),
            total: total.to_string(),
            pay_text: pay_text(&practice, total, new.due_on, &reference),
            after: vec![
                "Haben Sie in den letzten Tagen schon gezahlt? Dann ist dieses Schreiben \
                 gegenstandslos."
                    .into(),
            ],
            payment_code: code(&practice, total, &reference),
            practice,
            draft: false,
        })
    }

    /// Issues the next reminder of an invoice and returns its level.
    pub fn remind(
        &mut self,
        invoice: &str,
        due_on: Date,
        fee: Cents,
        interest: Cents,
    ) -> Result<u8, AppError> {
        let proposal = self.reminder_proposal(invoice)?;
        if interest > proposal.interest.unwrap_or(Cents::ZERO) {
            return Err(invalid(
                "Die Verzugszinsen sind höher als der gesetzliche Betrag.",
            ));
        }
        if fee > Cents(500) {
            return Err(invalid(
                "Als Mahnkosten sind nur Papier, Druck und Porto erlaubt, also höchstens wenige Euro.",
            ));
        }
        let new = NewReminder {
            issued_on: today(),
            due_on,
            fee,
            interest,
        };
        let i = self.store.invoice(invoice)?.ok_or(AppError::NotFound)?;
        let doc = self.reminder_doc(&i, &new, proposal.level)?;
        let me = self.me();
        Ok(self.store.add_reminder(me, invoice, &new, |_, _| {
            Ok(Rendered {
                content: serde_json::to_string(&doc).map_err(in_store)?,
                pdf: reminder_pdf(&doc).map_err(in_store)?,
            })
        })?)
    }
}

fn code(p: &LetterHead, amount: Cents, reference: &str) -> String {
    p.iban
        .parse::<Iban>()
        .ok()
        .and_then(|iban| payment_code(&p.name, &iban, amount, reference))
        .unwrap_or_default()
}

fn pay_text(p: &LetterHead, amount: Cents, due: Date, reference: &str) -> String {
    let due = german(due);
    if amount <= Cents::ZERO {
        String::new()
    } else if p.iban.is_empty() {
        format!("Bitte zahlen Sie {amount} bis zum {due}.")
    } else {
        format!(
            "Bitte überweisen Sie {amount} bis zum {due} auf das Konto {} und geben Sie als \
             Verwendungszweck „{reference}“ an.",
            p.iban
        )
    }
}

/// Adds what depends on the number.
fn finish(doc: &mut InvoiceDoc, number: Option<InvoiceNumber>, new: &NewInvoice, totals: &Totals) {
    if let Some(n) = number {
        doc.number = n.to_string();
        doc.title = format!("Rechnung {n}");
    } else {
        doc.number = "folgt".into();
        doc.title = "Rechnung".into();
        doc.draft = true;
    }
    let reference = number.map_or_else(|| "Rechnung …".to_owned(), |n| format!("Rechnung {n}"));
    doc.pay_text = pay_text(&doc.practice, totals.gross, new.due_on, &reference);
    // Scanning a draft must not fill in a transfer.
    doc.payment_code = match code(&doc.practice, totals.gross, &reference) {
        c if c.is_empty() || !doc.draft => c,
        _ => "Entwurf - bitte nicht bezahlen".into(),
    };
}

fn render(doc: &InvoiceDoc) -> Result<Rendered, StoreError> {
    Ok(Rendered {
        content: serde_json::to_string(doc).map_err(in_store)?,
        pdf: invoice_pdf(doc).map_err(in_store)?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use openprax_crypto::KdfParams;
    use openprax_domain::Role;
    use openprax_domain::billing::{InvoiceState, PaymentWay};
    use openprax_domain::diagnosis::{Diagnosis, Laterality};
    use openprax_domain::entry::EntryKind;
    use openprax_store::{DataDir, PracticeInfo};
    use tempfile::TempDir;

    use super::*;
    use crate::{Fit, SetupRequest, setup_practice};

    pub(crate) const KDF: KdfParams = KdfParams::insecure_for_tests();
    const IBAN: &str = "DE89370400440532013000";

    fn practice() -> PracticeInfo {
        PracticeInfo {
            name: "Naturheilpraxis Sonnenblume".into(),
            owner: "Erika Musterfrau".into(),
            address: "Lindenstraße 1, 12345 Musterstadt".into(),
            tax_number: "12/345/67890".into(),
            permit_authority: String::new(),
        }
    }

    const OWNER_PASSWORD: &str = "ein-langes-passwort";

    /// With the password, as other bank details need it (T30).
    fn save_confirmed(s: &mut Session, settings: &BillingSettings) {
        s.with_password(OWNER_PASSWORD, |s| s.set_billing_settings(settings))
            .unwrap();
    }

    pub(crate) fn setup() -> (TempDir, DataDir, Session, PatientId) {
        let tmp = TempDir::new().unwrap();
        let dir = DataDir::new(tmp.path().join("p"));
        let req = SetupRequest {
            practice: practice(),
            owner_login: "erika".into(),
            owner_name: "Erika".into(),
            owner_password: OWNER_PASSWORD.into(),
        };
        let (mut s, _) = setup_practice(&dir, &req, KDF).unwrap();
        let mut data = MasterData::new("Müller", "Anna", jiff::civil::date(1980, 3, 12));
        data.street = "Rosenweg 12".into();
        data.postcode = "12345".into();
        data.city = "Musterstadt".into();
        data.insurance_kind = InsuranceKind::Privat;
        let patient = s.create_patient(&data).unwrap().id;
        let settings = BillingSettings {
            iban: IBAN.into(),
            profession: "Heilpraktikerin".into(),
            ..Default::default()
        };
        save_confirmed(&mut s, &settings);
        (tmp, dir, s, patient)
    }

    pub(crate) fn service(title: &str, fee: i64, vat: VatKind) -> PerformedData {
        PerformedData {
            day: today(),
            service_id: None,
            number: "21.1".into(),
            title: title.into(),
            by_analogy: false,
            quantity: 1,
            fee: Cents(fee),
            vat,
        }
    }

    /// Issues an invoice over what is not billed yet.
    pub(crate) fn issue(s: &mut Session, patient: PatientId) -> Invoice {
        let draft = s.invoice_proposal(patient).unwrap().draft;
        s.issue_invoice(patient, &draft).unwrap()
    }

    fn doc(s: &Session, id: &str) -> InvoiceDoc {
        serde_json::from_str(&s.store.invoice_content(id).unwrap()).unwrap()
    }

    #[test]
    fn settings_round_trip_and_checks() {
        let (_tmp, _dir, mut s, _) = setup();
        let settings = s.billing_settings().unwrap();
        assert_eq!(settings.iban, "DE89 3704 0044 0532 0130 00");
        assert_eq!(settings.payment_days, 14);
        assert!(!settings.intro.is_empty(), "the default");
        let changed = BillingSettings {
            small_business: true,
            intro: String::new(),
            closing: "Danke!\nErika".into(),
            bic: "cobadeffxxx".into(),
            reminder_fee: Cents(120),
            ..settings.clone()
        };
        save_confirmed(&mut s, &changed);
        let again = s.billing_settings().unwrap();
        assert_eq!(again.intro, "", "left empty on purpose");
        assert_eq!(again.bic, "COBADEFFXXX");
        assert_eq!(
            again,
            BillingSettings {
                bic: "COBADEFFXXX".into(),
                ..changed
            }
        );
        for wrong in [
            BillingSettings {
                iban: "DE89370400440532013001".into(),
                ..settings.clone()
            },
            BillingSettings {
                bic: "X".into(),
                ..settings.clone()
            },
            BillingSettings {
                payment_days: 0,
                ..settings.clone()
            },
            BillingSettings {
                reminder_fee: Cents(4000),
                ..settings
            },
        ] {
            assert!(s.set_billing_settings(&wrong).is_err(), "{wrong:?}");
        }
        assert_eq!(s.billing_settings().unwrap(), again, "nothing half saved");
    }

    #[test]
    fn e14_other_bank_details_need_the_password() {
        let (_tmp, _dir, mut s, _) = setup();
        let settings = s.billing_settings().unwrap();
        // Everything else is saved as before, and the same IBAN is the same
        // however it is typed.
        s.set_billing_settings(&BillingSettings {
            intro: "Guten Tag".into(),
            iban: IBAN.replace(' ', "").to_lowercase(),
            ..settings.clone()
        })
        .unwrap();
        let settings = BillingSettings {
            intro: "Guten Tag".into(),
            ..settings
        };
        assert_eq!(s.billing_settings().unwrap(), settings);

        let other = |iban: &str, bic: &str, bank: &str| BillingSettings {
            iban: iban.into(),
            bic: bic.into(),
            bank: bank.into(),
            intro: "Anders".into(),
            ..settings.clone()
        };
        let account = "GB82 WEST 1234 5698 7654 32";
        for changed in [
            other(account, "", ""),
            other("", "", ""),
            other(IBAN, "COBADEFFXXX", ""),
            other(IBAN, "", "Andere Bank"),
        ] {
            let refused = s.set_billing_settings(&changed);
            assert!(matches!(refused, Err(AppError::PasswordNeeded)));
            let wrong = s.with_password("falsches-passwort", |s| s.set_billing_settings(&changed));
            assert!(matches!(wrong, Err(AppError::WrongPassword)));
            assert_eq!(s.billing_settings().unwrap(), settings, "nothing is saved");
        }
        save_confirmed(&mut s, &other("", "", ""));
        let first = s.set_billing_settings(&other(account, "", ""));
        assert!(
            matches!(first, Err(AppError::PasswordNeeded)),
            "also the first"
        );
        save_confirmed(&mut s, &other(account, "", ""));
        assert_eq!(s.billing_settings().unwrap().iban, account);
    }

    /// Threat model T30: a bank account changed behind the practice's back
    /// shows on the next document, not when the money is missing.
    #[test]
    fn another_bank_account_is_pointed_out_once() {
        let (_tmp, _dir, mut s, patient) = setup();
        let warning = |s: &mut Session| s.invoice_proposal(patient).unwrap().iban_warning;
        assert_eq!(warning(&mut s), "", "nothing to compare with");
        let old = old_invoice(&mut s, patient, 60, 5200);
        assert_eq!(warning(&mut s), "", "still the same");

        let mut settings = s.billing_settings().unwrap();
        settings.iban = "GB82 WEST 1234 5698 7654 32".into();
        save_confirmed(&mut s, &settings);
        let text = warning(&mut s);
        assert!(text.contains("jetzt GB82 WEST"), "{text}");
        assert!(text.contains("vorher DE89 3704"), "{text}");
        assert!(text.contains("von Erika"), "{text}");
        assert_eq!(s.reminder_proposal(&old).unwrap().iban_warning, text);

        // After the first invoice with the new account it is the usual one.
        s.record_services(patient, &[service("Beratung", 2_600, VatKind::Healing)])
            .unwrap();
        let new = issue(&mut s, patient);
        assert_eq!(warning(&mut s), "");
        // A cancellation repeats the old account and changes nothing.
        s.cancel_invoice(&old, false).unwrap();
        assert_eq!(warning(&mut s), "");
        assert!(doc(&s, &new.id).practice.iban.starts_with("GB82"));
    }

    /// REQ-INV-1, REQ-INV-2: everything the law and insurers ask for.
    #[test]
    fn req_inv_1_an_invoice_has_all_required_fields() {
        let (_tmp, _dir, mut s, patient) = setup();
        s.add_diagnoses(
            patient,
            &[
                Diagnosis {
                    icd_code: Some("M54.5".into()),
                    icd_version: Some("2026".into()),
                    text: "Kreuzschmerz".into(),
                    certainty: Certainty::Gesichert,
                    laterality: Laterality::Keine,
                },
                Diagnosis {
                    icd_code: None,
                    icd_version: None,
                    text: "Migräne".into(),
                    certainty: Certainty::Verdacht,
                    laterality: Laterality::Keine,
                },
            ],
        )
        .unwrap();
        s.record_services(
            patient,
            &[
                service("Akupunktur", 2600, VatKind::Healing),
                PerformedData {
                    quantity: 2,
                    number: String::new(),
                    ..service("Tee", 535, VatKind::Reduced)
                },
            ],
        )
        .unwrap();
        let p = s.invoice_proposal(patient).unwrap();
        assert!(!p.resumed);
        assert_eq!(p.diagnoses.len(), 2);
        assert_eq!(
            p.draft.diagnoses,
            ["M54.5 G Kreuzschmerz"],
            "only sure ones"
        );
        assert_eq!(p.hints, [""; 0]);
        assert!(
            s.preview_invoice(patient, &p.draft)
                .unwrap()
                .pdf()
                .unwrap()
                .starts_with(b"%PDF")
        );
        assert_eq!(s.invoices(&InvoiceFilter::default()).unwrap(), []);

        let i = s.issue_invoice(patient, &p.draft).unwrap();
        let day = german(today());
        let d = doc(&s, &i.id);
        let number = i.number.to_string();
        assert_eq!(d.title, format!("Rechnung {number}"));
        assert_eq!(
            (d.number.as_str(), d.date.as_str(), d.period.as_str()),
            (number.as_str(), day.as_str(), day.as_str())
        );
        assert_eq!(
            d.recipient,
            ["Anna Müller", "Rosenweg 12", "12345 Musterstadt"]
        );
        assert_eq!(d.patient, "Anna Müller, geboren am 12.03.1980");
        assert_eq!(d.practice.tax_number, "12/345/67890");
        assert_eq!(d.practice.profession, "Heilpraktikerin");
        assert_eq!(d.lines[1].amount, "10,70 €");
        assert_eq!(
            (d.lines[0].vat.as_str(), d.lines[1].vat.as_str()),
            ("frei", "7 %")
        );
        let sums: Vec<_> = d
            .sums
            .iter()
            .map(|s| (s.label.as_str(), s.amount.as_str()))
            .collect();
        assert_eq!(
            sums,
            [
                ("Steuerfrei", "26,00 €"),
                ("Netto zu 7 %", "10,00 €"),
                ("Umsatzsteuer 7 %", "0,70 €"),
            ]
        );
        assert_eq!(d.total, "36,70 €");
        assert!(d.notes[0].contains("§ 4 Nr. 14 Buchst. a UStG"));
        assert!(d.default_notice.contains("§ 286 Abs. 3 BGB"));
        assert!(d.pay_text.contains(&number) && d.payment_code.contains("EUR36.70"));
        assert!(!d.draft);

        // The amounts as printed and as stored are the same.
        let lines = s.invoice(&i.id).unwrap().lines;
        assert_eq!(invoice_rows(&lines), d.lines);
        assert_eq!(i.gross.to_string(), d.total);
    }

    /// ADR-011: nothing that happens later reaches an issued invoice.
    #[test]
    fn req_gobd_1_an_issued_invoice_stays_as_it_is() {
        let (_tmp, _dir, mut s, patient) = setup();
        s.record_services(patient, &[service("Akupunktur", 2600, VatKind::Healing)])
            .unwrap();
        let i = issue(&mut s, patient);
        let pdf = s.invoice_document(&i.id).unwrap();
        let content = s.store.invoice_content(&i.id).unwrap();

        s.update_practice(&PracticeInfo {
            name: "Andere Praxis".into(),
            ..practice()
        })
        .unwrap();
        save_confirmed(&mut s, &BillingSettings::default());
        let data = MasterData::new("Neu", "Anna", jiff::civil::date(1980, 3, 12));
        s.update_patient(patient, &data, "Heirat").unwrap();
        s.cancel_invoice(&i.id, true).unwrap();

        assert_eq!(s.invoice_document(&i.id).unwrap(), pdf);
        assert_eq!(s.store.invoice_content(&i.id).unwrap(), content);
        assert!(s.verify(None).unwrap().0.is_ok());
    }

    #[test]
    fn a_cancellation_names_the_original_and_prepares_a_new_draft() {
        let (_tmp, _dir, mut s, patient) = setup();
        s.record_services(patient, &[service("Akupunktur", 2600, VatKind::Healing)])
            .unwrap();
        let mut draft = s.invoice_proposal(patient).unwrap().draft;
        draft.recipient = "Bernd Müller\nRosenweg 12\n12345 Musterstadt".into();
        draft.diagnoses = vec!["Kreuzschmerz".into()];
        let i = s.issue_invoice(patient, &draft).unwrap();
        let storno = s.cancel_invoice(&i.id, true).unwrap();
        let printed = doc(&s, &storno.id);
        assert_eq!(printed.title, format!("Stornorechnung {}", storno.number));
        assert_eq!(
            printed.cancels,
            format!("Rechnung {} vom {}", i.number, german(today()))
        );
        assert_eq!(
            (printed.total.as_str(), printed.lines[0].amount.as_str()),
            ("-26,00 €", "-26,00 €")
        );
        assert_eq!(
            (printed.pay_text.as_str(), printed.payment_code.as_str()),
            ("", "")
        );
        assert_eq!(printed.recipient[0], "Bernd Müller");
        // In VAT law the word means something else (UStAE 14.3).
        let json = s.store.invoice_content(&storno.id).unwrap();
        assert!(!json.contains("Gutschrift"));

        let p = s.invoice_proposal(patient).unwrap();
        assert!(p.resumed);
        assert_eq!(p.draft, draft);
        let new = s.issue_invoice(patient, &p.draft).unwrap();
        assert_eq!(new.number.no, 3);

        // A draft already begun is not thrown away.
        s.record_services(patient, &[service("Beratung", 900, VatKind::Healing)])
            .unwrap();
        let mut begun = s.invoice_proposal(patient).unwrap().draft;
        begun.closing = "Schon angefangen".into();
        s.save_invoice_draft(patient, &begun).unwrap();
        s.cancel_invoice(&new.id, true).unwrap();
        let p = s.invoice_proposal(patient).unwrap();
        assert_eq!(p.draft.closing, "Schon angefangen");
        assert_eq!(p.draft.services.len(), 2);
    }

    #[test]
    fn a_small_business_charges_no_tax() {
        let (_tmp, _dir, mut s, patient) = setup();
        let settings = s.billing_settings().unwrap();
        s.set_billing_settings(&BillingSettings {
            small_business: true,
            ..settings
        })
        .unwrap();
        s.record_services(
            patient,
            &[
                service("Akupunktur", 2600, VatKind::Healing),
                service("Vortrag", 11900, VatKind::Standard),
            ],
        )
        .unwrap();
        let i = issue(&mut s, patient);
        let d = doc(&s, &i.id);
        assert_eq!((i.tax, i.gross), (Cents::ZERO, Cents(14500)));
        assert!(d.sums.is_empty());
        // Each line says for which of the two reasons it is exempt.
        let marks: Vec<_> = d.lines.iter().map(|l| l.vat.as_str()).collect();
        assert_eq!(marks, ["frei ¹", "frei ²"]);
        assert_eq!(d.notes.len(), 2);
        assert!(d.notes[0].contains("„frei ¹“") && d.notes[0].contains("§ 4 Nr. 14"));
        assert!(d.notes[1].contains("„frei ²“") && d.notes[1].contains("§ 19 UStG"));
    }

    /// § 19 UStG applies to what was done while it applied. A tax printed by
    /// mistake would have to be paid (§ 14c UStG).
    #[test]
    fn the_day_of_the_service_decides_about_the_small_business() {
        let (_tmp, _dir, mut s, patient) = setup();
        let settings = s.billing_settings().unwrap();
        let last = today().checked_sub(10.days()).unwrap();
        let status = |from, until| BillingSettings {
            small_business: true,
            small_business_from: from,
            small_business_until: until,
            ..settings.clone()
        };
        assert!(
            s.set_billing_settings(&status(Some(today()), Some(last)))
                .is_err()
        );
        s.set_billing_settings(&status(None, Some(last))).unwrap();
        assert_eq!(
            s.billing_settings().unwrap().small_business_until,
            Some(last)
        );
        let on = |day| PerformedData {
            day,
            ..service("Vortrag", 11_900, VatKind::Standard)
        };
        s.record_services(patient, &[on(last), on(today())])
            .unwrap();
        let i = issue(&mut s, patient);
        assert_eq!((i.tax, i.gross), (Cents(1_900), Cents(23_800)));
        let marks: Vec<_> = doc(&s, &i.id).lines.into_iter().map(|l| l.vat).collect();
        assert_eq!(marks, ["frei", "19 %"]);

        // The other way round: from today on.
        s.set_billing_settings(&status(Some(today()), None))
            .unwrap();
        s.record_services(patient, &[on(last), on(today())])
            .unwrap();
        assert_eq!(issue(&mut s, patient).tax, Cents(1_900));

        // Switched off, the dates are gone as well.
        let off = BillingSettings {
            small_business: false,
            ..status(Some(last), None)
        };
        s.set_billing_settings(&off).unwrap();
        assert_eq!(s.billing_settings().unwrap(), settings);
    }

    /// The date and the number are final, so both are questioned in time.
    #[test]
    fn an_implausible_date_is_questioned() {
        let (_tmp, _dir, mut s, patient) = setup();
        assert_eq!(s.number_hints().unwrap(), [""; 0]);
        old_invoice(&mut s, patient, 90, 5_000);
        let hints = s.number_hints().unwrap();
        assert!(
            hints.len() == 1 && hints[0].contains("laut Rechner"),
            "{hints:?}"
        );
        assert!(
            s.invoice_proposal(patient)
                .unwrap()
                .hints
                .contains(&hints[0])
        );
        old_invoice(&mut s, patient, 20, 5_000);
        assert_eq!(s.number_hints().unwrap(), [""; 0]);
    }

    /// Invoices sent after the backup are unknown to the restored practice.
    #[test]
    fn a_restored_practice_asks_about_the_numbers() {
        let (tmp, _dir, mut s, patient) = setup();
        old_invoice(&mut s, patient, 5, 5_000);
        let backup = s.backup(&tmp.path().join("usb")).unwrap().path;
        drop(s);
        let dir = DataDir::new(tmp.path().join("neu"));
        let unlock = openprax_store::backup::Unlock::Password {
            login: "erika",
            password: "ein-langes-passwort",
        };
        drop(openprax_store::backup::restore(&backup, unlock, &dir).unwrap());
        let mut s = Session::unlock_with_kdf(&dir, "erika", "ein-langes-passwort", KDF).unwrap();
        let hints = s.number_hints().unwrap();
        assert!(
            hints.len() == 1 && hints[0].contains("wiederhergestellt"),
            "{hints:?}"
        );
        s.set_next_invoice_number(30, "Nach der Sicherung verschickt: bis 29")
            .unwrap();
        assert_eq!(s.number_hints().unwrap(), [""; 0]);
        assert_eq!(s.next_invoice_number().unwrap().no, 30);
    }

    #[test]
    fn nothing_is_issued_without_the_required_facts() {
        let (_tmp, _dir, mut s, patient) = setup();
        s.record_services(patient, &[service("Akupunktur", 2600, VatKind::Healing)])
            .unwrap();
        let good = s.invoice_proposal(patient).unwrap().draft;
        let none = InvoiceDraft {
            services: vec![],
            ..good.clone()
        };
        let nobody = InvoiceDraft {
            recipient: " \n".into(),
            ..good.clone()
        };
        let long = InvoiceDraft {
            recipient: "x\n".repeat(7),
            ..good.clone()
        };
        let days = InvoiceDraft {
            payment_days: 0,
            ..good.clone()
        };
        for wrong in [none, nobody, long, days] {
            assert!(s.preview_invoice(patient, &wrong).is_err(), "{wrong:?}");
            assert!(s.issue_invoice(patient, &wrong).is_err(), "{wrong:?}");
        }
        s.update_practice(&PracticeInfo {
            tax_number: String::new(),
            ..practice()
        })
        .unwrap();
        let e = s.issue_invoice(patient, &good).unwrap_err().to_string();
        assert!(e.contains("Steuernummer"), "{e}");
        assert_eq!(s.next_invoice_number().unwrap().no, 1, "no number used up");
    }

    #[test]
    fn hints_for_children_and_missing_details() {
        let (_tmp, _dir, mut s, _) = setup();
        let birth = today().checked_sub(17.years()).unwrap();
        let child = s
            .create_patient(&MasterData::new("Klein", "Kim", birth))
            .unwrap()
            .id;
        save_confirmed(&mut s, &BillingSettings::default());
        let hints = s.invoice_proposal(child).unwrap().hints.join(" ");
        for word in ["minderjährig", "Anschrift", "IBAN"] {
            assert!(hints.contains(word), "{word}: {hints}");
        }
        assert!(is_minor(birth, today()));
        let grown_up = today().checked_sub(18.years()).unwrap();
        assert!(!is_minor(grown_up, today()));
    }

    fn id_of(s: &Session, name: &str) -> String {
        s.fee_list_named(name).unwrap().unwrap().id
    }

    #[test]
    fn fees_above_the_maximum_get_a_hint_per_list() {
        let (_tmp, _dir, mut s, _) = setup();
        let csv = "Ziffer;Leistung;Betrag\n4;Beratung;20,00\n";
        assert_eq!(s.import_fee_list("Kasse A", csv.as_bytes()).unwrap(), 1);
        let a = FeeList::Imported(id_of(&s, "Kasse A"));
        assert_eq!(s.fee_list(&a).unwrap().len(), 1);
        // Beihilfe: 18.50 €
        let hints = |s: &Session, source: Option<&FeeList>, fee: i64| {
            s.fee_hints(source, "4", Cents(fee)).unwrap()
        };
        assert_eq!(hints(&s, None, 1850), [""; 0]);
        assert_eq!(hints(&s, None, 1900).len(), 1);
        assert_eq!(
            hints(&s, None, 2001),
            [
                "Über dem Höchstbetrag der Beihilfe des Bundes (18,50 €).",
                "Über dem Höchstbetrag in „Kasse A“ (20,00 €)."
            ]
        );
        assert_eq!(s.fee_hints(None, "", Cents(99_999)).unwrap(), [""; 0]);

        // Taken from a list: only that one counts.
        assert_eq!(hints(&s, Some(&a), 1900), [""; 0]);
        assert_eq!(
            hints(&s, Some(&a), 2001),
            ["Über dem Höchstbetrag in „Kasse A“ (20,00 €)."]
        );
        assert_eq!(
            hints(&s, Some(&FeeList::Beihilfe), 2001),
            ["Über dem Höchstbetrag der Beihilfe des Bundes (18,50 €)."]
        );

        // At most three are named.
        for name in ["Kasse B", "Kasse C"] {
            s.import_fee_list(name, csv.as_bytes()).unwrap();
        }
        let many = hints(&s, None, 2001);
        assert_eq!(many.len(), 4, "{many:?}");
        assert_eq!(many[3], "Auch in einem weiteren Verzeichnis darüber.");
        s.import_fee_list("Kasse D", csv.as_bytes()).unwrap();
        assert_eq!(
            hints(&s, None, 2001)[3],
            "Auch in 2 weiteren Verzeichnissen darüber."
        );

        assert!(s.import_fee_list("Kasse E", b"unsinn").is_err());
        assert!(
            s.replace_fee_list(&id_of(&s, "Kasse A"), b"unsinn")
                .is_err()
        );
        assert_eq!(s.fee_list(&a).unwrap().len(), 1, "kept");
    }

    #[test]
    fn lists_with_own_numbers_work() {
        let (_tmp, _dir, mut s, _) = setup();
        let csv = "Nr;Leistung;Preis\nE1;Eigene Beratung;30,00\nAKU-30;Akupunktur 30 Minuten;45,00\n\
                   ;Fußreflexmassage;25,00\n";
        assert_eq!(s.import_fee_list("Eigene", csv.as_bytes()).unwrap(), 3);
        let list = FeeList::Imported(id_of(&s, "Eigene"));
        let numbers: Vec<String> = s
            .fee_list(&list)
            .unwrap()
            .into_iter()
            .map(|i| i.number)
            .collect();
        assert_eq!(numbers, ["E1", "AKU-30", ""]);
        assert_eq!(
            s.fee_hints(Some(&list), "AKU-30", Cents(4501))
                .unwrap()
                .len(),
            1
        );
        assert_eq!(s.fee_hints(None, "", Cents(99_999)).unwrap(), [""; 0]);
        for wrong in [
            "Nr;Leistung;Preis\nAKUPUNKTUR-30;Lang;1\n".to_owned(),
            format!("Nr;Leistung;Preis\n1;{};1\n", "x".repeat(501)),
        ] {
            let e = s.import_fee_list("Falsch", wrong.as_bytes()).unwrap_err();
            assert!(e.to_string().contains("Zeile 2"), "{e}");
        }
    }

    #[test]
    fn fee_lists_are_limited_in_number_and_only_billing_changes_them() {
        let (_tmp, dir, mut s, _) = setup();
        let csv = b"Nr;Leistung;Preis\nE1;A;1\n";
        for i in 0..MAX_FEE_LISTS {
            s.import_fee_list(&format!("Liste {i}"), csv).unwrap();
        }
        let e = s.import_fee_list("Eine mehr", csv).unwrap_err().to_string();
        assert!(e.contains("höchstens 50"), "{e}");
        let id = id_of(&s, "Liste 0");
        s.replace_fee_list(&id, csv).unwrap();
        s.create_user("tom", "Tom", Role::Therapeut, "noch-ein-passwort")
            .unwrap();
        s.create_user("eva", "Eva", Role::Empfang, "noch-ein-passwort")
            .unwrap();
        drop(s);
        for (login, reads) in [("tom", true), ("eva", false)] {
            let mut s = Session::unlock_with_kdf(&dir, login, "noch-ein-passwort", KDF).unwrap();
            assert_eq!(s.fee_lists().is_ok(), reads, "{login}");
            assert_eq!(
                s.fee_list(&FeeList::Imported(id.clone())).is_ok(),
                reads,
                "{login}"
            );
            assert_eq!(s.fee_hints(None, "E1", Cents(1)).is_ok(), reads, "{login}");
            assert!(s.import_fee_list("Neu", csv).is_err(), "{login}");
            assert!(s.replace_fee_list(&id, csv).is_err(), "{login}");
            assert!(s.rename_fee_list(&id, "Anders").is_err(), "{login}");
            assert!(s.delete_fee_list(&id).is_err(), "{login}");
        }
    }

    #[test]
    fn the_last_visit_is_repeated_with_current_fees() {
        let (_tmp, _dir, mut s, patient) = setup();
        let data = ServiceData {
            number: "21.1".into(),
            title: "Akupunktur".into(),
            fee: Cents(2600),
            vat: VatKind::Healing,
            active: true,
        };
        let listed = s.save_service(None, &data).unwrap();
        let day = |n: i32| today().checked_sub(n.days()).unwrap();
        s.record_services(
            patient,
            &[
                PerformedData {
                    day: day(20),
                    ..service("Lange her", 100, VatKind::Healing)
                },
                PerformedData {
                    day: day(7),
                    service_id: Some(listed.id.clone()),
                    ..service("Akupunktur", 2600, VatKind::Healing)
                },
                PerformedData {
                    day: day(7),
                    quantity: 3,
                    ..service("Frei erfasst", 500, VatKind::Healing)
                },
            ],
        )
        .unwrap();
        s.save_service(
            Some(&listed.id),
            &ServiceData {
                fee: Cents(2900),
                ..data
            },
        )
        .unwrap();
        let again = s.services_of_last_visit(patient, today()).unwrap();
        let list: Vec<_> = again
            .iter()
            .map(|d| (d.title.as_str(), d.fee.0, d.quantity, d.day))
            .collect();
        assert_eq!(
            list,
            [
                ("Akupunktur", 2900, 1, today()),
                ("Frei erfasst", 500, 3, today())
            ]
        );
        assert_eq!(s.services_of_last_visit(patient, day(20)).unwrap(), []);
    }

    /// Assumption A-15 and spec 8.1 „Rights“.
    #[test]
    fn req_ds_2_roles_in_billing() {
        let (_tmp, dir, mut s, patient) = setup();
        s.add_entry(patient, EntryKind::Diagnose, "Kreuzschmerz", None)
            .unwrap();
        s.record_services(patient, &[service("Akupunktur", 2600, VatKind::Healing)])
            .unwrap();
        for (login, role) in [
            ("tom", Role::Therapeut),
            ("eva", Role::Empfang),
            ("ada", Role::Abrechnung),
        ] {
            s.create_user(login, login, role, "ein-langes-passwort")
                .unwrap();
        }
        assert_eq!(s.invoice_proposal(patient).unwrap().diagnoses.len(), 1);
        drop(s);

        let sign_in =
            |login| Session::unlock_with_kdf(&dir, login, "ein-langes-passwort", KDF).unwrap();
        let mut tom = sign_in("tom");
        assert_eq!(tom.performed_services(patient).unwrap().len(), 1);
        tom.record_services(patient, &[service("Beratung", 900, VatKind::Healing)])
            .unwrap();
        assert!(matches!(tom.unbilled(), Err(AppError::Forbidden)));
        assert!(matches!(
            tom.invoices(&InvoiceFilter::default()),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(
            tom.set_next_invoice_number(5, "x"),
            Err(AppError::Forbidden)
        ));
        drop(tom);

        let mut eva = sign_in("eva");
        assert!(matches!(
            eva.performed_services(patient),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(
            eva.record_services(patient, &[]),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(
            eva.proposed_fee_list(patient),
            Err(AppError::Forbidden)
        ));
        drop(eva);

        let mut ada = sign_in("ada");
        let p = ada.invoice_proposal(patient).unwrap();
        assert_eq!((p.diagnoses.len(), p.draft.diagnoses.len()), (0, 0));
        assert_eq!(p.services.len(), 2);
        // The services say something about the health, so this is logged.
        let seen = |r: &crate::AccessRecord| r.action == "invoice_write" && r.patient_no.is_some();
        let i = ada.issue_invoice(patient, &p.draft).unwrap();
        assert!(matches!(
            ada.set_billing_settings(&BillingSettings::default()),
            Err(AppError::Forbidden)
        ));
        ada.invoice_document(&i.id).unwrap();
        drop(ada);

        let mut s = sign_in("erika");
        let log = s.access_log(None, None, 5).unwrap();
        assert!(log.iter().any(|r| seen(r) && r.user_name == "ada"));
        assert!(
            log.iter()
                .any(|r| r.action == format!("invoice_open: {}", i.number) && r.user_name == "ada")
        );
    }

    /// Assumption A-14.
    #[test]
    fn a_blocked_record_gets_nothing_new_but_can_be_settled() {
        let (_tmp, _dir, mut s, patient) = setup();
        let list = Some(FeeList::Beihilfe);
        let old = [service("Akupunktur", 2600, VatKind::Healing)];
        s.record_services_from(patient, &old, list.as_ref())
            .unwrap();
        let i = issue(&mut s, patient);
        s.set_blocked(patient, true, "Widerspruch").unwrap();
        let new = [service("Beratung", 900, VatKind::Healing)];
        assert!(matches!(
            s.record_services_from(patient, &new, None),
            Err(AppError::RecordBlocked)
        ));
        // Whoever blocks it may read on, until another record is opened.
        let other = MasterData::new("Andere", "Toni", jiff::civil::date(1970, 1, 2));
        let other = s.create_patient(&other).unwrap().id;
        s.open_patient(other, None).unwrap();
        assert!(matches!(
            s.proposed_fee_list(patient),
            Err(AppError::RecordBlocked)
        ));
        s.open_patient(patient, Some("Rückfrage der Kasse"))
            .unwrap();
        assert_eq!(s.proposed_fee_list(patient).unwrap(), list, "as it was");
        assert!(matches!(
            s.invoice_proposal(patient),
            Err(AppError::RecordBlocked)
        ));
        assert_eq!(s.invoices(&InvoiceFilter::default()).unwrap().len(), 1);
        s.add_payment(
            &i.id,
            &NewPayment {
                day: today(),
                amount: Cents(600),
                way: PaymentWay::Transfer,
                reference: String::new(),
                bank_key: String::new(),
            },
        )
        .unwrap();
        s.cancel_invoice(&i.id, true).unwrap();
    }

    /// An invoice issued `days` ago and due after 14 days.
    pub(crate) fn old_invoice(s: &mut Session, patient: PatientId, days: i64, fee: i64) -> String {
        s.demo_invoice(patient, days, Cents(fee)).unwrap()
    }

    #[test]
    fn a_bank_statement_is_booked_once() {
        let (tmp, dir, mut s, patient) = setup();
        let a = old_invoice(&mut s, patient, 20, 5200);
        let b = old_invoice(&mut s, patient, 20, 8900);
        let numbers: Vec<_> = [&a, &b]
            .map(|id| s.invoice(id).unwrap().invoice.number.to_string())
            .into();
        // The payments of two days, one after the other.
        let on = |last: Date| {
            include_str!("../tests/fixtures/camt/camt053-v02.xml")
                .replace("2026-00002", &numbers[1])
                .replace("2026-12-21", &last.yesterday().unwrap().to_string())
                .replace("2026-12-22", &last.to_string())
                .replace(
                    "<Ustrd>RG 2026-00</Ustrd><Ustrd>001 Danke",
                    &format!("<Ustrd>{} Danke", numbers[0]),
                )
        };
        let xml = on(today());
        let file = tmp.path().join("auszug.xml");
        std::fs::write(&file, &xml).unwrap();

        let import = s.read_bank_statement(&file).unwrap();
        assert_eq!(import.other_account, None);
        assert_eq!((import.debits, import.returned, import.booked), (1, 1, 0));
        let sure: Vec<_> = import
            .entries
            .iter()
            .filter(|e| e.fit == Fit::Sure)
            .map(|e| (e.credit.clone(), e.parts.clone()))
            .collect();
        assert_eq!(
            sure.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>(),
            [
                vec![(b.clone(), Cents(8900))],
                vec![(a.clone(), Cents(5200))]
            ]
        );

        // All or none
        let mut wrong = sure.clone();
        wrong[1].1[0].0 = "gibt-es-nicht".into();
        assert!(s.book_bank_entries(&wrong).is_err());
        assert!(s.invoice(&b).unwrap().payments.is_empty());

        s.book_bank_entries(&sure).unwrap();
        assert!(s.book_bank_entries(&sure).is_err(), "booked already");
        for id in [&a, &b] {
            let v = s.invoice(id).unwrap();
            assert_eq!(v.invoice.state(today()), InvoiceState::Paid);
            assert_eq!(v.payments[0].way, PaymentWay::Transfer);
        }
        let paid = s.invoice(&b).unwrap().payments.remove(0);
        assert_eq!(
            paid.reference,
            format!("Anna Maria Mueller: Rechnung {}", numbers[1])
        );

        // The same statement again: nothing is offered or booked twice.
        let again = s.read_bank_statement(&file).unwrap();
        assert_eq!((again.booked, again.entries.len()), (2, 2));
        let e = s.book_bank_entries(&sure).unwrap_err();
        assert!(e.to_string().contains("schon gebucht"), "{e}");
        // Undone, it can be booked again.
        s.reverse_payment(&paid.id).unwrap();
        assert_eq!(s.read_bank_statement(&file).unwrap().booked, 1);

        // Not before its day
        std::fs::write(&file, on(today().saturating_add(2.days()))).unwrap();
        let import = s.read_bank_statement(&file).unwrap();
        assert_eq!((import.later, import.entries.len()), (4, 0));

        // Another account is pointed out; other files are refused.
        std::fs::write(&file, xml.replace("DE89370400440532013000", "DE00")).unwrap();
        let other = s.read_bank_statement(&file).unwrap().other_account;
        assert_eq!(other.as_deref(), Some("DE00"));
        std::fs::write(&file, ":20:X\n:61:1").unwrap();
        let e = s.read_bank_statement(&file).unwrap_err();
        assert!(e.to_string().contains("MT940"), "{e}");
        assert!(s.read_bank_statement(tmp.path()).is_err());

        s.create_user("tom", "Tom", Role::Therapeut, "noch-ein-passwort")
            .unwrap();
        drop(s);
        let s = Session::unlock_with_kdf(&dir, "tom", "noch-ein-passwort", KDF).unwrap();
        assert!(matches!(
            s.read_bank_statement(&file),
            Err(AppError::Forbidden)
        ));
    }

    #[test]
    fn reminders_claim_only_what_is_owed() {
        let (tmp, _dir, mut s, patient) = setup();
        let settings = s.billing_settings().unwrap();
        s.set_billing_settings(&BillingSettings {
            reminder_fee: Cents(110),
            ..settings
        })
        .unwrap();
        let id = old_invoice(&mut s, patient, 100, 100_000);
        let state = |s: &Session| s.invoice(&id).unwrap().invoice.state(today());
        assert_eq!(state(&s), InvoiceState::Overdue);

        let p = s.reminder_proposal(&id).unwrap();
        assert_eq!((p.level, p.fee), (1, Cents::ZERO));
        // 100 days less 14 to pay and 30 until default: 56 days of interest.
        let interest = p.interest.expect("the rate is known");
        assert!(
            interest > Cents(900) && interest < Cents(1200),
            "{interest}"
        );
        let later = today().checked_add(14.days()).unwrap();
        let too_much = Cents(interest.0 + 1);
        assert!(s.remind(&id, later, Cents::ZERO, too_much).is_err());
        assert!(
            s.remind(&id, later, Cents(110), Cents::ZERO).is_err(),
            "free"
        );
        assert_eq!(s.remind(&id, later, Cents::ZERO, Cents::ZERO).unwrap(), 1);
        assert_eq!(state(&s), InvoiceState::Open, "a new date to pay by");
        assert!(s.reminder_proposal(&id).is_err(), "not due yet");
        assert!(s.reminder_document(&id, 1).unwrap().starts_with(b"%PDF"));
        assert!(s.reminder_document(&id, 2).is_err());
        let file = tmp.path().join("mahnung.pdf");
        s.save_reminder_document(&id, 1, &file).unwrap();
        assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF"));
        assert!(
            s.save_reminder_document(&id, 1, &file).is_err(),
            "nothing is overwritten"
        );
        assert!(s.verify(None).unwrap().0.is_ok());
    }

    #[test]
    fn the_letter_adds_up() {
        let (_tmp, _dir, mut s, patient) = setup();
        let id = old_invoice(&mut s, patient, 60, 10_000);
        s.add_payment(
            &id,
            &NewPayment {
                day: today(),
                amount: Cents(4_000),
                way: PaymentWay::Transfer,
                reference: String::new(),
                bank_key: String::new(),
            },
        )
        .unwrap();
        let i = s.store.invoice(&id).unwrap().unwrap();
        let new = NewReminder {
            issued_on: today(),
            due_on: today(),
            fee: Cents(110),
            interest: Cents(25),
        };
        for level in 1..=3 {
            let d = s.reminder_doc(&i, &new, level).unwrap();
            let sums: Vec<_> = d.sums.iter().map(|s| s.amount.as_str()).collect();
            assert_eq!(sums, ["100,00 €", "-40,00 €", "1,10 €", "0,25 €"]);
            assert_eq!(d.total, "61,35 €");
            assert!(d.payment_code.contains("EUR61.35"));
            let json = serde_json::to_string(&d).unwrap();
            assert!(
                !json.contains("Akupunktur"),
                "says nothing about the treatment"
            );
        }
    }
}
