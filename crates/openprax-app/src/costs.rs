//! Information on the expected costs with an agreement on the fees
//! (§ 630c Abs. 3 BGB) and the price list for the practice (§ 12 `PAngV`),
//! P4-17.

use jiff::civil::Date;
use openprax_docs::costs::{CostDoc, PriceListDoc, PriceRow, cost_pdf, price_list_pdf};
use openprax_docs::invoice::LetterHead;
use openprax_domain::billing::VatKind;
use openprax_domain::consent::ConsentKind;
use openprax_domain::{Cents, PatientId, Permission};
use openprax_store::StoreError;
use openprax_store::patient_files::Attachment;
use openprax_store::retention::today;
use openprax_store::services::PerformedData;

use crate::billing::{
    BillingSettings, address_of, german, is_minor, patient_line, recipient_lines,
};
use crate::{AppError, Session};

const TITLE: &str = "Kosteninformation und Honorarvereinbarung";

/// `kinds` with the day each service is given.
fn vat_note(
    kinds: impl IntoIterator<Item = (VatKind, Date)>,
    settings: &BillingSettings,
) -> String {
    let taxed = kinds.into_iter().any(|(kind, day)| {
        kind.for_practice(settings.is_small_business(day))
            .exemption_note()
            .is_none()
    });
    if taxed {
        "Alle Preise sind Endpreise, einschließlich Umsatzsteuer, soweit sie anfällt."
    } else {
        "Alle Preise sind Endpreise, Umsatzsteuer fällt nicht an."
    }
    .into()
}

impl Session {
    /// Practice as printed here. Bank details would look like a request to pay.
    fn plain_letterhead(&self, s: &BillingSettings) -> Result<LetterHead, AppError> {
        Ok(LetterHead {
            tax_number: String::new(),
            iban: String::new(),
            bic: String::new(),
            bank: String::new(),
            ..self.letterhead(s)?
        })
    }

    /// Puts the information on the expected costs into the record as a PDF.
    /// The quantity of a service is how often it is expected. `handed_out`
    /// also notes on the card that the patient got it today.
    pub fn create_cost_information(
        &mut self,
        patient: PatientId,
        services: &[PerformedData],
        handed_out: bool,
    ) -> Result<Attachment, AppError> {
        self.require(Permission::RecordServices)?;
        self.require(Permission::WriteClinical)?;
        self.check_not_blocked(patient)?;
        let services = services
            .iter()
            .map(PerformedData::checked)
            .collect::<Result<Vec<_>, _>>()?;
        if services.is_empty() {
            return Err(AppError::Store(StoreError::Invalid(
                "Bitte mindestens eine Leistung auswählen.".into(),
            )));
        }
        let data = self.store.patient(patient)?.ok_or(AppError::NotFound)?.data;
        let settings = self.billing_settings()?;
        let day = today();
        let total = services.iter().fold(Cents::ZERO, |sum, s| sum + s.amount());
        let doc = CostDoc {
            practice: self.plain_letterhead(&settings)?,
            title: TITLE.into(),
            date: german(day),
            recipient: recipient_lines(&address_of(&data)),
            patient: patient_line(&data),
            rows: services
                .iter()
                .map(|s| PriceRow {
                    number: s.number.clone(),
                    title: s.title.clone(),
                    by_analogy: s.by_analogy,
                    fee: s.fee.to_string(),
                    quantity: s.quantity,
                    amount: s.amount().to_string(),
                })
                .collect(),
            total: total.to_string(),
            vat_note: vat_note(services.iter().map(|s| (s.vat, s.day)), &settings),
            signer: match data.birth_date {
                Some(birth) if is_minor(birth, day) => "Unterschrift der Sorgeberechtigten",
                Some(_) => "Unterschrift Patientin oder Patient",
                None => "Unterschrift (bei Minderjährigen: Sorgeberechtigte)",
            }
            .into(),
            draft: false,
        };
        let pdf = cost_pdf(&doc)?;
        let file = self.add_attachment(patient, &format!("Kosteninformation {day}.pdf"), &pdf)?;
        if handed_out {
            self.add_consent(patient, ConsentKind::Kosteninformation, day, Some(&file.id))?;
        }
        Ok(file)
    }

