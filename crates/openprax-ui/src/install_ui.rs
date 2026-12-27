//! One click fetches a new version, checks it, backs up the practice and
//! starts openPrax anew (ADR-015). Nothing here happens without that click,
//! and without a backup the program is not replaced.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use openprax_app::install::{Installation, Package, Ready, clean_up};
use openprax_app::update::{Release, running_version};
use semver::Version;
use slint::{ComponentHandle, Weak};

use crate::config::Config;
use crate::{AppWindow, Updates, jobs, updates_ui, with_app};

/// Long enough for a slow connection in the country.
const TIMEOUT: Duration = Duration::from_hours(1);
/// Between two changes of the progress bar.
const STEP: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct InstallState {
    /// How openPrax was installed, if a new version can take its place.
    installation: Option<Installation>,
    /// Stops the download that is running.
    loading: Option<Arc<AtomicBool>>,
    /// Takes the place of this version as soon as the practice is closed.
    ready: Option<(Version, Ready)>,
}

impl InstallState {
    /// The version to start instead of this one, at the very end.
    pub fn take(&mut self, config: &mut Config, path: &Path) -> Option<Ready> {
        let (version, ready) = self.ready.take()?;
        config.update_started = Some(version);
        let _ = config.save(path);
        Some(ready)
    }
}

/// Belongs to openPrax alone: it is deleted at every start.
fn downloads(config_path: &Path) -> PathBuf {
    config_path.with_file_name("openprax-update")
}

pub fn wire(ui: &AppWindow) {
    let u = ui.global::<Updates>();
    let w = ui.as_weak();
    u.on_install(move || install(&w.unwrap()));
    let w = ui.as_weak();
    u.on_cancel(move || give_up(&w.unwrap()));

    let folder = with_app(|app| downloads(&app.config_path));
    if updates_ui::available()
        && let Some(i) = Installation::detect()
    {
        clean_up(&i, &folder);
        if i.can_be_replaced(&folder) {
            set_installation(i);
        }
    }
    let tried = with_app(|app| {
        let tried = app.config.update_started.take()?;
        let _ = app.config.save(&app.config_path);
        Some(tried)
    });
    if let Some(version) = tried {
        report(ui, &version, &running_version());
    }
}

pub(crate) fn set_installation(installation: Installation) {
    with_app(|app| app.install.installation = Some(installation));
}

/// The first start after an update says whether it worked.
fn report(ui: &AppWindow, wanted: &Version, running: &Version) {
    let u = ui.global::<Updates>();
    let worked = running >= wanted;
    u.set_news_is_error(!worked);
    u.set_news(
        if worked {
            format!("openPrax wurde auf Version {running} aktualisiert.")
        } else {
            format!(
                "Version {wanted} wurde nicht eingespielt, openPrax läuft weiter mit Version \
                 {running}. Ihre Daten sind unverändert. Bitte versuchen Sie es noch einmal oder \
                 laden Sie die neue Version von der Download-Seite."
            )
        }
        .into(),
    );
}

/// What openPrax can do with this release: see `Updates.installs`.
pub fn found(ui: &AppWindow, release: &Release) {
    let installs = with_app(|app| {
        let i = app.install.installation.as_ref()?;
        Package::of(release, i)?;
        Some(if i.restarts() { 2 } else { 1 })
    });
    ui.global::<Updates>().set_installs(installs.unwrap_or(0));
}

fn message(ui: &AppWindow, text: &str, ok: bool) {
    let u = ui.global::<Updates>();
    u.set_file_ok(ok);
    u.set_file_status(text.into());
}

/// Without a backup there is no new version: it may change the database.
fn no_backup(ui: &AppWindow) {
    let text = "Vor dem Aktualisieren sichert openPrax die Praxis. Das geht im Moment nicht. \
                Bitte beheben Sie zuerst die Ursache, die unter „Datensicherung“ steht.";
    message(ui, text, false);
}

fn install(ui: &AppWindow) {
    let u = ui.global::<Updates>();
    let plan = with_app(|app| {
        let installation = app.install.installation.clone()?;
        let package = Package::of(app.updates.release()?, &installation)?;
        Some((installation, package, downloads(&app.config_path)))
    });
    let Some((installation, package, folder)) = plan else {
        return;
    };
    if !u.get_can_change() || u.get_loading() {
        return;
    }
    message(ui, "", true);
    if installation.restarts() {
        if !jobs::closes_with_backup(ui) {
            return no_backup(ui);
        }
        ui.set_closing_error("".into());
        ui.set_closing(true);
    }
    let stop = loading(ui);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = fetch(&installation, &package, &folder, &stop, &weak);
        // Fails only while the app is closing.
        let _ = weak.upgrade_in_event_loop(move |ui| received(&ui, &stop, result));
    });
}

