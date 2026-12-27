//! The notice about a new version: `update.json` (ADR-010, ADR-015).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use openprax_app::update::{RELEASE_KEYS, Release};
use semver::Version;
use sha2::{Digest, Sha256};

/// Ends of the names openPrax looks for. Without one of them, some practices
/// would see the notice but no button.
const EXPECTED: [&str; 7] = [
    "-linux-x86_64.AppImage",
    "-linux-aarch64.AppImage",
    "_amd64.deb",
    "_arm64.deb",
    "-windows-x86_64.msi",
    "-windows-aarch64.msi",
    "-macos-universal.dmg",
];
const SUMS: &str = "SHA256SUMS.txt";

/// The hash of every package, as downloaded and as stated by the build.
pub fn write(
    version: &Version,
    date: jiff::civil::Date,
    packages: &Path,
    summary: &str,
    security: bool,
) -> Result<String> {
    let stated = fs::read_to_string(packages.join(SUMS)).context(SUMS)?;
    let stated: Vec<&str> = stated
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(packages)? {
        let entry = entry?;
        let name = entry.file_name().into_string().ok().context("file name")?;
        if name == SUMS {
            continue;
        }
        let hash = hex::encode(Sha256::digest(fs::read(entry.path())?));
        ensure!(stated.contains(&hash.as_str()), "{name} is not in {SUMS}");
        files.insert(name, hash);
    }
    ensure!(
        files.len() == stated.len(),
        "not every file of {SUMS} is there"
    );
    for end in EXPECTED {
        let found: Vec<_> = files.keys().filter(|n| n.ends_with(end)).collect();
        match found[..] {
            [name] if end.starts_with('_') || name.contains(&format!("v{version}-")) => {}
            [name] => bail!("{name} is not version {version}"),
            _ => bail!("{} packages end with {end}", found.len()),
        }
    }
    let files: Vec<_> = files
        .iter()
        .map(|(name, sha256)| serde_json::json!({ "name": name, "sha256": sha256 }))
        .collect();
    let notice = serde_json::json!({
        "format": 1,
        "version": version,
        "date": date,
        "security": security,
        "summary": summary,
        "files": files,
    });
    Ok(serde_json::to_string_pretty(&notice)? + "\n")
}

pub fn check(file: &Path) -> Result<()> {
    let json = fs::read(file)?;
    let mut signature = file.as_os_str().to_owned();
    signature.push(".minisig");
    let signature = fs::read_to_string(signature)?;
    let release = Release::verify(&json, &signature, RELEASE_KEYS)?;
    println!(
        "Valid: version {} of {}, security: {}\n{}",
        release.version, release.date, release.security, release.summary
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_needs_every_package_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let version = Version::parse("0.2.0-beta.1").unwrap();
        let write = || {
            let date = jiff::civil::date(2027, 5, 2);
            write(&version, date, dir.path(), "Neu.", false)
        };
        let mut sums = Vec::new();
        for end in EXPECTED {
            let name = format!("openprax-v{version}{end}");
            sums.push(format!("{}  {name}", hex::encode(Sha256::digest(end))));
            fs::write(dir.path().join(name), end).unwrap();
        }
        assert!(write().is_err(), "no sums");
        fs::write(dir.path().join(SUMS), sums.join("\n")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&write().unwrap()).unwrap();
        assert_eq!(json["version"], "0.2.0-beta.1");
        assert_eq!(json["files"].as_array().unwrap().len(), EXPECTED.len());

        let one = dir
            .path()
            .join(format!("openprax-v{version}{}", EXPECTED[0]));
        fs::write(&one, "changed").unwrap();
        assert!(write().is_err(), "changed");
        fs::remove_file(&one).unwrap();
        assert!(write().is_err(), "missing");
    }
}