    /// The services offered with their prices, to hang up or lay out.
    pub fn price_list_pdf(&self) -> Result<Vec<u8>, AppError> {
        self.require(Permission::RecordServices)?;
        let services = self.services(false)?;
        if services.is_empty() {
            return Err(AppError::Store(StoreError::Invalid(
                "Die Preisliste ist noch leer.".into(),
            )));
        }
        let settings = self.billing_settings()?;
        Ok(price_list_pdf(&PriceListDoc {
            practice: self.plain_letterhead(&settings)?,
            title: "Preisliste".into(),
            date: german(today()),
            rows: services
                .iter()
                .map(|s| PriceRow {
                    number: s.data.number.clone(),
                    title: s.data.title.clone(),
                    fee: s.data.fee.to_string(),
                    ..Default::default()
                })
                .collect(),
            vat_note: vat_note(services.iter().map(|s| (s.data.vat, today())), &settings),
            draft: false,
        })?)
    }
}

#[cfg(test)]
mod tests {
    use openprax_domain::Role;

    use super::*;
    use crate::ServiceData;
    use crate::billing::tests::{KDF, service, setup};

    #[test]
    fn the_cost_information_is_kept_with_the_record() {
        let (_tmp, dir, mut s, patient) = setup();
        let items = [PerformedData {
            quantity: 6,
            ..service("Akupunktur", 2_600, VatKind::Healing)
        }];
        assert!(s.create_cost_information(patient, &[], true).is_err());
        let kind = ConsentKind::Kosteninformation;

        let file = s.create_cost_information(patient, &items, false).unwrap();
        assert_eq!(file.mime, "application/pdf");
        assert_eq!(file.filename, format!("Kosteninformation {}.pdf", today()));
        assert!(!s.has_consent(patient, kind).unwrap(), "not handed out yet");

        let file = s.create_cost_information(patient, &items, true).unwrap();
        let noted = s.consents(patient).unwrap();
        assert_eq!(noted.len(), 1);
        assert_eq!(noted[0].kind, kind);
        assert_eq!(noted[0].document_id.as_deref(), Some(file.id.as_str()));
        assert!(
            s.performed_services(patient).unwrap().is_empty(),
            "an estimate is not a service"
        );
        let wrong = PerformedData {
            quantity: 0,
            ..items[0].clone()
        };
        assert!(s.create_cost_information(patient, &[wrong], false).is_err());
        assert_eq!(s.attachments(patient).unwrap().len(), 2);
        assert!(s.verify(None).unwrap().0.is_ok());

        for (login, role) in [("ada", Role::Abrechnung), ("tom", Role::Therapeut)] {
            s.create_user(login, login, role, "ein-langes-passwort")
                .unwrap();
        }
        drop(s);
        let sign_in =
            |login| Session::unlock_with_kdf(&dir, login, "ein-langes-passwort", KDF).unwrap();
        let mut ada = sign_in("ada");
        assert!(matches!(
            ada.create_cost_information(patient, &items, false),
            Err(AppError::Forbidden)
        ));
        drop(ada);
        let mut tom = sign_in("tom");
        tom.create_cost_information(patient, &items, true).unwrap();
    }

    #[test]
    fn a_price_list_needs_prices() {
        let (_tmp, _dir, mut s, _) = setup();
        assert!(s.price_list_pdf().is_err());
        s.save_service(
            None,
            &ServiceData {
                number: "21.1".into(),
                title: "Akupunktur".into(),
                fee: Cents(2_600),
                vat: VatKind::Healing,
                active: true,
            },
        )
        .unwrap();
        assert!(s.price_list_pdf().unwrap().starts_with(b"%PDF"));
    }

    #[test]
    fn what_is_said_about_tax() {
        let taxed = |kinds: &[VatKind], small| {
            let settings = BillingSettings {
                small_business: small,
                ..BillingSettings::default()
            };
            vat_note(kinds.iter().map(|k| (*k, today())), &settings)
        };
        let mixed = [VatKind::Healing, VatKind::Standard];
        assert!(taxed(&mixed, false).contains("einschließlich"));
        assert!(taxed(&mixed, true).contains("fällt nicht an"));
        assert!(taxed(&[VatKind::Healing], false).contains("fällt nicht an"));
    }
}
