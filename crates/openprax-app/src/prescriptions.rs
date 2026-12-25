//! „Privatrezept“ and „Empfehlung“, together „sheets“ (P6-08, spec 8.3,
//! ADR-013).
//!
//! The way of a sheet: [`Session::sheet_proposal`] or [`Session::repeat_sheet`]
//! → the form → [`Session::preview_sheet`] → [`Session::issue_sheet`], which
//! takes the preview and nothing else. So nothing is issued that was not shown.
//!
//! What the form warns about comes from [`hints`], which gets the items and
//! nothing about the patient (REQ-RX-5).
//!
//! [`hints`]: openprax_domain::prescription::hints

use openprax_docs::prescription::{SheetDoc, SheetRow, sheet_pdf};
use openprax_domain::patient::MasterData;
use openprax_domain::prescription::{Parties, RX_SENTENCE, SheetDraft, SheetItem, SheetKind};
use openprax_domain::product::Supply;
use openprax_domain::{PatientId, Permission};
use openprax_store::StoreError;
use openprax_store::invoices::Rendered;
use openprax_store::prescriptions::{NewSheet, Sheet};
use openprax_store::retention::today;

use crate::billing::{address_of, german};
use crate::{AppError, Session};

fn invalid(message: impl Into<String>) -> AppError {
    AppError::Store(StoreError::Invalid(message.into()))
}

/// What the list says differently since an item was written (REQ-RX-9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemChange {
    /// Index of the item in the draft.
    pub item: usize,
    /// „Packung“, „Abgabe“, „Einnahmetext“ …
    pub fields: Vec<&'static str>,
    /// The usual intake text of today, if it changed. The draft keeps the old
    /// one, which was chosen for this patient.
    pub new_instructions: Option<String>,
}

/// What the page „Rezept schreiben“ starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetProposal {
    /// With the products as they are now.
    pub draft: SheetDraft,
    /// Continues a draft saved earlier.
    pub resumed: bool,
    pub changes: Vec<ItemChange>,
    /// Items left out because the practice does not use the product any more.
    pub left_out: Vec<String>,
    /// Who will sign, as printed: the name of this account.
    pub signer: String,
    /// Facts without which nothing can be issued (REQ-RX-6).
    pub missing: Vec<&'static str>,
    /// Why the sheet it was taken from was withdrawn, or empty.
    pub withdrawn: String,
}

/// A sheet exactly as it will be issued. Rendering takes a moment and can
/// happen on another thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetPreview {
    new: NewSheet,
    doc: SheetDoc,
    /// The list changed since the draft was written; the preview shows it as
    /// it is now.
    pub changes: Vec<ItemChange>,
}

impl SheetPreview {
    pub fn pdf(&self) -> Result<Vec<u8>, AppError> {
        Ok(sheet_pdf(&self.doc)?)
    }

    /// The draft as it is printed: products as they are now, shortcuts written
    /// out.
    #[must_use]
    pub fn draft(&self) -> &SheetDraft {
        &self.new.draft
    }
}

fn row(kind: SheetKind, i: &SheetItem) -> SheetRow {
    let detail = [i.form.as_str(), &i.package]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    SheetRow {
        name: i.name.clone(),
        detail,
        maker: i.maker.clone(),
        pzn: i.pzn.clone(),
        quantity: i.quantity.map(|n| n.to_string()).unwrap_or_default(),
        composition: i.composition.clone(),
        instructions: i.instructions.clone(),
        notice: if kind == SheetKind::Recommendation && i.supply == Supply::Rx {
            RX_SENTENCE.into()
        } else {
            String::new()
        },
    }
}

fn sheet_doc(new: &NewSheet, p: Parties) -> SheetDoc {
    let d = &new.draft;
    SheetDoc {
        heading: d.kind.label().into(),
        paper: d.paper.code().into(),
        on_a4: d.on_a4,
        date: german(new.issued_on),
        practice: p.practice,
        signer: p.signer,
        profession: p.profession,
        address: p.address,
        phone: p.phone,
        patient: p.patient,
        birth_date: p.birth_date,
        patient_address: p.patient_address.unwrap_or_default(),
        items: d.items.iter().map(|i| row(d.kind, i)).collect(),
        note: d.note.clone(),
    }
}

/// „Rosenweg 12, 12345 Musterstadt“
fn address_line(d: &MasterData) -> String {
    address_of(d).lines().skip(1).collect::<Vec<_>>().join(", ")
}

/// A draft with the products as they are now.
#[derive(Default)]
struct Refreshed {
    draft: SheetDraft,
    changes: Vec<ItemChange>,
    left_out: Vec<String>,
}

impl Session {
    /// Who writes to whom. The sheet is signed by the person who is logged in.
    fn parties(&self, patient: PatientId, with_address: bool) -> Result<Parties, AppError> {
        let practice = self.store.practice()?;
        let phone = self.store.practice_details()?.phone;
        let profession = self.my_profession()?;
        let data = self.store.patient(patient)?.ok_or(AppError::NotFound)?.data;
        Ok(Parties {
            practice: practice.name,
            signer: self.user().display_name.clone(),
            profession,
            address: practice.address,
            phone,
            patient: format!("{} {}", data.given_names, data.surname)
                .trim()
                .to_owned(),
            // Empty if it is not known: then no sheet can be issued.
            birth_date: data.birth_date.map(german).unwrap_or_default(),
            patient_address: with_address.then(|| address_line(&data)),
        })
    }

