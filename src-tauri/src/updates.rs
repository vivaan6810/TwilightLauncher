#[path = "../../crates/twilight-updater/src/nsis.rs"]
mod nsis;
pub(crate) mod signed;

use crate::AppContext;
use twilight_core::update_download::{download, release_response, Progress};
use tokio::sync::oneshot;
use reqwest::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Read, path::{Path, PathBuf}, process::{Command, Stdio}, time::Duration};
use tauri::{
    utils::{config::BundleType, platform::bundle_type},
    Manager, State,
};

const LATEST: &str = "https://api.github.com/repos/vivaan6810/TwilightLauncher/releases/latest";
const RELEASE_DOWNLOADS: &str = "https://github.com/vivaan6810/TwilightLauncher/releases/download/";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize, Clone)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

#[derive(Debug, PartialEq, Copy, Clone)]
enum Package {
    Image,
    Deb,
    Rpm,
    Msi,
    Nsis,
    Portable,
}

impl Package {
    fn label(self) -> &'static str {
        match self {
            Package::Image => "AppImage",
            Package::Deb => "Debian package",
            Package::Rpm => "RPM package",
            Package::Msi => "MSI installer",
            Package::Nsis => "setup executable",
            Package::Portable => "portable executable",
        }
    }
}

fn installed() -> Option<Package> {
    if cfg!(target_os = "linux") && image_path().is_some() {
        return Some(Package::Image);
    }
    if cfg!(windows)
        && std::env::current_exe()
            .ok()?
            .file_name()?
            .to_str()?
            .eq_ignore_ascii_case("TwilightLauncher-portable-x64.exe")
    {
        return Some(Package::Portable);
    }
    if matches!(bundle_type(), Some(BundleType::Msi)) && cfg!(windows) { return Some(Package::Msi); }
    // The portable payload no longer carries the NSIS bundle marker after a swap.
    if cfg!(windows) && std::env::current_exe().is_ok_and(|exe| nsis::installed(&exe)) {
        return Some(Package::Nsis);
    }
    match bundle_type()? {
        BundleType::AppImage if image_path().is_some() => Some(Package::Image),
        BundleType::Deb => Some(Package::Deb),
        BundleType::Rpm => Some(Package::Rpm),
        BundleType::Msi => Some(Package::Msi),
        BundleType::Nsis => Some(Package::Nsis),
        _ => None,
    }
}
fn image_path() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
    (path.is_absolute() && path.is_file()).then_some(path)
}

/// Windows builds that finish an update by replacing their own executable.
///
/// The MSI is deliberately not among them: Windows Installer owns the files it
/// installed and can repair a modified one back to the old version, which would
/// turn a swap into an update loop. An MSI therefore keeps its own installer.
fn replaces_itself(package: Package) -> bool {
    matches!(package, Package::Portable | Package::Nsis)
}

const UPDATER: &str = "TwilightUpdater.exe";

#[tauri::command]
pub fn download_windows_updater() -> Result<(), String> {
    if !installed().is_some_and(replaces_itself) { return Err("Unsupported installation.".into()); }
    Command::new("explorer.exe")
        .arg(if installed() == Some(Package::Nsis) {
            "https://github.com/vivaan6810/TwilightLauncher/releases/latest"
        } else {
            "https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightUpdater.exe"
        })
        .spawn().map(|_| ()).map_err(err)
}

