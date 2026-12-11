//! Twilight owns the profile and UI. The upstream CLI provides the signed
//! release installer, entitlement checks, registry validation and SDK builder.
use crate::{launch, models::Profile, paths::LauncherPaths};
use anyhow::{ensure, Context, Result};
use std::{ffi::OsString, path::PathBuf, process::Stdio, time::Duration};
use tokio::process::Command;

static HELPER_INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn ensure_helper(http: &reqwest::Client, paths: &LauncherPaths, log: &impl Fn(String)) -> Result<()> {
    if std::env::var_os("TWILIGHT_HORIZON_CLI").is_some() {
        return helper(paths).map(|_| ());
    }
    if helper(paths).is_ok() { return Ok(()); }
    let _install = HELPER_INSTALL.lock().await;
    if helper(paths).is_ok() { return Ok(()); }
    log("Downloading the official Horizon helper…".into());
    install_helper(http, paths).await.context("Could not download the official Horizon helper")?;
    helper(paths)?;
    Ok(())
}

fn helper(paths: &LauncherPaths) -> Result<PathBuf> {
    let name = if cfg!(windows) { "horizon-launcher.exe" } else { "horizon-launcher" };
    let explicit = std::env::var_os("TWILIGHT_HORIZON_CLI").map(PathBuf::from);
    let managed = paths.tools_dir().join("horizon").join(name);
    let found = explicit.or_else(|| managed.is_file().then_some(managed)).or_else(|| {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|file| file.is_file())
    }).context("Install the official Horizon launcher and put horizon-launcher on PATH, or set TWILIGHT_HORIZON_CLI to its absolute executable path.")?;
    ensure!(found.is_absolute() && found.is_file(), "Horizon CLI path is unavailable");
    Ok(found)
}

fn command(paths: &LauncherPaths, profile: &Profile) -> Result<Command> {
    ensure!(profile.horizon, "Select a Rust Edition profile");
    let home = paths.profile_dir(&profile.id)?;
    let mut cmd = Command::new(helper(paths)?);
    cmd.env("HORIZON_HOME", home)
        .env("HORIZON_LAUNCHER_HOME", paths.root.join("horizon-runtime").join(&profile.id))
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    Ok(cmd)
}

pub async fn json(paths: &LauncherPaths, profile: &Profile, args: &[&str]) -> Result<serde_json::Value> {
    let output = command(paths, profile)?.arg("--json").args(args).output().await?;
    ensure!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(serde_json::from_slice(&output.stdout)?)
}

pub async fn task(paths: &LauncherPaths, profile: &Profile, args: &[&str], log: &impl Fn(String)) -> Result<()> {
    let mut child = command(paths, profile)?.args(args).spawn()?;
    let result = launch::drain_pipes_with_exit(child.stdout.take(), child.stderr.take(), child.wait(),
        std::time::Duration::from_secs(2), log).await?;
    ensure!(result.success(), "Horizon {} exited with {result}. See the preceding output.", args[0]);
    Ok(())
}

pub async fn prepare(paths: &LauncherPaths, profile: &Profile, version: &str, log: &impl Fn(String)) -> Result<()> {
    ensure!(!version.is_empty() && version.len() <= 128 && !version.starts_with('-') &&
        version.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._-+".contains(&b)), "Choose a valid release");
    let installed = json(paths, profile, &["install", version]).await?;
    let tag = installed["installed"].as_str().context("Missing installed release")?;
    if installed["prepared"] != true {
        task(paths, profile, &["prepare", "--version", tag, "--download"], log).await?;
    }
    let state = paths.root.join("horizon-runtime").join(&profile.id);
    let marker = tempfile::NamedTempFile::new_in(&state)?;
    marker.persist(state.join("twilight-prepared"))?;
    Ok(())
}

pub async fn play(paths: &LauncherPaths, profile: &Profile, world: Option<&str>,
    stop: tokio::sync::oneshot::Receiver<()>, mut progress: impl FnMut(String, f32),
    log: impl Fn(String)) -> Result<Option<i32>> {
    progress("Checking Horizon installation…".into(), 0.05);
    let installed = json(paths, profile, &["versions", "--installed"]).await?;
    if installed["installed"].as_array().context("Invalid Horizon installed-version response")?.is_empty()
        || !paths.root.join("horizon-runtime").join(&profile.id).join("twilight-prepared").is_file() {
        progress("Downloading and preparing Horizon…".into(), 0.15);
        prepare(paths, profile, "latest", &log).await?;
    }
    let native = paths.profile_dir(&profile.id)?.join("horizon-native-mods");
    if native.is_dir() && std::fs::read_dir(native)?.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|ext| ext == "hmod"))) {
        ensure!(profile.horizon_native, "Enable native mod builds in this profile to run installed native code");
        progress("Building installed Horizon mods…".into(), 0.65);
        task(paths, profile, &["native-build", "--instance", "horizon", "--trust-native-code"], &log).await?;
    }
    let mut args: Vec<OsString> = ["play", "--instance", "horizon"].into_iter().map(Into::into).collect();
    if let Some(name) = world { args.extend(["--world".into(), name.into()]); }
    let mut child = command(paths, profile)?.args(args).spawn()?;
    progress("Starting Horizon Rust Edition…".into(), 1.0);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let code = launch::drain_pipes_with_exit(stdout, stderr, launch::wait_for_game(&mut child, stop),
        std::time::Duration::from_secs(2), &log).await?;
    Ok(code.map(|s| s.code().unwrap_or(-1)))
}

