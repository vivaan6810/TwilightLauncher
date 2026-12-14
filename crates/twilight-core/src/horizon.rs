//! Twilight owns the profile and UI. The upstream CLI provides the signed
//! release installer, entitlement checks, registry validation and SDK builder.
use crate::{launch, models::Profile, paths::LauncherPaths};
use anyhow::{ensure, Context, Result};
use std::{ffi::OsString, path::PathBuf, process::Stdio, time::Duration};
use tokio::process::Command;

mod catalogue;
pub use catalogue::{catalogue_rows, installed_preview};
mod datapacks;
mod native;
pub use native::installed_mods;
pub use datapacks::world_packs;

// Public helper calls take this lock once. Multi-command operations use the
// private command functions under one guard so selecting a build is atomic.
static RELEASE_WORK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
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

pub const LINKED_ACCOUNT_PREFIX: &str = "horizon:";

fn account_home(paths: &LauncherPaths) -> PathBuf { paths.root.join("horizon-account") }

fn release_tag(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && !value.starts_with('-')
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"@._-+".contains(&byte))
}

pub async fn sign_in(paths: &LauncherPaths, log: &impl Fn(String)) -> Result<(String, String)> {
    std::fs::create_dir_all(account_home(paths))?;
    command_task(helper_command(paths, account_home(paths))?, &["account", "sign-in"], log).await?;
    let accounts = command_json(helper_command(paths, account_home(paths))?, &["account", "list"]).await?;
    ensure!(accounts["owner"] == true, "Use a Microsoft account that owns Minecraft Java Edition");
    let selected = accounts["accounts"].as_array().and_then(|rows| rows.iter().find(|row| row["selected"] == true))
        .context("No verified account is selected in Horizon")?;
    let uuid = uuid::Uuid::parse_str(selected["uuid"].as_str().context("Missing Horizon account ID")?)?;
    let username = selected["name"].as_str().context("Missing Horizon account name")?;
    Ok((uuid.simple().to_string(), username.to_owned()))
}

pub async fn sign_out(paths: &LauncherPaths, uuid: &str) -> Result<()> {
    let uuid = uuid::Uuid::parse_str(uuid)?.simple().to_string();
    let accounts = command_json(helper_command(paths, account_home(paths))?, &["account", "list"]).await?;
    let present = accounts["accounts"].as_array().is_some_and(|rows| rows.iter().any(|row| {
        row["uuid"].as_str().and_then(|value| uuid::Uuid::parse_str(value).ok())
            .is_some_and(|value| value.simple().to_string() == uuid)
    }));
    if !present { return Ok(()); }
    command_task(helper_command(paths, account_home(paths))?, &["account", "sign-out", &uuid], &|_| {}).await
}

/// Why Horizon could not hand Twilight a Java session. Every message is safe to show:
/// it never contains a token, a device code, or session-file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    /// Horizon needs a browser sign-in (Microsoft refused the saved sign-in).
    SignInRequired,
    /// Horizon could not confirm Java Edition ownership.
    OwnershipRequired,
    /// The sign-in is still saved, but this renewal failed (network, rate limit, busy).
    Retry(String),
    /// The helper itself failed or answered something Twilight does not understand.
    Helper(String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignInRequired => f.write_str("Your linked Microsoft sign-in expired. Sign in again in Twilight Accounts."),
            Self::OwnershipRequired => f.write_str("Horizon could not confirm Java Edition ownership for this account. Check it at minecraft.net, then try again."),
            Self::Retry(reason) => write!(f, "Horizon could not renew the Java session right now ({reason}). Your linked account is still signed in; try again in a moment."),
            Self::Helper(reason) => write!(f, "The Horizon helper could not provide a Java session: {reason}"),
        }
    }
}

impl std::error::Error for SessionError {}

impl SessionError {
    /// A short category for timing logs.
    pub fn category(&self) -> &'static str {
        match self {
            Self::SignInRequired => "sign_in_required",
            Self::OwnershipRequired => "ownership_required",
            Self::Retry(_) => "retry",
            Self::Helper(_) => "helper_error",
        }
    }
}

/// A Java access token handed over by Horizon, plus how long Twilight may reuse it.
pub struct JavaSession {
    pub access_token: String,
    /// Unix seconds after which Twilight asks Horizon again. `None`: do not reuse.
    pub reuse_until: Option<i64>,
}

