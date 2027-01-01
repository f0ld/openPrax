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
mod accounting_ui;
mod appointment_series_ui;
mod appointment_ui;
mod asset_input;
mod assets_ui;
mod bank_debits_ui;
mod billing_ui;
mod booking_input;
mod calendar_link_ui;
mod calendar_page;
mod calendar_paper_ui;
mod calendar_setup_ui;
mod calendar_ui;
mod calendar_view;
mod card_appointments_ui;
mod clean_up_ui;
mod commands;
mod commands_ui;
mod config;
mod consents_ui;
#[cfg(feature = "demo")]
mod demo;
#[cfg(feature = "demo")]
mod demo_accounting;
#[cfg(feature = "demo")]
mod demo_calendar;
#[cfg(feature = "demo")]
mod demo_patients;
#[cfg(feature = "demo")]
mod demo_rx;
mod documents_ui;
mod dx_ui;
#[cfg(test)]
mod e2e;
#[cfg(test)]
mod e2e_rx;
mod export_ui;
mod files_ui;
mod follow_up_ui;
mod form_ui;
mod import_ui;
mod install_ui;
mod jobs;
mod journal_ui;
mod patients_ui;
mod power;
mod printing;
mod product_file_ui;
mod product_use_ui;
mod products_ui;
mod receipts_ui;
mod record_files_ui;
mod records_ui;
mod rx_ui;
mod scan_inbox;
mod scroll;
mod services_ui;
mod sheets_ui;
mod snippets_ui;
mod statistics_ui;
mod today_ui;
mod updates_ui;
mod users_ui;
mod wizard;
mod year_input;
mod year_ui;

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
use openprax_domain::{Permission, Role};
use openprax_store::backup::list_backups;
use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};

use crate::config::Config;
pub use crate::ui::{
    AccessLog, AccessRow, AccountRow, ActionRow, AppWindow, AssetRow, Assets, AttachmentRow,
    BackupInfo, BankRow, BatchRow, Billing, BookYearRow, Booking, Books, Calendar, CalendarLinks,
    CalendarPaper, CalendarSetup, CardAppointment, CardAppointments, ChartBar, ChartKey,
    ChartSegment, ChoiceRow, CleanUp, CommandRow, Commands, ConsentRow, Consents, DebitRow,
    DocumentRow, Documents, Dx, DxItem, EntryRow, FeeListRow, Files, FindingRow, FollowGroup,
    FollowUp, Form, FormLine, FulltextRow, GridBlock, GridColumn, GridShade, HistoryLine,
    HistoryRow, HoursRow, IcdRow, Import, ImportColumn, ImportPreviewRow, ImportQuestion,
    InvoiceRow, ItemRow, Journal, JournalRow, LinkRow, ListRow, MealRow, MonthCell, PatientForm,
    PatientRow, Patients, PaymentRow, PersonHit, PriceRow, ProductColumn, ProductRow, Products,
    ReceiptRow, Receipts, RecordEntryRow, RecordFileRow, RecordFiles, Records, ReviewRow, Rx,
    RxHit, RxItem, Screen, SeriesRow, ServiceHit, ServiceItem, ServiceRow, SetupRow, SheetRow,
    SheetRowView, Sheets, ShortcutRow, SnippetRow, Snippets, SourceRow, StatRow, StatTable, Stats,
    StepRow, SumLine, Svc, SwitchRow, Today, UnbilledRow, Updates, UseHit, Used, UserRow, Users,
    WayRow, Year,
};

/// Before a key is delivered: if the element with the focus has disappeared,
/// the main window takes over, so that shortcuts keep working (Ctrl+L above
/// all). If it was only scrolled away, it comes back into view: the text
/// would be lost otherwise.
pub(crate) fn keep_focus(ui: &AppWindow) {
    let is_visible = || {
        let window = i_slint_core::window::WindowInner::from_pub(ui.window());
        let focused = window.focus_item.borrow().upgrade();
        focused.is_some_and(|item| item.is_visible())
    };
    if is_visible() {
        return;
    }
    scroll::to_focus(ui);
    if !is_visible() {
        ui.invoke_restore_focus();
    }
}

