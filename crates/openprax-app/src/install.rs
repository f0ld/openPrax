//! Putting a new version in place of the running one (ADR-015).
//!
//! What is installed is decided by the signed notice alone ([`Release`]): the
//! name of the file and its hash. This module finds out how openPrax was
//! installed, checks the download while writing it, and swaps the program.
//! Going online is up to the desktop app.

use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};
use tempfile::TempPath;

use crate::update::{Release, ReleaseFile};

/// Where the files of a version are published.
const DOWNLOADS: &str = "https://github.com/f0ld/openPrax/releases/download";
/// No package is anywhere near this.
const LIMIT: u64 = 500 * 1024 * 1024;
/// Begins the name of every download.
const PREFIX: &str = ".openprax-neu-";

/// How this copy of openPrax got onto the computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installation {
    /// One file, wherever the user has put it.
    AppImage(PathBuf),
    /// The Windows installer, into this folder.
    Msi(PathBuf),
    /// The package of Debian, Ubuntu and Linux Mint.
    Deb,
    /// The disk image of macOS.
    Dmg,
}

impl Installation {
    /// `None` for everything openPrax cannot replace: an unpacked archive, a
    /// Flatpak, a copy built from source.
    #[must_use]
    pub fn detect() -> Option<Self> {
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        let exe = std::env::current_exe().ok()?;
        Self::from_place(&exe, var("APPIMAGE"), var("APPDIR"), var("ProgramFiles"))
    }

    fn from_place(
        exe: &Path,
        appimage: Option<PathBuf>,
        appdir: Option<PathBuf>,
        program_files: Option<PathBuf>,
    ) -> Option<Self> {
        // Programs started from another AppImage inherit its variables, so
        // the running program has to lie in the mounted image.
        if let (Some(file), Some(dir)) = (appimage, appdir)
            && exe.starts_with(&dir)
            && file.is_file()
        {
            return Some(Self::AppImage(file));
        }
        let folder = exe.parent()?;
        if cfg!(windows) {
            // The unpacked ZIP can lie anywhere, the installer needs an
            // administrator and proposes this folder.
            return program_files
                .filter(|p| exe.starts_with(p))
                .map(|_| Self::Msi(folder.to_owned()));
        }
        if cfg!(target_os = "macos") {
            return folder
                .ends_with("openPrax.app/Contents/MacOS")
                .then_some(Self::Dmg);
        }
        (exe == Path::new("/usr/bin/openprax")
            && Path::new("/var/lib/dpkg/info/openprax.list").exists())
        .then_some(Self::Deb)
    }

    /// Whether a new version can be put in place, with downloads in this
    /// folder. The command for the Windows installer cannot name every path.
    #[must_use]
    pub fn can_be_replaced(&self, downloads: &Path) -> bool {
        match self {
            Self::Msi(folder) => [folder, downloads]
                .iter()
                .all(|p| p.to_str().is_some_and(|p| !p.contains(['"', '%']))),
            _ => true,
        }
    }

    /// Whether openPrax can swap the program and start it again by itself.
    /// Otherwise the system opens the package.
    #[must_use]
    pub const fn restarts(&self) -> bool {
        matches!(self, Self::AppImage(_) | Self::Msi(_))
    }

    /// The end of the name of its package.
    fn suffix(&self) -> String {
        let arch = std::env::consts::ARCH;
        match self {
            Self::AppImage(_) => format!("-linux-{arch}.AppImage"),
            Self::Msi(_) => format!("-windows-{arch}.msi"),
            Self::Deb if arch == "aarch64" => "_arm64.deb".into(),
            Self::Deb => "_amd64.deb".into(),
            Self::Dmg => "-macos-universal.dmg".into(),
        }
    }
}

/// The package of a release that fits an installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub url: String,
    name: String,
    sha256: String,
}

impl Package {
    /// `None` if this release has none.
    #[must_use]
    pub fn of(release: &Release, installation: &Installation) -> Option<Self> {
        let suffix = installation.suffix();
        let ReleaseFile { name, sha256 } =
            release.files.iter().find(|f| f.name.ends_with(&suffix))?;
        // Signed, but it becomes part of a path and an address.
        let plain = |c: char| c.is_ascii_alphanumeric() || "._-+~".contains(c);
        (name.chars().all(plain) && !name.starts_with('.')).then(|| Self {
            url: format!("{DOWNLOADS}/v{}/{name}", release.version),
            name: name.clone(),
            sha256: sha256.clone(),
        })
    }