/// Horizon renews its own token when less than an hour remains; reuse ends at the same point.
const RENEW_BEFORE: i64 = 3600;

fn safe_text(value: &str) -> String {
    let clean: String = value.chars().filter(|c| !c.is_control()).take(200).collect();
    let clean = clean.trim().trim_end_matches('.').to_owned();
    if clean.is_empty() { "no reason given".into() } else { clean }
}

/// Reads `account session --json`: `{"session_file"}` on success, or `{"authentication": status}`
/// when Horizon could not renew. Only the second carries a reason; it is public status text.
fn session_reply(response: &serde_json::Value) -> Result<PathBuf, SessionError> {
    if let Some(file) = response["session_file"].as_str().filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(file));
    }
    let status = &response["authentication"];
    if !status.is_object() {
        return Err(SessionError::Helper("unexpected session response".into()));
    }
    let message = safe_text(status["message"].as_str().unwrap_or_default());
    let state = status["state"].as_str().unwrap_or_default();
    Err(match state {
        "sign_in_required" => SessionError::SignInRequired,
        "ownership_required" => SessionError::OwnershipRequired,
        "retry" | "needs_refresh" | "ready" => SessionError::Retry(message),
        _ => SessionError::Helper(format!("Horizon reported an unrecognized sign-in state ({})", safe_text(state))),
    })
}

fn read_session_file(home: &std::path::Path, path: PathBuf, uuid: uuid::Uuid) -> Result<String, SessionError> {
    use std::io::Read;
    let helper = |reason: &str| SessionError::Helper(reason.into());
    let directory = home.join("sessions").canonicalize().map_err(|_| helper("session folder missing"))?;
    // An entry named directly inside the sessions folder is removed even when it is rejected
    // (for example a link pointing elsewhere); removing it never touches what it points to.
    let listed = path.file_name().is_some()
        && path.parent().and_then(|parent| parent.canonicalize().ok()).as_deref() == Some(directory.as_path());
    let reject = |reason: &str| {
        if listed { let _ = std::fs::remove_file(&path); }
        helper(reason)
    };
    let resolved = match path.canonicalize() {
        Ok(resolved) => resolved,
        Err(_) => return Err(reject("session file missing")),
    };
    if resolved.parent() != Some(directory.as_path()) || !resolved.is_file() {
        return Err(reject("unexpected session location"));
    }
    let path = resolved;
    let file = std::fs::File::open(&path).map_err(|_| helper("could not open the session file"));
    let session = file.and_then(|file| serde_json::from_reader::<_, serde_json::Value>(file.take(16 * 1024))
        .map_err(|_| helper("invalid session file")));
    let removed = std::fs::remove_file(&path);
    let session = session?;
    removed.map_err(|_| helper("could not remove the read-once session file"))?;
    let identity = session["uuid"].as_str().and_then(|value| uuid::Uuid::parse_str(value).ok());
    if identity != Some(uuid) {
        return Err(helper("Horizon returned a different account"));
    }
    session["access_token"].as_str().filter(|value| !value.is_empty()).map(str::to_owned)
        .ok_or_else(|| helper("the session did not include a Java token"))
}

/// Asks Horizon for a Java session. Horizon renews the account on every call (several Microsoft,
/// Xbox and Minecraft requests), so callers should reuse the result until `reuse_until`.
pub async fn java_session(paths: &LauncherPaths, uuid: &str) -> Result<JavaSession, SessionError> {
    let uuid = uuid::Uuid::parse_str(uuid).map_err(|_| SessionError::Helper("invalid account ID".into()))?;
    let id = uuid.simple().to_string();
    let home = account_home(paths);
    // Helper stderr is never shown: a failing helper could print secrets before exiting.
    let command = helper_command(paths, home.clone())
        .map_err(|_| SessionError::Helper("the helper could not be started".into()))?;
    let response = command_json(command, &["account", "session", &id]).await.map_err(|error| {
        SessionError::Helper(if error.downcast_ref::<tokio::time::error::Elapsed>().is_some() {
            "the helper timed out".into()
        } else if error.downcast_ref::<serde_json::Error>().is_some() {
            "the helper returned unreadable output".into()
        } else {
            "the helper exited with an error".into()
        })
    })?;
    let access_token = read_session_file(&home, session_reply(&response)?, uuid)?;
    // Public status only: expiry, never tokens. A failure here only disables reuse.
    let reuse_until = match helper_command(paths, home) {
        Ok(command) => command_json(command, &["account", "list"]).await.ok()
            .and_then(|accounts| session_expiry(&accounts, uuid)).map(|expires| expires - RENEW_BEFORE),
        Err(_) => None,
    };
    Ok(JavaSession { access_token, reuse_until })
}