/// Install only the named CLI binary after checking GitHub's release asset digest.
async fn install_helper(http: &reqwest::Client, paths: &LauncherPaths) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    let asset = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "horizon-launcher-linux-x86_64.tar.gz",
        ("windows", "x86_64") => "horizon-launcher-windows-x64.zip",
        ("windows", "aarch64") => "horizon-launcher-windows-arm64.zip",
        _ => anyhow::bail!("Install the official Horizon launcher for this platform and set TWILIGHT_HORIZON_CLI."),
    };
    let releases: Vec<serde_json::Value> = http.get("https://api.github.com/repos/horizon-rust/horizon/releases?per_page=100")
        .timeout(Duration::from_secs(30))
        .send().await?.error_for_status()?.json().await?;
    let file = releases.iter().filter(|r| r["draft"] == false && r["prerelease"] == false)
        .filter_map(|r| r["assets"].as_array()?.iter().find(|a| a["name"] == asset)).next()
        .context("No published Horizon helper for this platform")?;
    let digest = file["digest"].as_str().and_then(|s| s.strip_prefix("sha256:")).context("Missing release checksum")?;
    let url = file["browser_download_url"].as_str().context("Missing release URL")?;
    ensure!(url.starts_with("https://github.com/horizon-rust/horizon/releases/download/"), "Invalid release URL");
    let size = file["size"].as_u64().context("Missing archive size")?;
    ensure!(size > 0 && size <= 256 << 20, "Unsupported Horizon archive size");
    let mut response = http.get(url)
        .timeout(Duration::from_secs(180))
        .send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(part) = response.chunk().await? {
        ensure!(bytes.len() as u64 + part.len() as u64 <= size, "Horizon archive exceeds published size");
        bytes.extend_from_slice(&part);
    }
    ensure!(bytes.len() as u64 == size && hex::encode(Sha256::digest(&bytes)) == digest, "Horizon archive checksum mismatch");
    let dest = paths.tools_dir().join("horizon");
    tokio::task::spawn_blocking(move || -> Result<()> {
        std::fs::create_dir_all(&dest)?;
        let name = if cfg!(windows) { "horizon-launcher.exe" } else { "horizon-launcher" };
        let mut tmp = tempfile::NamedTempFile::new_in(&dest)?;
        let input = std::io::Cursor::new(bytes);
        let cap = 512 << 20;
        let n = if asset.ends_with(".zip") {
            let mut zip = zip::ZipArchive::new(input)?;
            let mut entry = zip.by_name(name)?.take(cap + 1);
            let copied = std::io::copy(&mut entry, &mut tmp)?;
            copied
        } else {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(input));
            let mut count = 0;
            for entry in tar.entries()? {
                let entry = entry?;
                if entry.header().entry_type().is_file() && entry.path()?.as_ref() == std::path::Path::new(name) {
                    count = std::io::copy(&mut entry.take(cap + 1), &mut tmp)?;
                    break;
                }
            }
            count
        };
        ensure!(n > 0 && n <= cap, "Invalid Horizon executable");
        tmp.flush()?;
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            tmp.as_file().set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
        tmp.persist(dest.join(name))?;
        Ok(())
    }).await?
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn fresh_profile_prepares_and_builds_before_play_and_reuses_ready_release() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().into())?;
        let profile = Profile { horizon: true, horizon_native: true, ..Profile::default() };
        let game = paths.ensure_profile_layout(&profile.id)?;
        let helpers = paths.tools_dir().join("horizon");
        std::fs::create_dir_all(&helpers)?;
        let helper = helpers.join("horizon-launcher");
        std::fs::write(&helper, r#"#!/bin/sh
set -eu
mkdir -p "$HORIZON_LAUNCHER_HOME"
echo "$*" >> "$HORIZON_HOME/trace"
case "$1 $2" in
  "--json versions") if test -e "$HORIZON_LAUNCHER_HOME/installed"; then echo '{"installed":["build-1"]}'; else echo '{"installed":[]}'; fi ;;
  "--json install") touch "$HORIZON_LAUNCHER_HOME/installed"; echo '{"installed":"build-1","prepared":false}' ;;
  "prepare --version"|"native-build --instance") exit 0 ;;
  "play --instance") echo "game running"; exit 0 ;;
  *) exit 12 ;;
esac
"#)?;
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755))?;
        std::fs::create_dir(game.join("horizon-native-mods"))?;
        std::fs::write(game.join("horizon-native-mods/coordinates.hmod"), [])?;
        for _ in 0..2 {
            let (_sender, stop) = tokio::sync::oneshot::channel();
            assert_eq!(play(&paths, &profile, None, stop, |_, _| {}, |_| {}).await?, Some(0));
        }
        let trace = std::fs::read_to_string(game.join("trace"))?;
        assert_eq!(trace.lines().collect::<Vec<_>>(), [
            "--json versions --installed", "--json install latest", "prepare --version build-1 --download",
            "native-build --instance horizon --trust-native-code", "play --instance horizon",
            "--json versions --installed", "native-build --instance horizon --trust-native-code", "play --instance horizon",
        ]);
        Ok(())
    }
}
