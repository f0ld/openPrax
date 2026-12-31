//! What a bank statement says beyond invoices, booked in the form of the
//! accounting (P7-15). All data is invented.

use openprax_domain::accounting::ReceiptKind;

use super::*;
use crate::Billing;

const POWER: &str = "Stadtwerke Beispiel, 59,50 € als Ausgabe buchen";

fn statement(bill: &str, amount: &str) -> String {
    let day = today();
    let entry = |amount: &str, kind: &str, who: &str, text: &str| {
        let role = if kind == "DBIT" { "Cdtr" } else { "Dbtr" };
        format!(
            "<Ntry><Amt Ccy=\"EUR\">{amount}</Amt><CdtDbtInd>{kind}</CdtDbtInd><Sts>BOOK</Sts>\
             <BookgDt><Dt>{day}</Dt></BookgDt><NtryDtls><TxDtls><RltdPties><{role}><Nm>{who}</Nm>\
             </{role}></RltdPties><RmtInf><Ustrd>{text}</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>"
        )
    };
    format!(
        "<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id></Acct>\
         {}{}{}{}{}</Stmt></BkToCstmrStmt></Document>",
        entry("35.00", "CRDT", "Versicherung Beispiel", "Erstattung"),
        entry("59.50", "DBIT", "Stadtwerke Beispiel", "Strom Praxis"),
        entry("12.34", "DBIT", "Kino am Markt", "Privates"),
        entry(
            amount,
            "DBIT",
            "Zahlungsdienst",
            &format!("Rechnung {bill}")
        ),
        entry("61.00", "DBIT", "Stadtwerke Beispiel", "Strom Abschlag"),
    )
}

fn debits(ui: &AppWindow) -> Vec<String> {
    let rows = ui.global::<Billing>().get_debit_rows();
    rows.iter()
        .map(|r| format!("{} {}", r.payee, r.amount))
        .collect()
}

fn note(ui: &AppWindow, amount: &str) -> String {
    let rows = ui.global::<Billing>().get_debit_rows();
    let row = rows.iter().find(|r| r.amount.starts_with(amount));
    row.expect("a debit of this amount").note.into()
}

fn drafts() -> usize {
    session(|s| s.booking_drafts().unwrap().len())
}

/// Back on the statement, on the same side of it.
async fn back_on(ui: &AppWindow, side: i32) {
    until("the statement", || ui.get_page() == "billing").await;
    let b = ui.global::<Billing>();
    assert_eq!((b.get_tab().as_str(), b.get_bank_side()), ("bank", side));
    assert!(b.get_bank_loaded(), "{}", b.get_message());
    sleep(Duration::from_millis(30)).await;
}

pub async fn all(ui: &AppWindow, dir: &Path) {
    let (bill, amount) = session(|s| {
        let waiting = s.receipts(ReceiptFilter::Open).unwrap();
        let mut bills = waiting
            .iter()
            .filter(|r| r.kind == ReceiptKind::EInvoice && r.name == "rechnung.xml")
            .filter_map(|r| s.receipt_einvoice(&r.id).unwrap());
        let e = bills.next().expect("the e-invoice waits");
        (e.number, e.payable)
    });
    let amount = amount.plain().replace(',', ".");
    let file = dir.join("auszug-ausgaben.xml");
    std::fs::write(&file, statement(&bill, &amount)).unwrap();
    let b = ui.global::<Billing>();
    b.invoke_load("bank".into());
    b.set_bank_loaded(false);
    b.set_bank_path(file.to_string_lossy().into_owned().into());
    b.invoke_bank_read();
    assert!(!b.get_message_is_error(), "{}", b.get_message());
    assert!(
        !b.get_summary().contains("Abbuchung"),
        "a list of their own"
    );
    press(ui, "Abbuchungen (4)");
    assert_eq!(b.get_debit_summary(), "4 Abbuchungen.");

    a_debit_without_a_bill(ui).await;
    a_debit_with_its_bill(ui, &bill).await;
    a_bill_found_later(ui, dir).await;
    other_income(ui).await;
}