/// The SHA-256 a download is verified against, when the release provides one.
fn digest(asset: &Asset) -> Option<&str> {
    asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn pick(assets: &[Asset], kinds: &[Package], arch: &str) -> Result<Option<(Package, Asset)>, String> {
    for kind in kinds {
        // An asset without a digest cannot be installed, so it must not win the
        // choice: it would hide the fallback that could have finished the update.
        let mut matching = assets
            .iter()
            .filter(|a| matches_asset(&a.name, *kind, arch) && digest(*a).is_some());
        match (matching.next(), matching.next()) {
            (Some(asset), None) => return Ok(Some((*kind, asset.clone()))),
            (Some(_), Some(_)) => return Err("Ambiguous update package.".into()),
            (None, _) => continue,
        }
    }
    Ok(None)
}

pub fn can_uninstall_launcher() -> bool {
    installed().is_some()
}

fn validated_data_root(root: &Path) -> Result<PathBuf, String> {
    let metadata = std::fs::symlink_metadata(root)
        .map_err(|error| format!("Could not inspect launcher data: {error}"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("The launcher data directory is not a safe directory to remove.".into());
    }
    let name = root.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    #[cfg(windows)]
    let is_launcher_root = name.eq_ignore_ascii_case("data")
        && root.parent().and_then(Path::file_name).and_then(|name| name.to_str())
            .is_some_and(|parent| parent.eq_ignore_ascii_case("TwilightLauncher"));
    #[cfg(not(windows))]
    let is_launcher_root = name.eq_ignore_ascii_case("TwilightLauncher");
    if !is_launcher_root || root.parent().is_none() {
        return Err("The launcher data directory failed its safety check; nothing was deleted.".into());
    }
    root.canonicalize().map_err(|error| format!("Could not resolve launcher data: {error}"))
}

fn launch_detached(mut command: Command) -> Result<(), String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.spawn().map(|_| ()).map_err(|error| format!("Could not start the system uninstaller: {error}"))
}

#[cfg(target_os = "linux")]
fn schedule_linux_uninstall(package: Package, delete_data: bool, data: &Path) -> Result<(), String> {
    let erase = if delete_data { "1" } else { "0" };
    let data = data.to_string_lossy().into_owned();
    match package {
        Package::Image => {
            let image = image_path().ok_or("Could not locate the AppImage file.")?;
            let backup = previous_image(&image).to_string_lossy().into_owned();
            let lock = image_sidecar(&image, ".update-lock").to_string_lossy().into_owned();
            let script = "pid=$1; image=$2; backup=$3; lock=$4; erase=$5; data=$6\nwhile kill -0 \"$pid\" 2>/dev/null; do sleep 1; done\nrm -f -- \"$image\" \"$backup\" \"$lock\" || exit 1\nif [ \"$erase\" = 1 ]; then rm -rf -- \"$data\"; fi";
            let pid = std::process::id().to_string();
            let image = image.to_string_lossy().into_owned();
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(script).arg("twilight-uninstall").arg(pid)
                .arg(image).arg(backup).arg(lock).arg(erase).arg(data);
            launch_detached(command)
        }
        Package::Deb | Package::Rpm => {
            let remove = match package {
                Package::Deb => "pkexec dpkg --remove twilight-launcher",
                Package::Rpm => "pkexec rpm -e twilight-launcher",
                _ => unreachable!(),
            };
            let script = format!("pid=$1; erase=$2; data=$3\nwhile kill -0 \"$pid\" 2>/dev/null; do sleep 1; done\n{remove}\nstatus=$?\n[ $status -eq 0 ] || exit $status\nif [ \"$erase\" = 1 ]; then rm -rf -- \"$data\"; fi");
            let pid = std::process::id().to_string();
            let mut command = Command::new("/bin/sh");
            command.arg("-c").arg(script).arg("twilight-uninstall").arg(pid).arg(erase).arg(data);
            launch_detached(command)
        }
        _ => Err("This Linux installation type is not supported by the uninstaller.".into()),
    }
}

#[cfg(windows)]
fn powershell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(windows)]
fn append_data_cleanup(lines: &mut Vec<String>, delete_data: bool, data: &Path) {
    if delete_data {
        lines.push(format!(
            "Remove-Item -LiteralPath {} -Recurse -Force",
            powershell_quote(&data.to_string_lossy())
        ));
    }
}

#[cfg(windows)]
fn schedule_windows_uninstall(package: Package, delete_data: bool, data: &Path) -> Result<(), String> {
    let pid = std::process::id();
    let mut lines = vec!["$ErrorActionPreference='Stop'".to_string()];
    match package {
        Package::Portable => {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            lines.push(format!("while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 500 }}"));
            lines.push(format!("Remove-Item -LiteralPath {} -Force", powershell_quote(&exe.to_string_lossy())));
            append_data_cleanup(&mut lines, delete_data, data);
        }
        Package::Nsis => {
            let exe = std::env::current_exe().map_err(|error| error.to_string())?;
            let uninstaller = nsis::uninstaller(&exe).ok_or("Could not locate the NSIS uninstaller.")?;
            lines.push(format!("while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 500 }}"));
            lines.push(format!("$p=Start-Process -FilePath {} -ArgumentList '/S' -PassThru -Wait", powershell_quote(&uninstaller.to_string_lossy())));
            lines.push("if ($p.ExitCode -eq 0) {".to_string());
            append_data_cleanup(&mut lines, delete_data, data);
            lines.push("}".to_string());
        }
        Package::Msi => {
            let install_dir = std::env::current_exe().map_err(|error| error.to_string())?.parent()
                .ok_or("Could not locate the installed launcher directory.")?.to_path_buf();
            lines.push(format!("while (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ Start-Sleep -Milliseconds 500 }}"));
            lines.push(r"$roots=@('HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*')".to_string());
            lines.push(format!(r"$expected=[IO.Path]::GetFullPath({}).TrimEnd('\')", powershell_quote(&install_dir.to_string_lossy())));
            lines.push(r"$entry=Get-ItemProperty -Path $roots -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq 'TwilightLauncher' -and $_.InstallLocation -and ([IO.Path]::GetFullPath($_.InstallLocation).TrimEnd('\') -ieq $expected) } | Select-Object -First 1".to_string());
            lines.push(r"$id=$entry.PSChildName".to_string());
            lines.push(r"if ($id -notmatch '^\{[0-9A-Fa-f-]{36}\}$') { exit 2 }".to_string());
            lines.push(r"$p=Start-Process -FilePath 'msiexec.exe' -Verb RunAs -ArgumentList @('/x',$id,'/qn','/norestart') -PassThru -Wait".to_string());
            lines.push("if ($p.ExitCode -in @(0,3010)) {".to_string());
            append_data_cleanup(&mut lines, delete_data, data);
            lines.push("}".to_string());
        }
        _ => return Err("This Windows installation type is not supported by the uninstaller.".into()),
    }
    let mut command = twilight_core::platform::background_command("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command"])
        .arg(lines.join("\n"));
    launch_detached(command)
}

