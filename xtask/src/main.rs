//! Developer tasks: `cargo xtask <task>`.

mod fake;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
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
        #[arg(long, default_value = "dev-data")]
        out: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::FakeData {
            seed,
            patients,
            entries,
            out,
        } => {
            let started = Instant::now();
            fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
            let mut generator = fake::Generator::new(seed);
            let ps = generator.patients(patients);
            write_jsonl(&out.join("patients.jsonl"), &ps)?;
            let es = generator.entries(&ps, entries);
            write_jsonl(&out.join("entries.jsonl"), &es)?;
            println!(
                "{} Patienten, {} Einträge nach {} geschrieben ({:.1} s, Seed {seed})",
                ps.len(),
                es.len(),
                out.display(),
                started.elapsed().as_secs_f64()
            );
            Ok(())
        }
    }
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
