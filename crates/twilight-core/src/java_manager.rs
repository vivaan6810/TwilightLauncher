use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use serde::Deserialize;

use crate::models::JavaRuntimeInfo;
use crate::paths::LauncherPaths;

/// Fallback Java major version heuristic when Mojang's `javaVersion.majorVersion` is absent.
/// - `1.0` ..= `1.16.5`  -> Java 8
/// - `1.17` ..= `1.20.4` -> Java 17
/// - `1.20.5` ..= `1.21.x` (and `24w*` / `25w*` snapshots) -> Java 21
/// - `26.x+` (and `26w*`+ unobfuscated drops) -> Java 25
pub fn required_java_major_for_mc(mc_version: &str) -> u32 {
    let version = mc_version.trim();
    if let Some((year, week)) = version.split_once('w') {
        if year.len() == 2 && year.bytes().all(|b| b.is_ascii_digit()) && !week.is_empty() {
            return match year {
                y if y >= "26" => 25,
                y if y >= "24" => 21,
                y if y >= "21" => 17,
                _ => 8,
            };
        }
    }

    // Year-based releases and unknown versions use the latest supported runtime.
    let Some(rest) = version.strip_prefix("1.") else { return 25 };
    let mut parts = rest.split('.').map(|part| {
        part.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u32>().ok()
    });
    let minor = parts.next().flatten().unwrap_or(21);
    let patch = parts.next().flatten().unwrap_or(0);
    match (minor, patch) {
        (0..=16, _) => 8,
        (17..=19, _) | (20, 0..=4) => 17,
        _ => 21,
    }
}

#[derive(Debug, Deserialize)]
struct AdoptiumAvailableReleases {
    available_lts_releases: Vec<u32>,
    most_recent_feature_release: Option<u32>,
}

/// Queries Adoptium for supported Java major versions (always including 8, 17, 21, 25 plus any newer LTS/feature releases).
pub async fn fetch_available_java_majors(client: &reqwest::Client) -> Vec<u32> {
    let mut majors = vec![8, 17, 21, 25];
    let url = "https://api.adoptium.net/v3/info/available_releases";
    if let Ok(info) = crate::fetch_json::<AdoptiumAvailableReleases>(client, url).await {
        majors.extend(info.available_lts_releases.into_iter().filter(|&v| v >= 8 && v != 11));
        majors.extend(info.most_recent_feature_release.filter(|&v| v > 25));
    }
    majors.sort_unstable();
    majors.dedup();
    majors
}

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
    version: AdoptiumVersionData,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: AdoptiumPackage,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackage {
    /// Plural SHA-256 of the archive, as published by Adoptium (`binary.package.checksum`).
    checksum: Option<String>,
    link: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct AdoptiumVersionData {
    semver: String,
}

pub fn java_binary_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "javaw.exe"
    } else {
        "java"
    }
}

pub fn list_installed_portable_javas(paths: &LauncherPaths) -> Vec<JavaRuntimeInfo> {
    let Ok(entries) = std::fs::read_dir(paths.shared_java_dir()) else { return Vec::new() };
    let mut list: Vec<_> = entries.flatten().filter_map(|entry| {
        let folder = entry.path();
        if !folder.is_dir() || entry.file_name().to_string_lossy().starts_with(".temurin-") {
            return None; // Never offer an unfinished extraction.
        }
        let major = entry.file_name().to_string_lossy().split('-').nth(1).and_then(|v| v.parse().ok()).unwrap_or(25);
        installed_runtime(&folder, major)
    }).collect();
    list.sort_by_key(|j| j.major_version);
    list
}

fn installed_runtime(folder: &Path, major: u32) -> Option<JavaRuntimeInfo> {
    let exe = find_java_executable_in_dir(folder)?;
    let version = std::fs::read_to_string(folder.join(".semver")).unwrap_or_default();
    let label = if version.trim().is_empty() { folder.file_name()?.to_string_lossy().into_owned() }
        else { version.trim().to_owned() };
    Some(runtime_info(major, label, &exe))
}

