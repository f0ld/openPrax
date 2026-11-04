//! Development aid: drives the real UI through every screen and writes a PNG
//! snapshot of each into `$OPENPRAX_DEMO_DIR`. Uses synthetic data only.
//! Run with a throwaway `OPENPRAX_CONFIG` so the real configuration is untouched.

use std::cell::Cell;
use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use slint::ComponentHandle;

use crate::AppWindow;

fn snapshot(ui: &AppWindow, dir: &std::path::Path, name: &str) {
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

pub fn start(ui: &AppWindow) -> Option<slint::Timer> {
    let dir = PathBuf::from(std::env::var_os("OPENPRAX_DEMO_DIR")?);
    std::fs::create_dir_all(&dir).ok()?;
    let step = Rc::new(Cell::new(0u32));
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
                7 => {
                    snapshot(&ui, &dir, "07-start");
                    ui.invoke_backup_now();
                }
                8 => ui.invoke_test_restore(),
                9 => snapshot(&ui, &dir, "08-gesichert-getestet"),
                10 => {
                    ui.set_page("settings".into());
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
                    println!("demo: screen={} done", ui.get_screen());
                    let _ = slint::quit_event_loop();
                }
                _ => {}
            }
        },
    );
    Some(timer)
}