    /// Takes what the products are from the present list and names every
    /// difference. Quantity and intake text stay as they are (REQ-RX-9).
    fn refreshed(&self, draft: SheetDraft) -> Result<Refreshed, AppError> {
        let mut out = Refreshed::default();
        for item in &draft.items {
            let Some(used) = &item.product else {
                out.draft.items.push(item.clone());
                continue;
            };
            let now = self.store.product(&used.id)?.filter(|p| p.data.active);
            let Some(now) = now else {
                out.left_out.push(item.title());
                continue;
            };
            if now.version != used.version || !item.matches(&now.data) {
                let then = self
                    .store
                    .product_history(&used.id)?
                    .into_iter()
                    .find(|v| v.product.version == used.version);
                let fields = then.map_or_else(Vec::new, |v| v.product.data.changes(&now.data));
                // A new price is a new version too, but nothing for the sheet.
                if !fields.is_empty() {
                    out.changes.push(ItemChange {
                        item: out.draft.items.len(),
                        new_instructions: fields
                            .contains(&"Einnahmetext")
                            .then(|| now.data.instructions.clone()),
                        fields,
                    });
                }
            }
            out.draft
                .items
                .push(item.updated(&now.id, now.version, &now.data));
        }
        out.draft = SheetDraft {
            items: out.draft.items,
            ..draft
        };
        Ok(out)
    }

    fn proposal_from(
        &self,
        patient: PatientId,
        draft: SheetDraft,
    ) -> Result<SheetProposal, AppError> {
        let r = self.refreshed(draft)?;
        let parties = self.parties(patient, r.draft.with_address)?;
        Ok(SheetProposal {
            missing: parties.missing(),
            signer: parties.signer,
            draft: r.draft,
            changes: r.changes,
            left_out: r.left_out,
            ..SheetProposal::default()
        })
    }

