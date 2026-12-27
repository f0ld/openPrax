//! Admin command line for openPrax (P1-11).
//!
//! Passwords are read from the terminal, or from `OPENPRAX_PASSWORD` for
//! scripted use (e.g. scheduled backups).

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use openprax_app::access_db::{AccessDb, AccessError};
use openprax_app::{DataDir, PracticeInfo, Session, SetupRequest, setup_practice};
use openprax_crypto::{KdfParams, MasterKey, RecoveryKey};
use openprax_store::Store;
use openprax_store::backup::{self, Unlock};

#[derive(Debug, Parser)]
#[command(
    name = "openprax-cli",
    version,
    about = "Verwaltungswerkzeug für openPrax"
)]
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
        /// Früher notierter Kettenkopf (hex), der in der Kette vorkommen muss,
        /// z. B. der Prüfwert auf einem Karteikarten-Ausdruck
        #[arg(long)]
        expect_head: Option<String>,
        /// Ordner mit Sicherungen, deren Kettenköpfe in der Kette vorkommen
        /// müssen (Standard: <dir>/backups)
        #[arg(long)]
        sicherungen: Option<PathBuf>,
    },
    /// Verschlüsselte Sicherung schreiben, prüfen und alte Sicherungen aufräumen
    Backup {
        #[arg(long)]
        login: String,
        /// Sicherungsziel, z. B. USB-Stick oder Netzlaufwerk (Standard: <dir>/backups)
        #[arg(long)]
        ziel: Option<PathBuf>,
    },
    /// Sicherung in ein neues, leeres Datenverzeichnis zurückspielen
    Restore {
        /// Sicherungsdatei (.opbak)
        datei: PathBuf,
        /// Neues Datenverzeichnis
        #[arg(long)]
        nach: PathBuf,
        #[arg(long)]
        login: Option<String>,
        /// Mit dem Notfallschlüssel statt mit Benutzer und Passwort öffnen
        #[arg(long, conflicts_with = "login")]
        recovery: bool,
    },
    /// Wiederherstellung probeweise in ein temporäres Verzeichnis testen
    RestoreTest {
        #[arg(long)]
        login: String,
        /// Sicherungsdatei (Standard: neueste in <dir>/backups)
        datei: Option<PathBuf>,
    },
    /// Weiteren Benutzer anlegen (nur Praxisinhaber). Das Passwort des neuen
    /// Benutzers wird abgefragt oder aus `OPENPRAX_NEW_PASSWORD` gelesen.
    UserAdd {
        /// Anmeldename des Praxisinhabers
        #[arg(long)]
        login: String,
        /// Anmeldename des neuen Benutzers
        #[arg(long)]
        neu: String,
        /// Anzeigename, z. B. „Tom Beispiel“
        #[arg(long)]
        name: String,
        /// Rolle: Inhaber, Therapeut, Empfang oder Abrechnung
        #[arg(long)]
        rolle: openprax_domain::Role,
    },
    /// Aufbau einer Access-Datenbank (.mdb, .accdb) eines anderen
    /// Praxisprogramms beschreiben, ohne Inhalte auszugeben. Die Datei wird
    /// nur gelesen. Ein Kennwort wird abgefragt oder aus
    /// `OPENPRAX_ACCESS_PASSWORD` gelesen.
    AccessStruktur {
        /// Access-Datei; am besten eine Kopie
        datei: PathBuf,
        /// Zusätzlich die häufigen Werte einer Schlüsselspalte zeigen, z. B.
        /// `Patienten.Geschlecht` (mehrfach möglich)
        #[arg(long, value_name = "TABELLE.SPALTE")]
        werte: Vec<String>,
        /// Zusätzlich eine kleine Schlüsseltabelle ganz zeigen, z. B. die
        /// Arten von Einträgen (mehrfach möglich)
        #[arg(long, value_name = "TABELLE")]
        tabelle: Vec<String>,
        /// Bericht in eine neue Datei schreiben statt auf den Bildschirm
        #[arg(long)]
        nach: Option<PathBuf>,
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

/// Access keeps this file next to a database that is open.
fn open_elsewhere(path: &Path) -> bool {
    ["ldb", "laccdb"]
        .iter()
        .any(|ext| path.with_extension(ext).exists())
}

fn open_access(path: &Path) -> Result<AccessDb> {
    if open_elsewhere(path) {
        eprintln!(
            "Hinweis: Die Datenbank ist anscheinend noch geöffnet. Bitte das andere Programm \
             schließen oder eine Kopie verwenden, sonst kann der Bericht unvollständig sein."
        );
    }
    match AccessDb::open(path, None) {
        Err(AccessError::PasswordRequired) => {
            let pw = match std::env::var("OPENPRAX_ACCESS_PASSWORD") {
                Ok(pw) => pw,
                Err(_) => rpassword::prompt_password("Kennwort der Access-Datei: ")
                    .context("Kennwort konnte nicht gelesen werden")?,
            };
            Ok(AccessDb::open(path, Some(&pw))?)
        }
        other => Ok(other?),
    }
}

fn access_structure(path: &Path, codes: &[String], tables: &[String]) -> Result<String> {
    let mut db = open_access(path)?;
    let mut out = db.structure()?.to_string();
    if codes.is_empty() && tables.is_empty() {
        return Ok(out);
    }
    writeln!(
        out,
        "\n## Werte\n\n**Dieser Abschnitt enthält Inhalte der ausdrücklich genannten Spalten und \
         Tabellen. Vor der Weitergabe prüfen, dass darin keine Personen vorkommen.**"
    )?;
    for name in codes {
        let (table, column) = name
            .rsplit_once('.')
            .with_context(|| format!("„{name}“: erwartet wird TABELLE.SPALTE"))?;
        writeln!(out, "\n### {name}\n")?;
        match db.code_values(table, column) {
            Ok(v) => {
                for (value, n) in &v.values {
                    let value = if value.is_empty() { "(leer)" } else { value };
                    writeln!(out, "- {value}: {n}")?;
                }
                if v.hidden > 0 {
                    writeln!(
                        out,
                        "- {} seltene Werte (weniger als {}-mal) werden nicht angezeigt",
                        v.hidden,
                        openprax_app::access_db::MIN_OCCURRENCES
                    )?;
                }
            }
            Err(e @ AccessError::Refused(_)) => writeln!(out, "{e}")?,
            Err(e) => return Err(e.into()),
        }
    }
    for name in tables {
        writeln!(out, "\n### Tabelle {name}\n")?;
        match db.small_table(name) {
            Ok(t) => {
                writeln!(out, "| {} |", t.columns.join(" | "))?;
                writeln!(out, "|{}", " --- |".repeat(t.columns.len()))?;
                for row in &t.rows {
                    let cells: Vec<String> = row
                        .iter()
                        .map(|c| c.to_text().replace('|', "\\|"))
                        .collect();
                    writeln!(out, "| {} |", cells.join(" | "))?;
                }
            }
            Err(e @ AccessError::Refused(_)) => writeln!(out, "{e}")?,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(out)
}

fn run(cli: Cli) -> Result<ExitCode> {
    let dir = DataDir::new(&cli.dir);
    // Log into the practice's own logs/ folder once it exists.
    let _log = if dir.logs().is_dir() {
        Some(openprax_app::logging::init_file_logging(&dir.logs())?)
    } else {
        None
    };
    match cli.cmd {
        Cmd::Init {
            praxis,
            inhaber,
            login,
        } => init(&dir, praxis, inhaber, login),
        Cmd::Verify {
            login,
            recovery,
            expect_head,
            sicherungen,
        } => verify(&dir, login, recovery, expect_head, sicherungen),
        Cmd::Backup { login, ziel } => backup_cmd(&dir, &login, ziel),
        Cmd::Restore {
            datei,
            nach,
            login,
            recovery,
        } => restore_cmd(&datei, &nach, login, recovery),
        Cmd::RestoreTest { login, datei } => restore_test(&dir, &login, datei),
        Cmd::AccessStruktur {
            datei,
            werte,
            tabelle,
            nach,
        } => {
            let report = access_structure(&datei, &werte, &tabelle)?;
            match nach {
                Some(path) => {
                    // Never over an existing file: it could be the database.
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)
                        .and_then(|mut f| f.write_all(report.as_bytes()))
                        .with_context(|| format!("{} nicht geschrieben", path.display()))?;
                    println!("Bericht geschrieben: {}", path.display());
                }
                None => print!("{report}"),
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Migrate { login, dry_run } => migrate(&dir, &login, dry_run),
        Cmd::UserAdd {
            login,
            neu,
            name,
            rolle,
        } => user_add(&dir, &login, &neu, &name, rolle),
    }
}

fn init(dir: &DataDir, praxis: String, inhaber: String, login: String) -> Result<ExitCode> {
    let pw = password("Neues Passwort: ")?;
    if std::env::var("OPENPRAX_PASSWORD").is_err() && pw != password("Passwort wiederholen: ")? {
        bail!("Die Passwörter stimmen nicht überein");
    }
    let req = SetupRequest {
        practice: PracticeInfo {
            name: praxis,
            owner: inhaber.clone(),
            ..PracticeInfo::default()
        },
        owner_login: login,
        owner_name: inhaber,
        owner_password: pw,
    };
    let (_session, rk) = setup_practice(dir, &req, KdfParams::default())?;
    println!("Praxis angelegt in {}", dir.root().display());
    println!();
    println!(
        "NOTFALLSCHLÜSSEL — jetzt ausdrucken oder abschreiben und im Praxistresor aufbewahren:"
    );
    println!();
    println!("    {}", rk.display_grouped());
    println!();
    println!("Ohne Passwort und ohne diesen Schlüssel sind die Daten unwiederbringlich verloren.");
    Ok(ExitCode::SUCCESS)
}

fn verify(
    dir: &DataDir,
    login: Option<String>,
    recovery: bool,
    expect_head: Option<String>,
    sicherungen: Option<PathBuf>,
) -> Result<ExitCode> {
    let sicherungen = sicherungen.unwrap_or_else(|| dir.backups());
    let expected = expect_head
        .map(|h| -> Result<[u8; 32]> {
            let bytes = hex::decode(h.trim()).context("Kettenkopf ist kein Hex")?;
            bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("Kettenkopf muss 32 Bytes haben"))
        })
        .transpose()?;
    let (report, integrity, anchors) = if recovery {
        let key = recovery_unlock(dir)?;
        let store = Store::open(dir, &key)?;
        (
            store.verify_chain(expected)?,
            store.integrity_check()?,
            store.check_anchors(&sicherungen)?,
        )
    } else {
        let login = login.context("--login oder --recovery angeben")?;
        let session = Session::unlock(dir, &login, &password("Passwort: ")?)?;
        let (report, integrity) = session.verify(expected)?;
        (report, integrity, session.check_anchors(&sicherungen)?)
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
    println!(
        "Sicherungen:       {} passend, {} nicht lesbar",
        anchors.matching,
        anchors.unreadable.len()
    );
    print_mismatched(&anchors.mismatched);
    if report.is_ok() && integrity.is_empty() && anchors.is_ok() {
        println!("Prüfung bestanden.");
        Ok(ExitCode::SUCCESS)
    } else {
        println!("Prüfung FEHLGESCHLAGEN.");
        Ok(ExitCode::from(2))
    }
}

fn print_mismatched(paths: &[PathBuf]) {
    for p in paths {
        println!(
            "ABWEICHUNG: Der Kettenkopf der Sicherung {} ist nicht im Protokoll.",
            p.display()
        );
    }
    if !paths.is_empty() {
        println!(
            "Das ist normal, wenn die Praxis aus einer noch älteren Sicherung \
             wiederhergestellt wurde. Sonst wurde das Protokoll verändert. Diese \
             Sicherungen aufbewahren; openPrax löscht sie nicht."
        );
    }
}

fn user_add(
    dir: &DataDir,
    login: &str,
    new_login: &str,
    name: &str,
    role: openprax_domain::Role,
) -> Result<ExitCode> {
    let own = password("Ihr Passwort: ")?;
    let mut session = Session::unlock(dir, login, &own)?;
    let new_password = if let Ok(pw) = std::env::var("OPENPRAX_NEW_PASSWORD") {
        pw
    } else {
        let pw = rpassword::prompt_password("Passwort des neuen Benutzers: ")?;
        if pw != rpassword::prompt_password("Wiederholen: ")? {
            bail!("Die Passwörter stimmen nicht überein");
        }
        pw
    };
    let user = session.with_password(&own, |s| {
        s.create_user(new_login, name, role, &new_password)
    })?;
    println!("Benutzer „{}“ ({}) angelegt.", user.display_name, user.role);
    Ok(ExitCode::SUCCESS)
}

fn backup_cmd(dir: &DataDir, login: &str, ziel: Option<PathBuf>) -> Result<ExitCode> {
    let mut session = Session::unlock(dir, login, &password("Passwort: ")?)?;
    let target = ziel.unwrap_or_else(|| dir.backups());
    let report = session.backup(&target)?;
    println!("Sicherung geschrieben: {}", report.path.display());
    println!(
        "Anhänge: {} gesamt, {} neu kopiert",
        report.blobs_total, report.blobs_copied
    );
    if let Some(h) = report.chain_head {
        println!("Kettenkopf: {} (getrennt aufbewahren)", hex::encode(h));
    }
    for p in &report.removed {
        println!("Alte Sicherung entfernt: {}", p.display());
    }
    print_mismatched(&report.mismatched);
    if report.is_ok() {
        println!("Sicherung geprüft: in Ordnung.");
        Ok(ExitCode::SUCCESS)
    } else {
        for p in &report.problems {
            println!("FEHLER: {p}");
        }
        println!("Die Sicherung ist FEHLERHAFT. Alte Sicherungen wurden nicht entfernt.");
        Ok(ExitCode::from(2))
    }
}

fn restore_cmd(
    datei: &Path,
    nach: &Path,
    login: Option<String>,
    recovery: bool,
) -> Result<ExitCode> {
    let target = DataDir::new(nach);
    let (store, problems) = if recovery {
        let rk = RecoveryKey::parse(&rpassword::prompt_password("Notfallschlüssel: ")?)?;
        backup::restore(datei, Unlock::Recovery(&rk), &target)?
    } else {
        let login = login.context("--login oder --recovery angeben")?;
        let pw = password("Passwort: ")?;
        backup::restore(
            datei,
            Unlock::Password {
                login: &login,
                password: &pw,
            },
            &target,
        )?
    };
    let billing = store.last_invoice_day()?.is_some();
    drop(store);
    println!("Wiederhergestellt nach {}", nach.display());
    if billing {
        println!(
            "Achtung: Rechnungen, die nach dieser Sicherung verschickt wurden, fehlen jetzt. Damit \
             ihre Nummern nicht noch einmal vergeben werden, setzen Sie die nächste Nummer unter \
             „Rechnungen“, „Angaben“ höher."
        );
    }
    Ok(report_problems(
        &problems,
        "Wiederherstellung geprüft: in Ordnung.",
    ))
}

fn restore_test(dir: &DataDir, login: &str, datei: Option<PathBuf>) -> Result<ExitCode> {
    let mut session = Session::unlock(dir, login, &password("Passwort: ")?)?;
    let file = match datei {
        Some(f) => f,
        None => backup::list_backups(&dir.backups())?
            .into_iter()
            .next()
            .map(|(_, p)| p)
            .context("Keine Sicherung gefunden")?,
    };
    println!("Teste {}", file.display());
    let problems = session.test_restore(&file)?;
    Ok(report_problems(
        &problems,
        "Wiederherstellungstest bestanden.",
    ))
}

fn migrate(dir: &DataDir, login: &str, dry_run: bool) -> Result<ExitCode> {
    let (_, key) = openprax_store::users::unlock(dir, login, &password("Passwort: ")?)?;
    let pending = Store::pending_migrations(dir, &key)?;
    if pending.is_empty() {
        println!(
            "Schema ist aktuell (Version {}).",
            openprax_store::SCHEMA_VERSION
        );
    } else if dry_run {
        println!("Ausstehende Migrationen: {pending:?}");
    } else {
        Store::open(dir, &key)?;
        println!("Migrationen {pending:?} ausgeführt; Sicherung liegt in backups/.");
    }
    Ok(ExitCode::SUCCESS)
}

fn report_problems(problems: &[String], ok: &str) -> ExitCode {
    if problems.is_empty() {
        println!("{ok}");
        return ExitCode::SUCCESS;
    }
    for p in problems {
        println!("FEHLER: {p}");
    }
    ExitCode::from(2)
}

fn recovery_unlock(dir: &DataDir) -> Result<MasterKey> {
    let input = rpassword::prompt_password("Notfallschlüssel: ")?;
    let rk = RecoveryKey::parse(&input)?;
    Ok(openprax_store::keyslots::KeySlots::load(&dir.keyslots())?.unlock_recovery(&rk)?)
}
