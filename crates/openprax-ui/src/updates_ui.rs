//! Search for new versions (P3-19, ADR-010): with fetching one of them
//! (`install_ui`) and a connected calendar (`calendar_link_ui`) the only place
//! where openPrax goes online. Off unless the Inhaber switches it on or presses
//! the button.
//! It fetches two small files and sends nothing about the practice or the
//! version in use.

use std::path::Path;
use std::time::{Duration, Instant};

use jiff::Zoned;
use openprax_app::Session;
use openprax_app::update::{RELEASE_KEYS, Release, running_version};
use openprax_domain::Permission;
use slint::ComponentHandle;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::{AppWindow, Phase, Updates, with_app};

/// `update.json` and its signature, on a branch of the public repository.
const SOURCE: &str = "https://raw.githubusercontent.com/f0ld/openPrax/updates/update.json";
const PAGE: &str = "https://github.com/f0ld/openPrax/releases";
const DAYS_BETWEEN: i32 = 7;
/// After a failure, e.g. without a network, the next try by itself.
const RETRY: Duration = Duration::from_hours(6);
const TIMEOUT: Duration = Duration::from_secs(20);
/// Far more than either file needs.
const LIMIT: u64 = 256 * 1024;

#[derive(Default)]
pub struct UpdatesState {
    running: bool,
    release: Option<Release>,
    retry_at: Option<Instant>,
}

impl UpdatesState {
    /// The newer version found last.
    pub fn release(&self) -> Option<&Release> {
        self.release.as_ref()
    }
}

/// Not without a release key, and not in a Flatpak, which has no network
/// access and is updated from outside.
pub fn available() -> bool {
    !RELEASE_KEYS.is_empty() && !Path::new("/.flatpak-info").exists()
}

pub fn wire(ui: &AppWindow) {
    let u = ui.global::<Updates>();
    u.set_available(available());
    let w = ui.as_weak();
    u.on_toggled(move || {
        let ui = w.unwrap();
        let on = ui.global::<Updates>().get_enabled();
        choose(&ui, on);
    });
    u.set_ask(available() && with_app(|app| !app.config.update_asked && !app.config.update_check));
    let w = ui.as_weak();
    u.on_answer(move |yes| {
        let ui = w.unwrap();
        ui.global::<Updates>().set_enabled(yes);
        choose(&ui, yes);
    });
    let w = ui.as_weak();
    u.on_check(move || start(&w.unwrap()));
    let w = ui.as_weak();
    u.on_open_page(move || {
        if let Err(e) = crate::open_with_system(Path::new(PAGE)) {
            status(&w.unwrap(), &e, true);
        }
    });
    let w = ui.as_weak();
    u.on_check_file(move |path| check_file(&w.unwrap(), Path::new(path.as_str())));
}

fn choose(ui: &AppWindow, on: bool) {
    with_app(|app| {
        app.config.update_check = on;
        app.config.update_asked = true;
        let _ = app.config.save(&app.config_path);
    });
    ui.global::<Updates>().set_ask(false);
    tick(ui);
}

/// The practice decides whether openPrax goes online, not every user.
pub fn on_unlocked(ui: &AppWindow, s: &Session, enabled: bool) {
    let u = ui.global::<Updates>();
    u.set_can_change(s.user().role.allows(Permission::ManagePractice));
    u.set_enabled(enabled);
}

/// Called every few seconds while the practice is open.
pub fn tick(ui: &AppWindow) {
    let due = available()
        && with_app(|app| {
            let today = Zoned::now().date();
            let c = &app.config;
            let waited = c.update_checked_on.is_none_or(|d| {
                // A clock that was wrong must not switch the search off.
                d > today || (today - d).get_days() >= DAYS_BETWEEN
            });
            // A version found earlier is fetched again after a restart, so
            // that the notice stays until it is installed.
            let known = app.updates.release.is_none()
                && c.update_known
                    .as_ref()
                    .is_some_and(|v| *v > running_version());
            matches!(app.phase, Phase::Unlocked(_))
                && c.update_check
                && !app.updates.running
                && app.updates.retry_at.is_none_or(|t| Instant::now() >= t)
                && (waited || known)
        });
    if due {
        start(ui);
    }
}