pub async fn uninstall_launcher(ctx: &AppContext, delete_data: bool) -> Result<(), String> {
    if ctx.uninstalling.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Uninstall is already in progress.".into());
    }
    let _update = ctx.updating.try_lock().map_err(|_| "An update is already running.")?;
    let _lifecycle = ctx.lifecycle.try_write().map_err(|_| "Another launcher operation is still in progress. Finish it before uninstalling.")?;
    let package = installed().ok_or("Could not detect a supported installed launcher package.")?;
    if !ctx.active_games.lock().map_err(|_| "Could not inspect running games.")?.is_empty() {
        return Err("Close Minecraft before uninstalling TwilightLauncher.".into());
    }
    let data = if delete_data { validated_data_root(&ctx.paths.root)? } else { ctx.paths.root.clone() };
    let removed_credentials = if delete_data {
        Some(crate::secrets::forget_all(ctx).await?)
    } else {
        None
    };

    let scheduled = {
        #[cfg(target_os = "linux")]
        { schedule_linux_uninstall(package, delete_data, &data) }
        #[cfg(windows)]
        { schedule_windows_uninstall(package, delete_data, &data) }
        #[cfg(not(any(target_os = "linux", windows)))]
        { let _ = (package, delete_data, data); Err("Uninstall is not supported on this platform.".into()) }
    };
    if let Err(error) = scheduled {
        if let Some(credentials) = removed_credentials {
            if let Err(restore_error) = crate::secrets::restore_all(ctx, &credentials).await {
                return Err(format!("{error}. {restore_error}"));
            }
        }
        return Err(error);
    }
    ctx.uninstalling.store(true, std::sync::atomic::Ordering::Release);
    Ok(())
}

fn matches_asset(name: &str, package: Package, arch: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if !n.starts_with("twilight") {
        return false;
    }
    let parts: Vec<_> = n.split(|c: char| matches!(c, '-' | '_' | '.')).collect();
    let arch_ok = match arch {
        "x86_64" => parts.iter().any(|v| matches!(*v, "amd64" | "x64")) || n.contains("x86_64"),
        "aarch64" => parts.iter().any(|v| matches!(*v, "aarch64" | "arm64")),
        _ => false,
    };
    arch_ok
        && match package {
            Package::Image => n.ends_with(".appimage"),
            Package::Deb => n.ends_with(".deb"),
            Package::Rpm => n.ends_with(".rpm"),
            Package::Msi => n.ends_with(".msi"),
            Package::Nsis => n.ends_with("-setup.exe"),
            Package::Portable => n.ends_with(".exe") && parts.contains(&"portable"),
        }
}

/// A release that can update this copy, and how it lands.
struct Found {
    version: Version,
    package: Package,
    asset: Asset,
    signed: bool,
    updater: Option<Asset>,
    changelog: String,
}

