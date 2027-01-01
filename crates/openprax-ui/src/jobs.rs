//! Work that runs by itself while the practice is open: the check after the
//! start (P3-31) and the automatic backups (P3-32). One job runs at a time, on
//! its own thread and connection, so nobody has to wait for it. Locking cancels
//! it, because it holds the key.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp, Zoned};
use openprax_app::{BackupReport, BackupTrigger, Cancel, CheckReport, DataDir, daily_backup_due};
use openprax_domain::Permission;
use openprax_store::StoreError;
use openprax_store::job::CheckJob;
use slint::{CloseRequestResponse, ComponentHandle};

use crate::{App, AppWindow, Phase, Updates, clean_up_ui, local_time, with_app, wizard};

/// After a failed or unnecessary automatic backup, the next try.
const RETRY: Duration = Duration::from_mins(15);
/// From this age on, the last backup is too old.
const TOO_OLD: SignedDuration = SignedDuration::from_hours(3 * 24);
/// How long to wait for a cancelled job at exit.
const EXIT_WAIT: Duration = Duration::from_secs(2);
/// How many findings of the check are shown.
const SHOWN_PROBLEMS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Check,
    Backup(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    Manual,
    Daily,
    Closing,
}

impl Reason {
    fn trigger(self) -> BackupTrigger {
        match self {
            Reason::Manual => BackupTrigger::Manual,
            Reason::Daily | Reason::Closing => BackupTrigger::Automatic,
        }
    }
}

enum Outcome {
    Check(Result<CheckReport, StoreError>),
    /// `None`: nothing has changed since the last backup.
    Backup(Reason, Result<Option<BackupReport>, StoreError>),
}

struct Running {
    id: u64,
    kind: Kind,
    cancel: Cancel,
    /// Disconnects when the thread has ended.
    ended: Receiver<()>,
}

#[derive(Default)]
pub struct JobState {
    running: Option<Running>,
    last_id: u64,
    /// Waits until the session is back from another thread.
    finished: Option<Outcome>,
    /// Day of the last completed check.
    checked_on: Option<Date>,
    /// What the last check found. As long as there is something, there are no
    /// automatic backups. Kept here, not on the screen: locking clears that,
    /// and the check does not run again until the next day.
    problems: Vec<String>,
    /// When everything was last found in order.
    healthy_at: Option<Timestamp>,
    /// Day on which an automatic backup failed its verification.
    paused_on: Option<Date>,
    retry_at: Option<Instant>,
    /// Closing waits for a backup.
    closing: bool,
    /// Result of the last automatic backup, shown until one succeeds.
    warning: Option<String>,
    /// The last backup holds everything.
    up_to_date: bool,
}

impl JobState {
    /// Before the session is dropped.
    pub fn cancel(&mut self) {
        if let Some(r) = self.running.take() {
            r.cancel.cancel();
        }
        self.finished = None;
        self.closing = false;
        self.retry_at = None;
    }

    /// At exit: gives a cancelled job the time to clean up after itself.
    pub fn shut_down(&mut self) {
        let running = self.running.take();
        if let Some(r) = running {
            r.cancel.cancel();
            let _ = r.ended.recv_timeout(EXIT_WAIT);
        }
    }

    /// Nobody uses the screen, but the app must not lock yet.
    pub fn is_closing(&self) -> bool {
        self.closing && self.running.is_some()
    }

    /// Result of a check, also of the one that is part of a backup.
    pub fn checked(&mut self, problems: Vec<String>) {
        self.checked_on = Some(Zoned::now().date());
        self.healthy_at = problems.is_empty().then(Timestamp::now);
        self.problems = problems;
    }

    fn next(&self, last_backup: Option<Timestamp>, now: &Zoned, hour: i8) -> Option<Kind> {
        if self.running.is_some() || self.finished.is_some() {
            return None;
        }
        if self.closing {
            return Some(Kind::Backup(Reason::Closing));
        }
        if self.checked_on != Some(now.date()) {
            return Some(Kind::Check);
        }
        let held = !self.problems.is_empty()
            || self.paused_on == Some(now.date())
            || self.retry_at.is_some_and(|t| Instant::now() < t);
        (!held && daily_backup_due(last_backup, now, hour)).then_some(Kind::Backup(Reason::Daily))
    }
}

