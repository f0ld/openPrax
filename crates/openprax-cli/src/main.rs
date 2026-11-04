//! Admin command line for openPrax (P1-11).
//!
//! Passwords are read from the terminal, or from `OPENPRAX_PASSWORD` for
//! scripted use (e.g. scheduled backups).

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use openprax_app::{DataDir, PracticeInfo, Session, SetupRequest, setup_practice};
use openprax_crypto::{KdfParams, MasterKey, RecoveryKey};
use openprax_store::Store;

#[derive(Debug, Parser)]
#[command(name = "openprax-cli", version, about = "Verwaltungswerkzeug für openPrax")]
struct Cli {
    /// Datenverzeichnis der Praxis
    #[arg(long, short, env = "OPENPRAX_DIR", global = true, default_value = ".")]
    dir: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Neue Praxis anlegen
    Init {
        #[arg(long)]
        praxis: String,
        #[arg(long)]
        inhaber: String,
        /// Anmeldename des Inhabers
        #[arg(long)]
        login: String,
    },
    /// Datenbank und Protokollkette prüfen
    Verify {
        #[arg(long)]
        login: Option<String>,
        /// Mit dem Notfallschlüssel statt mit Benutzer und Passwort öffnen
        #[arg(long, conflicts_with = "login")]
        recovery: bool,
        /// Früher notierter Kettenkopf (hex), der in der Kette vorkommen muss
        #[arg(long)]
        expect_head: Option<String>,
    },
    /// Verschlüsselte Kopie der Datenbank schreiben
    Backup {
        #[arg(long)]
        login: String,
        /// Zieldatei (Standard: backups/praxis-<Zeit>.opdb)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Ausstehende Schema-Migrationen anzeigen bzw. ausführen
    Migrate {
        #[arg(long)]
        login: String,
        #[arg(long)]
        dry_run: bool,
    },
}

fn password(prompt: &str) -> Result<String> {
    if let Ok(pw) = std::env::var("OPENPRAX_PASSWORD") {
        return Ok(pw);
    }
    rpassword::prompt_password(prompt).context("Passwort konnte nicht gelesen werden")
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Fehler: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let dir = DataDir::new(&cli.dir);
    match cli.cmd {
        Cmd::Init { praxis, inhaber, login } => {
            let pw = password("Neues Passwort: ")?;
            if std::env::var("OPENPRAX_PASSWORD").is_err() && pw != password("Passwort wiederholen: ")? {
                bail!("Die Passwörter stimmen nicht überein");
            }
            let req = SetupRequest {
                practice: PracticeInfo { name: praxis, owner: inhaber.clone(), ..PracticeInfo::default() },
                owner_login: login,
                owner_name: inhaber,
                owner_password: pw,
            };
            let (_session, rk) = setup_practice(&dir, &req, KdfParams::default())?;
            println!("Praxis angelegt in {}", dir.root().display());
            println!();
            println!("NOTFALLSCHLÜSSEL — jetzt ausdrucken oder abschreiben und im Praxistresor aufbewahren:");
            println!();
            println!("    {}", rk.display_grouped());
            println!();
            println!("Ohne Passwort und ohne diesen Schlüssel sind die Daten unwiederbringlich verloren.");
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Verify { login, recovery, expect_head } => {
            let expected = expect_head
                .map(|h| -> Result<[u8; 32]> {
                    let bytes = hex::decode(h.trim()).context("Kettenkopf ist kein Hex")?;
                    bytes.try_into().map_err(|_| anyhow::anyhow!("Kettenkopf muss 32 Bytes haben"))
                })
                .transpose()?;
            let (report, integrity) = if recovery {
                let key = recovery_unlock(&dir)?;
                let store = Store::open(&dir, &key)?;
                (store.verify_chain(expected)?, store.integrity_check()?)
            } else {
                let login = login.context("--login oder --recovery angeben")?;
                Session::unlock(&dir, &login, &password("Passwort: ")?)?.verify(expected)?
            };
            println!("Protokolleinträge: {}", report.events);
            if let Some(head) = report.head {
                println!("Kettenkopf:        {}", hex::encode(head));
            }
            for p in &integrity {
                println!("DATENBANK: {p}");
            }
            for p in &report.problems {
                println!("PROTOKOLL: {p}");
            }
            if report.is_ok() && integrity.is_empty() {
                println!("Prüfung bestanden.");
                Ok(ExitCode::SUCCESS)
            } else {
                println!("Prüfung FEHLGESCHLAGEN.");
                Ok(ExitCode::from(2))
            }
        }
        Cmd::Backup { login, out } => {
            let session = Session::unlock(&dir, &login, &password("Passwort: ")?)?;
            let dest = out.unwrap_or_else(|| {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                dir.backups().join(format!("praxis-{ts}.opdb"))
            });
            let head = session.backup_database(&dest)?;
            println!("Sicherung geschrieben: {}", dest.display());
            if let Some(h) = head {
                println!("Kettenkopf: {} (getrennt aufbewahren)", hex::encode(h));
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Migrate { login, dry_run } => {
            let (_, key) = openprax_store::users::unlock(&dir, &login, &password("Passwort: ")?)?;
            let pending = Store::pending_migrations(&dir, &key)?;
            if pending.is_empty() {
                println!("Schema ist aktuell (Version {}).", openprax_store::SCHEMA_VERSION);
            } else if dry_run {
                println!("Ausstehende Migrationen: {pending:?}");
            } else {
                Store::open(&dir, &key)?;
                println!("Migrationen {pending:?} ausgeführt; Sicherung liegt in backups/.");
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn recovery_unlock(dir: &DataDir) -> Result<MasterKey> {
    let input = rpassword::prompt_password("Notfallschlüssel: ")?;
    let rk = RecoveryKey::parse(&input)?;
    Ok(openprax_store::keyslots::KeySlots::load(&dir.keyslots())?.unlock_recovery(&rk)?)
}