async fn latest(http: &Client, running: &Version) -> Result<Option<Found>, String> {
    let Some(package) = installed() else {
        return Ok(None);
    };
    let release: Release = release_response(http, LATEST, Duration::from_secs(12))
        .await?.json().await.map_err(|error| error.without_url().to_string())?;
    let version = Version::parse(release.tag_name.trim_start_matches('v')).map_err(err)?;
    // Compare against the version the bundle reports, not the crate version: a Cargo
    // version left behind by a release bump offered its own release as an update forever.
    if version <= *running || !version.pre.is_empty() {
        return Ok(None);
    }
    let Some((_, asset)) = pick(&release.assets, &[package], std::env::consts::ARCH)? else {
        if replaces_itself(package) {
            return Err(format!(
                "Twilight {} has no verified {} to install. Download it from GitHub.",
                release.tag_name.trim_start_matches('v'), package.label()
            ));
        }
        return Ok(None);
    };
    let signed = package == Package::Nsis && signed::configured() && release.assets.iter().any(|a|
        a.name == format!("{}.sig", asset.name) && a.size == 64);
    let updater = release.assets.into_iter().find(|a| a.name == UPDATER);
    Ok(Some(Found {
        version,
        package,
        signed,
        updater,
        asset,
        changelog: release.body.unwrap_or_default(),
    }))
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
pub struct AvailableUpdate {
    package: String,
    version: String,
    automatic: bool,
    signed: bool,
    manual_only: bool,
    native: bool,
    previous_failure: bool,
    pending: bool,
    size: u64,
    changelog: String,
}

#[tauri::command]
pub async fn check_update(app: tauri::AppHandle, ctx: State<'_, AppContext>) -> Result<Option<AvailableUpdate>, String> {
    if installed().is_some_and(replaces_itself) && replacement_pending(&replacement_lock(&ctx.paths.root)) {
        return Ok(Some(AvailableUpdate { automatic: false, signed: false, manual_only: false, native: true, package: String::new(), version: String::new(), previous_failure: false, pending: true, size: 0, changelog: String::new() }));
    }
    let running = app.package_info().version.clone();
    Ok(latest(&ctx.http, &running).await?.map(|found| {
        let version = found.version.to_string();
        let dir = ctx.paths.root.join("updates").join(&version);
        let native = replaces_itself(found.package);
        let previous_failure = native && (dir.join("replacement-failed").is_file() || dir.join("signed-attempt").is_file());
        AvailableUpdate {
            automatic: found.signed && !previous_failure && signed::unmetered(),
            signed: found.signed,
            manual_only: found.package == Package::Nsis && !found.signed,
            native,
            package: found.asset.name,
            version,
            previous_failure,
            pending: false,
            size: found.asset.size,
            changelog: found.changelog,
        }
    }))
}

// The native updater holds this file lock through restart.
fn replacement_lock(root: &std::path::Path) -> PathBuf {
    root.join("updates").join("replacement.lock")
}

fn replacement_pending(lock: &std::path::Path) -> bool {
    std::fs::File::open(lock).is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

fn image_sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}

fn previous_image(path: &Path) -> PathBuf {
    image_sidecar(path, ".previous")
}

struct ImageLock(std::fs::File);

impl Drop for ImageLock {
    fn drop(&mut self) {
        // A concurrent fork can hold a duplicate until exec, delaying close-based unlock.
        let _ = self.0.unlock();
    }
}

fn lock_image(path: &Path) -> Result<ImageLock, String> {
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(image_sidecar(path, ".update-lock")).map_err(err)?;
    lock.try_lock().map_err(|error| format!("Could not lock the AppImage for an update or restore: {error}"))?;
    Ok(ImageLock(lock))
}

fn image_matches(path: &Path, size: u64, expected: &str) -> std::io::Result<bool> {
    file_matches(std::fs::File::open(path)?, size, expected)
}

fn file_matches(mut file: std::fs::File, size: u64, expected: &str) -> std::io::Result<bool> {
    if file.metadata()?.len() != size {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 { break; }
        hash.update(&buffer[..read]);
    }
    Ok(hex::encode(hash.finalize()).eq_ignore_ascii_case(expected))
}

#[tauri::command]
pub fn can_restore_appimage() -> bool {
    image_path().is_some_and(|path| previous_image(&path).is_file())
}

#[tauri::command]
pub fn restore_appimage(ctx: State<'_, AppContext>) -> Result<(), String> {
    let _guard = ctx.updating.try_lock().map_err(|_| "An update is already running.")?;
    let _lifecycle = ctx.activity_guard()?;
    let path = image_path().ok_or("AppImage location unavailable.")?;
    restore_image(&path)
}

fn restore_image(path: &Path) -> Result<(), String> {
    let _image_lock = lock_image(path)?;
    std::fs::rename(previous_image(path), path).map_err(err)
}

#[derive(Default)]
pub struct DownloadControl(std::sync::Mutex<Option<(String, oneshot::Sender<()>)>>);

#[tauri::command]
pub fn cancel_update(control: State<'_, DownloadControl>, request_id: String) -> Result<(), String> {
    let mut active = control.0.lock().map_err(err)?;
    if active.as_ref().is_some_and(|(id, _)| id == &request_id) {
        if let Some((_, cancel)) = active.take() { let _ = cancel.send(()); }
    }
    Ok(())
}

async fn native_update(ctx: &AppContext, found: &Found, progress: &tauri::ipc::Channel<Progress>) -> Result<(), String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let asset = found.updater.as_ref().ok_or("The release is missing TwilightUpdater.exe.")?;
    let expected = digest(asset).ok_or("Missing updater SHA-256 checksum.")?;
    let url = format!("{RELEASE_DOWNLOADS}v{}/{UPDATER}", found.version);
    if asset.browser_download_url != url { return Err("Unexpected updater URL.".into()); }
    let dir = ctx.paths.root.join("updates");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let helper = dir.join(UPDATER);
    if !image_matches(&helper, asset.size, expected).unwrap_or(false) {
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(err)?;
        download(&ctx.http, &url, asset.size, expected, &mut temp, |event| { let _ = progress.send(event); }).await?;
        temp.as_file().sync_all().map_err(err)?;
        temp.persist(&helper).map_err(err)?;
    }
    let _ = progress.send(Progress::stage("staging", 0, found.asset.size));
    // Pin the verified file against writes and replacement through CreateProcess.
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    let pinned = options.open(&helper).map_err(err)?;
    if !file_matches(pinned.try_clone().map_err(err)?, asset.size, expected).map_err(err)? {
        return Err("The updater changed before it could start.".into());
    }
    let mut child = tokio::process::Command::new(&helper)
        .arg("--handoff").arg(std::env::current_exe().map_err(err)?)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(err)?;
    drop(pinned);
    let mut lines = BufReader::new(child.stdout.take().ok_or("Missing updater output.")?).lines();
    loop {
        let line = tokio::time::timeout(Duration::from_secs(65), lines.next_line()).await
            .map_err(|_| "Updater timed out.")?.map_err(err)?.ok_or("Updater stopped before it was ready.")?;
        if line == "ready" { break; }
        if let Some(message) = line.strip_prefix("error ") { return Err(message.into()); }
        let _ = progress.send(serde_json::from_str(&line).map_err(err)?);
    }
    child.stdin.take().ok_or("Missing updater input.")?.write_all(b"install\n").await.map_err(err)?;
    Ok(())
}