pub fn wire(ui: &AppWindow) {
    let w = ui.as_weak();
    ui.on_backup_now(move || backup_now(&w.unwrap()));
    let w = ui.as_weak();
    ui.on_close_retry(move || {
        let ui = w.unwrap();
        ui.set_closing_error("".into());
        with_app(|app| app.jobs.closing = true);
        tick(&ui);
    });
    let w = ui.as_weak();
    ui.on_close_cancel(move || stop_closing(&w.unwrap()));
    let w = ui.as_weak();
    ui.on_close_without_backup(move || {
        crate::install_ui::give_up(&w.unwrap());
        with_app(|app| app.jobs.shut_down());
        let _ = slint::quit_event_loop();
    });
    let w = ui.as_weak();
    ui.on_save_backup_settings(move || save_settings(&w.unwrap()));
    let w = ui.as_weak();
    ui.window().on_close_requested(move || {
        w.upgrade()
            .map_or(CloseRequestResponse::HideWindow, |ui| close_requested(&ui))
    });
}

/// Starts what is due. Called after signing in and every few seconds.
pub fn tick(ui: &AppWindow) {
    deliver(ui);
    let next = with_app(|app| {
        let Phase::Unlocked(s) = &app.phase else {
            return None;
        };
        let last = s.backup_status(Timestamp::now()).ok()?.last_backup;
        app.jobs.next(last, &Zoned::now(), app.config.backup_hour())
    });
    // Before the main screen the practice is still being set up.
    if let Some(kind) = next
        && ui.get_screen() == "main"
    {
        start(ui, kind);
    }
}

type Work = Box<dyn FnOnce() -> Outcome + Send>;

/// Opens the job's own connection. An error is a result like any other.
fn prepare(app: &mut App, kind: Kind, cancel: &Cancel) -> Option<Work> {
    let Phase::Unlocked(s) = &mut app.phase else {
        return None;
    };
    Some(match kind {
        Kind::Check => {
            let job = s.prepare_check(cancel).map_err(store_error);
            Box::new(move || Outcome::Check(job.and_then(CheckJob::run)))
        }
        Kind::Backup(reason) => {
            let job = s
                .prepare_backup(reason.trigger(), &app.config.backup_dir, cancel)
                .map_err(store_error);
            Box::new(move || {
                let result = job.and_then(|j| match reason {
                    Reason::Manual => j.run().map(Some),
                    Reason::Daily | Reason::Closing => j.run_if_changed(),
                });
                Outcome::Backup(reason, result)
            })
        }
    })
}

fn start(ui: &AppWindow, kind: Kind) {
    let cancel = Cancel::default();
    let Some(work) = with_app(|app| prepare(app, kind, &cancel)) else {
        return;
    };
    let (alive, ended) = channel::<()>();
    let id = with_app(|app| {
        app.jobs.last_id += 1;
        app.jobs.running = Some(Running {
            id: app.jobs.last_id,
            kind,
            cancel,
            ended,
        });
        app.jobs.last_id
    });
    refresh(ui);
    let weak = ui.as_weak();
    crate::background(
        move || {
            let outcome = work();
            drop(alive);
            outcome
        },
        move |outcome| {
            let current = with_app(|app| {
                let current = app.jobs.running.as_ref().is_some_and(|r| r.id == id);
                if current {
                    app.jobs.running = None;
                    app.jobs.finished = Some(outcome);
                }
                current
            });
            // Otherwise the practice was locked meanwhile.
            if current && let Some(ui) = weak.upgrade() {
                tick(&ui);
            }
        },
    );
}

fn store_error(e: openprax_app::AppError) -> StoreError {
    match e {
        openprax_app::AppError::Store(e) => e,
        e => StoreError::Invalid(e.to_string()),
    }
}

/// Logs and shows a result, as soon as the session is at hand.
fn deliver(ui: &AppWindow) {
    let outcome = with_app(|app| {
        matches!(app.phase, Phase::Unlocked(_))
            .then(|| app.jobs.finished.take())
            .flatten()
    });
    match outcome {
        Some(Outcome::Check(result)) => show_check(ui, result),
        Some(Outcome::Backup(reason, result)) => {
            // The user has gone back to work meanwhile: do not close now.
            let stays = reason == Reason::Closing && with_app(|app| !app.jobs.closing);
            show_backup(ui, if stays { Reason::Daily } else { reason }, result);
        }
        None => {}
    }
}

