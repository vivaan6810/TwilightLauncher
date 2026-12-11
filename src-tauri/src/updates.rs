use crate::AppContext;
use reqwest::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{io::{Read, Write}, path::{Path, PathBuf}, time::Duration};
use tauri::{
    utils::{config::BundleType, platform::bundle_type},
    State,
};

const LATEST: &str = "https://api.github.com/repos/vivaan6810/minecraftlauncher/releases/latest";
const RELEASE_DOWNLOADS: &str = "https://github.com/vivaan6810/minecraftlauncher/releases/download/";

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
    version: String,
    previous_failure: bool,
    pending: bool,
    size: u64,
    changelog: String,
}

#[tauri::command]
pub async fn check_update(ctx: State<'_, AppContext>) -> Result<Option<AvailableUpdate>, String> {
    if installed() == Some(Package::Portable) && portable_pending(&portable_lock(&ctx.paths.root)) {
        return Ok(Some(AvailableUpdate { version: String::new(), previous_failure: false, pending: true, size: 0, changelog: String::new() }));
    }
    Ok(latest(&ctx.http).await?.map(|(v, kind, asset, changelog)| {
        let version = v.to_string();
        let dir = ctx.paths.root.join("updates").join(&version);
        let previous_failure = kind == Package::Portable && dir.join("portable-failed").is_file();
        AvailableUpdate { version, previous_failure, pending: false, size: asset.size, changelog }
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
    let path = image_path().ok_or("AppImage location unavailable.")?;
    let _image_lock = lock_image(&path)?;
    std::fs::rename(previous_image(&path), &path).map_err(err)
}

#[tauri::command]
pub async fn install_update(ctx: State<'_, AppContext>, version: String) -> Result<(), String> {
    let _guard = ctx
        .updating
        .try_lock()
        .map_err(|_| "An update is already running.")?;
    let (available, kind, asset, _) = latest(&ctx.http).await?.ok_or("Update unavailable.")?;
    if available.to_string() != version {
        return Err("The release changed. Reopen the launcher to check again.".into());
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
    if kind == Package::Image && image_matches(&dest, asset.size, expected).map_err(err)? {
        return Ok(());
    }
    let mut temp = tempfile::NamedTempFile::new_in(dest.parent().ok_or("Missing installation directory.")?).map_err(err)?;
    let mut response = ctx
        .http
        .get(&asset.browser_download_url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .map_err(err)?
        .error_for_status()
        .map_err(err)?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(err)? {
        size += chunk.len() as u64;
        if size > asset.size {
            return Err("Unexpected download length.".into());
        }
        temp.write_all(&chunk).map_err(err)?;
        hash.update(&chunk);
    }
    if size == 0 || size != asset.size || hex::encode(hash.finalize()) != expected {
        return Err("The downloaded update failed verification.".into());
    }
    temp.as_file().sync_all().map_err(err)?;
    if kind == Package::Portable {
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
        return Ok(());
    }
    if kind == Package::Image {
        let permissions = std::fs::metadata(&dest).map_err(err)?.permissions();
        temp.as_file().set_permissions(permissions.clone()).map_err(err)?;
        // Linux refuses to execute a file while any handle still has it open for writing.
        let staged = temp.into_temp_path();
        if asset.name.ends_with("-Slim.AppImage") {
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
        let backup = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
        std::fs::copy(&dest, backup.path()).map_err(err)?;
        backup.as_file().set_permissions(permissions).map_err(err)?;
        backup.as_file().sync_all().map_err(err)?;
        backup.persist(previous_image(&dest)).map_err(err)?;
        staged.persist(&dest).map_err(err)?;
        return Ok(());
    }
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
        Package::Msi => std::process::Command::new("msiexec.exe")
            .arg("/i")
            .arg(dest)
            .spawn()
            .map(|_| ())
            .map_err(err),
        Package::Nsis => std::process::Command::new(dest)
            .spawn()
            .map(|_| ())
            .map_err(err),
        Package::Portable => unreachable!(),
    };
    if handoff.is_ok() {
        if let Some(private) = download_dir { let _ = private.keep(); }
    }
    handoff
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