    /// Writes `source` to a new file and compares it with the signed hash.
    /// `progress` gets the number of bytes so far and says whether to go on.
    ///
    /// For an `AppImage` the file is next to it, otherwise in `downloads`:
    /// only there can it take its place in one step, and that it can be
    /// written there shows early that the user may replace it. It is deleted
    /// if anything is wrong, and with the [`Ready`] if that is not used.
    pub fn receive(
        &self,
        source: &mut dyn Read,
        installation: &Installation,
        downloads: &Path,
        progress: &mut dyn FnMut(u64) -> bool,
    ) -> Result<Ready, InstallError> {
        let folder = match installation {
            Installation::AppImage(file) => file.parent().unwrap_or(Path::new("/")),
            _ => downloads,
        };
        let refused = |e: std::io::Error| match e.kind() {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                InstallError::NotAllowed(folder.to_owned())
            }
            _ => InstallError::Io(e),
        };
        fs::create_dir_all(folder).map_err(refused)?;
        let mut file = tempfile::Builder::new()
            .prefix(PREFIX)
            .suffix(&format!("-{}", self.name))
            .tempfile_in(folder)
            .map_err(refused)?;
        let mut hash = Sha256::new();
        let mut block = vec![0; 1 << 16];
        let mut received = 0;
        loop {
            let n = source.read(&mut block).map_err(InstallError::Download)?;
            if n == 0 {
                break;
            }
            received += n as u64;
            if received > LIMIT {
                return Err(InstallError::NotGenuine);
            }
            hash.update(&block[..n]);
            file.write_all(&block[..n]).map_err(InstallError::Io)?;
            if !progress(received) {
                return Err(InstallError::Cancelled);
            }
        }
        if !hex::encode(hash.finalize()).eq_ignore_ascii_case(&self.sha256) {
            return Err(InstallError::NotGenuine);
        }
        file.as_file().sync_all().map_err(InstallError::Io)?;
        Ok(Ready {
            installation: installation.clone(),
            file: file.into_temp_path(),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("Das Herunterladen wurde abgebrochen.")]
    Cancelled,
    #[error("Das Herunterladen ist fehlgeschlagen: {0}")]
    Download(std::io::Error),
    #[error(
        "Die geladene Datei ist beschädigt oder nicht echt. Sie wurde gelöscht. Bitte später \
         erneut versuchen."
    )]
    NotGenuine,
    #[error("openPrax darf im Ordner „{0}“ nichts ändern. Bitte die Download-Seite verwenden.")]
    NotAllowed(PathBuf),
    #[error("Die neue Version konnte nicht gespeichert werden: {0}")]
    Io(std::io::Error),
}

/// A checked package, waiting until openPrax has closed the practice.
#[derive(Debug)]
pub struct Ready {
    installation: Installation,
    file: TempPath,
}

impl Ready {
    /// Swaps the program and starts the new one, or lets the installer do
    /// both. To be called after the practice is closed.
    pub fn apply(self) -> std::io::Result<()> {
        match &self.installation {
            Installation::AppImage(running) => {
                let replaced = replace(running, &self.file);
                // If that failed, the old version says so.
                start(running)?;
                replaced
            }
            Installation::Msi(folder) => {
                let msi = self.file.keep().map_err(|e| e.error)?;
                let mut c = Command::new("cmd");
                hidden(
                    &mut c,
                    &installer_command(Path::new("msiexec"), &msi, folder),
                );
                c.spawn().map(drop)
            }
            Installation::Deb | Installation::Dmg => Ok(()),
        }
    }

    /// The package, for the system to open. It stays until [`clean_up`].
    pub fn keep(self) -> std::io::Result<PathBuf> {
        self.file.keep().map_err(|e| e.error)
    }
}

/// Starts an `AppImage` from inside another one.
fn start(appimage: &Path) -> std::io::Result<()> {
    let mut new = Command::new(appimage);
    // These belong to the image that is running now.
    for name in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
        new.env_remove(name);
    }
    new.spawn().map(drop)
}

/// Removes what earlier downloads have left: the installer after it has done
/// its work, or a file whose download was cut off by a power failure.
pub fn clean_up(installation: &Installation, downloads: &Path) {
    let _ = fs::remove_dir_all(downloads);
    let Installation::AppImage(file) = installation else {
        return;
    };
    let entries = file.parent().and_then(|p| fs::read_dir(p).ok());
    for entry in entries.into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PREFIX) && name.ends_with(".AppImage") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// The new file takes the place of the old one in one step. The running
/// program keeps the old one open until it ends.
fn replace(running: &Path, new: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(running)?.permissions().mode() | 0o700;
        fs::set_permissions(new, fs::Permissions::from_mode(mode))?;
    }
    fs::rename(new, running)
}