#[tauri::command]
pub async fn install_update(
    app: tauri::AppHandle, ctx: State<'_, AppContext>, control: State<'_, DownloadControl>, version: String,
    request_id: String, progress: tauri::ipc::Channel<Progress>, automatic: Option<bool>,
) -> Result<&'static str, String> {
    let _guard = ctx
        .updating
        .try_lock()
        .map_err(|_| "An update is already running.")?;
    let running = app.package_info().version.clone();
    let found = latest(&ctx.http, &running).await?.ok_or("Update unavailable.")?;
    if found.version.to_string() != version {
        return Err("The release changed. Check for updates again.".into());
    }
    let kind = found.package;
    if kind == Package::Nsis {
        // `check_update` decided on an unrestricted connection. A metered connection
        // that appeared since then must not start the download by itself; the player
        // can still start it from the prompt.
        if automatic == Some(true) && !signed::unmetered() {
            return Ok("metered");
        }
        let _lifecycle = ctx.activity_guard()?;
        let pending = app.state::<signed::Pending>();
        let (cancel, cancelled) = oneshot::channel();
        *control.0.lock().map_err(err)? = Some((request_id, cancel));
        let result = tokio::select! {
            biased;
            _ = cancelled => Ok("cancelled"),
            result = signed::stage(&ctx, &found, &progress, &pending) => result,
        };
        control.0.lock().map_err(err)?.take();
        return result;
    }
    if replaces_itself(kind) {
        let _exclusive = ctx.lifecycle.try_write().map_err(|_| "Close Minecraft and finish other operations before updating.")?;
        if ctx.uninstalling.load(std::sync::atomic::Ordering::Acquire) {
            return Err("Uninstall is in progress.".into());
        }
        let (cancel, cancelled) = oneshot::channel();
        *control.0.lock().map_err(err)? = Some((request_id, cancel));
        let result = tokio::select! {
            biased;
            _ = cancelled => Ok("cancelled"),
            result = native_update(&ctx, &found, &progress) => result.map(|_| "restarting"),
        };
        control.0.lock().map_err(err)?.take();
        if matches!(result, Ok("restarting")) { app.exit(0); }
        return result;
    }
    let _lifecycle = ctx.activity_guard()?;
    let asset = &found.asset;
    let expected = digest(asset).ok_or("GitHub did not provide a SHA-256 digest.")?;
    if !asset
        .name
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
        || !asset
            .browser_download_url
            .starts_with(RELEASE_DOWNLOADS)
    {
        return Err("Unexpected release asset.".into());
    }
    let dir = ctx.paths.root.join("updates").join(found.version.to_string());
    let mut download_dir = None;
    let dest = match kind {
        Package::Image => image_path().ok_or("AppImage location unavailable.")?,
        Package::Portable | Package::Nsis => unreachable!(),
        _ => {
            std::fs::create_dir_all(&dir).map_err(err)?;
            let mut builder = tempfile::Builder::new();
            builder.prefix("installer-");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                builder.permissions(std::fs::Permissions::from_mode(0o700));
            }
            let private = builder.tempdir_in(&dir).map_err(err)?;
            let dest = private.path().join(&asset.name);
            download_dir = Some(private);
            dest
        }
    };
    let _image_lock = if kind == Package::Image {
        Some(lock_image(&dest)?)
    } else {
        None
    };
    let report = |event| { let _ = progress.send(event); };
    let stage = |name| report(Progress::stage(name, asset.size, asset.size));
    if kind == Package::Image && image_matches(&dest, asset.size, expected).map_err(err)? {
        return Ok("appimage");
    }
    let mut temp = tempfile::NamedTempFile::new_in(dest.parent().ok_or("Missing installation directory.")?).map_err(err)?;
    let (cancel, cancelled) = oneshot::channel();
    *control.0.lock().map_err(err)? = Some((request_id, cancel));
    let result = tokio::select! {
        biased;
        _ = cancelled => Ok(false),
        result = download(&ctx.http, &asset.browser_download_url, asset.size, expected, &mut temp, report) => result.map(|_| true),
    };
    control.0.lock().map_err(err)?.take();
    if !result? { return Ok("cancelled"); }
    temp.as_file().sync_all().map_err(err)?;
    if kind == Package::Image {
        let permissions = std::fs::metadata(&dest).map_err(err)?.permissions();
        temp.as_file().set_permissions(permissions.clone()).map_err(err)?;
        // Linux refuses to execute a file while any handle still has it open for writing.
        let staged = temp.into_temp_path();
        if asset.name == "TwilightLauncher-x86_64.AppImage" || asset.name.ends_with("-Slim.AppImage") {
            stage("dependencies");
            let check = tokio::time::timeout(Duration::from_secs(30),
                tokio::process::Command::new(&*staged)
                    .env_remove("APPIMAGE")
                    .env_remove("APPDIR")
                    .env_remove("LD_LIBRARY_PATH")
                    .env("APPIMAGE_EXTRACT_AND_RUN", "1")
                    .arg("--twilight-check-deps")
                    .kill_on_drop(true)
                    .output()
            ).await.map_err(|_| "Checking AppImage dependencies timed out.")?.map_err(err)?;
            if !check.status.success() {
                return Err(format!("The new AppImage cannot start on this system. {}", String::from_utf8_lossy(&check.stderr).trim()));
            }
        }
        let parent = dest.parent().ok_or("Missing installation directory.")?;
        stage("backup");
        let backup = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
        std::fs::copy(&dest, backup.path()).map_err(err)?;
        backup.as_file().set_permissions(permissions).map_err(err)?;
        backup.as_file().sync_all().map_err(err)?;
        backup.persist(previous_image(&dest)).map_err(err)?;
        stage("installing");
        staged.persist(&dest).map_err(err)?;
        return Ok("appimage");
    }
    stage("installer");
    temp.persist(&dest).map_err(err)?;
    let manager = if kind == Package::Msi { "msiexec.exe" } else { "xdg-open" };
    handoff_package(kind, &ctx.paths.root, &dest, download_dir.ok_or("Missing installer directory.")?, manager.as_ref()).await
}