/// Shows a download and returns what stops it.
pub(crate) fn loading(ui: &AppWindow) -> Arc<AtomicBool> {
    let u = ui.global::<Updates>();
    u.set_progress(0.0);
    u.set_progress_text("Die neue Version wird geladen …".into());
    u.set_loading(true);
    let stop = Arc::new(AtomicBool::new(false));
    with_app(|app| app.install.loading = Some(stop.clone()));
    stop
}

fn fetch(
    installation: &Installation,
    package: &Package,
    folder: &Path,
    stop: &AtomicBool,
    ui: &Weak<AppWindow>,
) -> Result<Ready, String> {
    let response = updates_ui::agent(TIMEOUT)
        .get(&package.url)
        .call()
        .map_err(|e| format!("Das Herunterladen ist fehlgeschlagen: {e}"))?;
    let mut body = response.into_body();
    let total = body.content_length();
    let mut shown = Instant::now();
    package
        .receive(&mut body.as_reader(), installation, folder, &mut |bytes| {
            if shown.elapsed() >= STEP {
                shown = Instant::now();
                let (text, share) = progress(bytes, total);
                let _ = ui.upgrade_in_event_loop(move |ui| {
                    let u = ui.global::<Updates>();
                    u.set_progress_text(text.into());
                    u.set_progress(share);
                });
            }
            !stop.load(Ordering::Relaxed)
        })
        .map_err(|e| e.to_string())
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a progress bar needs no precision"
)]
fn progress(bytes: u64, total: Option<u64>) -> (String, f32) {
    let mb = |b: u64| b.div_ceil(1_000_000);
    match total.filter(|t| *t >= bytes) {
        Some(total) => (
            format!("{} von {} MB geladen", mb(bytes), mb(total)),
            bytes as f32 / total as f32,
        ),
        None => (format!("{} MB geladen", mb(bytes)), 0.0),
    }
}

pub(crate) fn received(ui: &AppWindow, stop: &AtomicBool, result: Result<Ready, String>) {
    if stop.load(Ordering::Relaxed) {
        return; // Given up meanwhile; the file is deleted with `result`.
    }
    let u = ui.global::<Updates>();
    let restarts = u.get_installs() == 2;
    u.set_loading(false);
    let version = with_app(|app| {
        app.install.loading = None;
        app.updates.release().map(|r| r.version.clone())
    });
    match (result, version) {
        (Ok(ready), Some(version)) if restarts => {
            if jobs::closes_with_backup(ui) {
                with_app(|app| app.install.ready = Some((version, ready)));
                u.set_restarting(true);
                jobs::close_after_backup(ui);
            } else {
                ui.set_closing(false);
                no_backup(ui);
            }
        }
        (Ok(ready), _) => match open(ready) {
            Ok(()) => message(
                ui,
                "Die neue Version ist geladen, echt und zum Installieren geöffnet. Schließen Sie \
                 openPrax danach und starten Sie es neu.",
                true,
            ),
            Err(e) => message(ui, &e, false),
        },
        (Err(e), _) => {
            if restarts {
                ui.set_closing(false);
            }
            message(ui, &e, false);
        }
    }
}

fn open(ready: Ready) -> Result<(), String> {
    let file = ready.keep().map_err(|e| e.to_string())?;
    crate::open_with_system(&file)
}

/// The user goes back to work, or the practice is locked or closed without a
/// backup: no new version now.
pub fn give_up(ui: &AppWindow) {
    with_app(|app| {
        if let Some(stop) = app.install.loading.take() {
            stop.store(true, Ordering::Relaxed);
        }
        app.install.ready = None;
    });
    let u = ui.global::<Updates>();
    u.set_loading(false);
    u.set_restarting(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_readable() {
        let (text, share) = progress(12_100_000, Some(48_400_000));
        assert_eq!(text, "13 von 49 MB geladen");
        assert!((share - 0.25).abs() < 0.001);
        assert_eq!(progress(5, None), ("1 MB geladen".to_owned(), 0.0));
        // A server that announces too little.
        assert_eq!(progress(5, Some(4)).0, "1 MB geladen");
    }
}
