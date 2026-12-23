//! openPrax desktop application (P1-12, P1-07).
//!
//! Screens: setup wizard, unlock, main frame. All business logic lives in
//! `openprax-app`; this file wires the Slint UI to it. Slow operations
//! (Argon2id, backups) run on a worker thread and hand the session back to the
//! UI thread, so the window never freezes.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(test)]
mod a11y_check;
mod accesslog_ui;
mod commands;
mod commands_ui;
mod config;
mod consents_ui;
#[cfg(feature = "demo")]
mod demo;
mod dx_ui;
#[cfg(test)]
mod e2e;
mod files_ui;
mod import_ui;
mod patients_ui;
mod power;
mod records_ui;
mod scan_inbox;
mod snippets_ui;
mod users_ui;
mod wizard;

/// Code generated from `ui/*.slint`. Besides the OS sleep hooks in `power`
/// (ADR-005), the only place `unsafe` is allowed.
#[allow(
    unsafe_code,
    clippy::all,
    clippy::pedantic,
    missing_debug_implementations
)]
mod ui {
    slint::include_modules!();
}

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use openprax_app::logging::{LogGuard, init_file_logging};
use openprax_app::{DataDir, PracticeInfo, Session, SetupRequest, setup_practice};
use openprax_crypto::{KdfParams, RecoveryKey};
use openprax_domain::Role;
use openprax_store::backup::list_backups;
use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};

use crate::config::Config;
pub use crate::ui::{
    AccessLog, AccessRow, AppWindow, AttachmentRow, BackupInfo, CommandRow, Commands, ConsentRow,
    Consents, Dx, DxItem, EntryRow, Files, FulltextRow, HistoryRow, IcdRow, Import, ImportColumn,
    ImportPreviewRow, PatientForm, PatientRow, Patients, Records, ReviewRow, ShortcutRow,
    SnippetRow, Snippets, UserRow, Users,
};

/// Opens a file with the system's default program (PDF viewer for printing).
pub(crate) fn open_with_system(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(path)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Konnte die Datei nicht öffnen: {e}"))
}

/// Resident memory in MB (Linux only; for the performance probes).
pub(crate) fn resident_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: u64 = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    Some(kb / 1024)
}

/// `OPENPRAX_STARTUP_PROBE=1`: prints the time to the first rendered frame
/// and the memory in use, then quits (spec 4 cold-start budget, P2-24).
/// With `OPENPRAX_PROBE_LOGIN` and `OPENPRAX_PROBE_PASSWORD` (synthetic
/// reference data only) it then unlocks, searches, opens the first card and
/// prints the memory again (idle-memory budget).
fn startup_probe(ui: &AppWindow, started: Instant) {
    let done = std::cell::Cell::new(false);
    let weak = ui.as_weak();
    let result = ui.window().set_rendering_notifier(move |state, _| {
        if !matches!(state, slint::RenderingState::AfterRendering) || done.replace(true) {
            return;
        }
        println!(
            "startup: first frame after {} ms, resident {} MB",
            started.elapsed().as_millis(),
            resident_mb().map_or("?".to_owned(), |m| m.to_string())
        );
        let login = std::env::var("OPENPRAX_PROBE_LOGIN").ok();
        let password = std::env::var("OPENPRAX_PROBE_PASSWORD").ok();
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let (Some(login), Some(password), Some(ui)) = (login, password, weak.upgrade()) else {
                let _ = slint::quit_event_loop();
                return;
            };
            ui.set_login(login.into());
            ui.set_password(password.into());
            ui.invoke_unlock();
            probe_after_unlock(&ui);
        });
    });
    if result.is_err() {
        eprintln!("startup probe: renderer does not report frames");
    }
}