/// Looked at and left, typed and left, booked.
async fn a_debit_without_a_bill(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    let f = ui.global::<Form>();
    let before = drafts();
    press(ui, POWER);
    focus_on(ui, "Kategorie 1").await;
    assert_eq!(ui.get_page(), "accounting");
    assert_eq!(
        (f.get_party().as_str(), f.get_day()),
        (
            "Stadtwerke Beispiel",
            today().strftime("%d.%m.%Y").to_string().into()
        )
    );
    el_containing(ui, "Vom Kontoauszug: 59,50 € an Stadtwerke Beispiel.");
    shortcut(ui, &[], Key::Escape);
    back_on(ui, 1).await;
    assert_eq!(drafts(), before, "nothing is stored by looking at it");

    press(ui, POWER);
    focus_on(ui, "Kategorie 1").await;
    choose(ui, "Kategorie 1", "Praxisbedarf und Übriges").await;
    shortcut(ui, &[], Key::Escape);
    back_on(ui, 1).await;
    assert_eq!(drafts(), before + 1);
    // The other one of the same name has a form of its own.
    press(ui, "Stadtwerke Beispiel, 61,00 € als Ausgabe buchen");
    focus_on(ui, "Kategorie 1").await;
    let amounts = |ui: &AppWindow| ui.global::<Form>().get_lines().row_data(0).unwrap().amount;
    assert_eq!(amounts(ui), "61,00");
    shortcut(ui, &[], Key::Escape);
    back_on(ui, 1).await;
    press(ui, POWER);
    focus_on(ui, "Kategorie 1").await;
    el_containing(ui, "Ihre Eingaben von vorhin");
    assert_eq!(
        el(ui, "Kategorie 1").accessible_value().as_deref(),
        Some("Praxisbedarf und Übriges")
    );
    // The booking takes the whole of the entry.
    choose(ui, "Umsatzsteuer 1", "19 %").await;
    fill(ui, "Betrag 1", "50");
    submit(ui);
    el_containing(ui, "auf dem Kontoauszug stehen 59,50 €");
    fill(ui, "Betrag 1", "59,50");
    submit(ui);
    back_on(ui, 1).await;
    assert!(
        b.get_message().starts_with("Gebucht als"),
        "{}",
        b.get_message()
    );
    assert_eq!(drafts(), before);
    let booked = last();
    let bank = booked.bank.as_ref().expect("the entry of the statement");
    assert_eq!((bank.amount, gross(&booked)), (Cents(5_950), Cents(5_950)));
    assert_eq!(debits(ui).len(), 3, "{:?}", debits(ui));
    assert!(b.get_debit_summary().contains("1 schon gebucht"));
    assert_eq!(
        note(ui, "61,00"),
        "Zuletzt gebucht als „Praxisbedarf und Übriges“."
    );
}

async fn a_debit_with_its_bill(ui: &AppWindow, bill: &str) {
    let rows = debits(ui);
    let row = rows.iter().find(|r| r.starts_with("Zahlungsdienst"));
    let label = row.unwrap().replacen("dienst ", "dienst, ", 1);
    assert!(note(ui, "264,88").contains("passt dazu"), "{bill}");
    press(ui, &format!("{label} als Ausgabe buchen"));
    focus_on(ui, "Kategorie 1").await;
    let f = ui.global::<Form>();
    assert!(ui.global::<Receipts>().get_selected(), "beside its bill");
    // Name and amounts are of the bill, the day is that of the payment.
    assert_ne!(f.get_party(), "Zahlungsdienst");
    assert_eq!(f.get_day(), today().strftime("%d.%m.%Y").to_string());
    assert_eq!(f.get_lines().row_count(), 2);
    el_containing(ui, "Vom Kontoauszug: 264,88 €");
    choose(ui, "Kategorie 1", "Praxisbedarf und Übriges").await;
    choose(ui, "Kategorie 2", "Praxisbedarf und Übriges").await;
    submit(ui);
    back_on(ui, 1).await;
    let booked = bookings().into_iter().max_by_key(|b| b.number).unwrap();
    assert_eq!(booked.receipts.len(), 1);
    assert_eq!(booked.data.bank.unwrap().name, "Zahlungsdienst");
    assert_eq!(debits(ui).len(), 2);
}

