use crate::AppContext;
use twilight_core::update_download::{download, Progress};
use tokio::sync::oneshot;
use reqwest::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::Read, path::{Path, PathBuf}, process::{Command, Stdio}, time::Duration};
use tauri::{
    utils::{config::BundleType, platform::bundle_type},
    State,
};

const LATEST: &str = "https://api.github.com/repos/vivaan6810/TwilightLauncher/releases/latest";
const RELEASE_DOWNLOADS: &str = "https://github.com/vivaan6810/TwilightLauncher/releases/download/";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}

#[derive(PartialEq, Copy, Clone)]
enum Package {
    Image,
    Deb,
    Rpm,
    Msi,
    Nsis,
    Portable,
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
            let dir = std::env::current_exe().map_err(|error| error.to_string())?.parent()
                .ok_or("Could not locate the installed launcher directory.")?.to_path_buf();
            let uninstaller = ["uninstall.exe", "unins000.exe"].iter().map(|name| dir.join(name))
                .find(|path| path.is_file()).ok_or("Could not locate the NSIS uninstaller.")?;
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
    let mut command = Command::new("powershell.exe");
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

async fn latest(http: &Client) -> Result<Option<(Version, Package, Asset, String)>, String> {
    let Some(package) = installed() else {
        return Ok(None);
    };
    let release: Release = http
        .get(LATEST)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(err)?
        .error_for_status()
        .map_err(err)?
        .json()
        .await
        .map_err(err)?;
    let version = Version::parse(release.tag_name.trim_start_matches('v')).map_err(err)?;
    if version <= Version::parse(env!("CARGO_PKG_VERSION")).map_err(err)? || !version.pre.is_empty()
    {
        return Ok(None);
    }
    let mut assets = release
        .assets
        .into_iter()
        .filter(|a| matches_asset(&a.name, package, std::env::consts::ARCH));
    let Some(asset) = assets.next() else {
        return Ok(None);
    };
    if assets.next().is_some() {
        return Err("Ambiguous update package.".into());
    }
    Ok(Some((version, package, asset, release.body.unwrap_or_default())))
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
pub struct AvailableUpdate {
    package: String,
    version: String,
    previous_failure: bool,
    pending: bool,
    size: u64,
    changelog: String,
}

#[tauri::command]
pub async fn check_update(ctx: State<'_, AppContext>) -> Result<Option<AvailableUpdate>, String> {
    if installed() == Some(Package::Portable) && portable_pending(&portable_lock(&ctx.paths.root)) {
        return Ok(Some(AvailableUpdate { package: String::new(), version: String::new(), previous_failure: false, pending: true, size: 0, changelog: String::new() }));
    }
    Ok(latest(&ctx.http).await?.map(|(v, kind, asset, changelog)| {
        let version = v.to_string();
        let dir = ctx.paths.root.join("updates").join(&version);
        let previous_failure = kind == Package::Portable && dir.join("portable-failed").is_file();
        AvailableUpdate { package: asset.name, version, previous_failure, pending: false, size: asset.size, changelog }
    }))
}

// Windows denies a second open while the helper holds its exclusive handle.
fn portable_lock(root: &std::path::Path) -> PathBuf {
    root.join("updates").join("portable.lock")
}

fn portable_pending(lock: &std::path::Path) -> bool {
    matches!(std::fs::File::open(lock), Err(e) if e.raw_os_error() == Some(32))
}

fn image_sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}

fn previous_image(path: &Path) -> PathBuf {
    image_sidecar(path, ".previous")
}

fn lock_image(path: &Path) -> Result<std::fs::File, String> {
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
        .open(image_sidecar(path, ".update-lock")).map_err(err)?;
    lock.try_lock().map_err(|error| format!("Could not lock the AppImage for an update or restore: {error}"))?;
    Ok(lock)
}

fn image_matches(path: &Path, size: u64, expected: &str) -> std::io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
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
    Ok(hex::encode(hash.finalize()) == expected)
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
    let _image_lock = lock_image(&path)?;
    std::fs::rename(previous_image(&path), &path).map_err(err)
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

#[tauri::command]
pub async fn install_update(
    ctx: State<'_, AppContext>, control: State<'_, DownloadControl>, version: String,
    request_id: String, progress: tauri::ipc::Channel<Progress>,
) -> Result<&'static str, String> {
    let _guard = ctx
        .updating
        .try_lock()
        .map_err(|_| "An update is already running.")?;
    let _lifecycle = ctx.activity_guard()?;
    let (available, kind, asset, _) = latest(&ctx.http).await?.ok_or("Update unavailable.")?;
    if available.to_string() != version {
        return Err("The release changed. Check for updates again.".into());
    }
    let expected = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .ok_or("GitHub did not provide a SHA-256 digest.")?;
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
    let dir = ctx.paths.root.join("updates").join(available.to_string());
    let mut download_dir = None;
    let dest = match kind {
        Package::Image => image_path().ok_or("AppImage location unavailable.")?,
        Package::Portable => {
            std::fs::create_dir_all(&dir).map_err(err)?;
            std::env::current_exe().map_err(err)?
        }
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
    if kind == Package::Portable {
        stage("staging");
        let staged = temp.into_temp_path();
        let mut helper = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", include_str!("portable-update.ps1")])
            .env("TWILIGHT_UPDATE_PID", std::process::id().to_string())
            .env("TWILIGHT_UPDATE_FROM", &*staged)
            .env("TWILIGHT_UPDATE_TO", &dest)
            .env("TWILIGHT_UPDATE_DIGEST", expected)
            .env("TWILIGHT_UPDATE_FAILURE", dir.join("portable-failed"))
            .env("TWILIGHT_UPDATE_LOCK", portable_lock(&ctx.paths.root))
            .stdout(std::process::Stdio::piped())
            .spawn().map_err(err)?;
        use std::io::BufRead;
        let output = helper.stdout.take().ok_or("Missing helper output.")?;
        let mut ready = String::new();
        std::io::BufReader::new(output).read_line(&mut ready).map_err(err)?;
        if ready.trim() != "ready" {
            return Err("Another portable update is pending, or its helper could not start.".into());
        }
        staged.keep().map_err(err)?;
        return Ok("portable");
    }
    if kind == Package::Image {
        let permissions = std::fs::metadata(&dest).map_err(err)?.permissions();
        temp.as_file().set_permissions(permissions.clone()).map_err(err)?;
        // Linux refuses to execute a file while any handle still has it open for writing.
        let staged = temp.into_temp_path();
        if asset.name.ends_with("-Slim.AppImage") {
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
    let handoff = match kind {
        Package::Image => unreachable!(),
        Package::Deb | Package::Rpm => tokio::process::Command::new("xdg-open")
            .arg(&dest)
            .status()
            .await
            .map_err(err)?
            .success()
            .then_some(())
            .ok_or("Could not open the system installer.".into()),
        Package::Msi => {
            let status = tokio::process::Command::new("msiexec.exe")
                .arg("/i")
                .arg(dest)
                .status()
                .await
                .map_err(err)?;
            if matches!(status.code(), Some(0 | 3010)) {
                Ok(())
            } else {
                Err(format!("The Windows installer exited with {status}."))
            }
        }
        Package::Nsis => {
            let status = tokio::process::Command::new(dest)
                .status()
                .await
                .map_err(err)?;
            status.success().then_some(()).ok_or_else(|| format!("The NSIS installer exited with {status}."))
        }
        Package::Portable => unreachable!(),
    };
    if handoff.is_ok() {
        if let Some(private) = download_dir { let _ = private.keep(); }
    }
    handoff.map(|_| if matches!(kind, Package::Deb | Package::Rpm) { "handoff" } else { "installed" })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn appimage_lock_serializes_replacement_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("Twilight.AppImage");
        let first = lock_image(&image).unwrap();
        assert!(lock_image(&image).is_err());
        drop(first);
        assert!(lock_image(&image).is_ok());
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