#[cfg(test)]
thread_local! {
    /// What a test would have opened, and what the file contained.
    pub(crate) static OPENED: RefCell<Vec<(PathBuf, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

/// Opens a file with the system's default program (PDF viewer for printing).
/// Tests and the demo run on somebody's desktop and open nothing there.
pub(crate) fn open_with_system(path: &std::path::Path) -> Result<(), String> {
    #[cfg(test)]
    OPENED.with(|o| {
        let content = std::fs::read(path).unwrap_or_default();
        o.borrow_mut().push((path.to_owned(), content));
    });
    if cfg!(any(test, feature = "demo")) {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        use std::os::windows::process::CommandExt as _;
        // No console window flashing up in front of the app.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut c = std::process::Command::new("cmd");
        c.raw_arg(start_command(path))
            .creation_flags(CREATE_NO_WINDOW);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    #[cfg(not(target_os = "windows"))]
    cmd.arg(path);
    cmd.spawn()
        .map(drop)
        .map_err(|e| format!("Konnte die Datei nicht öffnen: {e}"))
}

/// Arguments for `cmd` that open `path`. Always in quotes: Rust adds them only
/// around spaces, and `cmd` would run what follows an `&` in a folder name as
/// a command. Windows paths cannot contain quotes themselves.
#[cfg(any(target_os = "windows", test))]
fn start_command(path: &std::path::Path) -> std::ffi::OsString {
    let mut args = std::ffi::OsString::from("/C start \"\" \"");
    args.push(path);
    args.push("\"");
    args
}

/// Memory of this process in MB (Linux only; for the performance probes):
/// `VmRSS` now, `VmHWM` at its highest.
pub(crate) fn memory_mb(field: &str) -> String {
    let mb = || -> Option<u64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status
            .lines()
            .find_map(|l| l.strip_prefix(field)?.strip_prefix(':'))?;
        let kb: u64 = line.trim().trim_end_matches("kB").trim().parse().ok()?;
        Some(kb / 1024)
    };
    mb().map_or("?".to_owned(), |m| m.to_string())
}

/// `OPENPRAX_STARTUP_PROBE=1`: prints the time to the first rendered frame
/// and the memory in use, then quits (spec 4 cold-start budget, P2-24).
/// With `OPENPRAX_PROBE_LOGIN` and `OPENPRAX_PROBE_PASSWORD` (synthetic
/// reference data only) it then unlocks, searches, opens the first card and
/// prints the memory again (idle-memory budget). With `OPENPRAX_PROBE_CALENDAR`
/// it goes on to the week of today in the calendar (P5-24).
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
            memory_mb("VmRSS")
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
    let calendar = std::env::var_os("OPENPRAX_PROBE_CALENDAR").is_some();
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
            // Idle means: the check and the backup after the start are done.
            if step.get() > 2 && !ui.get_backup().activity.is_empty() {
                return;
            }
            let p = ui.global::<Patients>();
            match step.replace(step.get() + 1) {
                0 => ui.invoke_show_patients(),
                1 => p.invoke_search("m".into()),
                2 => p.invoke_open(0),
                8 => {
                    println!(
                        "probe: unlocked, list and card shown, resident {} MB, at most {} MB",
                        memory_mb("VmRSS"),
                        memory_mb("VmHWM")
                    );
                    if calendar {
                        ui.global::<Calendar>().invoke_load();
                        ui.global::<Calendar>().invoke_go("week".into());
                    } else {
                        let _ = slint::quit_event_loop();
                    }
                }
                14 => {
                    println!(
                        "probe: week with {} appointments shown, resident {} MB, at most {} MB",
                        slint::Model::row_count(&ui.global::<Calendar>().get_blocks()),
                        memory_mb("VmRSS"),
                        memory_mb("VmHWM")
                    );
                    let _ = slint::quit_event_loop();
                }
                _ => {} // let it settle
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
    pub(crate) record_files: record_files_ui::RecordFilesState,
    pub(crate) users: users_ui::UsersState,
    pub(crate) documents: documents_ui::DocumentsState,
    pub(crate) services: services_ui::ServicesState,
    pub(crate) billing: billing_ui::BillingState,
    pub(crate) accounting: accounting_ui::AccountingState,
    pub(crate) calendar: calendar_ui::CalendarState,
    pub(crate) calendar_links: calendar_link_ui::LinkState,
    pub(crate) products: products_ui::ProductsState,
    pub(crate) rx: rx_ui::RxState,
    pub(crate) sheets: sheets_ui::SheetsState,
    pub(crate) used: product_use_ui::UsedState,
    pub(crate) updates: updates_ui::UpdatesState,
    pub(crate) install: install_ui::InstallState,
    pub(crate) jobs: jobs::JobState,
    /// Shown recovery key, until the user has re-typed it.
    pending_recovery: Option<RecoveryKey>,
    /// The printable recovery sheet: a private temp file, deleted on drop
    /// (after confirmation, on lock and on exit).
    recovery_pdf: Option<tempfile::NamedTempFile>,
    /// The document last given to the PDF viewer, deleted with the next one,
    /// on lock and on exit.
    printed: Option<tempfile::NamedTempFile>,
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
    ui.set_start_maximized(config.maximized);
    ui.set_idle_minutes(i32::try_from(config.idle_minutes.clamp(1, 60)).unwrap_or(5));
    ui.set_data_dir(config.data_dir.to_string_lossy().into_owned().into());
    ui.set_backup_dir(config.backup_dir.to_string_lossy().into_owned().into());
    ui.set_backup_hour(config.backup_hour().into());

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
            record_files: record_files_ui::RecordFilesState::default(),
            users: users_ui::UsersState::default(),
            documents: documents_ui::DocumentsState::default(),
            services: services_ui::ServicesState::default(),
            billing: billing_ui::BillingState::default(),
            accounting: accounting_ui::AccountingState::default(),
            calendar: calendar_ui::CalendarState::default(),
            calendar_links: calendar_link_ui::LinkState::default(),
            products: products_ui::ProductsState::default(),
            rx: rx_ui::RxState::default(),
            sheets: sheets_ui::SheetsState::default(),
            used: product_use_ui::UsedState::default(),
            updates: updates_ui::UpdatesState::default(),
            install: install_ui::InstallState::default(),
            jobs: jobs::JobState::default(),
            pending_recovery: None,
            recovery_pdf: None,
            printed: None,
            lock_requested: false,
            last_input: Instant::now(),
            last_input_wall: SystemTime::now(),
            log_guard: log,
        });
    });

    wire_callbacks(&ui);
    scroll::wire(&ui);
    patients_ui::wire(&ui);
    snippets_ui::wire(&ui);
    dx_ui::wire(&ui);
    consents_ui::wire(&ui);
    commands_ui::wire(&ui);
    records_ui::wire(&ui);
    accesslog_ui::wire(&ui);
    import_ui::wire(&ui);
    record_files_ui::wire(&ui);
    files_ui::wire(&ui);
    users_ui::wire(&ui);
    documents_ui::wire(&ui);
    services_ui::wire(&ui);
    billing_ui::wire(&ui);
    accounting_ui::wire(&ui);
    statistics_ui::wire(&ui);
    calendar_ui::wire(&ui);
    products_ui::wire(&ui);
    rx_ui::wire(&ui);
    product_use_ui::wire(&ui);
    let w = ui.as_weak();
    ui.on_page_changed(move || {
        let ui = w.unwrap();
        rx_ui::page_changed(&ui);
        accounting_ui::page_changed(&ui);
        statistics_ui::page_changed(&ui);
    });
    export_ui::setup(&ui);
    updates_ui::wire(&ui);
    install_ui::wire(&ui);
    jobs::wire(&ui);
    let idle_timer = start_idle_timer(&ui);
    Ok((ui, idle_timer))
}