fn show_check(ui: &AppWindow, result: Result<CheckReport, StoreError>) {
    let problems = match result {
        Err(StoreError::Cancelled) => return refresh(ui),
        Ok(report) => {
            let logged = with_app(|app| match &mut app.phase {
                Phase::Unlocked(s) => s.record_check(&report).map_err(|e| e.to_string()),
                _ => Ok(()),
            });
            let mut problems = report.problems;
            problems.extend(logged.err());
            problems
        }
        Err(e) => vec![e.to_string()],
    };
    let healthy = problems.is_empty();
    with_app(|app| app.jobs.checked(problems));
    refresh(ui);
    if healthy {
        clean_up_ui::run(ui);
    }
}

fn findings(problems: &[String]) -> String {
    let mut lines: Vec<String> = problems
        .iter()
        .take(SHOWN_PROBLEMS)
        .map(|p| format!("• {p}"))
        .collect();
    if problems.len() > SHOWN_PROBLEMS {
        lines.push(format!("… und {} weitere", problems.len() - SHOWN_PROBLEMS));
    }
    lines.join("\n")
}

fn show_backup(ui: &AppWindow, reason: Reason, result: Result<Option<BackupReport>, StoreError>) {
    let report = match result {
        Err(StoreError::Cancelled) => return refresh(ui),
        Ok(report) => report,
        Err(e) => return backup_failed(ui, reason, format!("Sicherung fehlgeschlagen: {e}.")),
    };
    let Some(report) = report else {
        return backup_done(ui, reason, None);
    };
    let logged = with_app(|app| match &mut app.phase {
        Phase::Unlocked(s) => s.record_backup(reason.trigger(), &report),
        _ => Ok(()),
    });
    if !report.is_ok() {
        if reason != Reason::Manual {
            // Each try would leave another faulty file in the target.
            with_app(|app| app.jobs.paused_on = Some(Zoned::now().date()));
        }
        let text = format!(
            "Die Sicherung ist fehlerhaft: {}",
            report.problems.join("; ")
        );
        return backup_failed(ui, reason, text);
    }
    if let Err(e) = logged {
        let text = format!("Die Sicherung ist geschrieben, aber nicht protokolliert: {e}.");
        return backup_failed(ui, reason, text);
    }
    backup_done(ui, reason, Some(&report));
}

fn backup_failed(ui: &AppWindow, reason: Reason, text: String) {
    with_app(|app| {
        app.jobs.up_to_date = false;
        app.jobs.retry_at = Some(Instant::now() + RETRY);
        if reason != Reason::Manual {
            app.jobs.warning = Some(text.clone());
        }
    });
    match reason {
        Reason::Manual => crate::show_message(ui, (text, true)),
        Reason::Daily => refresh(ui),
        Reason::Closing => hold_closing(ui, text),
    }
}

/// `None`: the last backup already holds everything.
fn backup_done(ui: &AppWindow, reason: Reason, report: Option<&BackupReport>) {
    let mismatched = report.map_or(&[][..], |r| &r.mismatched);
    let new = remember_mismatches(mismatched);
    let notice = (!new.is_empty()).then(|| anchor_warning(&new));
    with_app(|app| {
        let jobs = &mut app.jobs;
        jobs.up_to_date = true;
        jobs.retry_at = Some(Instant::now() + RETRY);
        jobs.warning.clone_from(&notice);
        if report.is_some() {
            // The copy went through the same check as after a start.
            jobs.checked(Vec::new());
            jobs.paused_on = None;
        }
    });
    if report.is_some() && reason != Reason::Closing {
        clean_up_ui::run(ui);
    }
    match (reason, notice) {
        (Reason::Manual, _) => crate::show_message(
            ui,
            if mismatched.is_empty() {
                (report.map(success).unwrap_or_default(), false)
            } else {
                with_app(|app| app.jobs.warning = None);
                (anchor_warning(mismatched), true)
            },
        ),
        (Reason::Daily, _) => refresh(ui),
        (Reason::Closing, Some(text)) => hold_closing(ui, text),
        (Reason::Closing, None) => {
            let _ = slint::quit_event_loop();
        }
    }
}

/// Closing stops until the user has read this and decided.
fn hold_closing(ui: &AppWindow, text: String) {
    with_app(|app| app.jobs.closing = false);
    ui.set_closing_error(text.into());
    refresh(ui);
}

fn success(r: &BackupReport) -> String {
    format!(
        "Sicherung erfolgreich geschrieben und geprüft: {} ({} neue Anhänge).",
        r.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        r.blobs_copied
    )
}

