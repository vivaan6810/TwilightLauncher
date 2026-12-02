use crate::AppContext;
use reqwest::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io::Write, path::PathBuf, time::Duration};
use tauri::{
    utils::{config::BundleType, platform::bundle_type},
    State,
};

const LATEST: &str = "https://api.github.com/repos/vivo6810/minecraftlauncher/releases/latest";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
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

async fn latest(http: &Client) -> Result<Option<(Version, Package, Asset)>, String> {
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
    Ok(Some((version, package, asset)))
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn check_update(ctx: State<'_, AppContext>) -> Result<Option<String>, String> {
    Ok(latest(&ctx.http).await?.map(|(v, _, _)| v.to_string()))
}

#[tauri::command]
pub async fn install_update(ctx: State<'_, AppContext>, version: String) -> Result<(), String> {
    let _guard = ctx
        .updating
        .try_lock()
        .map_err(|_| "An update is already running.")?;
    let (available, kind, asset) = latest(&ctx.http).await?.ok_or("Update unavailable.")?;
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
            .starts_with("https://github.com/vivo6810/minecraftlauncher/releases/download/")
    {
        return Err("Unexpected release asset.".into());
    }
    let dir = ctx.paths.root.join("updates").join(available.to_string());
    let dest = if kind == Package::Image {
        image_path().ok_or("AppImage location unavailable.")?
    } else {
        std::fs::create_dir_all(&dir).map_err(err)?;
        dir.join(&asset.name)
    };
    let mut temp =
        tempfile::NamedTempFile::new_in(dest.parent().ok_or("Missing installation directory.")?)
            .map_err(err)?;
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
    if kind == Package::Image {
        temp.as_file()
            .set_permissions(std::fs::metadata(&dest).map_err(err)?.permissions())
            .map_err(err)?;
    }
    temp.as_file().sync_all().map_err(err)?;
    temp.persist(&dest).map_err(err)?;
    match kind {
        Package::Image => Ok(()),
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
        Package::Portable => {
            // Windows locks a running executable. Stage next to it and replace on exit.
            let exe = std::env::current_exe().map_err(err)?;
            let mut staged =
                tempfile::NamedTempFile::new_in(exe.parent().ok_or("Missing portable folder.")?)
                    .map_err(err)?;
            std::io::copy(
                &mut std::fs::File::open(dest).map_err(err)?,
                staged.as_file_mut(),
            )
            .map_err(err)?;
            staged.as_file().sync_all().map_err(err)?;
            let (_, from) = staged.keep().map_err(err)?;
            let run=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",
                "Wait-Process -Id $env:TWILIGHT_UPDATE_PID -ErrorAction SilentlyContinue; [IO.File]::Replace($env:TWILIGHT_UPDATE_FROM,$env:TWILIGHT_UPDATE_TO,$null)"])
                .env("TWILIGHT_UPDATE_PID",std::process::id().to_string()).env("TWILIGHT_UPDATE_FROM",&from).env("TWILIGHT_UPDATE_TO",exe).spawn();
            if let Err(e) = run {
                let _ = std::fs::remove_file(from);
                return Err(err(e));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