/// Installs with a progress window, into the same folder as before, then
/// starts openPrax again, also if the user has refused: then it is still the
/// old one.
fn installer_command(installer: &Path, msi: &Path, folder: &Path) -> OsString {
    let mut c = OsString::from("/S /C \"start \"\" /wait \"");
    c.push(installer);
    c.push("\" /i \"");
    c.push(msi);
    c.push("\" /passive /norestart INSTALLFOLDER=\"");
    c.push(folder);
    c.push("\" & start \"\" \"");
    c.push(folder.join("openprax.exe"));
    c.push("\"\"");
    c
}

#[cfg(windows)]
fn hidden(command: &mut Command, arguments: &std::ffi::OsStr) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.raw_arg(arguments).creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hidden(command: &mut Command, arguments: &std::ffi::OsStr) {
    command.arg(arguments);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(files: &[(&str, &str)]) -> Release {
        let files: Vec<_> = files
            .iter()
            .map(|(name, content)| {
                let sha256 = hex::encode(Sha256::digest(content));
                serde_json::json!({"name": name, "sha256": sha256})
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "format": 1, "version": "0.2.0-beta.1", "date": "2027-05-02", "files": files
        }))
        .unwrap()
    }

    fn image(path: &Path) -> Installation {
        Installation::AppImage(path.to_owned())
    }

    #[test]
    fn an_appimage_is_told_from_a_program_started_by_one() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("openPrax.AppImage");
        fs::write(&file, "").unwrap();
        let mount = dir.path().join("mount");
        let exe = mount.join("usr/bin/openprax");
        let from = |exe: &Path, file: &Path| {
            Installation::from_place(exe, Some(file.to_owned()), Some(mount.clone()), None)
        };
        assert_eq!(from(&exe, &file), Some(image(&file)));
        // Started from the terminal of another AppImage.
        assert_eq!(from(Path::new("/opt/openprax/openprax"), &file), None);
        assert_eq!(from(&exe, &dir.path().join("weg.AppImage")), None);
        // An unpacked archive or a copy from source.
        let exe = dir.path().join("openprax");
        assert_eq!(Installation::from_place(&exe, None, None, None), None);
    }

    #[test]
    fn the_right_package_is_chosen() {
        let arch = std::env::consts::ARCH;
        let name = format!("openprax-v0.2.0-beta.1-linux-{arch}.AppImage");
        let r = release(&[
            ("openprax-v0.2.0-beta.1-windows-x86_64.msi", "a"),
            ("openprax-v0.2.0-beta.1-linux-other.AppImage", "b"),
            (&name, "c"),
        ]);
        let here = image(Path::new("/home/x/openPrax.AppImage"));
        let p = Package::of(&r, &here).unwrap();
        assert_eq!(
            p.url,
            format!("https://github.com/f0ld/openPrax/releases/download/v0.2.0-beta.1/{name}")
        );
        assert_eq!(Package::of(&r, &Installation::Dmg), None);
        // Never outside the folder, whatever the notice says.
        for name in [
            "../x-macos-universal.dmg",
            "a/b-macos-universal.dmg",
            ".x-macos-universal.dmg",
        ] {
            assert_eq!(
                Package::of(&release(&[(name, "")]), &Installation::Dmg),
                None
            );
        }
    }

    #[test]
    fn only_the_signed_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("update");
        let left = || fs::read_dir(&downloads).unwrap().count();
        let r = release(&[("openprax-macos-universal.dmg", "neu")]);
        let p = Package::of(&r, &Installation::Dmg).unwrap();
        let receive = |content: &str, go_on: bool| {
            let mut source = content.as_bytes();
            p.receive(&mut source, &Installation::Dmg, &downloads, &mut |_| go_on)
        };

        let ready = receive("neu", true).unwrap();
        assert_eq!(left(), 1);
        drop(ready);
        assert_eq!(left(), 0, "not used");
        for (content, go_on) in [
            ("Neu", true),
            ("neu und mehr", true),
            ("", true),
            ("neu", false),
        ] {
            assert!(receive(content, go_on).is_err());
            assert_eq!(left(), 0, "nothing is left of {content:?}");
        }

        let kept = receive("neu", true).unwrap().keep().unwrap();
        assert_eq!(fs::read(&kept).unwrap(), b"neu");
        assert!(
            kept.to_str()
                .unwrap()
                .ends_with("-openprax-macos-universal.dmg")
        );
        clean_up(&Installation::Dmg, &downloads);
        assert!(!downloads.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_without_permission_is_named() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("opt");
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        if fs::write(folder.join("x"), "").is_ok() {
            return; // root may write anywhere
        }
        let here = image(&folder.join("openPrax.AppImage"));
        let name = format!("x-linux-{}.AppImage", std::env::consts::ARCH);
        let p = Package::of(&release(&[(&name, "neu")]), &here).unwrap();
        let e = p
            .receive(&mut "neu".as_bytes(), &here, dir.path(), &mut |_| true)
            .unwrap_err();
        assert!(matches!(e, InstallError::NotAllowed(f) if f == folder));
    }

    #[test]
    fn only_own_left_overs_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let running = dir.path().join("openPrax.AppImage");
        let downloads = dir.path().join("update");
        fs::create_dir(&downloads).unwrap();
        let names = [
            "openPrax.AppImage",
            ".openprax-neu-x1-openprax-v1-linux-x86_64.AppImage",
            "brief.neu",
        ];
        for name in names {
            fs::write(dir.path().join(name), "").unwrap();
        }
        clean_up(&image(&running), &downloads);
        assert!(!downloads.exists());
        assert_eq!(
            names.map(|n| dir.path().join(n).exists()),
            [true, false, true]
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_appimage_is_replaced_and_started() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let running = dir.path().join("openPrax.AppImage");
        fs::write(&running, "alt").unwrap();
        fs::set_permissions(&running, fs::Permissions::from_mode(0o755)).unwrap();
        let proof = dir.path().join("gestartet");
        let script = format!("#!/bin/sh\necho \"$APPIMAGE\" > '{}'\n", proof.display());
        let name = format!("x-linux-{}.AppImage", std::env::consts::ARCH);
        let here = image(&running);
        let p = Package::of(&release(&[(&name, &script)]), &here).unwrap();
        let ready = p
            .receive(&mut script.as_bytes(), &here, dir.path(), &mut |_| true)
            .unwrap();
        assert_eq!(fs::read(&running).unwrap(), b"alt", "not yet");
        ready.apply().unwrap();
        assert_eq!(fs::read_to_string(&running).unwrap(), script);
        for _ in 0..200 {
            if fs::read(&proof).is_ok_and(|p| !p.is_empty()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(fs::read_to_string(&proof).unwrap(), "\n");
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["gestartet", "openPrax.AppImage"]);
    }

    #[test]
    fn the_installer_gets_the_folder_and_starts_openprax_again() {
        let msi = Path::new("C:/Users/E & K/openprax.msi");
        let folder = Path::new("D:/Programme/openPrax");
        let c = installer_command(Path::new("msiexec"), msi, folder)
            .into_string()
            .unwrap();
        assert!(c.starts_with(
            "/S /C \"start \"\" /wait \"msiexec\" /i \"C:/Users/E & K/openprax.msi\" /passive"
        ));
        assert!(c.contains(
            " INSTALLFOLDER=\"D:/Programme/openPrax\" & start \"\" \"D:/Programme/openPrax"
        ));
        assert!(c.ends_with("openprax.exe\"\""));
        let here = Installation::Msi(folder.to_owned());
        assert!(here.can_be_replaced(Path::new("C:/Users/E & K")));
        // `cmd` would replace this by the value of a variable.
        assert!(!here.can_be_replaced(Path::new("C:/Users/%TEMP%")));
    }

    /// The real `cmd` with a program that writes down its arguments, once as
    /// the installer and once as openPrax. No batch file: `start` opens it in
    /// a window that stays.
    #[cfg(windows)]
    #[test]
    fn cmd_understands_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("arguments.rs");
        let program = dir.path().join("arguments.exe");
        fs::write(
            &source,
            r#"fn main() {
                let a: Vec<String> = std::env::args().skip(1).collect();
                let me = std::env::current_exe().unwrap();
                std::fs::write(me.with_extension("tmp"), a.join("|")).unwrap();
                std::fs::rename(me.with_extension("tmp"), me.with_extension("txt")).unwrap();
            }"#,
        )
        .unwrap();
        let built = Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&program)
            .status()
            .unwrap();
        assert!(built.success());
        let folder = dir.path().join("E & K (neu)");
        fs::create_dir(&folder).unwrap();
        let openprax = folder.join("openprax.exe");
        let installer = dir.path().join("install & more.exe");
        fs::copy(&program, &openprax).unwrap();
        fs::copy(&program, &installer).unwrap();
        let msi = folder.join("openprax.msi");

        let mut c = Command::new("cmd");
        hidden(&mut c, &installer_command(&installer, &msi, &folder));
        let mut running = c.spawn().unwrap();
        let written = |by: &Path| {
            (0..600).find_map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                fs::read_to_string(by.with_extension("txt")).ok()
            })
        };
        assert_eq!(
            written(&installer).expect("the installer was not started"),
            format!(
                "/i|{}|/passive|/norestart|INSTALLFOLDER={}",
                msi.display(),
                folder.display()
            )
        );
        assert_eq!(written(&openprax).expect("openPrax was not started"), "");
        assert!(running.wait().unwrap().success());
    }
}