fn runtime_info(major_version: u32, version_string: String, exe: &Path) -> JavaRuntimeInfo {
    JavaRuntimeInfo {
        major_version, version_string,
        vendor: "Eclipse Temurin (Portable)".into(),
        executable_path: exe.to_string_lossy().into_owned(),
        managed_portable: true,
    }
}

fn find_java_executable_in_dir(dir: &Path) -> Option<PathBuf> {
    let binary = Path::new("bin").join(java_binary_name());
    walkdir::WalkDir::new(dir).max_depth(4).into_iter().flatten()
        .find(|entry| entry.file_type().is_file() && entry.path().ends_with(&binary))
        .map(walkdir::DirEntry::into_path)
}

/// Ensures an isolated portable OpenJDK runtime (`shared/java/temurin-{major}`) exists
/// for the requested Java major version (8, 17, 21, 25, or newer), downloading from Adoptium if needed.
pub async fn ensure_portable_java(
    client: &reqwest::Client,
    paths: &LauncherPaths,
    major_version: u32,
) -> Result<JavaRuntimeInfo> {
    let java_root = paths.shared_java_dir();
    let target_dir = java_root.join(format!("temurin-{major_version}"));
    if let Some(info) = installed_runtime(&target_dir, major_version) {
        return Ok(info);
    }

    let adoptium_os = match std::env::consts::OS {
        "windows" => "windows",
        "macos" => "mac",
        _ => "linux",
    };
    let adoptium_arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x64" };

    // Prefer JRE for lightweight footprint; fall back to JDK if Adoptium only published JDK builds for a brand-new release
    let mut selected_asset: Option<AdoptiumAsset> = None;
    for image_type in ["jre", "jdk"] {
        let api_url = format!(
            "https://api.adoptium.net/v3/assets/latest/{major_version}/hotspot?architecture={adoptium_arch}&image_type={image_type}&os={adoptium_os}&vendor=eclipse"
        );
        if let Ok(assets) = crate::fetch_json::<Vec<AdoptiumAsset>>(client, &api_url).await {
            selected_asset = assets.into_iter().next();
            if selected_asset.is_some() { break; }
        }
    }

    let first = selected_asset.with_context(|| {
        format!("No portable OpenJDK {major_version} found for {adoptium_os}/{adoptium_arch}")
    })?;

    tokio::fs::create_dir_all(&java_root).await?;
    let archive_bytes = client
        .get(&first.binary.package.link)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let package = first.binary.package;
    let label = first.version.semver;
    tokio::task::spawn_blocking(move || -> Result<JavaRuntimeInfo> {
        use sha2::{Digest, Sha256};
        let expected = package.checksum.filter(|s| s.len() == 64)
            .context("Adoptium did not publish a checksum for portable OpenJDK")?;
        anyhow::ensure!(
            hex::encode(Sha256::digest(&archive_bytes)).eq_ignore_ascii_case(&expected),
            "Portable OpenJDK archive failed its SHA-256 check"
        );
        // Unpack beside the final folder and swap it in, so an interrupted
        // extraction cannot leave a half-written runtime that looks usable.
        let stage = tempfile::Builder::new().prefix(".temurin-").tempdir_in(&java_root)?;
        let staging = stage.path().join("runtime");
        std::fs::create_dir_all(&staging)?;
        let cursor = std::io::Cursor::new(archive_bytes);
        if package.name.ends_with(".zip") {
            zip::ZipArchive::new(cursor)?.extract(&staging)?;
        } else if package.name.ends_with(".tar.gz") || package.name.ends_with(".tgz") {
            tar::Archive::new(flate2::read::GzDecoder::new(cursor)).unpack(&staging)?;
        } else {
            anyhow::bail!("Unsupported portable OpenJDK archive");
        }
        let exe = find_java_executable_in_dir(&staging)
            .context("Extracted portable OpenJDK archive did not contain bin/java")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))?;
        }
        let _ = std::fs::write(staging.join(".semver"), &label);
        if target_dir.try_exists()? {
            std::fs::remove_dir_all(&target_dir)?;
        }
        std::fs::rename(&staging, &target_dir)?;
        Ok(runtime_info(major_version, label, &target_dir.join(exe.strip_prefix(&staging)?)))
    }).await?
}