/// The Java access token alone, without reuse information.
#[deprecated(note = "use java_session, which also reports how long the token may be reused")]
pub async fn java_access_token(paths: &LauncherPaths, uuid: &str) -> Result<String> {
    Ok(java_session(paths, uuid).await?.access_token)
}

fn session_expiry(accounts: &serde_json::Value, uuid: uuid::Uuid) -> Option<i64> {
    let row = accounts["accounts"].as_array()?.iter().find(|row| {
        row["uuid"].as_str().and_then(|value| uuid::Uuid::parse_str(value).ok()) == Some(uuid)
    })?;
    let status = &row["authentication"];
    (status["state"] == "ready").then(|| status["expires_at"].as_i64()).flatten()
}

fn command(paths: &LauncherPaths, profile: &Profile) -> Result<Command> {
    ensure!(profile.horizon, "Select a Rust Edition profile");
    let home = paths.profile_dir(&profile.id)?;
    helper_command(paths, home)
}

fn helper_command(paths: &LauncherPaths, home: PathBuf) -> Result<Command> {
    let runtime = paths.root.join("horizon-runtime").join("shared");
    std::fs::create_dir_all(&runtime)?;
    let mut cmd = Command::new(helper(paths)?);
    cmd.env("HORIZON_HOME", home)
        .env("HORIZON_LAUNCHER_HOME", runtime)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    Ok(cmd)
}

pub async fn json(paths: &LauncherPaths, profile: &Profile, args: &[&str]) -> Result<serde_json::Value> {
    let _guard = RELEASE_WORK.lock().await;
    command_json(command(paths, profile)?, args).await
}

async fn command_json(mut command: Command, args: &[&str]) -> Result<serde_json::Value> {
    let limit = if matches!(args, ["install", ..] | ["mods", "install", ..]) { 900 } else { 60 };
    let output = tokio::time::timeout(std::time::Duration::from_secs(limit),
        command.arg("--json").args(args).output()).await.context("Horizon command timed out")??;
    // Helper stderr can be long or noisy; keep it short in the message the UI shows.
    let stderr: String = String::from_utf8_lossy(&output.stderr).trim().chars().take(400).collect();
    ensure!(output.status.success(), "{stderr}");
    Ok(serde_json::from_slice(&output.stdout)?)
}

// Horizon's update --check emits plain text even with --json.
pub async fn update_available(paths: &LauncherPaths, profile: &Profile, project: &str) -> Result<bool> {
    let _guard = RELEASE_WORK.lock().await;
    let output = tokio::time::timeout(std::time::Duration::from_secs(8),
        command(paths, profile)?.args(["mods", "update", "--check", "--instance", "horizon", "--", project]).output())
        .await.context("Horizon update check timed out")??;
    ensure!(output.status.success(), "Horizon update check failed");
    let report = std::str::from_utf8(&output.stdout)?.trim_end();
    if report.ends_with(" is available.") { return Ok(true); }
    ensure!(report.ends_with(": up to date."), "Unknown Horizon update status");
    Ok(false)
}

pub async fn task(paths: &LauncherPaths, profile: &Profile, args: &[&str], log: &impl Fn(String)) -> Result<()> {
    let _guard = RELEASE_WORK.lock().await;
    command_task(command(paths, profile)?, args, log).await
}