fn main() -> Result<()> {
    let started = Instant::now();
    let config_path = Config::path();
    let config = Config::load(&config_path)?;
    printing::sweep();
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
            if !receipts_ui::dropped(&ui, path) {
                patients_ui::attach_file(&ui, path);
            }
            return EventResult::Propagate;
        }
        if matches!(event, E::KeyboardInput { .. })
            && let Some(ui) = drop_target.upgrade()
        {
            keep_focus(&ui);
            scroll::after_key(&ui);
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

    // The demo takes pictures at sizes of its own.
    if cfg!(not(feature = "demo")) && ui.get_start_maximized() {
        ui.window().set_maximized(true);
    }
    #[cfg(feature = "demo")]
    let _demo = demo::start(&ui);
    if std::env::var_os("OPENPRAX_STARTUP_PROBE").is_some() {
        startup_probe(&ui, started);
    }

    ui.run()?;
    let update = with_app(|app| app.install.take(&mut app.config, &app.config_path));
    // Closing the window locks: the session (and its key) is dropped here.
    with_app(|app| app.jobs.shut_down());
    APP.with(|a| a.borrow_mut().take());
    printing::sweep();
    // Only now, with the practice closed and backed up.
    if let Some(update) = update {
        update.apply()?;
    }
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
                && !app.jobs.is_closing()
                && (app.last_input.elapsed() >= timeout || wall_idle >= timeout)
        });
        let Some(ui) = weak.upgrade() else { return };
        if idle {
            lock(&ui);
        } else {
            jobs::tick(&ui);
            updates_ui::tick(&ui);
            calendar_link_ui::tick(&ui);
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
        let file = printing::recovery_file(&pdf)?;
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

/// Shows the practice name and keeps it for the unlock screen.
pub(crate) fn practice_renamed(ui: &AppWindow, name: &str) {
    with_app(|app| {
        if app.config.practice_name != name {
            name.clone_into(&mut app.config.practice_name);
            let _ = app.config.save(&app.config_path);
        }
    });
    ui.set_practice_name(name.into());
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
            documents_ui::on_unlocked(ui, s);
            services_ui::on_unlocked(ui, s);
            billing_ui::on_unlocked(ui, s);
            export_ui::on_unlocked(ui, s);
            accounting_ui::on_unlocked(ui, s, app.config.receipt_dir.as_deref());
            statistics_ui::on_unlocked(ui, s);
            calendar_ui::on_unlocked(ui, s, app.config.hide_names);
            products_ui::on_unlocked(ui, s);
            rx_ui::on_unlocked(ui, s);
            product_use_ui::on_unlocked(ui, s);
            updates_ui::on_unlocked(ui, s, app.config.update_check);
        }
    });
    calendar_link_ui::on_unlocked(ui);
    snippets_ui::refresh(ui);
    ui.set_user_name(name.into());
    ui.set_user_role(role.into());
    practice_renamed(ui, &practice);
    ui.set_page("start".into());
    products_ui::restore(ui);
    ui.set_error("".into());
    ui.set_backup(BackupInfo::default());
    ui.set_can_backup(with_app(|app| {
        matches!(&app.phase, Phase::Unlocked(s) if s.user().role.allows(Permission::RunBackup))
    }));
    jobs::refresh(ui);
    today_ui::open(ui);
    ui.set_screen("main".into());
    jobs::tick(ui);
}

