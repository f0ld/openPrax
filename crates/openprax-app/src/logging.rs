//! Local diagnostic logs (P1-13, spec 5.2 and 9.3).
//!
//! Logs go to daily files in the practice's `logs/` folder and never leave the
//! machine. **No personal data in logs:** log events carry only technical facts
//! (versions, counts, outcomes) — never names, logins, patient data, file
//! contents, passwords or keys. The test `tests/no_personal_data_in_logs.rs` runs the main
//! workflows with full verbosity and fails if any such value shows up.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::EnvFilter;

/// Number of daily log files kept.
pub const KEEP_LOG_FILES: usize = 30;

/// Keeps the background log writer alive; drop it on exit to flush.
#[derive(Debug)]
pub struct LogGuard(#[allow(dead_code)] WorkerGuard);

/// Starts logging into `dir` (normally `DataDir::logs()`). The level comes
/// from `OPENPRAX_LOG` (e.g. `debug`), default `info`.
pub fn init_file_logging(dir: &Path) -> Result<LogGuard, std::io::Error> {
    let appender = Builder::new()
        .rotation(Rotation::DAILY)
        .filename_prefix("openprax")
        .filename_suffix("log")
        .max_log_files(KEEP_LOG_FILES)
        .build(dir)
        .map_err(std::io::Error::other)?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env("OPENPRAX_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_env_filter(filter)
        .try_init()
        .map_err(std::io::Error::other)?;
    Ok(LogGuard(guard))
}