fn probe_after_unlock(ui: &AppWindow) {
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let step = std::cell::Cell::new(0);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(250),
        move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_screen() != "main" {
                return;
            }
            let p = ui.global::<Patients>();
            match step.replace(step.get() + 1) {
                0 => ui.invoke_show_patients(),
                1 => p.invoke_search("m".into()),
                2 => p.invoke_open(0),
                3..=7 => {} // let it settle
                _ => {
                    println!(
                        "probe: unlocked, list and card shown, resident {} MB",
                        resident_mb().map_or("?".to_owned(), |m| m.to_string())
                    );
                    let _ = slint::quit_event_loop();
                }
            }
        },
    );
    std::mem::forget(timer); // runs until the probe quits
}

/// How often the idle check runs.
const IDLE_CHECK: Duration = Duration::from_secs(2);

pub(crate) enum Phase {
    Setup,
    Locked,
    Unlocked(Box<Session>),
    /// The session is on a worker thread.
    Busy,
}

pub(crate) struct App {
    pub(crate) config: Config,
    pub(crate) config_path: PathBuf,
    /// Argon2id parameters for a new practice (setup wizard).
    kdf: KdfParams,
    pub(crate) phase: Phase,
    pub(crate) patients: patients_ui::PatientScreens,
    pub(crate) dx: dx_ui::DxState,
    pub(crate) consents: consents_ui::ConsentState,
    pub(crate) commands: commands_ui::CommandState,
    pub(crate) records: records_ui::RecordsState,
    pub(crate) access_log: accesslog_ui::AccessLogState,
    pub(crate) import: import_ui::ImportState,
    pub(crate) users: users_ui::UsersState,
    /// Shown recovery key, until the user has re-typed it.
    pending_recovery: Option<RecoveryKey>,
    /// The printable recovery sheet: a private temp file, deleted on drop
    /// (after confirmation, on lock and on exit).
    recovery_pdf: Option<tempfile::NamedTempFile>,
    /// Lock as soon as the running background task returns the session.
    lock_requested: bool,
    /// Last user input, monotonic and wall-clock. The wall clock also advances
    /// during OS sleep, so a laptop that slept past the timeout locks on wake.
    last_input: Instant,
    last_input_wall: SystemTime,
    log_guard: Option<LogGuard>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

pub(crate) fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|a| f(a.borrow_mut().as_mut().expect("app initialised")))
}

/// Runs `work` on a worker thread and `done` on the UI thread afterwards.
pub(crate) fn background<R: Send + 'static>(
    work: impl FnOnce() -> R + Send + 'static,
    done: impl FnOnce(R) + Send + 'static,
) {
    std::thread::spawn(move || {
        let result = work();
        let _ = slint::invoke_from_event_loop(move || done(result));
    });
}

fn local_time(t: Option<Timestamp>) -> String {
    t.map_or_else(
        || "noch nie".to_owned(),
        |t| {
            t.to_zoned(TimeZone::system())
                .strftime("%d.%m.%Y, %H:%M Uhr")
                .to_string()
        },
    )
}

fn role_label(role: Role) -> &'static str {
    role.as_str()
}