/// The bill comes when the form is open already, or one is written by hand.
async fn a_bill_found_later(ui: &AppWindow, dir: &Path) {
    let before = drafts();
    press(ui, "Stadtwerke Beispiel, 61,00 € als Ausgabe buchen");
    focus_on(ui, "Kategorie 1").await;
    let category = || el(ui, "Kategorie 1").accessible_value();
    assert_eq!(category().as_deref(), Some("Praxisbedarf und Übriges"));
    choose(ui, "Kategorie 1", "Laufende EDV-Kosten").await;
    press(ui, "Eigenbeleg erstellen");
    focus_on(ui, "Gezahlt an").await;
    let r = ui.global::<Receipts>();
    assert_eq!(
        (r.get_own_party().as_str(), r.get_own_amount().as_str()),
        ("Stadtwerke Beispiel", "61,00")
    );
    press(ui, "Abbrechen");
    focus_on(ui, "Kategorie 1").await;
    assert_eq!(category().as_deref(), Some("Laufende EDV-Kosten"));
    // Rather the file after all.
    assert!(receipts_ui::dropped(ui, &pdf(dir, "abschlag.pdf")));
    assert!(r.get_selected());
    el_containing(ui, "Vom Kontoauszug: 61,00 € an Stadtwerke Beispiel.");
    assert_eq!(category().as_deref(), Some("Laufende EDV-Kosten"));
    sleep(Duration::from_millis(600)).await;
    assert_eq!(drafts(), before + 1, "one draft, with the receipt");
    shortcut(ui, &[], Key::Escape);
    back_on(ui, 1).await;

    press(ui, "Stadtwerke Beispiel, 61,00 € als Ausgabe buchen");
    focus_on(ui, "Kategorie 1").await;
    assert!(r.get_title().ends_with("abschlag.pdf"));
    assert_eq!(category().as_deref(), Some("Laufende EDV-Kosten"));
    submit(ui);
    back_on(ui, 1).await;
    let booked = bookings().into_iter().max_by_key(|b| b.number).unwrap();
    assert_eq!((booked.receipts.len(), drafts()), (1, before));
    assert_eq!(booked.data.bank.unwrap().amount, Cents(6_100));
    // Later the page belongs to no payment any more.
    expense_key(ui);
    focus_on(ui, "Name").await;
    assert_eq!(ui.global::<Form>().get_receipts(), "Ohne Beleg.");
    shortcut(ui, &[], Key::Escape);
    assert_eq!(ui.get_page(), "accounting");
    ui.global::<Billing>().invoke_load("bank".into());
    back_on(ui, 1).await;
}

async fn other_income(ui: &AppWindow) {
    let b = ui.global::<Billing>();
    press(ui, "Zahlungseingänge");
    b.set_bank_show_others(true);
    b.invoke_bank_filter();
    sleep(Duration::from_millis(30)).await;
    press(
        ui,
        "Versicherung Beispiel, 35,00 € als andere Einnahme buchen",
    );
    focus_on(ui, "Kategorie 1").await;
    assert_eq!(ui.global::<Form>().get_direction(), 1);
    el_containing(ui, "Vom Kontoauszug: 35,00 € von Versicherung Beispiel.");
    choose(ui, "Kategorie 1", "Sonstige Einnahmen ohne Umsatzsteuer").await;
    submit(ui);
    back_on(ui, 0).await;
    assert_eq!(gross(&last()), Cents(-3_500));
    assert!(b.get_summary().contains("1 schon gebucht"));
}
