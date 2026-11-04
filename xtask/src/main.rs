//! Developer tasks: `cargo xtask <task>`.

use anyhow::{Result, bail};

fn main() -> Result<()> {
    let task = std::env::args().nth(1);
    match task.as_deref() {
        None | Some("help") => {
            println!(
                "Aufgaben:\n  fake-data   synthetische Testdaten erzeugen (P0-04, noch nicht implementiert)"
            );
            Ok(())
        }
        Some(other) => bail!("unbekannte Aufgabe: {other}"),
    }
}