/// Creates the window and the app state and wires every screen. `kdf` is
/// used for the new practice in the setup wizard; the end-to-end tests pass
/// cheap parameters.
fn start(
    config: Config,
    config_path: PathBuf,
    kdf: KdfParams,
) -> Result<(AppWindow, slint::Timer)> {
    let ui = AppWindow::new()?;
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_dark(config.dark);
    ui.set_font_scale(config.clamped_font_scale());
    ui.set_idle_minutes(i32::try_from(config.idle_minutes.clamp(1, 60)).unwrap_or(5));
    ui.set_data_dir(config.data_dir.to_string_lossy().into_owned().into());
    ui.set_backup_dir(config.backup_dir.to_string_lossy().into_owned().into());

    let dir = DataDir::new(&config.data_dir);
    let log = dir
        .logs()
        .is_dir()
        .then(|| init_file_logging(&dir.logs()).ok())
        .flatten();
    let phase = if dir.exists() {
        ui.set_practice_name(config_practice_label(&config).into());
        ui.set_screen("unlock".into());
        Phase::Locked
    } else {
        ui.set_screen("setup".into());
        ui.set_setup_step(0);
        Phase::Setup
    };
    APP.with(|a| {
        *a.borrow_mut() = Some(App {
            config,
            config_path,
            kdf,
            phase,
            patients: patients_ui::PatientScreens::default(),
            dx: dx_ui::DxState::default(),
            consents: consents_ui::ConsentState::default(),
            commands: commands_ui::CommandState::default(),
            records: records_ui::RecordsState::default(),
            access_log: accesslog_ui::AccessLogState::default(),
            import: import_ui::ImportState::default(),
            users: users_ui::UsersState::default(),
            pending_recovery: None,
            recovery_pdf: None,
            lock_requested: false,
            last_input: Instant::now(),
            last_input_wall: SystemTime::now(),
            log_guard: log,
        });
    });

    wire_callbacks(&ui);
    patients_ui::wire(&ui);
    snippets_ui::wire(&ui);
    dx_ui::wire(&ui);
    consents_ui::wire(&ui);
    commands_ui::wire(&ui);
    records_ui::wire(&ui);
    accesslog_ui::wire(&ui);
    import_ui::wire(&ui);
    files_ui::wire(&ui);
    users_ui::wire(&ui);
    let idle_timer = start_idle_timer(&ui);
    Ok((ui, idle_timer))
}

fn main() -> Result<()> {
    let started = Instant::now();
    let config_path = Config::path();
    let config = Config::load(&config_path)?;
    let (ui, _idle_timer) = start(config, config_path, KdfParams::default())?;
    // Matches the window to the desktop entry and its icon (P3-13).
    slint::set_xdg_app_id("org.openprax.openPrax")?;
    power::watch(&ui, lock);
    // Every keyboard or pointer event counts as activity (auto-lock, P1-07).
    let drop_target = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        use winit::event::WindowEvent as E;
        // Drag and drop onto the open Karteikarte attaches the file (P2-14).
        if let E::DroppedFile(path) = event
            && let Some(ui) = drop_target.upgrade()
        {
            patients_ui::attach_file(&ui, path);
            return EventResult::Propagate;
        }
        if matches!(
            event,
            E::KeyboardInput { .. }
                | E::MouseInput { .. }
                | E::MouseWheel { .. }
                | E::CursorMoved { .. }
                | E::Touch(_)
        ) {
            APP.with(|a| {
                if let Ok(mut a) = a.try_borrow_mut()
                    && let Some(app) = a.as_mut()
                {
                    touch(app);
                }
            });
        }
        EventResult::Propagate
    });

    #[cfg(feature = "demo")]
    let _demo = demo::start(&ui);
    if std::env::var_os("OPENPRAX_STARTUP_PROBE").is_some() {
        startup_probe(&ui, started);
    }

    ui.run()?;
    // Closing the window locks: the session (and its key) is dropped here.
    APP.with(|a| a.borrow_mut().take());
    Ok(())
}

fn config_practice_label(config: &Config) -> String {
    if config.practice_name.is_empty() {
        "Praxis".to_owned()
    } else {
        config.practice_name.clone()
    }
}

fn touch(app: &mut App) {
    app.last_input = Instant::now();
    app.last_input_wall = SystemTime::now();
    if let Phase::Unlocked(s) = &mut app.phase {
        s.touch(app.last_input);
    }
}

