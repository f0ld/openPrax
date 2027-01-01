//! Development aid: drives the real UI through every screen and writes a PNG
//! snapshot of each into `$OPENPRAX_DEMO_DIR`. Uses synthetic data only.
//! Run with a throwaway `OPENPRAX_CONFIG` so the real configuration is untouched.

use std::cell::Cell;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model};

use crate::{
    AccessLog, AppWindow, Billing, Commands, Consents, Documents, Dx, Import, Patients, Records,
    Snippets, Svc, Users, demo_accounting, demo_calendar,
};

pub fn snapshot(ui: &AppWindow, dir: &std::path::Path, name: &str) {
    let Ok(buf) = ui.window().take_snapshot() else {
        eprintln!("demo: snapshot {name} failed");
        return;
    };
    let path = dir.join(format!("{name}.png"));
    let file = BufWriter::new(File::create(&path).expect("create snapshot"));
    let mut enc = png::Encoder::new(file, buf.width(), buf.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut w| w.write_image_data(buf.as_bytes()))
        .expect("write snapshot");
    println!("demo: {}", path.display());
}

/// Font scale for the rest of the walk-through: `OPENPRAX_DEMO_FONT_SCALE`
/// (1.0–2.0) checks every screen at large text sizes (P3-09).
pub fn font_scale() -> f32 {
    std::env::var("OPENPRAX_DEMO_FONT_SCALE")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .map_or(1.0, |f| f.clamp(1.0, 2.0))
}

/// The first step of the calendar; its script is in a file of its own.
const CALENDAR: u32 = 1000;
/// The step at which the pages of phase 6 begin.
const RX: u32 = 160;
/// The first step of the accounting; its script is in a file of its own.
const ACCOUNTING: u32 = 2000;

/// `OPENPRAX_DEMO_PART=calendar`: only the calendar.
fn only_calendar() -> bool {
    std::env::var("OPENPRAX_DEMO_PART").is_ok_and(|part| part == "calendar")
}

/// `OPENPRAX_DEMO_PART=accounting`: only the accounting.
fn only_accounting() -> bool {
    std::env::var("OPENPRAX_DEMO_PART").is_ok_and(|part| part == "accounting")
}

