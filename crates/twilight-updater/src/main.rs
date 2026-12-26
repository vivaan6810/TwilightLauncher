#![cfg_attr(windows, windows_subsystem = "windows")]

mod nsis;
#[path = "../../twilight-core/src/update_download.rs"]
mod transfer;

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tempfile::NamedTempFile;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const PORTABLE: &str = "TwilightLauncher-portable-x64.exe";
const REPO: &str = "vivaan6810/TwilightLauncher";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
    size: u64,
}

#[cfg(windows)]
fn dialog(text: &str, confirm: bool) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let text: Vec<_> = text.encode_utf16().chain([0]).collect();
    let flags = if confirm {
        MB_OKCANCEL | MB_ICONINFORMATION
    } else {
        MB_OK | MB_ICONERROR
    };
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            windows_sys::w!("Twilight Updater"),
            flags,
        ) == IDOK
    }
}

#[cfg(not(windows))]
fn dialog(text: &str, _: bool) -> bool {
    eprintln!("{text}");
    false
}

fn supported(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    name.eq_ignore_ascii_case(PORTABLE) || nsis::installed(path)
}

fn manual_target() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let mut choices = vec![
        exe.with_file_name(PORTABLE),
        exe.with_file_name("twilight-launcher.exe"),
    ];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        choices.push(PathBuf::from(local).join("TwilightLauncher/twilight-launcher.exe"));
    }
    choices.into_iter().find(|p| p.is_file() && supported(p))
        .context("Close Twilight and run TwilightUpdater.exe beside the portable launcher or its installed EXE. MSI copies use Windows Installer.")
}