fn wire_callbacks(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.on_setup_next(move || on_setup_next(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_print_recovery(move || print_recovery(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_setup_back(move || {
        let ui = weak.unwrap();
        ui.set_error("".into());
        ui.set_setup_step((ui.get_setup_step() - 1).max(0));
    });
    let weak = ui.as_weak();
    ui.on_unlock(move || on_unlock(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_lock(move || lock(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_backup_now(move || on_backup_now(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_test_restore(move || on_test_restore(&weak.unwrap()));
    let weak = ui.as_weak();
    ui.on_settings_changed(move || on_settings_changed(&weak.unwrap()));
}

fn start_idle_timer(ui: &AppWindow) -> slint::Timer {
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    timer.start(slint::TimerMode::Repeated, IDLE_CHECK, move || {
        let idle = with_app(|app| {
            let timeout = Duration::from_mins(u64::from(app.config.idle_minutes.clamp(1, 60)));
            let wall_idle = SystemTime::now()
                .duration_since(app.last_input_wall)
                .unwrap_or_default();
            matches!(app.phase, Phase::Unlocked(_))
                && (app.last_input.elapsed() >= timeout || wall_idle >= timeout)
        });
        if idle && let Some(ui) = weak.upgrade() {
            lock(&ui);
        }
    });
    timer
}

// --- Setup wizard ---

fn on_setup_next(ui: &AppWindow) {
    ui.set_error("".into());
    let step = ui.get_setup_step();
    let check = match step {
        1 => wizard::check_practice(&ui.get_practice_name(), &ui.get_owner_name()),
        2 => wizard::check_account(
            &ui.get_setup_login(),
            &ui.get_setup_password(),
            &ui.get_setup_password2(),
        ),
        3 => match wizard::check_locations(&ui.get_data_dir(), &ui.get_backup_dir()) {
            Ok(()) => return start_setup(ui),
            Err(e) => Err(e),
        },
        4 => return confirm_recovery(ui),
        _ => Ok(()),
    };
    match check {
        Ok(()) => ui.set_setup_step(step + 1),
        Err(e) => ui.set_error(e.into()),
    }
}

fn start_setup(ui: &AppWindow) {
    let data_dir = PathBuf::from(ui.get_data_dir().trim());
    let backup_dir = PathBuf::from(ui.get_backup_dir().trim());
    let req = SetupRequest {
        practice: PracticeInfo {
            name: ui.get_practice_name().trim().to_owned(),
            owner: ui.get_owner_name().trim().to_owned(),
            address: ui.get_address().trim().to_owned(),
            tax_number: ui.get_tax_number().trim().to_owned(),
            permit_authority: String::new(),
        },
        owner_login: ui.get_setup_login().trim().to_owned(),
        owner_name: ui.get_owner_name().trim().to_owned(),
        owner_password: ui.get_setup_password().to_string(),
    };
    ui.set_busy(true);
    with_app(|app| app.phase = Phase::Busy);
    let dir = DataDir::new(&data_dir);
    let kdf = with_app(|app| app.kdf);
    let weak = ui.as_weak();
    background(
        move || setup_practice(&dir, &req, kdf).map_err(|e| e.to_string()),
        move |result| {
            let ui = weak.unwrap();
            ui.set_busy(false);
            match result {
                Ok((session, recovery)) => {
                    // The unlock screen then only asks for the password.
                    ui.set_login(ui.get_setup_login().trim().into());
                    ui.set_setup_password("".into());
                    ui.set_setup_password2("".into());
                    ui.set_recovery_key(recovery.display_grouped().into());
                    ui.set_recovery_confirm("".into());
                    let logs = DataDir::new(&data_dir).logs();
                    with_app(|app| {
                        app.config.data_dir = data_dir;
                        app.config.backup_dir = backup_dir;
                        app.config.recovery_confirmed = false;
                        let _ = app.config.save(&app.config_path);
                        if app.log_guard.is_none() {
                            app.log_guard = init_file_logging(&logs).ok();
                        }
                        app.pending_recovery = Some(recovery);
                        app.phase = Phase::Unlocked(Box::new(session));
                        touch(app);
                    });
                    ui.set_setup_step(4);
                }
                Err(e) => {
                    with_app(|app| app.phase = Phase::Setup);
                    ui.set_error(e.into());
                }
            }
        },
    );
}

/// Writes the Notfallschlüssel sheet to a private temp file and opens it in
/// the PDF viewer for printing. The file is deleted once the key is confirmed.
fn print_recovery(ui: &AppWindow) {
    let result = with_app(|app| {
        let key = app
            .pending_recovery
            .as_ref()
            .ok_or("Kein Notfallschlüssel angezeigt.")?;
        let pdf = openprax_app::recovery_sheet_pdf(&ui.get_practice_name(), key)
            .map_err(|e| e.to_string())?;
        let mut file = tempfile::Builder::new()
            .prefix("openprax-notfallschluessel-")
            .suffix(".pdf")
            .tempfile()
            .map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut file, &pdf).map_err(|e| e.to_string())?;
        let path = file.path().to_owned();
        app.recovery_pdf = Some(file);
        Ok::<_, String>(path)
    });
    let status = match result.and_then(|path| open_with_system(&path)) {
        Ok(()) => "Das PDF wird im Standardprogramm geöffnet. Nach dem Bestätigen wird die Datei wieder gelöscht.".to_owned(),
        Err(e) => e,
    };
    ui.set_recovery_print_status(status.into());
}

fn confirm_recovery(ui: &AppWindow) {
    let typed = ui.get_recovery_confirm();
    let result = with_app(|app| {
        let shown = app
            .pending_recovery
            .as_ref()
            .ok_or("Kein Notfallschlüssel angezeigt.")?;
        wizard::check_recovery(shown, &typed)?;
        app.pending_recovery = None;
        app.recovery_pdf = None;
        app.config.recovery_confirmed = true;
        app.config.save(&app.config_path).map_err(|e| e.to_string())
    });
    match result {
        Ok(()) => {
            ui.set_recovery_key("".into());
            ui.set_recovery_confirm("".into());
            enter_main(ui);
        }
        Err(e) => ui.set_error(e.into()),
    }
}

// --- Unlock and lock ---

fn on_unlock(ui: &AppWindow) {
    if ui.get_busy() {
        return;
    }
    let login = ui.get_login().trim().to_owned();
    let password = ui.get_password().to_string();
    ui.set_password("".into());
    ui.set_error("".into());
    if login.is_empty() || password.is_empty() {
        ui.set_error("Bitte Anmeldename und Passwort eingeben.".into());
        return;
    }
    ui.set_busy(true);
    let dir = with_app(|app| {
        app.phase = Phase::Busy;
        DataDir::new(&app.config.data_dir)
    });
    let weak = ui.as_weak();
    background(
        move || Session::unlock(&dir, &login, &password).map_err(|e| e.to_string()),
        move |result| {
            let ui = weak.unwrap();
            ui.set_busy(false);
            match result {
                Ok(mut session) => {
                    let needs_recovery = with_app(|app| {
                        session.set_idle_timeout(Duration::from_mins(u64::from(
                            app.config.idle_minutes,
                        )));
                        !app.config.recovery_confirmed && session.user().role == Role::Inhaber
                    });
                    if needs_recovery {
                        // The key shown at setup was never confirmed: issue a new one.
                        match session.set_recovery_key() {
                            Ok(rk) => {
                                ui.set_recovery_key(rk.display_grouped().into());
                                ui.set_recovery_confirm("".into());
                                ui.set_setup_step(4);
                                ui.set_screen("setup".into());
                                with_app(|app| app.pending_recovery = Some(rk));
                            }
                            Err(e) => ui.set_error(e.to_string().into()),
                        }
                        with_app(|app| {
                            app.phase = Phase::Unlocked(Box::new(session));
                            touch(app);
                        });
                    } else {
                        with_app(|app| {
                            app.phase = Phase::Unlocked(Box::new(session));
                            touch(app);
                        });
                        enter_main(&ui);
                    }
                }
                Err(e) => {
                    with_app(|app| app.phase = Phase::Locked);
                    ui.set_error(e.into());
                }
            }
        },
    );
}

fn enter_main(ui: &AppWindow) {
    let info = with_app(|app| match &app.phase {
        Phase::Unlocked(s) => Some((
            s.user().display_name.clone(),
            role_label(s.user().role),
            s.practice().map(|p| p.name).unwrap_or_default(),
        )),
        _ => None,
    });
    let Some((name, role, practice)) = info else {
        return;
    };
    with_app(|app| {
        if let Phase::Unlocked(s) = &app.phase {
            patients_ui::on_unlocked(ui, s);
            dx_ui::on_unlocked(ui, s);
            records_ui::on_unlocked(ui, s);
            accesslog_ui::on_unlocked(ui, s, &mut app.access_log);
            import_ui::on_unlocked(ui, s);
            users_ui::on_unlocked(ui, s);
        }
    });
    snippets_ui::refresh(ui);
    ui.set_user_name(name.into());
    ui.set_user_role(role.into());
    with_app(|app| {
        if app.config.practice_name != practice {
            app.config.practice_name.clone_from(&practice);
            let _ = app.config.save(&app.config_path);
        }
    });
    ui.set_practice_name(practice.into());
    ui.set_page("start".into());
    ui.set_error("".into());
    ui.set_backup(BackupInfo::default());
    refresh_backup_info(ui, None);
    ui.set_screen("main".into());
}

/// Locks the session: closes the database and wipes the key from memory.
fn lock(ui: &AppWindow) {
    // Never lose input: save the unsaved entry text before the key is dropped.
    patients_ui::flush_draft(ui);
    let locked = with_app(
        |app| match std::mem::replace(&mut app.phase, Phase::Locked) {
            Phase::Unlocked(s) => {
                let _ = s.lock();
                app.pending_recovery = None;
                app.recovery_pdf = None;
                true
            }
            Phase::Busy => {
                app.phase = Phase::Busy;
                app.lock_requested = true;
                false
            }
            other => {
                app.phase = other;
                false
            }
        },
    );
    if locked {
        patients_ui::clear(ui);
        snippets_ui::clear(ui);
        dx_ui::close(ui);
        consents_ui::clear(ui);
        commands_ui::clear(ui);
        records_ui::reset(ui);
        accesslog_ui::clear(ui);
        import_ui::clear(ui);
        users_ui::clear(ui);
        ui.set_password("".into());
        ui.set_recovery_key("".into());
        ui.set_recovery_confirm("".into());
        ui.set_user_name("".into());
        ui.set_backup(BackupInfo::default());
        ui.set_error("".into());
        let label = with_app(|app| config_practice_label(&app.config));
        ui.set_practice_name(label.into());
        ui.set_screen("unlock".into());
    }
}

// --- Backup ---

fn refresh_backup_info(ui: &AppWindow, message: Option<(String, bool)>) {
    let status = with_app(|app| match &app.phase {
        Phase::Unlocked(s) => s.backup_status(Timestamp::now()).ok(),
        _ => None,
    });
    let mut info = ui.get_backup();
    if let Some(st) = status {
        info.last_backup = local_time(st.last_backup).into();
        info.last_test = local_time(st.last_restore_test).into();
        info.test_due = st.restore_test_due;
    }
    if let Some((text, is_error)) = message {
        info.message = text.into();
        info.message_is_error = is_error;
    }
    ui.set_backup(info);
}

/// Moves the session to a worker thread for `work`, then back.
pub(crate) fn with_session_in_background<R: Send + 'static>(
    ui: &AppWindow,
    work: impl FnOnce(&mut Session) -> R + Send + 'static,
    done: impl FnOnce(&AppWindow, R) + Send + 'static,
) {
    let session = with_app(|app| match std::mem::replace(&mut app.phase, Phase::Busy) {
        Phase::Unlocked(s) => Some(s),
        other => {
            app.phase = other;
            None
        }
    });
    let Some(mut session) = session else { return };
    ui.set_busy(true);
    let weak = ui.as_weak();
    background(
        move || {
            let r = work(&mut session);
            (session, r)
        },
        move |(session, r)| {
            let ui = weak.unwrap();
            ui.set_busy(false);
            let lock_now = with_app(|app| {
                app.phase = Phase::Unlocked(session);
                std::mem::take(&mut app.lock_requested)
            });
            done(&ui, r);
            if lock_now {
                lock(&ui);
            }
        },
    );
}

fn on_backup_now(ui: &AppWindow) {
    let target = with_app(|app| app.config.backup_dir.clone());
    with_session_in_background(
        ui,
        move |s| s.backup(&target).map_err(|e| e.to_string()),
        |ui, r| {
            let msg = match r {
                Ok(rep) if rep.is_ok() && !rep.mismatched.is_empty() => {
                    (anchor_warning(&rep.mismatched), true)
                }
                Ok(rep) if rep.is_ok() => (
                    format!(
                        "Sicherung erfolgreich geschrieben und geprüft: {} ({} neue Anhänge).",
                        rep.path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        rep.blobs_copied
                    ),
                    false,
                ),
                Ok(rep) => (
                    format!("Die Sicherung ist fehlerhaft: {}", rep.problems.join("; ")),
                    true,
                ),
                Err(e) => (format!("Sicherung fehlgeschlagen: {e}"), true),
            };
            refresh_backup_info(ui, Some(msg));
        },
    );
}

/// The backup is fine, but older ones do not belong to this history (P3-29).
fn anchor_warning(mismatched: &[std::path::PathBuf]) -> String {
    let names: Vec<_> = mismatched
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy())
        .collect();
    format!(
        "Die Sicherung ist geschrieben und geprüft. Ältere Sicherungen passen aber nicht zum \
         Änderungsprotokoll: {}. Das ist normal, wenn die Praxis aus einer noch älteren \
         Sicherung wiederhergestellt wurde. Sonst wurde das Protokoll verändert: Bewahren Sie \
         diese Dateien auf. openPrax löscht sie nicht.",
        names.join(", ")
    )
}

fn on_test_restore(ui: &AppWindow) {
    let target = with_app(|app| app.config.backup_dir.clone());
    let newest = list_backups(&target)
        .ok()
        .and_then(|l| l.into_iter().next())
        .map(|(_, p)| p);
    let Some(file) = newest else {
        refresh_backup_info(
            ui,
            Some(("Es gibt noch keine Sicherung zum Testen.".into(), true)),
        );
        return;
    };
    with_session_in_background(
        ui,
        move |s| s.test_restore(&file).map_err(|e| e.to_string()),
        |ui, r| {
            let msg = match r {
                Ok(p) if p.is_empty() => ("Wiederherstellungstest bestanden.".to_owned(), false),
                Ok(p) => (
                    format!("Wiederherstellungstest fehlgeschlagen: {}", p.join("; ")),
                    true,
                ),
                Err(e) => (format!("Wiederherstellungstest fehlgeschlagen: {e}"), true),
            };
            refresh_backup_info(ui, Some(msg));
        },
    );
}

// --- Settings ---

fn on_settings_changed(ui: &AppWindow) {
    let dark = ui.get_dark();
    let scale = ui.get_font_scale().clamp(1.0, 2.0);
    let minutes = u32::try_from(ui.get_idle_minutes().clamp(1, 60)).unwrap_or(5);
    with_app(|app| {
        app.config.dark = dark;
        app.config.font_scale = scale;
        app.config.idle_minutes = minutes;
        let _ = app.config.save(&app.config_path);
        if let Phase::Unlocked(s) = &mut app.phase {
            s.set_idle_timeout(Duration::from_mins(u64::from(minutes)));
        }
    });
}