#[allow(clippy::too_many_lines)] // a linear script of UI steps
pub fn start(ui: &AppWindow) -> Option<slint::Timer> {
    let dir = PathBuf::from(std::env::var_os("OPENPRAX_DEMO_DIR")?);
    std::fs::create_dir_all(&dir).ok()?;
    // `OPENPRAX_DEMO_SIZE=1920x1050`: window size for the walk-through (P3-09).
    if let Some((w, h)) = std::env::var("OPENPRAX_DEMO_SIZE")
        .ok()
        .and_then(|v| {
            v.split_once('x')
                .map(|(w, h)| (w.parse::<f32>(), h.parse::<f32>()))
        })
        .and_then(|(w, h)| Some((w.ok()?, h.ok()?)))
    {
        ui.window().set_size(slint::LogicalSize::new(w, h));
    }
    let step = Rc::new(Cell::new(0u32));
    let patients = Cell::new(0);
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(400),
        move || {
            let ui = weak.unwrap();
            if ui.get_busy() {
                return;
            }
            // `OPENPRAX_DEMO_FROM=rx`: only what phase 6 needs, then its pages.
            if step.get() == 22 && std::env::var_os("OPENPRAX_DEMO_FROM").is_some() {
                step.set(RX);
            }
            let s = step.get();
            step.set(s + 1);
            match s {
                0 => snapshot(&ui, &dir, "01-willkommen"),
                1 => ui.invoke_setup_next(),
                2 => {
                    ui.set_practice_name("Naturheilpraxis Sonnenblume".into());
                    ui.set_owner_name("Erika Musterfrau".into());
                    ui.set_address("Lindenstraße 1, 12345 Musterstadt".into());
                    snapshot(&ui, &dir, "02-praxis");
                    ui.invoke_setup_next();
                }
                3 => {
                    ui.set_setup_login("erika".into());
                    ui.set_setup_password("ein-langes-passwort".into());
                    ui.set_setup_password2("ein-langes-passwort".into());
                    snapshot(&ui, &dir, "03-konto");
                    ui.invoke_setup_next();
                }
                4 => {
                    ui.set_data_dir(dir.join("praxis").to_string_lossy().into_owned().into());
                    ui.set_backup_dir(dir.join("usb").to_string_lossy().into_owned().into());
                    snapshot(&ui, &dir, "04-speicherorte");
                    ui.invoke_setup_next();
                }
                5 => {
                    ui.set_recovery_confirm("falsch".into());
                    ui.invoke_setup_next();
                    snapshot(&ui, &dir, "05-notfallschluessel-falsch");
                }
                6 => {
                    ui.set_recovery_confirm(ui.get_recovery_key());
                    ui.set_error("".into());
                    snapshot(&ui, &dir, "06-notfallschluessel");
                    ui.invoke_setup_next();
                }
                7 if only_calendar() => step.set(CALENDAR),
                7 if only_accounting() => step.set(ACCOUNTING),
                7 => {
                    snapshot(&ui, &dir, "07-start");
                    ui.invoke_backup_now();
                }
                8 => ui.invoke_test_restore(),
                9 => snapshot(&ui, &dir, "08-gesichert-getestet"),
                10 => {
                    ui.set_page("settings".into());
                    let sn = ui.global::<Snippets>();
                    sn.set_new_shortcut("aku".into());
                    sn.set_new_text("Akupunktur, 8 Nadeln, 20 Minuten Liegezeit.".into());
                    sn.invoke_save();
                    ui.set_dark(true);
                    ui.set_font_scale(1.3);
                    ui.invoke_settings_changed();
                }
                11 => snapshot(&ui, &dir, "09-einstellungen-dunkel-130"),
                12 => {
                    ui.invoke_lock();
                    ui.set_login("erika".into());
                    ui.set_password("falsches-passwort".into());
                    ui.invoke_unlock();
                }
                13 => snapshot(&ui, &dir, "10-entsperren-falsch"),
                14 => {
                    ui.set_password("ein-langes-passwort".into());
                    ui.invoke_unlock();
                }
                15 => {
                    snapshot(&ui, &dir, "11-wieder-entsperrt");
                    ui.set_dark(false);
                    ui.set_font_scale(font_scale());
                    ui.invoke_settings_changed();
                    ui.invoke_new_patient();
                }
                16 => {
                    let p = ui.global::<Patients>();
                    let mut f = p.get_form();
                    f.surname = "Müller".into();
                    f.given = "Anna Maria".into();
                    f.birth = "12.03.1980".into();
                    f.sex = 1;
                    f.insurance = 0;
                    f.insurer = "Debeka".into();
                    f.street = "Lindenstraße 4".into();
                    f.postcode = "79098".into();
                    f.city = "Freiburg".into();
                    f.phone = "0761 123456".into();
                    f.warnings = "Allergie: Pflaster, Nickel".into();
                    p.set_form(f);
                    snapshot(&ui, &dir, "12-neuer-patient");
                    p.invoke_save_form(false);
                }
                17 => {
                    let p = ui.global::<Patients>();
                    for text in [
                        "A: Seit drei Wochen zunehmende Erschöpfung, Einschlafen erschwert.",
                        "B: RR 125/80 mmHg, Puls 72/min. Zunge belegt.",
                        "D: Ein- und Durchschlafstörungen",
                        "T: #aku",
                        "Patientin verträgt die Behandlung gut. Termin in zwei Wochen.",
                    ] {
                        p.set_quick_text(text.into());
                        p.invoke_save_quick_entry();
                    }
                }
                18 => snapshot(&ui, &dir, "13-karteikarte"),
                19 => {
                    ui.invoke_new_patient();
                    let p = ui.global::<Patients>();
                    let mut f = p.get_form();
                    f.surname = "müller".into();
                    f.given = "Anna".into();
                    f.birth = "12.03.1980".into();
                    p.set_form(f);
                    p.invoke_save_form(false);
                }
                20 => snapshot(&ui, &dir, "14-doppelanlage"),
                21 => {
                    let p = ui.global::<Patients>();
                    p.invoke_cancel_form();
                    for (s, g, b) in [
                        ("Weiß", "Hannah", "01.07.1992"),
                        ("von Weizsäcker", "Clara", "23.11.1955"),
                        ("Öztürk", "Mehmet", "05.05.1975"),
                    ] {
                        ui.invoke_new_patient();
                        let mut f = p.get_form();
                        f.surname = s.into();
                        f.given = g.into();
                        f.birth = b.into();
                        p.set_form(f);
                        p.invoke_save_form(false);
                    }
                    ui.invoke_show_patients();
                    p.set_query("wei".into());
                    p.invoke_search("wei".into());
                }
                22 => snapshot(&ui, &dir, "15-suche-wei"),
                23 => {
                    let p = ui.global::<Patients>();
                    p.set_query("müller".into());
                    p.invoke_search("müller".into());
                    p.invoke_open(0);
                    p.set_quick_text("Entwurf: Patientin ruft wegen Terminverschiebung an".into());
                }
                30 => {
                    ui.invoke_lock();
                    ui.set_login("erika".into());
                    ui.set_password("ein-langes-passwort".into());
                    ui.invoke_unlock();
                }
                31 => {
                    let p = ui.global::<Patients>();
                    ui.invoke_show_patients();
                    p.set_query("müller".into());
                    p.invoke_search("müller".into());
                    p.invoke_open(0);
                }
                32 => {
                    snapshot(&ui, &dir, "16-entwurf-wiederhergestellt");
                    let p = ui.global::<Patients>();
                    p.invoke_select_entry(1);
                    p.set_edit_text("RR 130/80 mmHg, Puls 72/min. Zunge belegt.".into());
                    p.set_edit_reason("Messwert korrigiert".into());
                    snapshot(&ui, &dir, "17-korrektur");
                    p.invoke_save_correction();
                }
                33 => {
                    let p = ui.global::<Patients>();
                    p.invoke_select_entry(1);
                    p.invoke_open_history();
                }
                34 => snapshot(&ui, &dir, "18-verlauf"),
                35 => {
                    // Import a small synthetic code list through the settings field.
                    let list = dir.join("icd-test.csv");
                    std::fs::write(&list, "M54.5;Kreuzschmerz\nM54.4;Lumboischialgie\nG47.0;Ein- und Durchschlafstörungen\nR51;Kopfschmerz\n").unwrap();
                    let d = ui.global::<Dx>();
                    d.set_import_path(list.to_string_lossy().into_owned().into());
                    d.invoke_import();
                    ui.set_page("settings".into());
                }
                36 => {
                    snapshot(&ui, &dir, "19-icd-import");
                    let p = ui.global::<Patients>();
                    ui.invoke_show_patients();
                    p.set_query("müller".into());
                    p.invoke_search("müller".into());
                    p.invoke_open(0);
                    let d = ui.global::<Dx>();
                    d.set_open(true);
                    d.set_query("kreuz".into());
                    d.invoke_search("kreuz".into());
                }
                37 => {
                    let d = ui.global::<Dx>();
                    d.invoke_add(0);
                    d.invoke_set_laterality(0, 2);
                    d.set_free_text("Erschöpfungssyndrom".into());
                    d.invoke_add_free();
                    d.invoke_set_certainty(1, 1);
                    d.set_query("schlaf".into());
                    d.invoke_search("schlaf".into());
                }
                38 => {
                    snapshot(&ui, &dir, "20-diagnosen");
                    ui.global::<Dx>().invoke_save();
                }
                39 => snapshot(&ui, &dir, "21-karteikarte-diagnosen"),
                40 => {
                    // Synthetic attachments: a drawn test image and a minimal PDF.
                    let png = dir.join("Zungenbefund.png");
                    let img = image::RgbImage::from_fn(640, 400, |x, y| {
                        let r = u8::try_from(x * 255 / 640).unwrap_or(0);
                        let g = u8::try_from(y * 255 / 400).unwrap_or(0);
                        image::Rgb([r, g, 160])
                    });
                    img.save(&png).unwrap();
                    let pdf = dir.join("Laborbefund.pdf");
                    std::fs::write(&pdf, lab_report_pdf()).unwrap();
                    crate::patients_ui::attach_file(&ui, &pdf);
                    crate::patients_ui::attach_file(&ui, &png);
                }
                41 => {
                    snapshot(&ui, &dir, "22-anhaenge");
                    ui.global::<Patients>().invoke_open_attachment(0);
                }
                42 => {
                    snapshot(&ui, &dir, "23-bildvorschau");
                    let p = ui.global::<Patients>();
                    p.invoke_close_preview();
                    p.invoke_open_attachment(1);
                    p.set_export_path(dir.join("export-labor.pdf").to_string_lossy().into_owned().into());
                    p.invoke_export_attachment(false);
                }
                43 => {
                    snapshot(&ui, &dir, "24-export-bestaetigen");
                    let p = ui.global::<Patients>();
                    p.invoke_export_attachment(true);
                    p.invoke_preview_goto(2);
                }
                44 => {
                    snapshot(&ui, &dir, "24b-pdf-seite-2");
                    println!("demo: exported={}", dir.join("export-labor.pdf").exists());
                    ui.global::<Patients>().invoke_close_preview();
                    let c = ui.global::<Consents>();
                    c.set_adding(true);
                    c.set_new_kind(0); // Datenschutzhinweis erhalten
                    c.set_new_doc(2); // the scanned PDF
                    c.invoke_add();
                    c.set_adding(true);
                    c.set_new_kind(2); // Terminerinnerungen
                    c.invoke_add();
                    c.set_adding(true);
                    c.set_new_kind(1); // Kontakt per E-Mail
                    c.invoke_add();
                }
                45 => {
                    let c = ui.global::<Consents>();
                    c.invoke_request_revoke(1);
                }
                46 => {
                    snapshot(&ui, &dir, "25-widerruf-bestaetigen");
                    ui.global::<Consents>().invoke_confirm_revoke();
                }
                47 => snapshot(&ui, &dir, "26-einwilligungen"),
                48 => {
                    let scans = dir.join("scans");
                    std::fs::create_dir_all(&scans).unwrap();
                    let p = ui.global::<Patients>();
                    p.set_scan_dir(scans.to_string_lossy().into_owned().into());
                    p.invoke_save_scan_dir();
                    std::fs::write(scans.join("Scan_2026-11-05_001.pdf"), b"%PDF-1.4\n% synthetischer Scan\n").unwrap();
                }
                // 49..=64: idle while the 3 s poll sees the file twice.
                65 => snapshot(&ui, &dir, "27-scan-eingang"),
                66 => ui.global::<Patients>().invoke_assign_scan(0),
                67 => {
                    snapshot(&ui, &dir, "28-scan-zugeordnet");
                    println!("demo: scan original removed={}", !dir.join("scans/Scan_2026-11-05_001.pdf").exists());
                    ui.set_page("fulltext".into());
                    let p = ui.global::<Patients>();
                    p.set_ft_query("schlaf".into());
                    p.invoke_ft_search("schlaf".into());
                }
                // 68: the 300 ms search delay passes.
                69 => snapshot(&ui, &dir, "29-volltextsuche"),
                70 => {
                    let p = ui.global::<Patients>();
                    let last = i32::try_from(slint::Model::row_count(&p.get_ft_rows())).unwrap_or(1) - 1;
                    p.invoke_ft_open(last);
                }
                71 => snapshot(&ui, &dir, "30-treffer-in-karteikarte"),
                72 => {
                    ui.invoke_show_patients();
                    let c = ui.global::<Commands>();
                    c.set_query("sicher".into());
                    c.invoke_search("sicher".into());
                    c.set_open(true);
                }
                73 => {
                    snapshot(&ui, &dir, "31-befehlspalette-aktionen");
                    let c = ui.global::<Commands>();
                    c.set_query("müller".into());
                    c.invoke_search("müller".into());
                }
                74 => {
                    snapshot(&ui, &dir, "32-befehlspalette-patient");
                    let c = ui.global::<Commands>();
                    let last = i32::try_from(slint::Model::row_count(&c.get_rows())).unwrap_or(1) - 1;
                    c.invoke_run(last);
                }
                75 => {
                    println!("demo: palette opened page={}", ui.get_page());
                    ui.global::<Commands>().set_help_open(true);
                }
                76 => snapshot(&ui, &dir, "33-tastenkuerzel"),
                77 => {
                    ui.global::<Commands>().set_help_open(false);
                    let r = ui.global::<Records>();
                    r.set_closing(true);
                }
                78 => {
                    snapshot(&ui, &dir, "34-behandlung-abschliessen");
                    ui.global::<Records>().invoke_close_treatment();
                }
                79 => {
                    snapshot(&ui, &dir, "35-behandlung-abgeschlossen");
                    // A synthetic record whose retention ran out long ago.
                    crate::with_app(|app| {
                        if let crate::Phase::Unlocked(s) = &mut app.phase {
                            let p = s
                                .create_patient(&openprax_domain::patient::MasterData::new(
                                    "Altbestand",
                                    "Berta",
                                    jiff::civil::date(1941, 7, 9),
                                ))
                                .unwrap();
                            s.set_treatment_end(p.id, Some(jiff::civil::date(2014, 2, 28)))
                                .unwrap();
                        }
                    });
                    crate::records_ui::refresh_due(&ui);
                    ui.set_page("start".into());
                }
                80 => {
                    snapshot(&ui, &dir, "36-erinnerung-aufbewahrung");
                    ui.global::<Records>().invoke_load_review();
                }
                81 => {
                    snapshot(&ui, &dir, "37-aufbewahrung-pruefen");
                    ui.global::<Records>().invoke_review_open(0);
                }
                82 => {
                    let r = ui.global::<Records>();
                    r.set_extend_date("28.02.2034".into());
                    r.set_extend_reason("laufendes Verfahren".into());
                    r.set_extending(true);
                }
                83 => {
                    snapshot(&ui, &dir, "38-laenger-aufbewahren");
                    let r = ui.global::<Records>();
                    r.set_extending(false);
                    r.set_blocking(true);
                    r.set_block_reason("Löschwunsch der Patientin".into());
                }
                84 => {
                    snapshot(&ui, &dir, "39-akte-sperren");
                    ui.global::<Records>().invoke_block();
                }
                85 => {
                    snapshot(&ui, &dir, "40-akte-gesperrt");
                    ui.global::<Records>().invoke_load_review();
                    ui.global::<Records>().invoke_blocked_open(0);
                    ui.global::<Records>().set_open_reason("Prüfung der Löschung".into());
                }
                86 => {
                    snapshot(&ui, &dir, "41-gesperrte-akte-oeffnen");
                    ui.global::<Records>().invoke_confirm_open();
                    ui.global::<Records>().set_delete_confirm(true);
                }
                87 => {
                    snapshot(&ui, &dir, "42-loeschen-bestaetigen");
                    ui.global::<Records>().invoke_delete_record();
                }
                88 => {
                    snapshot(&ui, &dir, "43-loeschprotokoll");
                    ui.set_page("access-log".into());
                    ui.global::<AccessLog>().invoke_load();
                }
                89 => {
                    snapshot(&ui, &dir, "44-zugriffsprotokoll");
                    let c = ui.global::<Commands>();
                    c.invoke_search("müller".into());
                    let last = i32::try_from(slint::Model::row_count(&c.get_rows())).unwrap_or(1) - 1;
                    c.invoke_run(last);
                    ui.global::<AccessLog>().invoke_show_for_card();
                }
                90 => {
                    snapshot(&ui, &dir, "45-zugriffe-einer-akte");
                    ui.set_page("card".into());
                    let r = ui.global::<Records>();
                    r.invoke_pdf_prepare(false);
                    r.set_pdf_path(dir.join("karteikarte.pdf").to_string_lossy().into_owned().into());
                }
                91 => {
                    snapshot(&ui, &dir, "46-karteikarte-pdf");
                    ui.global::<Records>().invoke_pdf_save();
                }
                92 => {
                    snapshot(&ui, &dir, "47-pdf-gespeichert");
                    println!("demo: pdf={}", dir.join("karteikarte.pdf").exists());
                    let r = ui.global::<Records>();
                    r.invoke_pdf_prepare(true);
                    r.set_pdf_path(dir.join("datenauskunft.zip").to_string_lossy().into_owned().into());
                }
                93 => {
                    snapshot(&ui, &dir, "48-datenauskunft");
                    ui.global::<Records>().invoke_pdf_save();
                    println!("demo: zip={}", dir.join("datenauskunft.zip").exists());
                }
                94 => {
                    // Synthetic export of another program: Windows-1252, semicolons.
                    let csv = b"Name;Vorname;Geb.-Datum;Stra\xdfe;PLZ;Ort;Telefon privat;Kundennr.\r\n\
                        Schr\xf6der;J\xfcrgen;03.04.1955;Bahnhofstra\xdfe 2;79100;Freiburg;0761 22233;K-17\r\n\
                        Wei\xdf;Gr\xe9ta;1990-07-21;Am Markt 5;79098;Freiburg;;K-18\r\n\
                        M\xfcller;Anna Maria;12.03.1980;Lindenstra\xdfe 4;79098;Freiburg;0761 123456;K-19\r\n\
                        Ohnedatum;Otto;;Weg 1;79098;Freiburg;;K-20\r\n";
                    std::fs::write(dir.join("patienten.csv"), csv).unwrap();
                    let im = ui.global::<Import>();
                    im.invoke_open_page();
                    im.set_path(dir.join("patienten.csv").to_string_lossy().into_owned().into());
                    im.invoke_load();
                }
                95 => {
                    snapshot(&ui, &dir, "49-csv-import-pruefen");
                    ui.global::<Import>().invoke_run();
                }
                96 => {
                    snapshot(&ui, &dir, "50-csv-importiert");
                    let im = ui.global::<Import>();
                    // The export of `SoliPrax`, with invented people.
                    im.set_path(
                        concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../openprax-app/tests/fixtures/excel/patientendaten.xls"
                        )
                        .into(),
                    );
                    im.invoke_load();
                    snapshot(&ui, &dir, "50a-soliprax-pruefen");
                    im.invoke_run();
                    snapshot(&ui, &dir, "50a-soliprax-importiert");
                    records_from_soliprax(&ui, &dir);
                    im.set_path(
                        concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../openprax-app/tests/fixtures/access/praxis-2000-kennwort.mdb"
                        )
                        .into(),
                    );
                    im.invoke_load();
                    snapshot(&ui, &dir, "50b-access-kennwort");
                    im.set_password("Übung-1".into());
                    im.invoke_load();
                }
                97 => {
                    snapshot(&ui, &dir, "50c-access-tabelle");
                    // Keyboard only (P2-25): Tab to the Patienten entry in
                    // the sidebar and press Enter.
                    ui.set_page("start".into());
                    ui.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
                }
                98 => {
                    let tab = slint::platform::Key::Tab;
                    for _ in 0..4 {
                        ui.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: tab.into() });
                        ui.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: tab.into() });
                    }
                }
                99 => {
                    snapshot(&ui, &dir, "51-tastatur-fokus");
                    let enter = slint::platform::Key::Return;
                    ui.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: enter.into() });
                    ui.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: enter.into() });
                }
                100 => {
                    snapshot(&ui, &dir, "52-tastatur-enter");
                    println!("demo: keyboard page={}", ui.get_page());
                }
                101 => {
                    // User management (P3-07): create a Therapeut.
                    ui.set_page("users".into());
                    let u = ui.global::<Users>();
                    u.invoke_load();
                    u.set_new_name("Tom Beispiel".into());
                    u.set_new_login("tom".into());
                    u.set_new_role(1);
                    u.set_new_password("tom-sein-passwort".into());
                    u.set_new_password2("tom-sein-passwort".into());
                    u.invoke_create();
                }
                // 100..=105: Argon2id runs on the worker thread.
                108 => {
                    snapshot(&ui, &dir, "53-benutzer");
                    let u = ui.global::<Users>();
                    let tom = (0..u.get_rows().row_count())
                        .find(|&i| u.get_rows().row_data(i).is_some_and(|r| r.login == "tom"));
                    println!("demo: user created={}", tom.is_some());
                    if let Some(i) = tom.and_then(|i| i32::try_from(i).ok()) {
                        u.invoke_set_role(i, u.get_inhaber());
                        snapshot(&ui, &dir, "53b-inhaber-passwort");
                        u.invoke_set_role(i, 2); // Empfang
                        u.set_confirm_deactivate(i);
                    }
                }
                109 => {
                    snapshot(&ui, &dir, "54-benutzer-rolle-deaktivieren");
                    let d = ui.global::<Documents>();
                    d.invoke_load();
                    d.set_phone("0761 123456".into());
                    d.invoke_pick_state(1);
                    d.set_recipients("Labor Muster GmbH\nSteuerberatung Beispiel".into());
                    d.invoke_save_answers();
                }
                110 => {
                    snapshot(&ui, &dir, "55-datenschutz-unterlagen");
                    // Only the lower half, which does not fit on one screen.
                    ui.window().set_size(slint::PhysicalSize::new(1100, 2100));
                    ui.global::<Documents>().invoke_prepare(0);
                }
                111 => {
                    snapshot(&ui, &dir, "56-datenschutz-unterlagen-ganz");
                    ui.window().set_size(slint::PhysicalSize::new(1100, 720));
                }
                112 => {
                    // A drive that is missing, first noticed on closing (P3-32).
                    let usb = dir.join("usb");
                    std::fs::rename(&usb, dir.join("usb-abgezogen")).unwrap();
                    ui.window().dispatch_event(slint::platform::WindowEvent::CloseRequested);
                    snapshot(&ui, &dir, "57-schliessen-sicherung");
                }
                114 => {
                    snapshot(&ui, &dir, "58-schliessen-ziel-fehlt");
                    ui.invoke_close_cancel();
                    ui.set_page("start".into());
                    let mut info = ui.get_backup();
                    info.problems = "• Datensatz entry/0197… wurde außerhalb von openPrax verändert (Nr. 4711)".into();
                    ui.set_backup(info);
                }
                115 => {
                    snapshot(&ui, &dir, "59-start-warnungen");
                    let b = ui.global::<Billing>();
                    b.invoke_load("prices".into());
                    for (number, fee) in [("1", "15,00"), ("4", "18,50"), ("21.1", "26,00"), ("5", "9,00")] {
                        b.set_list_query(number.into());
                        b.invoke_list_search();
                        b.invoke_list_take(0);
                        b.set_price_fee(fee.into());
                        b.invoke_price_save();
                    }
                    for (name, rows) in [
                        ("Kasse Nord", "1;Eingehende Untersuchung;12,30;20,50\n4;Beratung;;18,00\n"),
                        ("Eigene Ziffern", "E1;Schröpfmassage;;28,00\nAKU-30;Akupunktur, 30 Minuten;;45,00\n"),
                    ] {
                        let file = dir.join(format!("{name}.csv"));
                        let _ = std::fs::write(&file, format!("Ziffer;Leistung;Betrag von;Betrag bis\n{rows}"));
                        b.set_import_name(name.into());
                        b.set_import_path(file.to_string_lossy().into_owned().into());
                        b.invoke_import_list();
                    }
                    b.set_list_index(0);
                    b.set_list_query("massage".into());
                    b.invoke_list_search();
                }
                116 => {
                    snapshot(&ui, &dir, "60-preisliste");
                    ui.global::<Billing>().invoke_price_start(1);
                    ui.global::<Billing>().set_price_fee("30,00".into());
                    ui.global::<Billing>().invoke_price_changed();
                }
                117 => {
                    snapshot(&ui, &dir, "61-preis-aendern");
                    let b = ui.global::<Billing>();
                    b.invoke_load("settings".into());
                    b.set_tax_number("06/123/45678".into());
                    b.set_profession("Heilpraktikerin".into());
                    b.set_iban("DE89370400440532013000".into());
                    b.set_bank("Musterbank".into());
                    b.set_default_closing("Vielen Dank für Ihr Vertrauen.\nErika Musterfrau".into());
                    b.set_reminder_fee("1,10".into());
                    b.invoke_save_settings();
                    snapshot(&ui, &dir, "61b-bankverbindung-passwort");
                    b.set_bank_password("ein-langes-passwort".into());
                    b.invoke_save_settings();
                }
                118 => {
                    snapshot(&ui, &dir, "62-rechnungsangaben");
                    println!("demo: settings={}", ui.global::<Billing>().get_settings_status());
                    crate::with_app(|app| {
                        if let crate::Phase::Unlocked(s) = &mut app.phase {
                            let p = s.search_patients("weiß", 1).unwrap().hits[0].id;
                            s.demo_invoice(p, 50, openprax_domain::Cents(5200)).unwrap();
                        }
                    });
                    open_mueller(&ui);
                    let v = ui.global::<Svc>();
                    v.invoke_start();
                    v.invoke_search("1".into());
                    v.invoke_add(0);
                    v.invoke_choose_source(2);
                    v.set_query("ak".into());
                    v.invoke_search("ak".into());
                }
                119 => {
                    snapshot(&ui, &dir, "63-leistung-suchen");
                    let v = ui.global::<Svc>();
                    v.invoke_add(0);
                    v.set_other_title("Schröpfen mit Schröpfkopfmassage".into());
                    v.set_other_fee("22,00".into());
                    v.invoke_add_other();
                    v.invoke_set_analogy(1, true);
                    v.invoke_set_quantity(1, "2".into());
                }
                120 => {
                    snapshot(&ui, &dir, "64-leistungen-erfassen");
                    ui.global::<Svc>().invoke_save();
                }
                121 => {
                    snapshot(&ui, &dir, "65-karteikarte-leistungen");
                    ui.global::<Svc>().invoke_write_invoice();
                }
                123 => {
                    snapshot(&ui, &dir, "66-rechnung-schreiben");
                    ui.global::<Billing>().set_confirm_issue(true);
                }
                124 => {
                    snapshot(&ui, &dir, "67-rechnung-bestaetigen");
                    ui.global::<Billing>().invoke_issue();
                }
                126 => {
                    snapshot(&ui, &dir, "68-rechnung");
                    ui.global::<Billing>().invoke_start("pay".into());
                }
                127 => {
                    snapshot(&ui, &dir, "69-zahlung");
                    let b = ui.global::<Billing>();
                    b.set_pay_amount("20".into());
                    b.set_pay_reference("Kontoauszug 12".into());
                    b.invoke_pay();
                }
                128 => {
                    snapshot(&ui, &dir, "70-teilzahlung");
                    ui.global::<Billing>().invoke_start("cancel".into());
                }
                129 => {
                    snapshot(&ui, &dir, "71-stornieren");
                    ui.global::<Billing>().invoke_start("undo".into());
                    ui.global::<Billing>().invoke_start_undo(0);
                }
                130 => {
                    snapshot(&ui, &dir, "72-zahlung-zuruecknehmen");
                    ui.global::<Billing>().invoke_start("close".into());
                    ui.global::<Billing>().set_waive(true);
                }
                131 => {
                    snapshot(&ui, &dir, "73-erledigt");
                    ui.global::<Billing>().invoke_start("".into());
                    ui.global::<Billing>().invoke_load("open".into());
                }
                132 => {
                    snapshot(&ui, &dir, "74-offene-rechnungen");
                    ui.global::<Billing>().invoke_open(0);
                    ui.global::<Billing>().invoke_start("remind".into());
                }
                134 => {
                    snapshot(&ui, &dir, "75-erinnern");
                    ui.global::<Billing>().invoke_remind();
                }
                136 => {
                    snapshot(&ui, &dir, "76-erinnerung-erstellt");
                    ui.global::<Billing>().invoke_load("all".into());
                }
                137 => {
                    snapshot(&ui, &dir, "77-alle-rechnungen");
                    ui.global::<Billing>().invoke_load("unbilled".into());
                }
                138 => {
                    snapshot(&ui, &dir, "78-nicht-abgerechnet");
                    ui.global::<Billing>().invoke_load("bank".into());
                }
                139 => {
                    snapshot(&ui, &dir, "79-kontoauszug-leer");
                    let file = dir.join("auszug.xml");
                    std::fs::write(&file, bank_statement()).unwrap();
                    let b = ui.global::<Billing>();
                    b.set_bank_path(file.to_string_lossy().into_owned().into());
                    b.invoke_bank_read();
                    b.set_bank_show_others(true);
                    b.invoke_bank_filter();
                }
                140 => {
                    snapshot(&ui, &dir, "80-kontoauszug");
                    ui.global::<Billing>().invoke_bank_book();
                }
                141 => {
                    snapshot(&ui, &dir, "81-kontoauszug-gebucht");
                    ui.global::<Billing>().invoke_load("export".into());
                }
                142 => {
                    snapshot(&ui, &dir, "82-steuer-rechnungsliste");
                    export(&ui, &dir, 0);
                    export(&ui, &dir, 1);
                }
                143 => {
                    snapshot(&ui, &dir, "83-steuer-zahlungsliste");
                    let b = ui.global::<Billing>();
                    b.set_datev_consultant("1001".into());
                    b.set_datev_client("1".into());
                    export(&ui, &dir, 2);
                }
                144 => {
                    snapshot(&ui, &dir, "84-steuer-datev");
                    ui.global::<Billing>().set_export_services(true);
                    export(&ui, &dir, 3);
                }
                145 => {
                    snapshot(&ui, &dir, "85-steuer-pruefung");
                    open_mueller(&ui);
                    let v = ui.global::<Svc>();
                    v.invoke_start_plan();
                    for query in ["1", "ak"] {
                        v.invoke_search(query.into());
                        v.invoke_add(0);
                    }
                    v.set_hits(slint::ModelRc::default());
                    v.invoke_set_quantity(1, "6".into());
                }
                146 => {
                    snapshot(&ui, &dir, "86-kosteninformation");
                    ui.global::<Svc>().invoke_save();
                }
                149 => {
                    snapshot(&ui, &dir, "87-kosteninformation-pdf");
                    ui.global::<Patients>().invoke_close_preview();
                    ui.global::<Billing>().invoke_load("prices".into());
                }
                150 => {
                    snapshot(&ui, &dir, "88-preisliste");
                    open_mueller(&ui);
                    let r = ui.global::<Records>();
                    r.invoke_pdf_prepare(false);
                    r.set_pdf_billing(true);
                    let _ = std::fs::remove_file(dir.join("karteikarte-rechnungen.pdf"));
                    let dest = dir.join("karteikarte-rechnungen.pdf");
                    r.set_pdf_path(dest.to_string_lossy().into_owned().into());
                    // The dialog is far down in the left column.
                    ui.window().set_size(slint::PhysicalSize::new(1100, 2100));
                }
                151 => {
                    snapshot(&ui, &dir, "89-karteikarte-pdf");
                    ui.window().set_size(slint::PhysicalSize::new(1100, 720));
                    ui.global::<Records>().invoke_pdf_save();
                    crate::billing_ui::with_session(|s, _| {
                        let mut settings = s.billing_settings().unwrap();
                        settings.iban = "GB82 WEST 1234 5698 7654 32".into();
                        s.with_password("ein-langes-passwort", |s| {
                            s.set_billing_settings(&settings)
                        })
                        .unwrap();
                    });
                    ui.global::<Svc>().invoke_write_invoice();
                }
                153 => {
                    snapshot(&ui, &dir, "90-andere-bankverbindung");
                    // A payment taken back after its period was exported.
                    crate::billing_ui::with_session(|s, _| {
                        let paid = s.invoices(&openprax_app::InvoiceFilter::default()).unwrap();
                        let undo = paid.iter().find_map(|i| {
                            let all = s.invoice(&i.id).unwrap().payments;
                            all.into_iter().find(|p| p.reverses.is_none() && !p.reversed)
                        });
                        s.reverse_payment(&undo.unwrap().id).unwrap();
                    });
                    ui.window().set_size(slint::PhysicalSize::new(1100, 1300));
                    let b = ui.global::<Billing>();
                    b.set_export_kind(2);
                    b.invoke_load("export".into());
                }
                154 => {
                    snapshot(&ui, &dir, "91-steuer-korrektur");
                    let b = ui.global::<Billing>();
                    b.invoke_load("settings".into());
                    b.set_small_business(true);
                    b.set_small_business_until("31.12.2026".into());
                    b.set_new_number("118".into());
                    b.set_number_reason("Wechsel des Programms".into());
                }
                155 => {
                    snapshot(&ui, &dir, "92-angaben-ganz");
                    folder_of_records(&ui, &dir);
                }
                // The files are read one per tick.
                158 => snapshot(&ui, &dir, "93-karteikarten-ordner"),
                // Phases 6 and 5 have files of their own.
                RX..CALENDAR => {
                    if !crate::demo_rx::step(&ui, &dir, s - RX) {
                        step.set(CALENDAR);
                    }
                }
                ACCOUNTING.. if demo_accounting::step(&ui, &dir, s - ACCOUNTING) => {}
                CALENDAR..ACCOUNTING
                    if patients.get() == 0 && demo_calendar::step(&ui, &dir, s - CALENDAR) => {}
                // The patient list comes last: it adds many patients.
                CALENDAR..ACCOUNTING
                    if crate::demo_patients::step(&ui, &dir, patients.replace(patients.get() + 1)) => {}
                CALENDAR.. => {
                    println!(
                        "demo: resident {} MB",
                        crate::memory_mb("VmRSS")
                    );
                    println!("demo: screen={} page={} done", ui.get_screen(), ui.get_page());
                    let _ = slint::quit_event_loop();
                }
                // 24..=29 and beyond: idle ticks, letting the 2 s draft timer fire.
                _ => {}
            }
        },
    );
    Some(timer)
}