/// The backups in `mismatched` that nobody has been told about yet. They stay
/// in the target for good, so an automatic backup mentions each only once.
fn remember_mismatches(mismatched: &[PathBuf]) -> Vec<PathBuf> {
    with_app(|app| {
        let mut new = Vec::new();
        for p in mismatched {
            let name = file_name(p);
            if !app.config.reported_backups.contains(&name) {
                app.config.reported_backups.push(name);
                new.push(p.clone());
            }
        }
        if !new.is_empty() {
            let _ = app.config.save(&app.config_path);
        }
        new
    })
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The backup is fine, but older ones do not belong to this history (P3-29).
fn anchor_warning(mismatched: &[PathBuf]) -> String {
    let names: Vec<String> = mismatched.iter().map(|p| file_name(p)).collect();
    format!(
        "Die Sicherung ist geschrieben und geprüft. Ältere Sicherungen passen aber nicht zum \
         Änderungsprotokoll: {}. Das ist normal, wenn die Praxis aus einer noch älteren \
         Sicherung wiederhergestellt wurde. Sonst wurde das Protokoll verändert: Bewahren Sie \
         diese Dateien auf. openPrax löscht sie nicht.",
        names.join(", ")
    )
}

/// Shows what runs, when the last backup was, and what is wrong with it.
pub fn refresh(ui: &AppWindow) {
    let mut info = ui.get_backup();
    with_app(|app| {
        info.activity = match &app.jobs.running {
            Some(r) if r.kind == Kind::Check => "Daten werden geprüft …".into(),
            Some(_) => "Datensicherung läuft …".into(),
            None => "".into(),
        };
        let Phase::Unlocked(s) = &app.phase else {
            return;
        };
        info.problems = findings(&app.jobs.problems).into();
        info.check = app
            .jobs
            .healthy_at
            .map(|at| {
                format!(
                    "Datenbank und Änderungsprotokoll geprüft: {}, keine Auffälligkeiten.",
                    local_time(Some(at))
                )
            })
            .unwrap_or_default()
            .into();
        let now = Timestamp::now();
        let Ok(st) = s.backup_status(now) else { return };
        info.last_backup = local_time(st.last_backup).into();
        info.last_test = local_time(st.last_restore_test).into();
        info.test_due = st.restore_test_due;
        info.warning = match (&app.jobs.warning, st.last_backup) {
            (Some(w), _) => w.into(),
            (None, Some(t)) if !app.jobs.up_to_date && now.duration_since(t) > TOO_OLD => format!(
                "Die letzte Sicherung ist {} Tage alt.",
                now.duration_since(t).as_hours() / 24
            )
            .into(),
            _ => "".into(),
        };
    });
    ui.set_backup(info);
}

fn backup_now(ui: &AppWindow) {
    let running = with_app(|app| {
        if let Some(r) = &app.jobs.running
            && r.kind == Kind::Check
        {
            // It starts again afterwards, unless the backup finds all in order.
            r.cancel.cancel();
            app.jobs.running = None;
        }
        app.jobs.running.is_some()
    });
    if !running {
        start(ui, Kind::Backup(Reason::Manual));
    }
}

/// Deleting a record removes files that a running backup may still copy.
/// `false` if the user has to wait.
pub fn make_way_for_deletion(ui: &AppWindow) -> bool {
    let free = with_app(|app| match &app.jobs.running {
        None => true,
        Some(r) if r.kind == Kind::Check => {
            app.jobs.shut_down();
            true
        }
        Some(_) => false,
    });
    refresh(ui);
    free
}

// --- Closing ---

/// As if somebody had put off the backups for today.
#[cfg(test)]
pub(crate) fn without_backup_today(yes: bool) {
    with_app(|app| app.jobs.paused_on = yes.then(|| Zoned::now().date()));
}

/// Closing makes a backup first. A locked practice closes at once: without
/// the key there is no backup, and the daily one catches up.
pub(crate) fn close_requested(ui: &AppWindow) -> CloseRequestResponse {
    if ui.global::<Updates>().get_loading() || !closes_with_backup(ui) {
        crate::install_ui::give_up(ui);
    }
    if closes_with_backup(ui) {
        close_after_backup(ui);
        CloseRequestResponse::KeepWindowShown
    } else {
        keep_what_was_typed(ui);
        CloseRequestResponse::HideWindow
    }
}

/// Nothing typed is lost, whether a backup follows or not.
fn keep_what_was_typed(ui: &AppWindow) {
    crate::product_use_ui::put_away(ui);
    crate::patients_ui::flush_draft(ui);
    crate::billing_ui::flush(ui);
    crate::rx_ui::flush(ui);
    crate::accounting_ui::flush(ui);
}

pub fn closes_with_backup(ui: &AppWindow) -> bool {
    ui.get_screen() == "main"
        && with_app(|app| {
            !matches!(app.phase, Phase::Locked | Phase::Setup)
                && app.jobs.problems.is_empty()
                && app.jobs.paused_on != Some(Zoned::now().date())
        })
}

/// Closes as soon as a backup holds everything.
pub fn close_after_backup(ui: &AppWindow) {
    keep_what_was_typed(ui);
    with_app(|app| {
        app.jobs.closing = true;
        if let Some(r) = &app.jobs.running
            && r.kind == Kind::Check
        {
            r.cancel.cancel();
            app.jobs.running = None;
        }
    });
    ui.set_closing_error("".into());
    ui.set_closing(true);
    tick(ui);
}

/// Back to work; a backup that is running goes on.
pub fn stop_closing(ui: &AppWindow) {
    crate::install_ui::give_up(ui);
    with_app(|app| app.jobs.closing = false);
    ui.set_closing(false);
    ui.set_closing_error("".into());
}

// --- Settings ---

fn save_settings(ui: &AppWindow) {
    let text = ui.get_backup_dir().trim().to_owned();
    let hour = u32::try_from(ui.get_backup_hour().clamp(0, 23)).unwrap_or(12);
    let allowed = with_app(
        |app| matches!(&app.phase, Phase::Unlocked(s) if s.user().role.allows(Permission::RunBackup)),
    );
    if !allowed {
        return;
    }
    let target = PathBuf::from(&text);
    let data = with_app(|app| app.config.data_dir.clone());
    let result = wizard::check_backup_dir(&DataDir::new(&data), &target).and_then(|()| {
        std::fs::create_dir_all(&target).map_err(|e| format!("Ordner nicht nutzbar: {e}"))
    });
    ui.set_backup_settings_error(result.is_err());
    ui.set_backup_settings_status(match result {
        Ok(()) => {
            with_app(|app| {
                app.config.backup_dir = target;
                app.config.backup_hour = hour;
                let _ = app.config.save(&app.config_path);
                // The new target may lack a backup.
                app.jobs.retry_at = None;
                app.jobs.warning = None;
                app.jobs.up_to_date = false;
            });
            "Gespeichert.".into()
        }
        Err(e) => e.into(),
    });
    refresh(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Zoned {
        format!("{s}[Europe/Berlin]").parse().unwrap()
    }

    #[test]
    fn check_first_then_the_daily_backup() {
        let now = at("2026-12-23T14:00");
        let mut jobs = JobState::default();
        assert_eq!(jobs.next(None, &now, 12), Some(Kind::Check));
        jobs.checked_on = Some(now.date());
        assert_eq!(jobs.next(None, &now, 12), Some(Kind::Backup(Reason::Daily)));
        let noon = at("2026-12-23T12:30").timestamp();
        assert_eq!(jobs.next(Some(noon), &now, 12), None);
        // The next day both again.
        let tomorrow = at("2026-12-24T14:00");
        assert_eq!(jobs.next(Some(noon), &tomorrow, 12), Some(Kind::Check));
        jobs.checked_on = Some(tomorrow.date());
        assert_eq!(
            jobs.next(Some(noon), &tomorrow, 12),
            Some(Kind::Backup(Reason::Daily))
        );
    }

    #[test]
    fn no_automatic_backup_of_damaged_data_and_no_endless_retries() {
        let now = at("2026-12-23T14:00");
        let mut jobs = JobState {
            checked_on: Some(now.date()),
            problems: vec!["Kette unterbrochen".into()],
            ..Default::default()
        };
        assert_eq!(jobs.next(None, &now, 12), None);
        jobs.problems.clear();
        jobs.paused_on = Some(now.date());
        assert_eq!(jobs.next(None, &now, 12), None);
        jobs.paused_on = None;
        jobs.retry_at = Some(Instant::now() + RETRY);
        assert_eq!(jobs.next(None, &now, 12), None);
        // Closing does not wait for the next try.
        jobs.closing = true;
        assert_eq!(
            jobs.next(None, &now, 12),
            Some(Kind::Backup(Reason::Closing))
        );
    }

    #[test]
    fn many_findings_are_cut() {
        let problems: Vec<String> = (1..=8).map(|i| format!("Nr. {i}")).collect();
        let text = findings(&problems);
        assert_eq!(text.lines().count(), 6);
        assert!(text.ends_with("… und 3 weitere"));
    }
}