async fn command_task(mut command: Command, args: &[&str], log: &impl Fn(String)) -> Result<()> {
    let mut child = command.args(args).spawn()?;
    let limit = match args.first().copied() {
        Some("native-build" | "prepare") => 3600,
        Some("account") => 1000,
        _ => 600,
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let wait = async {
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(limit)).await;
            let _ = stop.send(());
        });
        let result = launch::wait_for_game(&mut child, stopped).await;
        timer.abort();
        result
    };
    let result = launch::drain_pipes_with_exit(stdout, stderr, wait, std::time::Duration::from_secs(2), log)
        .await?.context("Horizon command timed out")?;
    ensure!(result.success(), "Horizon {} exited with {result}. See the preceding output.", args[0]);
    Ok(())
}

fn base_release(tag: &str) -> bool {
    release_tag(tag) && !matches!(tag, "." | ".." | "latest" | "nightly")
        && !tag.starts_with("native-")
}

// The helper shares its selected instance between profiles. Only Twilight's
// per-profile marker identifies the base release requested by this profile.
pub fn saved_release(paths: &LauncherPaths, profile: &Profile) -> Result<Option<String>> {
    paths.profile_dir(&profile.id)?;
    let marker = paths.root.join("horizon-runtime").join(&profile.id).join("twilight-prepared");
    let value = match std::fs::read_to_string(marker) {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let tag = value.trim();
    Ok(base_release(tag).then(|| tag.to_owned()))
}

// The JSON listing only contains tags. The text listing also reports Horizon's
// check_prepared and has_sounds results. Only an exact ready row allows reuse.
pub async fn is_prepared(paths: &LauncherPaths, profile: &Profile, tag: &str) -> Result<bool> {
    let _guard = RELEASE_WORK.lock().await;
    let output = tokio::time::timeout(Duration::from_secs(60),
        command(paths, profile)?.args(["versions", "--installed"]).output()).await
        .context("Horizon release check timed out")??;
    ensure!(output.status.success(), "Horizon could not check prepared releases");
    Ok(String::from_utf8_lossy(&output.stdout).lines().any(|line| {
        let row = line.trim().trim_start_matches('*').trim_start();
        row.split_whitespace().eq([tag, "prepared"])
    }))
}

pub async fn prepare(paths: &LauncherPaths, profile: &Profile, version: &str, log: &impl Fn(String)) -> Result<()> {
    ensure!(base_release(version) || matches!(version, "latest" | "nightly"), "Choose a valid release");
    let _guard = RELEASE_WORK.lock().await;
    let installed = command_json(command(paths, profile)?, &["install", version]).await?;
    let tag = installed["installed"].as_str().context("Missing installed release")?;
    ensure!(base_release(tag), "Invalid Horizon release returned by the helper");
    ensure!(matches!(version, "latest" | "nightly") || tag == version,
        "Horizon installed {tag} instead of the requested {version}");
    // Explicit repair must also restore sounds, which install's JSON omits.
    if installed["prepared"] != true || version == tag {
        command_task(command(paths, profile)?, &["prepare", "--version", tag, "--download"], log).await?;
    }
    let state = paths.root.join("horizon-runtime").join(&profile.id);
    std::fs::create_dir_all(&state)?;
    let marker = tempfile::NamedTempFile::new_in(&state)?;
    std::fs::write(marker.path(), tag)?;
    marker.persist(state.join("twilight-prepared"))?;
    Ok(())
}

pub async fn play(paths: &LauncherPaths, profile: &Profile, world: Option<&str>,
    stop: tokio::sync::oneshot::Receiver<()>, progress: impl FnMut(String, f32),
    log: impl Fn(String)) -> Result<Option<i32>> {
    play_destination(paths, profile, world, None, None, stop, progress, log).await
}

pub async fn play_destination(paths: &LauncherPaths, profile: &Profile, world: Option<&str>, server: Option<&str>, account: Option<&str>,
    stop: tokio::sync::oneshot::Receiver<()>, mut progress: impl FnMut(String, f32),
    log: impl Fn(String)) -> Result<Option<i32>> {
    progress("Checking Horizon installation…".into(), 0.05);
    let saved = saved_release(paths, profile)?;
    if saved.is_none() && paths.root.join("horizon-runtime").join(&profile.id).join("twilight-prepared").try_exists()? {
        anyhow::bail!("Invalid saved Horizon release. Choose a release and prepare it again in profile settings.");
    }
    let mut version = match saved {
        Some(tag) if is_prepared(paths, profile, &tag).await? => tag,
        missing => {
            progress("Downloading and preparing Horizon…".into(), 0.15);
            prepare(paths, profile, missing.as_deref().unwrap_or("latest"), &log).await?;
            saved_release(paths, profile)?.context("Missing prepared Horizon release")?
        }
    };
    log(format!("Horizon base release: {version}"));
    let home = paths.profile_dir(&profile.id)?;
    if tokio::task::spawn_blocking(move || native::needs_build(&home)).await?? {
        ensure!(profile.horizon_native, "Enable native mod builds in this profile to run installed native code");
        progress("Building enabled Horizon mods…".into(), 0.65);
        let _guard = RELEASE_WORK.lock().await;
        command_task(command(paths, profile)?, &["native-build", "--instance", "horizon", "--version", version.trim(), "--trust-native-code"], &log).await?;
        let instances = command_json(command(paths, profile)?, &["instance", "list"]).await?;
        version = instances.as_array().and_then(|rows| rows.iter().find(|row| row["id"] == "horizon"))
            .and_then(|row| row["version"].as_str()).context("Horizon did not report the native mod build")?.to_owned();
        ensure!(release_tag(&version) && version.starts_with("native-") && version.len() > 7,
            "Horizon did not select a native mod build. Launch cancelled.");
        log(format!("Horizon native build: {version}"));
    }
    let mut args: Vec<OsString> = ["play", "--instance", "horizon"].into_iter().map(Into::into).collect();
    args.push(format!("--version={}", version.trim()).into());
    if let Some(account) = account { args.push(format!("--account={account}").into()); }
    if let Some(name) = world { args.extend(["--world".into(), name.into()]); }
    if let Some(address) = server { args.push(format!("--server={address}").into()); }
    let mut child = {
        let _guard = RELEASE_WORK.lock().await;
        command(paths, profile)?.args(args).spawn()?
    };
    progress("Starting Horizon Rust Edition…".into(), 1.0);
    let destination = world.map(|name| ("world", name))
        .or_else(|| server.map(|address| ("server", address)));
    launch::track_game(paths, &profile.id, &mut child, stop, destination, true, &log).await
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
    async fn shared_sign_in_consumes_the_java_session_file() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().into())?;
        let helpers = paths.tools_dir().join("horizon");
        std::fs::create_dir_all(&helpers)?;
        let helper = helpers.join("horizon-launcher");
        std::fs::write(&helper, r#"#!/bin/sh
set -eu
case "$*" in
  "account sign-in") touch "$HORIZON_LAUNCHER_HOME/signed-in"; exit 0 ;;
  "--json account list") test -f "$HORIZON_LAUNCHER_HOME/signed-in"; echo '{"owner":true,"accounts":[{"uuid":"00000000000000000000000000000001","name":"Player","selected":true,"authentication":{"state":"ready","expires_at":2000000000,"message":"Ready for online play"}}]}' ;;
  "--json account session "*)
    mkdir -p "$HORIZON_HOME/sessions"
    printf '{"uuid":"%s","access_token":"fixture-token"}' "$4" > "$HORIZON_HOME/sessions/test.json"
    printf '{"session_file":"%s/sessions/test.json"}\n' "$HORIZON_HOME"
    ;;
  *) exit 12 ;;
