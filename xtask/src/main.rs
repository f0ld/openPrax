//! Developer tasks: `cargo xtask <task>`.

mod fake;
mod notice;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "xtask", about = "openPrax developer tasks")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Generate synthetic patients and record entries (P0-04). Never use real data.
    FakeData {
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 20_000)]
        patients: u32,
        #[arg(long, default_value_t = 400_000)]
        entries: u32,
        /// Working days of appointments before 1 November 2026, kept (12 months).
        #[arg(long, default_value_t = 250)]
        kept_days: usize,
        /// Working days of appointments from 1 November 2026 on (about 5,000).
        #[arg(long, default_value_t = 84)]
        upcoming_days: usize,
        #[arg(long, default_value = "dev-data")]
        out: PathBuf,
    },
    /// Walk through every screen at 100, 150 and 200 % font size and save
    /// PNG snapshots to `<out>/100`, `<out>/150`, `<out>/200` (P3-09).
    /// Synthetic data in a throwaway configuration; needs a display.
    Screenshots {
        #[arg(long, default_value = "target/screenshots")]
        out: PathBuf,
        /// Window size, e.g. 1280x800.
        #[arg(long, default_value = "1280x800")]
        size: String,
    },
    /// Write `update.json` for a published version, to be signed afterwards
    /// (ADR-015). Used by `packaging/publish-update.sh`.
    UpdateNotice {
        version: semver::Version,
        /// The packages as downloaded from the release, with SHA256SUMS.txt.
        #[arg(long)]
        packages: PathBuf,
        /// One German sentence for the user.
        #[arg(long)]
        summary: String,
        /// Fixes a security problem.
        #[arg(long)]
        security: bool,
        #[arg(long, default_value = "update.json")]
        out: PathBuf,
    },
    /// Check a signed `update.json` the way openPrax does.
    CheckNotice { file: PathBuf },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::FakeData {
            seed,
            patients,
            entries,
            kept_days,
            upcoming_days,
            out,
        } => {
            let started = Instant::now();
            fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
            let mut generator = fake::Generator::new(seed);
            let ps = generator.patients(patients);
            write_jsonl(&out.join("patients.jsonl"), &ps)?;
            let es = generator.entries(&ps, entries);
            write_jsonl(&out.join("entries.jsonl"), &es)?;
            let appointments = generator.appointments(&ps, kept_days, upcoming_days);
            write_jsonl(&out.join("appointments.jsonl"), &appointments)?;
            println!(
                "{} Patienten, {} Einträge, {} Termine nach {} geschrieben ({:.1} s, Seed {seed})",
                ps.len(),
                es.len(),
                appointments.len(),
                out.display(),
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
        Cmd::Screenshots { out, size } => screenshots(&out, &size),
        Cmd::UpdateNotice {
            version,
            packages,
            summary,
            security,
            out,
        } => {
            let today = jiff::Zoned::now().date();
            let json = notice::write(&version, today, &packages, &summary, security)?;
            fs::write(&out, json).with_context(|| format!("write {}", out.display()))
        }
        Cmd::CheckNotice { file } => notice::check(&file),
    }
}

fn screenshots(out: &std::path::Path, size: &str) -> Result<()> {
    let status = Command::new(env!("CARGO"))
        .args(["build", "-p", "openprax-ui", "--features", "demo"])
        .status()?;
    anyhow::ensure!(status.success(), "build failed");
    let target =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let exe = target
        .join("debug")
        .join(format!("openprax{}", std::env::consts::EXE_SUFFIX));
    for percent in [100, 150, 200] {
        let dir = out.join(percent.to_string());
        // Fresh practice each run: the walk-through starts with the setup wizard.
        if dir.exists() {
            fs::remove_dir_all(&dir).with_context(|| format!("remove {}", dir.display()))?;
        }
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        let dir = fs::canonicalize(&dir)?;
        let status = Command::new(&exe)
            .env("OPENPRAX_CONFIG", dir.join("config.json"))
            .env("OPENPRAX_DEMO_DIR", &dir)
            .env(
                "OPENPRAX_DEMO_FONT_SCALE",
                format!("{}", f64::from(percent) / 100.0),
            )
            .env("OPENPRAX_DEMO_SIZE", size)
            .stdout(std::process::Stdio::null())
            .status()
            .with_context(|| format!("start {}", exe.display()))?;
        anyhow::ensure!(status.success(), "walk-through at {percent} % failed");
        println!("{percent} %: {}", dir.display());
    }
    Ok(())
}

fn write_jsonl<T: serde::Serialize>(path: &std::path::Path, items: &[T]) -> Result<()> {
    let mut w =
        BufWriter::new(File::create(path).with_context(|| format!("create {}", path.display()))?);
    for item in items {
        serde_json::to_writer(&mut w, item)?;
        w.write_all(b"\n")?;
    }
    w.flush()?;
    Ok(())
}