fn start(ui: &AppWindow) {
    if with_app(|app| std::mem::replace(&mut app.updates.running, true)) {
        return;
    }
    ui.global::<Updates>().set_busy(true);
    status(ui, "Suche nach neuen Versionen …", false);
    let w = ui.as_weak();
    std::thread::spawn(move || {
        let result = fetch();
        // Fails only while the app is closing.
        let _ = w.upgrade_in_event_loop(move |ui| finished(&ui, result));
    });
}

/// Only over HTTPS, and without anything that tells who is asking.
pub fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(3);
    agent_of(config)
}

/// What holds for every connection of openPrax. The tests talk to a server on
/// this computer.
pub fn agent_of(config: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> ureq::Agent {
    config
        .https_only(!cfg!(test))
        .timeout_connect(Some(TIMEOUT))
        .user_agent("openPrax")
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn fetch() -> Result<Release, String> {
    let agent = agent(TIMEOUT);
    let get = |url: &str| -> Result<Vec<u8>, ureq::Error> {
        let mut response = agent.get(url).call()?;
        response.body_mut().with_config().limit(LIMIT).read_to_vec()
    };
    let failed = |e: ureq::Error| format!("Die Suche nach neuen Versionen ist fehlgeschlagen: {e}");
    let json = get(SOURCE).map_err(failed)?;
    let signature = get(&format!("{SOURCE}.minisig")).map_err(failed)?;
    Release::verify(&json, &String::from_utf8_lossy(&signature), RELEASE_KEYS)
        .map_err(|e| e.to_string())
}

pub(crate) fn finished(ui: &AppWindow, result: Result<Release, String>) {
    let u = ui.global::<Updates>();
    u.set_busy(false);
    u.set_file_status("".into());
    let today = Zoned::now().date();
    with_app(|app| {
        app.updates.running = false;
        app.updates.retry_at = None;
        if let Ok(r) = &result {
            app.config.update_checked_on = Some(today);
            app.config.update_known = Some(r.version.clone());
            let _ = app.config.save(&app.config_path);
        } else {
            app.updates.retry_at = Some(Instant::now() + RETRY);
        }
    });
    match result {
        Err(e) => status(ui, &e, true),
        Ok(r) if r.is_newer_than(&running_version()) => {
            u.set_found(
                format!("Version {} vom {}", r.version, r.date.strftime("%d.%m.%Y")).into(),
            );
            u.set_summary(r.summary.as_str().into());
            u.set_security(r.security);
            status(ui, "", false);
            crate::install_ui::found(ui, &r);
            with_app(|app| app.updates.release = Some(r));
        }
        Ok(_) => {
            u.set_found("".into());
            with_app(|app| app.updates.release = None);
            let text = format!(
                "openPrax {} ist die neueste Version (geprüft am {}).",
                running_version(),
                today.strftime("%d.%m.%Y")
            );
            status(ui, &text, false);
        }
    }
}

fn check_file(ui: &AppWindow, path: &Path) {
    let (ok, text) = with_app(|app| match &app.updates.release {
        None => (
            false,
            "Bitte zuerst nach neuen Versionen suchen.".to_owned(),
        ),
        Some(r) => match r.identify(path) {
            Ok(Some(name)) => (
                true,
                format!(
                    "Die Datei ist echt und unverändert: {name}. Sie können sie jetzt ausführen."
                ),
            ),
            Ok(None) => (
                false,
                format!(
                    "Diese Datei gehört nicht zu Version {}. Bitte nicht ausführen, sondern löschen und neu herunterladen.",
                    r.version
                ),
            ),
            Err(e) => (false, format!("Die Datei ist nicht lesbar: {e}")),
        },
    });
    let u = ui.global::<Updates>();
    u.set_file_ok(ok);
    u.set_file_status(text.into());
}

fn status(ui: &AppWindow, text: &str, error: bool) {
    let u = ui.global::<Updates>();
    u.set_status(text.into());
    u.set_status_is_error(error);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs the network"]
    fn tls_works() {
        let e = fetch().unwrap_err();
        assert!(e.contains("404"), "{e}");
    }
}