async fn handoff_package(
    kind: Package, root: &Path, dest: &Path, directory: tempfile::TempDir, manager: &Path,
) -> Result<&'static str, String> {
    let mut command = tokio::process::Command::new(manager);
    match kind {
        Package::Deb | Package::Rpm => {
            // The confirmation dialog can outlive xdg-open. Log cleanup before spawning.
            signed::record_cleanup(root, dest).map_err(err)?;
            if !command.arg(dest).status().await.map_err(err)?.success() {
                return Err("Could not open the system installer.".into());
            }
            let _ = directory.keep();
            Ok("handoff")
        }
        Package::Msi => {
            let status = command.arg("/i").arg(dest).status().await.map_err(err)?;
            match status.code() {
                Some(0 | 3010) => Ok("installed"),
                _ => Err(format!("The Windows installer exited with {status}.")),
            }
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[tokio::test]
    async fn installer_handoff_records_before_open_and_keeps_only_pending_packages() {
        use std::os::unix::fs::PermissionsExt;
        for kind in [Package::Deb, Package::Rpm, Package::Msi] {
            for success in [true, false] {
                let root = tempfile::tempdir().unwrap();
                let manager = root.path().join("fake manager");
                std::fs::write(&manager, r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
printf '%s\n' "$@" > args
if [ "$1" = /i ]; then
    test -f "$2"
    test ! -f updates/cleanup
else
    test -f "$1"
    grep -Fxq -- "$1" updates/cleanup
fi
test ! -f fail
"#).unwrap();
                std::fs::set_permissions(&manager, std::fs::Permissions::from_mode(0o700)).unwrap();
                if !success { std::fs::write(root.path().join("fail"), b"").unwrap(); }
                let dir = tempfile::tempdir_in(root.path()).unwrap();
                let path = dir.path().join("Twilight Launcher");
                std::fs::write(&path, b"payload").unwrap();
                let result = handoff_package(kind, root.path(), &path, dir, &manager).await;
                let msi = kind == Package::Msi;
                assert_eq!(result.is_ok(), success, "{kind:?} {result:?}");
                let args = std::fs::read_to_string(root.path().join("args")).unwrap();
                assert_eq!(args, format!("{}{}\n", if msi { "/i\n" } else { "" }, path.display()));
                assert_eq!(path.exists(), success && !msi);
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn restore_is_exclusive_and_consumes_only_the_previous_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Twilight.AppImage");
        std::fs::write(&path, b"current").unwrap();
        std::fs::write(previous_image(&path), b"previous").unwrap();
        let lock = lock_image(&path).unwrap();
        assert!(restore_image(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"current");
        drop(lock);
        restore_image(&path).unwrap();
        assert!(restore_image(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"previous");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn appimage_lock_serializes_replacement_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("Twilight.AppImage");
        let first = lock_image(&image).unwrap();
        let _inherited = first.0.try_clone().unwrap();
        assert!(lock_image(&image).is_err());
        drop(first);
        let _second = lock_image(&image).unwrap();
    }

    #[test]
    fn data_deletion_only_accepts_the_launcher_data_directory() {
        let parent = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let root = parent.path().join("TwilightLauncher").join("data");
        #[cfg(not(windows))]
        let root = parent.path().join("TwilightLauncher");
        std::fs::create_dir_all(&root).unwrap();
        let detour = parent.path().join("detour");
        std::fs::create_dir(&detour).unwrap();
        let noncanonical = detour.join("..").join(root.strip_prefix(parent.path()).unwrap());
        let canonical = validated_data_root(&noncanonical).unwrap();
        assert_eq!(canonical, root.canonicalize().unwrap());
        assert_ne!(canonical, noncanonical);

        let unrelated = parent.path().join("Minecraft");
        std::fs::create_dir(&unrelated).unwrap();
        assert!(validated_data_root(&unrelated).is_err());
        assert!(validated_data_root(parent.path()).is_err());
    }

    #[test]
    fn detects_an_already_installed_image_by_digest() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("Twilight.AppImage");
        std::fs::write(&image, b"new image").unwrap();
        let digest = hex::encode(Sha256::digest(b"new image"));
        assert!(image_matches(&image, 9, &digest).unwrap());
        assert!(!image_matches(&image, 8, &digest).unwrap());
        std::fs::write(&image, b"old image").unwrap();
        assert!(!image_matches(&image, 9, &digest).unwrap());
    }

    #[test]
    fn setup_is_never_a_portable_payload() {
        let asset = |name: &str| Asset {
            name: name.into(), browser_download_url: String::new(),
            digest: Some(format!("sha256:{}", "a".repeat(64))), size: 1,
        };
        let setup = asset("TwilightLauncher_9.0.0_x64-setup.exe");
        assert!(replaces_itself(Package::Nsis) && replaces_itself(Package::Portable));
        assert!(!replaces_itself(Package::Msi));
        assert!(pick(&[setup.clone()], &[Package::Portable], "x86_64").unwrap().is_none());
        let mut exe = asset("TwilightLauncher-portable-x64.exe");
        assert!(pick(&[exe.clone()], &[Package::Portable], "x86_64").unwrap().is_some());
        exe.digest = None;
        assert!(pick(&[setup, exe], &[Package::Portable], "x86_64").unwrap().is_none());
    }

    /// The asset list of the v1.9.8 release, verbatim. A name change or an extra
    /// bundle in the release must not make `pick` ambiguous or silent.
    #[test]
    fn published_assets_select_one_package_for_every_install_type() {
        let names = [
            "SHA256SUMS.txt",
            "TwilightLauncher-1.9.8-1.x86_64.rpm",
            "TwilightLauncher-portable-x64.exe",
            "TwilightLauncher_1.9.8_amd64-Slim.AppImage",
            "TwilightLauncher_1.9.8_amd64.deb",
            "TwilightLauncher_1.9.8_x64-setup.exe",
            "TwilightLauncher_1.9.8_x64-setup.exe.sig",
            "TwilightLauncher_1.9.8_x64_en-US.msi",
            "TwilightUpdater.exe",
        ];
        check_packages(&names);
        check_packages(&[
            "TwilightLauncher-x86_64-Slim.AppImage", "TwilightLauncher-amd64.deb",
            "TwilightLauncher-x86_64.rpm", "TwilightLauncher-x64.msi",
            "TwilightLauncher-x64-setup.exe", "TwilightLauncher-x64-setup.exe.sig",
            "TwilightLauncher-portable-x64.exe", "TwilightUpdater.exe", "SHA256SUMS.txt",
        ]);
    }

    fn check_packages(names: &[&str]) {
        let assets: Vec<Asset> = names
            .iter()
            .map(|name| Asset {
                name: (*name).into(),
                browser_download_url: String::new(),
                digest: Some(format!("sha256:{}", "a".repeat(64))),
                size: 1,
            })
            .collect();
        for package in [
            Package::Image,
            Package::Deb,
            Package::Rpm,
            Package::Msi,
            Package::Nsis,
            Package::Portable,
        ] {
            let (chosen, asset) = pick(&assets, &[package], "x86_64")
                .unwrap()
                .unwrap_or_else(|| panic!("{package:?} matched no asset"));
            assert_eq!(chosen, package);
            assert!(matches_asset(&asset.name, package, "x86_64"), "{package:?} picked {}", asset.name);
        }
        assert!(pick(&assets, &[Package::Image], "aarch64").unwrap().is_none());
    }

    /// A copy the launcher wrote more than an hour ago; `discard` will not spare it.
    fn age(path: &Path) {
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60);
        std::fs::File::options().write(true).open(path).unwrap()
            .set_modified(old).unwrap();
    }

    #[test]
    fn cleanup_record_removes_files_and_directories_only() {
        let root = tempfile::tempdir().unwrap();
        let updates = root.path().join("updates");
        let wrapper = updates.join("1.9.9").join("installer-a");
        std::fs::create_dir_all(&wrapper).unwrap();
        let payload = wrapper.join("payload.deb");
        std::fs::write(&payload, b"x").unwrap();
        let kept = updates.join("kept.exe");
        std::fs::write(&kept, b"y").unwrap();
        #[cfg(unix)]
        let (link, outside) = {
            let outside = root.path().join("outside");
            std::fs::create_dir(&outside).unwrap();
            std::fs::write(outside.join("keep"), b"z").unwrap();
            let link = updates.join("link");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            (link, outside)
        };
        age(&payload);
        age(&kept);
        let mut lines = format!("{}\n{}\n", payload.display(), kept.display());
        #[cfg(unix)]
        {
            lines.push_str(&format!("{}\n", link.display()));
        }
        // The record an earlier release wrote is drained too.
        std::fs::write(updates.join("signed-cleanup"), format!("{}\n", kept.display())).unwrap();
        std::fs::write(updates.join("cleanup"), lines).unwrap();

        signed::sweep_kept(root.path());

        assert!(!payload.exists());
        assert!(!wrapper.exists(), "the empty installer directory goes with it");
        assert!(!kept.exists());
        assert!(!updates.join("cleanup").exists());
        assert!(!updates.join("signed-cleanup").exists());
        #[cfg(unix)]
        {
            // A recorded symlink is unlinked, never followed.
            assert!(std::fs::symlink_metadata(&link).is_err());
            assert!(outside.join("keep").is_file());
        }
    }

    #[test]
    fn cleanup_spares_a_copy_that_may_still_be_installing() {
        let root = tempfile::tempdir().unwrap();
        let updates = root.path().join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let fresh = updates.join("fresh.deb");
        let stale = updates.join("stale.deb");
        for path in [&fresh, &stale] {
            std::fs::write(path, b"package").unwrap();
        }
        age(&stale);
        let record = updates.join("cleanup");
        std::fs::write(&record, format!("{}\n{}\n", fresh.display(), stale.display())).unwrap();

        signed::sweep_kept(root.path());

        // The player may still be looking at the confirmation for this one.
        assert!(fresh.exists());
        assert!(!stale.exists());
        let remaining = std::fs::read_to_string(&record).unwrap();
        assert!(remaining.contains(fresh.to_str().unwrap()));
        assert!(!remaining.contains(stale.to_str().unwrap()));
    }

    #[test]
    fn cleanup_never_recursively_deletes_outside_the_updates_dir() {
        let root = tempfile::tempdir().unwrap();
        let updates = root.path().join("updates").join("1.9.9");
        std::fs::create_dir_all(&updates).unwrap();
        // An installer-named directory somewhere else entirely.
        let foreign = root.path().join("installer-foreign");
        std::fs::create_dir_all(&foreign).unwrap();
        std::fs::write(foreign.join("keep.txt"), b"keep").unwrap();
        // A genuine recorded wrapper inside the updates dir.
        let wrapper = updates.join("installer-a");
        std::fs::create_dir_all(&wrapper).unwrap();
        std::fs::write(wrapper.join("payload.deb"), b"x").unwrap();
        let record = root.path().join("updates").join("cleanup");
        std::fs::write(&record, format!("{}\n{}\n", foreign.display(), wrapper.display())).unwrap();

        signed::sweep_kept(root.path());

        // The foreign directory and its contents survive untouched, while
        // the recorded wrapper inside updates/ is removed recursively.
        assert!(foreign.join("keep.txt").is_file());
        assert!(!wrapper.exists());
    }

    #[test]
    fn chooses_matching_format_and_architecture() {
        assert!(matches_asset(
            "TwilightLauncher_2.0.0_amd64.AppImage",
            Package::Image,
            "x86_64"
        ));
        assert!(!matches_asset(
            "TwilightLauncher_2.0.0_arm64.AppImage",
            Package::Image,
            "x86_64"
        ));
        assert!(!matches_asset(
            "TwilightLauncher-portable-x64.exe",
            Package::Nsis,
            "x86_64"
        ));
        assert!(matches_asset(
            "TwilightLauncher_2.0.0_x64-setup.exe",
            Package::Nsis,
            "x86_64"
        ));
    }
}