esac
"#)?;
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755))?;
        let (uuid, name) = sign_in(&paths, &|_| {}).await?;
        assert_eq!(name, "Player");
        let profile = Profile { horizon: true, ..Profile::default() };
        paths.ensure_profile_layout(&profile.id)?;
        assert_eq!(json(&paths, &profile, &["account", "list"]).await?["owner"], true);
        let session = java_session(&paths, &uuid).await?;
        assert_eq!(session.access_token, "fixture-token");
        assert_eq!(session.reuse_until, Some(2_000_000_000 - RENEW_BEFORE));
        assert!(!account_home(&paths).join("sessions/test.json").exists());
        Ok(())
    }

    #[tokio::test]
    async fn session_replies_are_classified_without_exposing_secrets() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().into())?;
        let helpers = paths.tools_dir().join("horizon");
        std::fs::create_dir_all(&helpers)?;
        let helper = helpers.join("horizon-launcher");
        std::fs::write(&helper, r#"#!/bin/sh
set -eu
mode="$(cat "$HORIZON_HOME/mode")"
case "$mode" in
  retry) echo '{"authentication":{"state":"retry","expires_at":null,"message":"Minecraft rate limit\u0007."}}' ;;
  sign_in) echo '{"authentication":{"state":"sign_in_required","expires_at":null,"message":"Sign in again in your browser."}}' ;;
  owner) echo '{"authentication":{"state":"ownership_required","expires_at":null,"message":"Check ownership."}}' ;;
  crash) echo "helper broke secret-token" >&2; exit 3 ;;
  unknown) echo '{"authentication":{"state":"paused","expires_at":null,"message":"Paused."}}' ;;
  garbage) echo '{"unexpected":true}' ;;
  other)
    case "$*" in
      "--json account session "*)
        mkdir -p "$HORIZON_HOME/sessions"
        printf '{"uuid":"00000000000000000000000000000009","access_token":"secret-token"}' > "$HORIZON_HOME/sessions/s.json"
        printf '{"session_file":"%s/sessions/s.json"}\n' "$HORIZON_HOME" ;;
      *) echo '{"accounts":[]}' ;;
    esac ;;
