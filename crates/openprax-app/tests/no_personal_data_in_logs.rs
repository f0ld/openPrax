//! P1-13: no personal data in logs (spec 9.3).
//!
//! Runs in its own test binary: `tracing` caches per-callsite interest
//! process-wide, so a scoped subscriber only reliably sees events when no
//! other test has hit the same callsites first.

use std::io::Write;
use std::sync::{Arc, Mutex};

use openprax_app::{DataDir, PracticeInfo, Session, SetupRequest, setup_practice};
use openprax_crypto::KdfParams;
use openprax_domain::Role;
use tempfile::TempDir;

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn no_personal_data_in_logs() {
    const SECRETS: &[&str] = &[
        "Sonnenblume",
        "Mustermann",
        "erika",
        "Therapeutin Tina",
        "tina",
        "geheimes-passwort-1",
        "anderes-passwort-2",
        "Laborbefund",
    ];
    let capture = Capture::default();
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();

    let mut recovery = String::new();
    tracing::subscriber::with_default(subscriber, || {
        let tmp = TempDir::new().unwrap();
        let dir = DataDir::new(tmp.path().join("p"));
        let kdf = KdfParams::insecure_for_tests();
        let req = SetupRequest {
            practice: PracticeInfo {
                name: "Naturheilpraxis Sonnenblume".into(),
                owner: "Erika Mustermann".into(),
                ..Default::default()
            },
            owner_login: "erika".into(),
            owner_name: "Erika Mustermann".into(),
            owner_password: "geheimes-passwort-1".into(),
        };
        let (mut s, rk) = setup_practice(&dir, &req, kdf).unwrap();
        recovery = rk.display_grouped();
        s.create_user(
            "tina",
            "Therapeutin Tina",
            Role::Therapeut,
            "anderes-passwort-2",
        )
        .unwrap();
        let report = s.backup(&tmp.path().join("usb")).unwrap();
        s.test_restore(&report.path).unwrap();
        let _ = s.lock();
        let _ = Session::unlock_with_kdf(&dir, "erika", "falsches-passwort", kdf);
        let _ = Session::unlock_with_kdf(&dir, "tina", "anderes-passwort-2", kdf).unwrap();
    });

    let log = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(log.lines().count() >= 3, "expected some log output:\n{log}");
    for secret in SECRETS.iter().copied().chain([recovery.as_str()]) {
        assert!(
            !log.to_lowercase().contains(&secret.to_lowercase()),
            "log contains {secret:?}:\n{log}"
        );
    }
}