/// Saves one of the files for the tax adviser next to the screenshots.
fn export(ui: &AppWindow, dir: &std::path::Path, kind: i32) {
    let b = ui.global::<Billing>();
    b.set_export_kind(kind);
    b.invoke_export_changed();
    let name = b.get_export_path();
    let name = std::path::Path::new(name.as_str()).file_name().unwrap();
    b.set_export_path(dir.join(name).to_string_lossy().into_owned().into());
    b.invoke_export_save();
    println!("demo: {}", b.get_message());
}

/// Payments for the open invoices: one right, one without its number, one
/// that has nothing to do with the practice.
pub fn bank_statement() -> String {
    let day = openprax_app::today();
    let open = crate::with_app(|app| match &app.phase {
        crate::Phase::Unlocked(s) => s
            .invoices(&openprax_app::InvoiceFilter {
                only_open: true,
                ..Default::default()
            })
            .unwrap(),
        _ => Vec::new(),
    });
    let mut rows = vec![(
        "Finanzamt Musterstadt".to_owned(),
        "500.00".to_owned(),
        "Erstattung".to_owned(),
    )];
    for (n, i) in open.iter().enumerate() {
        let text = if n == 0 {
            format!("Rechnung {} Danke", i.number)
        } else {
            "Behandlung Oktober".to_owned()
        };
        let c = i.open().0;
        rows.push((
            i.recipient.clone(),
            format!("{}.{:02}", c / 100, c % 100),
            text,
        ));
    }
    let entry = |kind: &str, role: &str, who: &str, amount: &str, text: &str| {
        format!(
            "<Ntry><Amt Ccy=\"EUR\">{amount}</Amt><CdtDbtInd>{kind}</CdtDbtInd><Sts>BOOK</Sts>\
             <BookgDt><Dt>{day}</Dt></BookgDt><NtryDtls><TxDtls><RltdPties><{role}>\
             <Nm>{who}</Nm></{role}></RltdPties><RmtInf><Ustrd>{text}</Ustrd></RmtInf>\
             </TxDtls></NtryDtls></Ntry>"
        )
    };
    let received = rows
        .iter()
        .map(|(payer, amount, text)| entry("CRDT", "Dbtr", payer, amount, text));
    let paid = [
        ("Vermietung Beispiel", "850.00", "Miete Praxisraum"),
        ("Laborbedarf Beispiel GmbH", "59.50", "RE-2026/118"),
        ("Kino am Markt", "24.00", "Kartenzahlung"),
    ]
    .map(|(payee, amount, text)| entry("DBIT", "Cdtr", payee, amount, text));
    let entries: String = received.chain(paid).collect();
    format!(
        "<Document><BkToCstmrStmt><Stmt><Acct><Id><IBAN>DE89370400440532013000</IBAN></Id>\
         </Acct>{entries}</Stmt></BkToCstmrStmt></Document>"
    )
}