esac
"#)?;
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755))?;
        std::fs::create_dir_all(account_home(&paths))?;
        let uuid = "00000000000000000000000000000001";
        let cases: [(&str, fn(&SessionError) -> bool); 7] = [
            ("retry", |e| matches!(e, SessionError::Retry(reason) if reason == "Minecraft rate limit")),
            ("sign_in", |e| *e == SessionError::SignInRequired),
            ("owner", |e| *e == SessionError::OwnershipRequired),
            ("crash", |e| matches!(e, SessionError::Helper(reason) if reason == "the helper exited with an error")),
            ("unknown", |e| matches!(e, SessionError::Helper(reason) if reason.contains("unrecognized sign-in state (paused)"))),
            ("garbage", |e| matches!(e, SessionError::Helper(_))),
            ("other", |e| matches!(e, SessionError::Helper(reason) if reason.contains("different account"))),
        ];
        for (mode, expected) in cases {
            std::fs::write(account_home(&paths).join("mode"), mode)?;
            let error = java_session(&paths, uuid).await.err().context("expected a session error")?;
            assert!(expected(&error), "{mode}: {error:?}");
            assert!(!error.to_string().contains("secret-token"));
        }
        assert!(!account_home(&paths).join("sessions/s.json").exists(), "the read-once file is removed even when rejected");
        let outside = root.path().join("outside.json");
        std::fs::write(&outside, r#"{"uuid":"00000000000000000000000000000001","access_token":"secret-token"}"#)?;
        let link = account_home(&paths).join("sessions/link.json");
        std::os::unix::fs::symlink(&outside, &link)?;
        let error = read_session_file(&account_home(&paths), link.clone(), uuid::Uuid::parse_str(uuid)?).unwrap_err();
        assert_eq!(error, SessionError::Helper("unexpected session location".into()));
        assert!(std::fs::symlink_metadata(&link).is_err(), "the rejected link is removed");
        assert!(outside.exists(), "its target is left alone");
        assert!(SessionError::Retry("x".into()).to_string().contains("still signed in"));
        assert!(SessionError::SignInRequired.to_string().contains("Sign in again"));
        Ok(())
    }

    #[tokio::test]
    async fn content_commands_wait_for_native_selection() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().into())?;
        let profile = Profile { horizon: true, ..Profile::default() };
        let guard = RELEASE_WORK.lock().await;
        let log = |_: String| {};
        // Without the lock both calls would immediately fail on the missing helper.
        let wait = Duration::from_millis(30);
        assert!(tokio::time::timeout(wait, task(&paths, &profile, &["mods", "update"], &log)).await.is_err());
        assert!(tokio::time::timeout(wait, json(&paths, &profile, &["mods", "install"])).await.is_err());
        drop(guard);
        Ok(())
    }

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
  "--json mods") echo '[{"kind":"mod","file":"horizon-native-mods/renamed.hmod"}]' ;;
  "versions --installed")
    echo "build-10  prepared"
    if test -e "$HORIZON_LAUNCHER_HOME/installed"; then
      if test -e "$HORIZON_LAUNCHER_HOME/prepared"; then echo "* build-1  prepared"; else echo "  build-1  not prepared"; fi
    fi ;;
  "--json install")
    touch "$HORIZON_LAUNCHER_HOME/installed"
    if test -e "$HORIZON_LAUNCHER_HOME/prepared"; then echo '{"installed":"build-1","prepared":true}'; else echo '{"installed":"build-1","prepared":false}'; fi
    ;;
  "prepare --version") touch "$HORIZON_LAUNCHER_HOME/prepared" ;;
  "native-build --instance") cp "$HORIZON_HOME/next-built-version" "$HORIZON_HOME/built-version" ;;
  "--json instance") printf '[{"id":"horizon","version":"%s"}]\n' "$(cat "$HORIZON_HOME/built-version")" ;;
  "play --instance") echo "game running"; exit 0 ;;
  *) exit 12 ;;