/// Locks the session: closes the database and wipes the key from memory.
fn lock(ui: &AppWindow) {
    // Never lose input: save the unsaved entry text before the key is dropped.
    product_use_ui::put_away(ui);
    patients_ui::flush_draft(ui);
    billing_ui::flush(ui);
    accounting_ui::flush(ui);
    rx_ui::flush(ui);
    products_ui::keep(ui);
    // Jobs hold a copy of the key.
    with_app(|app| app.jobs.cancel());
    jobs::stop_closing(ui);
    let locked = with_app(
        |app| match std::mem::replace(&mut app.phase, Phase::Locked) {
            Phase::Unlocked(s) => {
                let _ = s.lock();
                app.pending_recovery = None;
                app.recovery_pdf = None;
                app.printed = None;
                printing::sweep();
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
        documents_ui::clear(ui);
        services_ui::clear(ui);
        billing_ui::clear(ui);
        accounting_ui::clear(ui);
        statistics_ui::clear(ui);
        calendar_ui::clear(ui);
        calendar_link_ui::on_locked(ui);
        products_ui::clear(ui);
        rx_ui::clear(ui);
        product_use_ui::clear(ui);
        export_ui::clear(ui);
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

// --- Restore test ---

fn show_message(ui: &AppWindow, (text, is_error): (String, bool)) {
    let mut info = ui.get_backup();
    info.message = text.into();
    info.message_is_error = is_error;
    ui.set_backup(info);
    jobs::refresh(ui);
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

fn on_test_restore(ui: &AppWindow) {
    let target = with_app(|app| app.config.backup_dir.clone());
    let newest = list_backups(&target)
        .ok()
        .and_then(|l| l.into_iter().next())
        .map(|(_, p)| p);
    let Some(file) = newest else {
        return show_message(
            ui,
            ("Es gibt noch keine Sicherung zum Testen.".into(), true),
        );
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
            show_message(ui, msg);
        },
    );
}

// --- Settings ---

fn on_settings_changed(ui: &AppWindow) {
    let dark = ui.get_dark();
    let scale = ui.get_font_scale().clamp(1.0, 2.0);
    let maximized = ui.get_start_maximized();
    let minutes = u32::try_from(ui.get_idle_minutes().clamp(1, 60)).unwrap_or(5);
    with_app(|app| {
        app.config.dark = dark;
        app.config.font_scale = scale;
        app.config.maximized = maximized;
        app.config.idle_minutes = minutes;
        let _ = app.config.save(&app.config_path);
        if let Phase::Unlocked(s) = &mut app.phase {
            s.set_idle_timeout(Duration::from_mins(u64::from(minutes)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tests_open_no_other_program() {
        let path = std::path::Path::new("/nirgends/Blatt.pdf");
        assert_eq!(open_with_system(path), Ok(()));
        assert_eq!(
            OPENED.with(|o| o.borrow().clone()),
            [(path.to_owned(), Vec::new())]
        );
    }

    #[test]
    fn windows_paths_are_always_quoted() {
        let args = start_command(std::path::Path::new(r"C:\A&calc\Akte.pdf"));
        assert_eq!(args, r#"/C start "" "C:\A&calc\Akte.pdf""#);
    }
}