pub fn open_mueller(ui: &AppWindow) {
    ui.invoke_show_patients();
    let p = ui.global::<Patients>();
    p.set_query("müller".into());
    p.invoke_search("müller".into());
    p.invoke_open(0);
}

/// A synthetic two-page lab report in the PDF standard font Helvetica.
fn lab_report_pdf() -> Vec<u8> {
    let pages = [
        "BT /F1 22 Tf 60 760 Td (Laborbefund - synthetische Testdaten) Tj ET \
         BT /F1 12 Tf 60 720 Td (Ferritin 18 ng/ml  Vitamin D 21 ng/ml  TSH 2,1 mU/l) Tj ET \
         0.85 0.9 1 rg 60 600 475 80 re f",
        "BT /F1 22 Tf 60 760 Td (Seite 2: Beurteilung) Tj ET \
         BT /F1 12 Tf 60 720 Td (Werte im Referenzbereich bis auf Vitamin D.) Tj ET",
    ];
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [4 0 R 6 0 R] /Count 2 >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (i, content) in pages.iter().enumerate() {
        let contents = 5 + 2 * i;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {contents} 0 R >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// Records of single patients (P3-21), with an invented one.
fn records_from_soliprax(ui: &AppWindow, dir: &std::path::Path) {
    const FILES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../openprax-app/tests/fixtures/soliprax/"
    );
    crate::with_app(|app| {
        if let crate::Phase::Unlocked(s) = &mut app.phase {
            let erika = openprax_domain::patient::MasterData::new(
                "Müller-Lüdenscheidt",
                "Erika",
                None::<jiff::civil::Date>,
            );
            s.create_patient(&erika).unwrap();
        }
    });
    let im = ui.global::<Import>();
    im.invoke_open_page();
    snapshot(ui, dir, "50a-anleitung");
    im.set_path(format!("{FILES}akte.rps").into());
    im.invoke_load();
    snapshot(ui, dir, "50a-karteikarte-pruefen");
    ui.global::<crate::RecordFiles>().invoke_run();
    snapshot(ui, dir, "50a-karteikarte-uebernommen");
    im.set_path(format!("{FILES}auskunft.pdf").into());
    im.invoke_load();
    snapshot(ui, dir, "50a-auskunft-pruefen");
    ui.global::<crate::RecordFiles>().invoke_run();
    ui.global::<crate::RecordFiles>().invoke_open_card();
    snapshot(ui, dir, "50a-karteikarte-offen");
    im.invoke_open_page();
}

/// Many patients at once: here the same record again and again, and one
/// damaged file.
fn folder_of_records(ui: &AppWindow, dir: &std::path::Path) {
    const FILE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../openprax-app/tests/fixtures/soliprax/akte.rps"
    );
    let folder = dir.join("karteikarten");
    std::fs::create_dir_all(&folder).unwrap();
    for n in 1..=7 {
        std::fs::copy(FILE, folder.join(format!("Patientenakte {n}.rps"))).unwrap();
    }
    std::fs::write(folder.join("Patientenakte 8.rps"), "beschädigt").unwrap();
    let im = ui.global::<Import>();
    im.invoke_open_page();
    im.set_path(folder.to_string_lossy().into_owned().into());
    im.invoke_load();
}