    /// Continues the draft of this patient or starts an empty sheet, with kind
    /// and paper of the one issued last.
    pub fn sheet_proposal(&self, patient: PatientId) -> Result<SheetProposal, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        if let Some(draft) = self.store.sheet_draft(patient)? {
            return Ok(SheetProposal {
                resumed: true,
                ..self.proposal_from(patient, draft)?
            });
        }
        let (kind, paper, on_a4) = self.store.last_sheet_format()?.unwrap_or_default();
        self.proposal_from(
            patient,
            SheetDraft {
                kind,
                paper,
                on_a4,
                ..SheetDraft::default()
            },
        )
    }

    /// Starts a new sheet from an earlier one of the same patient
    /// (REQ-RX-9). Nothing is issued and nothing is stored.
    pub fn repeat_sheet(&self, patient: PatientId, id: &str) -> Result<SheetProposal, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let old = self
            .store
            .sheet(id)?
            .filter(|s| s.patient_id == patient)
            .ok_or_else(|| invalid("Dieses Blatt gehört nicht zu dieser Karteikarte."))?;
        let printed: SheetDoc =
            serde_json::from_str(&self.store.sheet_content(id)?).unwrap_or_default();
        let draft = SheetDraft {
            kind: old.kind,
            paper: old.paper,
            on_a4: printed.on_a4,
            with_address: !printed.patient_address.is_empty(),
            items: old.items,
            note: old.note,
            repeats: Some(old.id),
        };
        Ok(SheetProposal {
            withdrawn: old.withdrawn.map(|w| w.reason).unwrap_or_default(),
            ..self.proposal_from(patient, draft)?
        })
    }

    /// Autosaves the unfinished sheet; an empty one is removed.
    pub fn save_sheet_draft(
        &mut self,
        patient: PatientId,
        draft: &SheetDraft,
    ) -> Result<(), AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let me = self.me();
        Ok(self.store.save_sheet_draft(me, patient, draft)?)
    }

    pub fn delete_sheet_draft(&mut self, patient: PatientId) -> Result<(), AppError> {
        self.require(Permission::WriteClinical)?;
        let me = self.me();
        Ok(self.store.delete_sheet_draft(me, patient)?)
    }

    /// The page for a checked draft, or what is missing.
    fn complete_doc(&self, new: &NewSheet) -> Result<SheetDoc, AppError> {
        let parties = self.parties(new.patient, new.draft.with_address)?;
        let missing = parties.missing();
        if !missing.is_empty() {
            return Err(invalid(format!(
                "Zum Ausstellen fehlt noch: {}.",
                missing.join(", ")
            )));
        }
        Ok(sheet_doc(new, parties))
    }

    /// Checks the draft and prepares the page: products as the list has them
    /// now, `#kürzel` written out, dated today.
    pub fn preview_sheet(
        &self,
        patient: PatientId,
        draft: &SheetDraft,
    ) -> Result<SheetPreview, AppError> {
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let Refreshed {
            mut draft,
            changes,
            left_out,
        } = self.refreshed(draft.clone())?;
        if !left_out.is_empty() {
            return Err(invalid(format!(
                "Nicht mehr in der Produktliste: {}. Bitte vom Blatt nehmen.",
                left_out.join("; ")
            )));
        }
        for item in &mut draft.items {
            item.instructions = self.expand_snippets(&item.instructions);
        }
        draft.note = self.expand_snippets(&draft.note);
        let new = NewSheet {
            patient,
            issued_on: today(),
            draft: draft.checked().map_err(invalid)?,
        };
        Ok(SheetPreview {
            doc: self.complete_doc(&new)?,
            new,
            changes,
        })
    }

    /// Issues what the preview shows, or refuses with
    /// [`StoreError::PreviewOutdated`] if the day, the patient, the practice or
    /// a product changed since (REQ-RX-7). From now on it cannot be changed.
    pub fn issue_sheet(&mut self, preview: &SheetPreview) -> Result<Sheet, AppError> {
        self.require(Permission::WriteClinical)?;
        let new = &preview.new;
        self.check_not_blocked(new.patient)?;
        let doc = self.complete_doc(&NewSheet {
            issued_on: today(),
            ..new.clone()
        })?;
        if doc != preview.doc {
            return Err(AppError::Store(StoreError::PreviewOutdated));
        }
        let me = self.me();
        Ok(self.store.issue_sheet(me, new, |_| {
            let failed = |e: String| StoreError::Invalid(e);
            Ok(Rendered {
                content: serde_json::to_string(&doc).map_err(|e| failed(e.to_string()))?,
                pdf: sheet_pdf(&doc).map_err(|e| failed(e.to_string()))?,
            })
        })?)
    }

    /// The sheets of a patient, newest first, withdrawn ones included.
    pub fn sheets(&self, patient: PatientId, limit: Option<usize>) -> Result<Vec<Sheet>, AppError> {
        self.require(Permission::ReadClinical)?;
        self.check_readable(patient)?;
        Ok(self.store.sheets(patient, limit)?)
    }

    fn known_sheet(&self, id: &str) -> Result<Sheet, AppError> {
        self.store
            .sheet(id)?
            .ok_or_else(|| invalid("Rezept nicht gefunden"))
    }

    /// The stored page, to print or to look at, exactly as it was issued
    /// (REQ-RX-8). Logged.
    pub fn sheet_document(&mut self, id: &str) -> Result<Vec<u8>, AppError> {
        self.require(Permission::ReadClinical)?;
        let sheet = self.known_sheet(id)?;
        self.check_readable(sheet.patient_id)?;
        let pdf = self.store.get_blob(&sheet.pdf)?;
        let me = self.me();
        self.store.log_access(
            me,
            Some(&sheet.patient_id.to_string()),
            &format!("sheet_open: {id}"),
        )?;
        Ok(pdf)
    }

    /// Marks a sheet as withdrawn (REQ-RX-11). The paper stays valid until the
    /// patient gives it back; the form has to say so.
    pub fn withdraw_sheet(&mut self, id: &str, reason: &str) -> Result<Sheet, AppError> {
        self.require(Permission::WriteClinical)?;
        let sheet = self.known_sheet(id)?;
        self.check_not_blocked(sheet.patient_id)?;
        let me = self.me();
        Ok(self.store.withdraw_sheet(me, id, reason)?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use openprax_domain::billing::VatKind;
    use openprax_domain::entry::EntryKind;
    use openprax_domain::prescription::{Hint, Paper, hints};
    use openprax_domain::product::{ProductData, SalePrice};
    use openprax_domain::{Cents, Role};
    use openprax_store::DataDir;
    use openprax_store::products::Product;
    use tempfile::TempDir;

    use super::*;
    use crate::PracticeInfo;
    use crate::billing::tests::{KDF, setup as billing_setup};

    const PASSWORD: &str = "ein-langes-passwort";

    /// Changes something about the practice, which is given as it was.
    type Change = fn(&mut Session, &PracticeInfo);

    fn set_phone(s: &mut Session, phone: &str) {
        let me = s.me();
        s.store.set_details(me, &[("phone", phone)]).unwrap();
    }

    pub(crate) fn setup() -> (TempDir, DataDir, Session, PatientId) {
        let (tmp, dir, mut s, patient) = billing_setup();
        set_phone(&mut s, "0123 45678");
        (tmp, dir, s, patient)
    }

    pub(crate) fn data(name: &str, supply: Supply) -> ProductData {
        ProductData {
            name: name.into(),
            form: "Tropfen".into(),
            package: "50 ml".into(),
            supply,
            instructions: "3 x täglich 20 Tropfen".into(),
            active: true,
            ..ProductData::default()
        }
    }

    fn product(s: &mut Session, name: &str) -> Product {
        s.save_product(None, &data(name, Supply::Pharmacy)).unwrap()
    }

    fn item(p: &Product) -> SheetItem {
        SheetItem::from_product(&p.id, p.version, &p.data)
    }

    fn draft(items: Vec<SheetItem>) -> SheetDraft {
        SheetDraft {
            items,
            ..SheetDraft::default()
        }
    }

    fn issue(s: &mut Session, patient: PatientId, draft: &SheetDraft) -> Sheet {
        let preview = s.preview_sheet(patient, draft).unwrap();
        s.issue_sheet(&preview).unwrap()
    }

    fn printed(s: &Session, sheet: &Sheet) -> SheetDoc {
        serde_json::from_str(&s.store.sheet_content(&sheet.id).unwrap()).unwrap()
    }

    fn outdated<T>(r: &Result<T, AppError>) -> bool {
        matches!(r, Err(AppError::Store(StoreError::PreviewOutdated)))
    }

    /// Nothing about sheets is stored: no row, no file, no entry.
    fn assert_nothing_stored(s: &Session, patient: PatientId) {
        assert_eq!(s.sheets(patient, None).unwrap(), []);
        assert_eq!(s.entry_count(patient).unwrap(), 0);
        let blobs: i64 = s
            .store
            .conn()
            .query_row("SELECT count(*) FROM blob", [], |r| r.get(0))
            .unwrap();
        assert_eq!(blobs, 0);
    }

    #[test]
    fn a_sheet_from_the_first_word_to_the_reprint() {
        let (_tmp, _dir, mut s, patient) = setup();
        let start = s.sheet_proposal(patient).unwrap();
        assert_eq!(start.draft, SheetDraft::default());
        assert_eq!((start.resumed, start.missing.len()), (false, 0));
        assert_eq!(start.signer, "Erika");

        let p = product(&mut s, "Mittel A");
        let mut d = draft(vec![item(&p)]);
        d.paper = Paper::A6;
        d.on_a4 = true;
        d.with_address = true;
        d.items[0].quantity = Some(2);
        s.save_sheet_draft(patient, &d).unwrap();
        let resumed = s.sheet_proposal(patient).unwrap();
        assert!(resumed.resumed);
        assert_eq!((&resumed.draft, resumed.changes.len()), (&d, 0));

        let preview = s.preview_sheet(patient, &d).unwrap();
        let shown = preview.pdf().unwrap();
        let sheet = s.issue_sheet(&preview).unwrap();
        // REQ-RX-8: what is stored is what was shown.
        assert!(s.sheet_document(&sheet.id).unwrap() == shown);
        assert_eq!(
            printed(&s, &sheet),
            SheetDoc {
                heading: "Privatrezept".into(),
                paper: "a6".into(),
                on_a4: true,
                date: german(today()),
                practice: "Naturheilpraxis Sonnenblume".into(),
                signer: "Erika".into(),
                profession: "Heilpraktikerin".into(),
                address: "Lindenstraße 1, 12345 Musterstadt".into(),
                phone: "0123 45678".into(),
                patient: "Anna Müller".into(),
                birth_date: "12.03.1980".into(),
                patient_address: "Rosenweg 12, 12345 Musterstadt".into(),
                items: vec![SheetRow {
                    name: "Mittel A".into(),
                    detail: "Tropfen, 50 ml".into(),
                    quantity: "2".into(),
                    instructions: "3 x täglich 20 Tropfen".into(),
                    ..SheetRow::default()
                }],
                note: String::new(),
            }
        );
        let entry = &s.timeline(patient, 5, None).unwrap()[0];
        assert_eq!(entry.kind, EntryKind::Medikation);
        assert!(entry.body.starts_with("Privatrezept vom "));

        // The draft is gone; the next sheet starts with the same paper.
        let next = s.sheet_proposal(patient).unwrap();
        assert!(!next.resumed && next.draft.is_empty());
        assert_eq!((next.draft.paper, next.draft.on_a4), (Paper::A6, true));
        let log = s.access_log(None, None, 5).unwrap();
        let action = format!("sheet_open: {}", sheet.id);
        assert!(
            log.iter()
                .any(|r| r.action == action && r.patient_no.is_some())
        );
    }

    #[test]
    fn req_rx_4_prescription_only_items_go_on_no_prescription() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = s.save_product(None, &data("Mittel A", Supply::Rx)).unwrap();
        let mut d = draft(vec![item(&p)]);
        let refused = s.preview_sheet(patient, &d).unwrap_err().to_string();
        assert!(refused.starts_with("Mittel 1: "), "{refused}");
        assert!(refused.contains("§ 48 AMG"), "{refused}");
        assert_nothing_stored(&s, patient);

        d.kind = SheetKind::Recommendation;
        let sheet = issue(&mut s, patient, &d);
        assert_eq!(printed(&s, &sheet).heading, "Empfehlung");
        assert_eq!(printed(&s, &sheet).items[0].notice, RX_SENTENCE);
    }

    /// The hints know the product and nobody's health; the search neither.
    #[test]
    fn req_rx_5_hints_and_search_do_not_depend_on_the_patient() {
        let (_tmp, _dir, mut s, healthy) = setup();
        let ill = s
            .create_patient(&MasterData::new(
                "Beispiel",
                "Eva",
                jiff::civil::date(2025, 1, 1),
            ))
            .unwrap()
            .id;
        let items: Vec<SheetItem> = [
            ("Mittel C", Supply::Rx),
            ("Mittel A", Supply::Unknown),
            ("Mittel B", Supply::Free),
        ]
        .into_iter()
        .map(|(name, supply)| item(&s.save_product(None, &data(name, supply)).unwrap()))
        .collect();
        s.add_entry(ill, EntryKind::Diagnose, "Allergie gegen Mittel B", None)
            .unwrap();
        let mut seen = Vec::new();
        for patient in [healthy, ill] {
            s.open_patient(patient, None).unwrap();
            let mut d = s.sheet_proposal(patient).unwrap().draft;
            d.kind = SheetKind::Recommendation;
            d.items.clone_from(&items);
            s.save_sheet_draft(patient, &d).unwrap();
            let d = s.sheet_proposal(patient).unwrap().draft;
            let found: Vec<String> = s
                .search_products("mittel", 10)
                .unwrap()
                .into_iter()
                .map(|p| p.data.name)
                .collect();
            assert_eq!(found, ["Mittel A", "Mittel B", "Mittel C"]);
            issue(&mut s, patient, &d);
            seen.push(hints(d.kind, &d.items));
        }
        assert_eq!(seen[0], [(0, Hint::NeedsDoctor), (1, Hint::SupplyUnknown)]);
        assert_eq!(seen[0], seen[1]);
    }

    #[test]
    fn req_rx_6_nothing_is_issued_without_the_required_facts() {
        let (_tmp, _dir, mut s, patient) = setup();
        let mut d = draft(vec![item(&product(&mut s, "Mittel A"))]);
        let full = s.practice().unwrap();
        let shown = s.preview_sheet(patient, &d).unwrap();
        let cases: [(&str, Change, Change); 4] = [
            (
                "Name der Praxis",
                |s, p| {
                    let me = s.me();
                    let p = PracticeInfo {
                        name: " ".into(),
                        ..p.clone()
                    };
                    s.store.update_practice(me, &p).unwrap();
                },
                |s, p| s.update_practice(p).unwrap(),
            ),
            (
                "Anschrift der Praxis",
                |s, p| {
                    let me = s.me();
                    let p = PracticeInfo {
                        address: String::new(),
                        ..p.clone()
                    };
                    s.store.update_practice(me, &p).unwrap();
                },
                |s, p| s.update_practice(p).unwrap(),
            ),
            (
                "Telefonnummer der Praxis",
                |s, _| set_phone(s, ""),
                |s, _| set_phone(s, "0123 45678"),
            ),
            (
                "Berufsbezeichnung",
                |s, _| {
                    let me = s.me();
                    s.store.set_details(me, &[("profession", "")]).unwrap();
                },
                |s, _| {
                    let me = s.me();
                    s.store
                        .set_details(me, &[("profession", "Heilpraktikerin")])
                        .unwrap();
                },
            ),
        ];
        for (what, remove, restore) in cases {
            remove(&mut s, &full);
            assert_eq!(s.sheet_proposal(patient).unwrap().missing, [what]);
            let e = s.preview_sheet(patient, &d).unwrap_err().to_string();
            assert_eq!(e, format!("Zum Ausstellen fehlt noch: {what}."));
            // Removed after the preview was made.
            assert!(s.issue_sheet(&shown).is_err(), "{what}");
            assert_nothing_stored(&s, patient);
            restore(&mut s, &full);
        }

        // The address of the patient only if it is to be printed.
        let mut person = s.store.patient(patient).unwrap().unwrap().data;
        person.street.clear();
        person.postcode.clear();
        person.city.clear();
        s.update_patient(patient, &person, "").unwrap();
        d.with_address = true;
        let e = s.preview_sheet(patient, &d).unwrap_err().to_string();
        assert!(e.contains("Anschrift der Patientin"), "{e}");
        d.with_address = false;
        issue(&mut s, patient, &d);
    }

    /// Threat T53.
    #[test]
    fn req_rx_7_a_change_after_the_preview_is_shown_first() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = product(&mut s, "Mittel A");
        let d = draft(vec![item(&p)]);

        let shown = s.preview_sheet(patient, &d).unwrap();
        let mut changed = p.data.clone();
        changed.package = "100 ml".into();
        s.save_product(Some(&p.id), &changed).unwrap();
        assert!(outdated(&s.issue_sheet(&shown)));
        assert_nothing_stored(&s, patient);

        // The next preview has the change and says so.
        let shown = s.preview_sheet(patient, &d).unwrap();
        assert_eq!(shown.changes[0].fields, ["Packung"]);
        assert_eq!(shown.draft().items[0].package, "100 ml");

        let mut person = s.store.patient(patient).unwrap().unwrap().data;
        person.surname = "Neu".into();
        s.update_patient(patient, &person, "Heirat").unwrap();
        assert!(outdated(&s.issue_sheet(&shown)));

        let shown = s.preview_sheet(patient, &d).unwrap();
        set_phone(&mut s, "0123 99999");
        assert!(outdated(&s.issue_sheet(&shown)));

        let shown = s.preview_sheet(patient, &d).unwrap();
        changed.active = false;
        s.save_product(Some(&p.id), &changed).unwrap();
        assert!(outdated(&s.issue_sheet(&shown)));
        let e = s.preview_sheet(patient, &d).unwrap_err().to_string();
        assert!(e.contains("Mittel A, Tropfen, 50 ml"), "{e}");
        assert_nothing_stored(&s, patient);
    }

    #[test]
    fn req_rx_8_a_reprint_is_the_stored_page() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = product(&mut s, "Mittel A");
        let sheet = issue(&mut s, patient, &draft(vec![item(&p)]));
        let first = s.sheet_document(&sheet.id).unwrap();
        s.save_product(Some(&p.id), &data("Anders", Supply::Rx))
            .unwrap();
        let mut person = s.store.patient(patient).unwrap().unwrap().data;
        person.surname = "Neu".into();
        s.update_patient(patient, &person, "Heirat").unwrap();
        let mut practice = s.practice().unwrap();
        practice.name = "Andere Praxis".into();
        s.update_practice(&practice).unwrap();
        assert!(s.sheet_document(&sheet.id).unwrap() == first);
    }

    #[test]
    fn req_rx_9_a_repeat_takes_the_text_and_names_what_changed() {
        let (_tmp, _dir, mut s, patient) = setup();
        let [same, other, off] = ["Mittel A", "Mittel B", "Mittel C"].map(|n| product(&mut s, n));
        let mut d = draft(vec![item(&off), item(&same), item(&other)]);
        d.paper = Paper::A6;
        d.note = "Bitte kühl lagern".into();
        d.items[2].quantity = Some(3);
        d.items[2].instructions = "nur morgens".into();
        let first = issue(&mut s, patient, &d);

        let mut new = other.data.clone();
        new.package = "100 ml".into();
        new.instructions = "2 x täglich".into();
        s.save_product(Some(&other.id), &new).unwrap();
        let mut gone = off.data.clone();
        gone.active = false;
        s.save_product(Some(&off.id), &gone).unwrap();

        let again = s.repeat_sheet(patient, &first.id).unwrap();
        assert_eq!(again.left_out, ["Mittel C, Tropfen, 50 ml"]);
        assert_eq!(
            again.changes,
            [ItemChange {
                item: 1,
                fields: vec!["Packung", "Einnahmetext"],
                new_instructions: Some("2 x täglich".into()),
            }]
        );
        let r = &again.draft;
        assert_eq!((r.paper, r.note.as_str()), (Paper::A6, "Bitte kühl lagern"));
        assert_eq!(r.repeats.as_ref(), Some(&first.id));
        assert_eq!(r.items[0], d.items[1]);
        // What was chosen for the patient stays, what the product is does not.
        assert_eq!(r.items[1].package, "100 ml");
        assert_eq!(r.items[1].instructions, "nur morgens");
        assert_eq!(r.items[1].quantity, Some(3));
        let second = issue(&mut s, patient, r);
        assert_eq!(second.repeats, Some(first.id.clone()));

        // Prescription-only since then.
        new.supply = Supply::Rx;
        s.save_product(Some(&other.id), &new).unwrap();
        let r = s.repeat_sheet(patient, &second.id).unwrap();
        assert_eq!(r.changes[0].fields, ["Abgabe"]);
        let e = s.preview_sheet(patient, &r.draft).unwrap_err().to_string();
        assert!(e.contains("§ 48 AMG"), "{e}");

        s.withdraw_sheet(&second.id, "falsche Packung").unwrap();
        let r = s.repeat_sheet(patient, &second.id).unwrap();
        assert_eq!(r.withdrawn, "falsche Packung");
    }

    /// A new price is a new version of the product, but nothing on the sheet
    /// is different.
    #[test]
    fn a_new_price_is_no_change_for_a_sheet() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = s
            .save_product(None, &data("Mittel A", Supply::Free))
            .unwrap();
        let first = issue(&mut s, patient, &draft(vec![item(&p)]));
        s.set_sells_products(true).unwrap();
        let price = SalePrice {
            amount: Cents(1_290),
            vat: VatKind::Standard,
        };
        s.set_product_price(&p.id, Some(price)).unwrap();
        let again = s.repeat_sheet(patient, &first.id).unwrap();
        assert_eq!(again.changes, []);
        assert_eq!(again.draft.items[0].product.as_ref().unwrap().version, 2);
        issue(&mut s, patient, &again.draft);
    }

    /// Threat T54.
    #[test]
    fn a_sheet_is_repeated_for_the_same_patient_only() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = product(&mut s, "Mittel A");
        let sheet = issue(&mut s, patient, &draft(vec![item(&p)]));
        let other = s
            .create_patient(&MasterData::new(
                "Beispiel",
                "Eva",
                jiff::civil::date(1980, 1, 1),
            ))
            .unwrap()
            .id;
        assert!(s.repeat_sheet(other, &sheet.id).is_err());
        let r = s.repeat_sheet(patient, &sheet.id).unwrap();
        let wrong = s.preview_sheet(other, &r.draft).unwrap();
        assert!(s.issue_sheet(&wrong).is_err());
        assert_eq!(s.sheets(other, None).unwrap(), []);
    }

    #[test]
    fn req_rx_10_the_text_is_printed_as_it_was_typed() {
        let (_tmp, _dir, mut s, patient) = setup();
        s.save_snippet("abend", "abends 1 Tasse #nach dem Essen")
            .unwrap();
        s.save_snippet("nach", "DARF NICHT EINGESETZT WERDEN")
            .unwrap();
        let typed = "½ TL – dann  2 x\n  *nicht* mehr als 3; #abend #unbekannt";
        let mut d = draft(vec![SheetItem {
            name: "Kamillentee".into(),
            quantity: Some(1),
            instructions: typed.into(),
            ..SheetItem::default()
        }]);
        d.note = "#abend".into();
        let expanded = "abends 1 Tasse #nach dem Essen";
        let sheet = issue(&mut s, patient, &d);
        let doc = printed(&s, &sheet);
        assert_eq!(doc.items[0].instructions, typed.replace("#abend", expanded));
        assert_eq!(doc.note, expanded);
        assert_eq!(sheet.items[0].instructions, doc.items[0].instructions);
    }

    #[test]
    fn req_rx_11_a_withdrawn_sheet_is_marked_on_the_card() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = product(&mut s, "Quittensalbe");
        let sheet = issue(&mut s, patient, &draft(vec![item(&p)]));
        s.withdraw_sheet(&sheet.id, "falsches Mittel").unwrap();
        let entry = s.timeline(patient, 5, None).unwrap().remove(0);
        assert!(entry.body.starts_with("Zurückgezogen am "));
        let hits = s.fulltext_search("Quittensalbe", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(s.entry_history(sheet.entry_id).unwrap().len(), 2);
        assert!(s.sheets(patient, None).unwrap()[0].withdrawn.is_some());
        assert!(s.sheet_document(&sheet.id).is_ok());
    }

    #[test]
    fn a_blocked_record_gets_no_sheet() {
        let (_tmp, _dir, mut s, patient) = setup();
        let p = product(&mut s, "Mittel A");
        let d = draft(vec![item(&p)]);
        let sheet = issue(&mut s, patient, &d);
        let shown = s.preview_sheet(patient, &d).unwrap();
        s.set_blocked(patient, true, "Widerspruch").unwrap();
        let blocked = |r: Result<(), AppError>| matches!(r, Err(AppError::RecordBlocked));
        assert!(blocked(s.sheet_proposal(patient).map(drop)));
        assert!(blocked(s.repeat_sheet(patient, &sheet.id).map(drop)));
        assert!(blocked(s.save_sheet_draft(patient, &d)));
        assert!(blocked(s.preview_sheet(patient, &d).map(drop)));
        assert!(blocked(s.issue_sheet(&shown).map(drop)));
        assert!(blocked(s.withdraw_sheet(&sheet.id, "x").map(drop)));
        // The Inhaber who has it open with a reason still reads it.
        assert_eq!(s.sheets(patient, None).unwrap().len(), 1);
        s.sheet_document(&sheet.id).unwrap();
    }

    /// Section 6 of the specification, one line per action and role.
    #[test]
    fn req_rx_16_rights_of_each_role() {
        let (_tmp, dir, mut s, patient) = setup();
        let p = s
            .save_product(None, &data("Mittel A", Supply::Free))
            .unwrap();
        s.set_sells_products(true).unwrap();
        let d = draft(vec![item(&p)]);
        let shown = s.preview_sheet(patient, &d).unwrap();
        let sheet = issue(&mut s, patient, &d);
        for role in [Role::Therapeut, Role::Empfang, Role::Abrechnung] {
            s.create_user(role.as_str(), role.as_str(), role, PASSWORD)
                .unwrap();
        }
        drop(s);
        let price = SalePrice {
            amount: Cents(500),
            vat: VatKind::Reduced,
        };
        for (login, treats, bills) in [
            ("erika", true, true),
            ("Therapeut", true, false),
            ("Empfang", false, false),
            ("Abrechnung", false, true),
        ] {
            let mut s = Session::unlock_with_kdf(&dir, login, PASSWORD, KDF).unwrap();
            let check = |what: &str, allowed: bool, r: Result<(), AppError>| {
                let forbidden = matches!(r, Err(AppError::Forbidden));
                assert_eq!(!forbidden, allowed, "{login}: {what}: {r:?}");
            };
            let list = treats || bills;
            check("list", list, s.products(true).map(drop));
            check("search", list, s.search_products("a", 5).map(drop));
            check("product", list, s.product(&p.id).map(drop));
            check("versions", list, s.product_history(&p.id).map(drop));
            check(
                "edit",
                treats,
                s.save_product(Some(&p.id), &p.data).map(drop),
            );
            check(
                "price",
                bills,
                s.set_product_price(&p.id, Some(price)).map(drop),
            );
            check("switch", login == "erika", s.set_sells_products(true));

            check("see", treats, s.sheets(patient, None).map(drop));
            check("reprint", treats, s.sheet_document(&sheet.id).map(drop));
            check("write", treats, s.sheet_proposal(patient).map(drop));
            check(
                "repeat",
                treats,
                s.repeat_sheet(patient, &sheet.id).map(drop),
            );
            check("draft", treats, s.save_sheet_draft(patient, &d));
            check("discard", treats, s.delete_sheet_draft(patient));
            check("preview", treats, s.preview_sheet(patient, &d).map(drop));
            check("issue", treats, s.issue_sheet(&shown).map(drop));
            check(
                "withdraw",
                treats,
                s.withdraw_sheet(&sheet.id, "x").map(drop),
            );
        }
    }

    /// Who treats signs in their own name (assumption A-48).
    #[test]
    fn the_sheet_is_signed_by_who_is_logged_in() {
        let (_tmp, dir, mut s, patient) = setup();
        let p = product(&mut s, "Mittel A");
        let d = draft(vec![item(&p)]);
        let shown = s.preview_sheet(patient, &d).unwrap();
        s.create_user("tom", "Tom Beispiel", Role::Therapeut, PASSWORD)
            .unwrap();
        drop(s);
        let mut tom = Session::unlock_with_kdf(&dir, "tom", PASSWORD, KDF).unwrap();
        // Not with the name of somebody else.
        assert!(outdated(&tom.issue_sheet(&shown)));
        let sheet = issue(&mut tom, patient, &d);
        assert_eq!(printed(&tom, &sheet).signer, "Tom Beispiel");
        assert_eq!(sheet.author_name, "Tom Beispiel");
    }

    /// Two people of one practice may have different professions.
    #[test]
    fn each_account_can_have_its_own_profession() {
        let (_tmp, dir, mut s, patient) = setup();
        let d = draft(vec![item(&product(&mut s, "Mittel A"))]);
        let tom = s
            .create_user("tom", "Tom Beispiel", Role::Therapeut, PASSWORD)
            .unwrap()
            .id;
        let own = "Heilpraktiker (Psychotherapie)";
        s.set_user_profession(tom, " Heilpraktiker  (Psychotherapie) ")
            .unwrap();
        assert_eq!(s.user_profession(tom).unwrap(), own);
        // Not for everybody else.
        let mine = issue(&mut s, patient, &d);
        assert_eq!(printed(&s, &mine).profession, "Heilpraktikerin");
        assert!(s.set_user_profession(tom, &"x".repeat(201)).is_err());
        assert!(
            s.set_user_profession(openprax_domain::UserId::new(), "x")
                .is_err()
        );
        drop(s);

        let mut s = Session::unlock_with_kdf(&dir, "tom", PASSWORD, KDF).unwrap();
        let sheet = issue(&mut s, patient, &d);
        assert_eq!(printed(&s, &sheet).profession, own);
        let pdf = s.sheet_document(&sheet.id).unwrap();
        assert!(matches!(
            s.set_user_profession(tom, "Arzt"),
            Err(AppError::Forbidden)
        ));
        assert!(matches!(s.rename_user(tom, "x"), Err(AppError::Forbidden)));
        assert!(s.user_profession(tom).is_err() && s.former_names(tom).is_err());
        drop(s);

        // Taken away again: that of the practice. The old sheet stays.
        let mut s = Session::unlock_with_kdf(&dir, "erika", PASSWORD, KDF).unwrap();
        s.set_user_profession(tom, "").unwrap();
        s.rename_user(tom, "Tom Neumann").unwrap();
        drop(s);
        let mut s = Session::unlock_with_kdf(&dir, "tom", PASSWORD, KDF).unwrap();
        let second = issue(&mut s, patient, &d);
        assert_eq!(printed(&s, &second).profession, "Heilpraktikerin");
        assert_eq!(printed(&s, &second).signer, "Tom Neumann");
        assert_eq!(printed(&s, &sheet).signer, "Tom Beispiel");
        assert!(s.sheet_document(&sheet.id).unwrap() == pdf);
    }

    #[test]
    fn a_corrected_name_leaves_the_former_one_readable() {
        let (_tmp, _dir, mut s, _) = setup();
        let me = s.me();
        s.rename_user(me, " Erika  Musterfrau ").unwrap();
        assert_eq!(s.user().display_name, "Erika Musterfrau");
        s.rename_user(me, "Erika Musterfrau").unwrap();
        s.rename_user(me, "Erika Muster").unwrap();
        let day = german(today());
        assert_eq!(
            s.former_names(me).unwrap(),
            format!("Erika (bis {day})\nErika Musterfrau (bis {day})")
        );
        for bad in ["", "  ", &"x".repeat(201)] {
            assert!(s.rename_user(me, bad).is_err());
        }

        // Both or neither.
        s.set_name_and_profession(me, "Erika Neu", "Heilpraktikerin")
            .unwrap();
        for (name, profession) in [("", "Arzt"), ("Anders", &*"x".repeat(201))] {
            assert!(s.set_name_and_profession(me, name, profession).is_err());
        }
        assert_eq!(s.user().display_name, "Erika Neu");
        assert_eq!(s.user_profession(me).unwrap(), "Heilpraktikerin");
        assert!(s.store.verify_chain(None).unwrap().is_ok());
    }

    #[test]
    fn req_rx_15_no_prices_until_selling_is_switched_on() {
        let (_tmp, _dir, mut s, _) = setup();
        let p = s
            .save_product(None, &data("Mittel A", Supply::NoMedicine))
            .unwrap();
        let price = Some(SalePrice {
            amount: Cents(500),
            vat: VatKind::Standard,
        });
        assert!(!s.sells_products().unwrap());
        assert!(s.set_product_price(&p.id, price).is_err());
        s.set_sells_products(true).unwrap();
        assert_eq!(s.set_product_price(&p.id, price).unwrap().price, price);
        s.set_sells_products(false).unwrap();
        assert_eq!(s.set_product_price(&p.id, None).unwrap().price, None);
    }
}