esac
"#)?;
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755))?;
        native::fixture(&game)?;
        std::fs::write(game.join("horizon-mods.txt"), "mod.coordinates:true\n")?;
        assert_eq!(installed_mods(&paths, &profile).await?[0]["enabled"], true);
        std::fs::write(game.join("trace"), "")?;
        for version in ["native-fixture-a", "native-fixture-b"] {
            std::fs::write(game.join("next-built-version"), version)?;
            let (_sender, stop) = tokio::sync::oneshot::channel();
            assert_eq!(play(&paths, &profile, None, stop, |_, _| {}, |_| {}).await?, Some(0));
        }
        assert_eq!(saved_release(&paths, &profile)?.as_deref(), Some("build-1"));
        let mismatch = prepare(&paths, &profile, "build-2", &|_| {}).await.unwrap_err();
        assert_eq!(mismatch.to_string(), "Horizon installed build-1 instead of the requested build-2");
        assert_eq!(saved_release(&paths, &profile)?.as_deref(), Some("build-1"));
        // Exercise both an installed release missing its assets and an absent release.
        for file in ["prepared", "installed"] {
            std::fs::remove_file(paths.root.join("horizon-runtime/shared").join(file))?;
            let (_sender, stop) = tokio::sync::oneshot::channel();
            assert_eq!(play(&paths, &profile, None, stop, |_, _| {}, |_| {}).await?, Some(0));
        }
        let trace = std::fs::read_to_string(game.join("trace"))?;
        let mut expected = vec![
            "--json install latest", "prepare --version build-1 --download",
            "native-build --instance horizon --version build-1 --trust-native-code", "--json instance list", "play --instance horizon --version=native-fixture-a",
            "versions --installed",
            "native-build --instance horizon --version build-1 --trust-native-code", "--json instance list", "play --instance horizon --version=native-fixture-b",
            "--json install build-2",
        ];
        for _ in 0..2 {
            expected.extend([
                "versions --installed", "--json install build-1", "prepare --version build-1 --download",
                "native-build --instance horizon --version build-1 --trust-native-code", "--json instance list",
                "play --instance horizon --version=native-fixture-b",
            ]);
        }
        assert_eq!(trace.lines().collect::<Vec<_>>(), expected);
        let mut untrusted = profile.clone();
        untrusted.horizon_native = false;
        std::fs::write(game.join("horizon-mods.txt"), "mod.coordinates:false\n")?;
        std::fs::write(game.join("trace"), "")?;
        let (_sender, stop) = tokio::sync::oneshot::channel();
        play(&paths, &untrusted, None, stop, |_, _| {}, |_| {}).await?;
        assert_eq!(std::fs::read_to_string(game.join("trace"))?,
            "versions --installed\nplay --instance horizon --version=build-1\n");
        std::fs::write(game.join("horizon-mods.txt"), "mod.coordinates:true\n")?;
        std::fs::write(game.join("next-built-version"), "build-1")?;
        std::fs::write(game.join("trace"), "")?;
        for (candidate, reason) in [(&untrusted, "Enable native"), (&profile, "did not select")] {
            let (_sender, stop) = tokio::sync::oneshot::channel();
            let error = play(&paths, candidate, None, stop, |_, _| {}, |_| {}).await.unwrap_err();
            assert!(error.to_string().contains(reason), "{error}");
        }
        assert!(!std::fs::read_to_string(game.join("trace"))?.contains("play --instance"));
        Ok(())
    }
}