fn hash(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

fn restore(mut backup: tempfile::TempPath, target: &Path) -> Result<()> {
    // persist replaces the destination with MoveFileExW on Windows. A process
    // or virus scanner may briefly keep the failed executable locked.
    for attempt in 0..=30 {
        match backup.persist(target) {
            Ok(()) => return Ok(()),
            Err(err) => {
                backup = err.path;
                if attempt == 30
                    || !cfg!(windows)
                    || !matches!(err.error.raw_os_error(), Some(5 | 32 | 33))
                {
                    backup.disable_cleanup(true);
                    return Err(err.error).with_context(|| {
                        format!("Restore the previous launcher from {}", backup.display())
                    });
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    unreachable!()
}

// Never remove the original before both the backup and the replacement are complete.
fn install(
    target: &Path,
    staged: NamedTempFile,
    digest: &str,
    mut start: impl FnMut(&Path) -> Result<()>,
) -> Result<()> {
    let parent = target.parent().context("Missing installation folder")?;
    let mut backup = NamedTempFile::new_in(parent)?;
    io::copy(&mut File::open(target)?, &mut backup)?;
    backup.as_file().sync_all()?;
    let backup = backup.into_temp_path();
    let staged = staged.into_temp_path();
    ensure!(
        hash(&staged)?.eq_ignore_ascii_case(digest),
        "Launcher checksum changed"
    );
    staged.persist(target)?;
    if let Err(err) = start(target) {
        restore(backup, target)?;
        start(target).context("Restored the previous executable but could not restart it")?;
        bail!("Twilight could not start. Restored the previous executable. {err}");
    }
    Ok(())
}

fn restart(path: &Path) -> Result<()> {
    let mut child = Command::new(path)
        .current_dir(path.parent().context("Missing installation folder")?)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(status) = child.try_wait()? {
            bail!("Launcher exited during startup ({status})");
        }
    }
    Ok(())
}

fn send(line: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "{line}")?;
    out.flush()
}

async fn run(auto: bool) -> Result<()> {
    let path = if auto {
        PathBuf::from(
            std::env::args_os()
                .nth(2)
                .context("Missing launcher path")?,
        )
    } else {
        manual_target()?
    };
    ensure!(
        path.is_absolute() && supported(&path) && path.symlink_metadata()?.is_file(),
        "Unsupported launcher path"
    );
    let target = path.canonicalize()?;
    ensure!(supported(&target), "Unexpected launcher path");
    let root = directories::ProjectDirs::from("io", "vivo6810", "TwilightLauncher")
        .context("Missing application data folder")?
        .data_dir()
        .to_owned();
    let dir = root.join("updates").join(VERSION);
    fs::create_dir_all(&dir)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("updates/replacement.lock"))?;
    lock.try_lock().context("An update is already running")?;
    let launcher = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("launcher.lock"))?;
    if !auto {
        launcher
            .try_lock()
            .context("Close Twilight before running the updater")?;
        if !dialog(&format!("Download Twilight {VERSION} from GitHub and replace {}? Twilight will reopen automatically.", path.display()), true) { return Ok(()); }
    }
    let original = hash(&target)?;
    let folder = target.parent().context("Missing installation folder")?;
    let mut staged = NamedTempFile::new_in(folder)
        .context("Cannot write to the installation folder")?;
    let http = reqwest::Client::builder()
        .user_agent("TwilightUpdater")
        .build()?;
    let release: Release = http
        .get(format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    ensure!(
        release.tag_name == format!("v{VERSION}"),
        "Release changed. Download the latest TwilightUpdater.exe."
    );
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == PORTABLE)
        .context("Missing portable launcher")?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .context("Missing launcher checksum")?;
    let url = format!("https://github.com/{REPO}/releases/download/v{VERSION}/{PORTABLE}");
    let mut input = tokio::io::BufReader::new(tokio::io::stdin());
    use tokio::io::AsyncBufReadExt;
    let mut line = String::new();
    let download = transfer::download(&http, &url, asset.size, digest, &mut staged, |progress| {
        if auto {
            if let Ok(line) = serde_json::to_string(&progress) { let _ = send(&line); }
        }
    });
    tokio::select! {
        result = download => result.map_err(anyhow::Error::msg)?,
        _ = input.read_line(&mut line), if auto => return Ok(()),
    }
    staged.as_file().sync_all()?;
    let failure = dir.join("replacement-failed");
    if auto {
        send("ready")?;
        input.read_line(&mut line).await?;
        if line.trim() != "install" {
            return Ok(());
        }
        fs::write(&failure, "Replacement did not complete")?;
        for attempt in 0..300 {
            match launcher.try_lock() {
                Ok(()) => break,
                Err(fs::TryLockError::WouldBlock) if attempt < 299 => (),
                Err(err) => bail!("Twilight did not release its data directory. {err}"),
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // The launcher lock may be released slightly before Windows unmaps the EXE.
        std::thread::sleep(Duration::from_millis(400));
    }
    ensure!(
        hash(&target)? == original,
        "Launcher changed while downloading"
    );
    let mut guard = Some(launcher);
    install(&target, staged, digest, |path| {
        drop(guard.take());
        restart(path)
    })?;
    let _ = fs::remove_file(failure);
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let auto = std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--handoff"));
    if let Err(err) = run(auto).await {
        if !auto || send(&format!("error {err:#}")).is_err() {
            dialog(&format!("Twilight update failed. {err:#}"), false);
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The test binary doubles as a portable launcher. A trailing byte distinguishes
    // the failing candidate from the original without requiring a second build.
    #[test]
    fn fake_launcher() -> Result<()> {
        if std::env::var_os("TWILIGHT_TEST_CHILD").is_none() {
            return Ok(());
        }
        let candidate = fs::read(std::env::current_exe()?)?.ends_with(b"failed candidate");
        let mut log = File::options().create(true).append(true).open("starts")?;
        writeln!(log, "{}", if candidate { "new" } else { "old" })?;
        ensure!(!candidate, "simulated startup failure");
        Ok(())
    }

    #[test]
    fn failed_process_restarts_restored_launcher() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join(PORTABLE);
        fs::copy(std::env::current_exe()?, &target)?;
        let original = hash(&target)?;
        let mut staged = NamedTempFile::new_in(dir.path())?;
        io::copy(&mut File::open(&target)?, &mut staged)?;
        staged.write_all(b"failed candidate")?;
        let digest = hash(staged.path())?;
        let result = install(&target, staged, &digest, |exe| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(exe, fs::Permissions::from_mode(0o700))?;
            }
            let output = Command::new(exe)
                .current_dir(dir.path())
                .env("TWILIGHT_TEST_CHILD", "1")
                .args(["--exact", "tests::fake_launcher"])
                .output()?;
            ensure!(output.status.success(), "candidate failed");
            Ok(())
        });
        assert!(result.unwrap_err().to_string().contains("Restored the previous executable"));
        assert_eq!(hash(&target)?, original);
        assert_eq!(fs::read_to_string(dir.path().join("starts"))?, "new\nold\n");
        Ok(())
    }

    #[test]
    fn replacement_and_rollback_preserve_sibling_files() -> Result<()> {
        for fail in [false, true] {
            let dir = tempfile::tempdir()?;
            let target = dir.path().join(PORTABLE);
            fs::write(&target, b"old")?;
            fs::write(dir.path().join("keep"), b"settings")?;
            let mut staged = NamedTempFile::new_in(dir.path())?;
            staged.write_all(b"new")?;
            let checksum = hash(staged.path())?;
            let mut starts = Vec::new();
            let result = install(&target, staged, &checksum, |exe| {
                starts.push(fs::read(exe)?);
                ensure!(!fail || starts.len() > 1, "startup failed");
                Ok(())
            });
            assert_eq!(result.is_err(), fail);
            assert_eq!(starts[0], b"new");
            if fail {
                assert_eq!(starts[1], b"old");
            }
            assert_eq!(fs::read(&target)?, if fail { b"old" } else { b"new" });
            assert_eq!(fs::read(dir.path().join("keep"))?, b"settings");
            assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn rollback_waits_for_windows_to_release_the_failed_executable() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir()?;
        let target = dir.path().join(PORTABLE);
        fs::write(&target, b"failed")?;
        let mut backup = NamedTempFile::new_in(dir.path())?;
        backup.write_all(b"original")?;
        let locked = File::options().read(true).share_mode(1).open(&target)?;
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            drop(locked);
        });
        restore(backup.into_temp_path(), &target)?;
        release.join().unwrap();
        assert_eq!(fs::read(target)?, b"original");
        Ok(())
    }

    #[test]
    fn failed_restore_keeps_backup_and_reports_its_path() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut backup = NamedTempFile::new_in(dir.path())?;
        backup.write_all(b"original")?;
        let path = backup.path().to_owned();
        let error = restore(
            backup.into_temp_path(),
            &dir.path().join("missing/launcher.exe"),
        )
        .unwrap_err();
        assert!(error.to_string().contains(&path.display().to_string()));
        assert_eq!(fs::read(path)?, b"original");
        Ok(())
    }

    #[test]
    fn changed_payload_never_runs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let target = dir.path().join(PORTABLE);
        fs::write(&target, b"original")?;
        let mut staged = NamedTempFile::new_in(dir.path())?;
        let expected = hash(staged.path())?;
        staged.write_all(b"changed")?;
        assert!(install(&target, staged, &expected, |_| panic!("unexpected launch")).is_err());
        assert_eq!(fs::read(target)?, b"original");
        Ok(())
    }

    #[test]
    fn only_known_installations_are_eligible() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let installed = dir.path().join("twilight-launcher.exe");
        assert!(!supported(&installed));
        for name in ["uninstall.exe", "unins000.exe"] {
            let marker = dir.path().join(name);
            fs::write(&marker, [])?;
            assert!(supported(&installed));
            assert_eq!(nsis::uninstaller(&installed).as_ref(), Some(&marker));
            assert!(!supported(&dir.path().join("other.exe")));
            fs::remove_file(marker)?;
        }
        assert!(supported(&dir.path().join(PORTABLE)));
        assert!(!supported(&dir.path().join("other.exe")));
        Ok(())
    }
}
