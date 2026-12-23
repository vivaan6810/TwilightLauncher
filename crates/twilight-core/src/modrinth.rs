use std::collections::HashSet;
use tokio::sync::watch;
use std::io::Read;
use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::models::{
    DatapackInstallTarget, ModLoaderKind, ModrinthContentKind, ModrinthSearchHit, Profile,
};
use crate::mojang::{download_verified_batch, DownloadTask};
use crate::paths::LauncherPaths;

const MODRINTH_API_V2: &str = "https://api.modrinth.com/v2";

pub mod content;

pub fn content_sha1(path: &std::path::Path) -> Result<String> {
    use sha1::{Digest, Sha1};
    let mut file = std::fs::File::open(path)?;
    anyhow::ensure!(file.metadata()?.len() <= crate::library::MAX_LOCAL_PACK_BYTES, "Content file is too large");
    let mut hash = Sha1::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(hex::encode(hash.finalize()))
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ModrinthSearchResponse {
    pub hits: Vec<ModrinthSearchHit>,
    pub total_hits: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthProjectVersion {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub files: Vec<ModrinthVersionFile>,
    pub dependencies: Vec<ModrinthDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthVersionFile {
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub size: u64,
    pub hashes: ModrinthHashes,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthHashes {
    pub sha1: Option<String>,
    pub sha512: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DependencyType {
    Required,
    Optional,
    Incompatible,
    Embedded,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthDependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    pub dependency_type: DependencyType,
}

#[derive(Debug, Deserialize)]
struct MrpackIndex {
    #[serde(rename = "formatVersion")]
    format_version: u32,
    game: String,
    name: String,
    dependencies: std::collections::HashMap<String, String>,
    files: Vec<MrpackFile>,
}

#[derive(Debug, Deserialize)]
struct MrpackFile {
    env: Option<std::collections::HashMap<String, String>>,
    path: String,
    hashes: ModrinthHashes,
    downloads: Vec<String>,
}

/// Searches Modrinth v2 across Mods, Modpacks, Resource Packs, Shader Packs, or Data Packs.
/// Supports both:
/// - Profile-Scoped mode (`mc_version` & `loader` pre-locked to the active profile)
/// - Universal Home Screen mode (`mc_version = None`, `loader = None`)
pub async fn search_modrinth(
    client: &reqwest::Client,
    query: &str,
    kind: ModrinthContentKind,
    mc_version: Option<&str>,
    loader: Option<ModLoaderKind>,
    limit: u32,
    offset: u32,
) -> Result<ModrinthSearchResponse> {
    let project_type = match kind {
        ModrinthContentKind::Mod => "mod",
        ModrinthContentKind::Modpack => "modpack",
        ModrinthContentKind::Resourcepack => "resourcepack",
        ModrinthContentKind::Shader => "shader",
        ModrinthContentKind::Datapack => "datapack",
    };

    let mut facets: Vec<Vec<String>> = vec![vec![format!("project_type:{project_type}")]];

    if let Some(ver) = mc_version {
        if !ver.is_empty() {
            facets.push(vec![format!("versions:{ver}")]);
        }
    }

    if matches!(kind, ModrinthContentKind::Mod | ModrinthContentKind::Modpack) {
        if let Some(ldr) = loader {
            if ldr != ModLoaderKind::None {
                facets.push(vec![format!("categories:{}", ldr.as_str())]);
            }
        }
    }

    let facets_json = serde_json::to_string(&facets)?;
    let resp: ModrinthSearchResponse = client
        .get(format!("{MODRINTH_API_V2}/search"))
        .query(&[
            ("query", query),
            ("facets", facets_json.as_str()),
            ("limit", &limit.to_string()),
            ("offset", &offset.to_string()),
        ])
        .send()
        .await
        .context("Modrinth search request failed")?
        .error_for_status()?
        .json()
        .await?;

    Ok(resp)
}

#[derive(Debug, Clone, Deserialize)]
pub struct PackReleaseMetadata {
    #[serde(flatten)]
    pub version: ModrinthProjectVersion,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    date_published: String,
}

pub async fn fetch_pack_releases(client: &reqwest::Client, project_id: &str) -> Result<Vec<PackReleaseMetadata>> {
    Ok(client.get(format!("{MODRINTH_API_V2}/project/{project_id}/version"))
        .send().await?.error_for_status()?.json().await?)
}

pub async fn fetch_pack_version(
    client: &reqwest::Client, project_id: &str, version_id: &str,
) -> Result<ModrinthProjectVersion> {
    anyhow::ensure!(!version_id.is_empty() && version_id.bytes().all(|b| b.is_ascii_alphanumeric()), "Invalid version ID");
    let version: ModrinthProjectVersion = client.get(format!("{MODRINTH_API_V2}/version/{version_id}"))
        .send().await?.error_for_status()?.json().await?;
    anyhow::ensure!(version.id == version_id && version.project_id == project_id, "Modpack release mismatch");
    Ok(version)
}

pub async fn fetch_compatible_versions(
    client: &reqwest::Client,
    project_id: &str,
    mc_version: Option<&str>,
    loader: Option<ModLoaderKind>,
) -> Result<Vec<ModrinthProjectVersion>> {
    let mut req = client.get(format!("{MODRINTH_API_V2}/project/{project_id}/version"));
    if let Some(v) = mc_version {
        let ver_json = serde_json::to_string(&vec![v])?;
        req = req.query(&[("game_versions", ver_json)]);
    }
    if let Some(l) = loader {
        if l != ModLoaderKind::None {
            let ldr_json = serde_json::to_string(&vec![l.as_str()])?;
            req = req.query(&[("loaders", ldr_json)]);
        }
    }

    let versions: Vec<ModrinthProjectVersion> = req.send().await?.error_for_status()?.json().await?;
    Ok(versions)
}

/// Recommend a newer release of the same pack, starting from the installed
/// archive's published hash and keeping the installed release channel.
fn pack_archive(version: &ModrinthProjectVersion) -> Option<&ModrinthVersionFile> {
    let mut archives = version.files.iter().filter(|file| file.filename.ends_with(".mrpack"));
    let first = archives.next()?;
    if first.primary { return Some(first); }
    archives.find(|file| file.primary).or(Some(first))
}

pub fn recommended_pack_release<'a>(
    releases: &'a [PackReleaseMetadata],
    installed: &PackReleaseMetadata,
) -> Option<&'a ModrinthProjectVersion> {
    fn archive_hash(release: &PackReleaseMetadata) -> Option<&str> {
        pack_archive(&release.version)?.hashes.sha1.as_deref()
    }
    fn published(release: &PackReleaseMetadata) -> Option<chrono::DateTime<chrono::FixedOffset>> {
        chrono::DateTime::parse_from_rfc3339(&release.date_published).ok()
    }
    let installed_hash = archive_hash(installed)?;
    let installed_date = published(installed)?;
    releases.iter().filter_map(|release| {
        let date = published(release)?;
        (release.version.project_id == installed.version.project_id
            && release.version_type == installed.version_type
            && archive_hash(release).is_some_and(|hash| !hash.eq_ignore_ascii_case(installed_hash))
            && date > installed_date).then_some((date, release))
    }).max_by_key(|(date, _)| *date).map(|(_, release)| &release.version)
}

#[cfg(test)]
#[test]
fn recommends_only_newer_pack_archives_on_the_installed_channel() {
    let release = |id: &str, hash: &str, day: u8, channel: &str| PackReleaseMetadata {
        version_type: channel.into(),
        date_published: format!("2026-01-{day:02}T00:00:00Z"),
        version: ModrinthProjectVersion {
        id: id.into(),
        project_id: "pack".into(),
        name: id.into(),
        version_number: id.into(),
        game_versions: vec![],
        loaders: vec![],
        dependencies: vec![],
        files: vec![ModrinthVersionFile {
            url: String::new(),
            filename: "pack.mrpack".into(),
            primary: true,
            size: 0,
            hashes: ModrinthHashes { sha1: Some(hash.into()), sha512: None },
        }],
        },
    };
    let installed = release("installed", "a", 2, "release");
    let mut primary_later = release("primary later", "a", 6, "release");
    let mut alternate = primary_later.version.files[0].clone();
    alternate.primary = false;
    alternate.hashes.sha1 = Some("other".into());
    primary_later.version.files.insert(0, alternate.clone());
    let mut no_primary = release("no primary", "a", 7, "release");
    no_primary.version.files[0].primary = false;
    no_primary.version.files.push(alternate);
    let candidates = [
        release("older", "b", 1, "release"),
        release("newer", "c", 3, "release"),
        release("same archive", "a", 4, "release"),
        release("beta", "d", 5, "beta"),
        primary_later,
        no_primary,
    ];
    assert_eq!(recommended_pack_release(&candidates, &installed).unwrap().id, "newer");
}

/// Installs a Mod, Resource Pack, Shader Pack, or Data Pack into the target profile.
/// - Mods recursively resolve `required` Modrinth dependencies into `<profile>/mods/`.
/// - Only AllWorlds packs are staged in datapacks_global for future worlds.
pub async fn install_content_into_profile(
    client: &reqwest::Client,
    paths: &LauncherPaths,
    profile: &Profile,
    project_id: &str,
    kind: ModrinthContentKind,
    datapack_target: Option<DatapackInstallTarget>,
) -> Result<Vec<String>> {
    let profile_dir = paths.ensure_profile_layout(&profile.id)?;
    let loader_filter = match kind {
        ModrinthContentKind::Mod => Some(profile.loader),
        _ => None,
    };

    let mut installed_files = Vec::new();
    let mut visited = HashSet::new();
    let mut stack = vec![project_id.to_string()];

    while let Some(current_proj) = stack.pop() {
        if !visited.insert(current_proj.clone()) {
            continue;
        }

        let versions = fetch_compatible_versions(
            client,
            &current_proj,
            Some(&profile.mc_version),
            loader_filter,
        )
        .await?;

        let chosen = versions.first().with_context(|| {
            format!(
                "No compatible Modrinth version found for project {current_proj} on MC {}",
                profile.mc_version
            )
        })?;

        let file = chosen
            .files
            .iter()
            .find(|f| f.primary)
            .or_else(|| chosen.files.first())
            .context("Modrinth version has no downloadable files")?;

        let safe_filename = std::path::Path::new(&file.filename)
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid Modrinth filename")?
            .to_string();

        match kind {
            ModrinthContentKind::Mod => {
                let dest = profile_dir.join("mods").join(&safe_filename);
                download_verified_batch(
                    client,
                    vec![DownloadTask {
                        url: file.url.clone(),
                        destination: dest,
                        expected_sha1: file.hashes.sha1.clone(),
                        label: safe_filename.clone(),
                    }],
                    1,
                    |_, _, _| {},
                )
                .await?;
                installed_files.push(safe_filename);

                for dep in &chosen.dependencies {
                    if dep.dependency_type == DependencyType::Required {
                        if let Some(dep_proj) = &dep.project_id {
                            stack.push(dep_proj.clone());
                        }
                    }
                }
            }
            ModrinthContentKind::Resourcepack => {
                let dest = profile_dir.join("resourcepacks").join(&safe_filename);
                download_verified_batch(
                    client,
                    vec![DownloadTask {
                        url: file.url.clone(),
                        destination: dest,
                        expected_sha1: file.hashes.sha1.clone(),
                        label: safe_filename.clone(),
                    }],
                    1,
                    |_, _, _| {},
                )
                .await?;
                installed_files.push(safe_filename);
            }
            ModrinthContentKind::Shader => {
                let dest = profile_dir.join("shaderpacks").join(&safe_filename);
                download_verified_batch(
                    client,
                    vec![DownloadTask {
                        url: file.url.clone(),
                        destination: dest,
                        expected_sha1: file.hashes.sha1.clone(),
                        label: safe_filename.clone(),
                    }],
                    1,
                    |_, _, _| {},
                )
                .await?;
                installed_files.push(safe_filename);
            }
            ModrinthContentKind::Datapack => {
                let target = datapack_target
                    .clone()
                    .unwrap_or(DatapackInstallTarget::AllWorlds);
                // An empty world list used to download the archive, copy it into
                // nothing, delete the staging file and still report success.
                if let DatapackInstallTarget::SpecificWorlds(worlds) = &target {
                    anyhow::ensure!(
                        !worlds.is_empty(),
                        "Choose at least one world for this data pack"
                    );
                }
                // A rejected per-world install must not leave the pack enabled globally.
                let staging = match &target {
                    DatapackInstallTarget::SpecificWorlds(_) => Some(tempfile::tempdir_in(&profile_dir)?),
                    DatapackInstallTarget::AllWorlds => None,
                };
                let staging_file = match &staging {
                    Some(dir) => dir.path().join(&safe_filename),
                    None => profile_dir.join("datapacks_global").join(&safe_filename),
                };
                download_verified_batch(
                    client,
                    vec![DownloadTask {
                        url: file.url.clone(),
                        destination: staging_file.clone(),
                        expected_sha1: file.hashes.sha1.clone(),
                        label: safe_filename.clone(),
                    }],
                    1,
                    |_, _, _| {},
                )
                .await?;

                match target {
                    DatapackInstallTarget::AllWorlds => {
                        sync_global_datapacks_to_worlds(&profile_dir, &paths.checked_saves_dir(&profile.id)?)?;
                    }
                    DatapackInstallTarget::SpecificWorlds(worlds) => {
                        for world in worlds {
                            let dir = crate::snapshots::world_path(paths, &profile.id, &world)?.join("datapacks");
                            if !crate::paths::plain_directory(&dir)? {
                                std::fs::create_dir(&dir)?;
                            }
                            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
                            std::io::copy(&mut std::fs::File::open(&staging_file)?, &mut temp)?;
                            temp.persist(dir.join(&safe_filename))?;
                        }
                    }
                }
                installed_files.push(safe_filename);
            }
            ModrinthContentKind::Modpack => {
                anyhow::bail!("Use install_modpack_as_new_profile for .mrpack modpacks");
            }
        }
    }

    Ok(installed_files)
}

/// Syncs staged `"All Worlds"` Data Packs from `<profile>/datapacks_global/` into every
/// world inside the profile's saves folder (called on install and before every game launch).
///
/// The saves folder is passed in rather than assumed: a Rust Edition profile keeps
/// its worlds in Horizon's instance folder, not in `<profile>/saves`
/// (`LauncherPaths::saves_dir`).
pub fn sync_global_datapacks_to_worlds(profile_dir: &Path, saves_dir: &Path) -> Result<()> {
    let global_dir = profile_dir.join("datapacks_global");
    if !global_dir.exists() || !saves_dir.exists() || global_dir.is_symlink() || saves_dir.is_symlink() {
        return Ok(());
    }

    let staged: Vec<PathBuf> = std::fs::read_dir(&global_dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()) && p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")))
        .collect();

    if staged.is_empty() {
        return Ok(());
    }

    for world_entry in std::fs::read_dir(&saves_dir)?.flatten() {
        let world_path = world_entry.path();
        if crate::paths::is_plain_dir(&world_entry.metadata()?) {
            let dp_dir = world_path.join("datapacks");
            if crate::paths::plain_directory(&dp_dir).is_err() { continue; }
            std::fs::create_dir_all(&dp_dir)?;
            // Verify the directory is still inside the world after creation.
            let world_real = world_path.canonicalize()?;
            if !dp_dir.canonicalize()?.starts_with(&world_real) { continue; }
            for pack in &staged {
                if let Some(name) = pack.file_name() {
                    let target = dp_dir.join(name);
                    if !target.try_exists()? && !dp_dir.join(format!("{}.disabled", name.to_string_lossy())).try_exists()? {
                        let mut temp = tempfile::NamedTempFile::new_in(&dp_dir)?;
                        std::io::copy(&mut std::fs::File::open(pack)?, &mut temp)?;
                        temp.persist_noclobber(target)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Downloads a Modrinth `.mrpack` modpack and creates a brand-new standalone Profile
/// configured with the modpack's exact Minecraft version, Mod Loader, mods, and overrides.
pub async fn install_modpack_as_new_profile(
    client: &reqwest::Client,
    paths: &LauncherPaths,
    project_id: &str,
    custom_profile_name: Option<String>,
    default_ram_mb: u32,
) -> Result<Profile> {
    let versions = fetch_compatible_versions(client, project_id, None, None).await?;
    let latest = versions
        .first()
        .context("Modpack project has no published versions")?;
    install_pack_version(client, paths, latest, custom_profile_name, default_ram_mb).await
}

pub async fn install_pack_version(
    _client: &reqwest::Client, paths: &LauncherPaths, version: &ModrinthProjectVersion,
    custom_profile_name: Option<String>, default_ram_mb: u32,
) -> Result<Profile> {
    let (_tx, cancel) = watch::channel(false);
    install_pack_with_progress(paths, version, custom_profile_name, default_ram_mb, cancel, |_| {}).await
}

#[derive(Debug, Serialize)]
pub struct PackProgress {
    pub stage: &'static str,
    pub completed: u64,
    pub total: u64,
}

pub async fn install_pack_with_progress(
    paths: &LauncherPaths, version: &ModrinthProjectVersion,
    custom_profile_name: Option<String>, default_ram_mb: u32,
    mut cancel: watch::Receiver<bool>, mut report: impl FnMut(PackProgress) + Send,
) -> Result<Profile> {
    let archive_bytes = tokio::select! {
        biased;
        _ = cancel.changed() => anyhow::bail!("Cancelled"),
        bytes = download_archive(version, &mut report) => bytes?,
    };
    let mut profile = import_with_progress(paths, archive_bytes, Some(&version.project_id), custom_profile_name, default_ram_mb, cancel, report).await?;
    profile.linked_version_id = Some(version.id.clone());
    Ok(profile)
}

async fn download_archive(
    version: &ModrinthProjectVersion, report: &mut (impl FnMut(PackProgress) + Send),
) -> Result<Vec<u8>> {
    let mrpack_file = pack_archive(version)
        .context("No .mrpack archive found in Modrinth release")?;

    let pack_http = pack_client()?;
    let url = reqwest::Url::parse(&mrpack_file.url)?;
    anyhow::ensure!(supported_pack_url(&url), "Unsupported pack download URL");
    let mut response = pack_http.get(url).send().await?.error_for_status()?;
    let total = response.content_length().unwrap_or(mrpack_file.size);
    let mut archive_bytes = Vec::new();
    let mut last = std::time::Instant::now();
    report(PackProgress { stage: "archive", completed: 0, total });
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(archive_bytes.len() as u64 + chunk.len() as u64 <= crate::library::MAX_LOCAL_PACK_BYTES, "Pack exceeds 512 MiB");
        archive_bytes.extend_from_slice(&chunk);
        let completed = archive_bytes.len() as u64;
        if completed == total || last.elapsed().as_millis() >= 100 {
            report(PackProgress { stage: "archive", completed, total });
            last = std::time::Instant::now();
        }
    }

    use sha1::{Digest, Sha1};
    report(PackProgress { stage: "verifying", completed: 0, total: 0 });
    let expected = mrpack_file.hashes.sha1.as_deref().context("Missing archive checksum")?;
    anyhow::ensure!(hex::encode(Sha1::digest(&archive_bytes)).eq_ignore_ascii_case(expected), "Archive checksum mismatch");
    Ok(archive_bytes)
}

fn supported_pack_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https" && url.port_or_known_default() == Some(443) &&
        matches!(url.host_str(), Some("cdn.modrinth.com" | "cdn-raw.modrinth.com" | "github.com" |
        "release-assets.githubusercontent.com" | "objects.githubusercontent.com" | "raw.githubusercontent.com" | "gitlab.com"))
}

fn pack_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().user_agent("TwilightLauncher")
        .timeout(std::time::Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if supported_pack_url(attempt.url()) && attempt.previous().len() < 10 { attempt.follow() }
            else { attempt.error("Unsupported pack redirect") }
        })).build()?)
}

pub async fn import_archive(
    _client: &reqwest::Client, paths: &LauncherPaths, archive_bytes: impl AsRef<[u8]> + Send + 'static,
    project_id: Option<&str>, custom_profile_name: Option<String>, default_ram_mb: u32,
) -> Result<Profile> {
    let (_tx, cancel) = watch::channel(false);
    import_with_progress(paths, archive_bytes, project_id, custom_profile_name, default_ram_mb, cancel, |_| {}).await
}

async fn import_with_progress(
    paths: &LauncherPaths, archive_bytes: impl AsRef<[u8]> + Send + 'static,
    project_id: Option<&str>, custom_profile_name: Option<String>, default_ram_mb: u32,
    cancel: watch::Receiver<bool>, mut report: impl FnMut(PackProgress) + Send,
) -> Result<Profile> {
    anyhow::ensure!(!*cancel.borrow(), "Cancelled");
    let worker_paths = paths.clone();
    let (stage, index, archive_bytes) = tokio::task::spawn_blocking(move || {
        let (stage, index) = read_index(&worker_paths, archive_bytes.as_ref())?;
        Ok::<_, anyhow::Error>((stage, index, archive_bytes))
    }).await.context("Archive extraction worker failed")??;
    anyhow::ensure!(!*cancel.borrow(), "Cancelled");
    let profile_id = uuid::Uuid::new_v4().to_string();

    let mc_version = index
        .dependencies
        .get("minecraft")
        .cloned()
        .unwrap_or_else(|| "1.21.4".to_string());

    let (loader, loader_version) = if let Some(v) = index.dependencies.get("fabric-loader") {
        (ModLoaderKind::Fabric, v.clone())
    } else if let Some(v) = index.dependencies.get("quilt-loader") {
        (ModLoaderKind::Quilt, v.clone())
    } else if let Some(v) = index.dependencies.get("neoforge") {
        (ModLoaderKind::Neoforge, v.clone())
    } else if let Some(v) = index.dependencies.get("forge") {
        (ModLoaderKind::Forge, v.clone())
    } else {
        (ModLoaderKind::None, "latest".to_string())
    };

    let mut tasks = Vec::new();
    let mut destinations = HashSet::new();
    anyhow::ensure!(index.files.len() <= crate::library::MAX_PACK_ENTRIES, "Too many indexed files");
    for item in index.files {
        if item.env.as_ref().and_then(|env| env.get("client")).is_some_and(|v| v == "unsupported") { continue; }
        anyhow::ensure!(safe_pack_path(&item.path), "Invalid pack file path");
        anyhow::ensure!(destinations.insert(item.path.to_lowercase()), "Duplicate pack file path: {}", item.path);
        let dest = LauncherPaths::resolve_inside_dir(stage.path(), Path::new(&item.path))?;
        {
            let url = item.downloads.iter().find(|url| reqwest::Url::parse(url).is_ok_and(|u| supported_pack_url(&u)))
                .context("Pack file has no supported download URL")?;
            anyhow::ensure!(item.hashes.sha1.as_ref().is_some_and(|h| h.len() == 40 && h.bytes().all(|c| c.is_ascii_hexdigit())), "Missing pack file SHA-1");
            tasks.push(DownloadTask {
                url: url.clone(),
                destination: dest,
                expected_sha1: item.hashes.sha1,
                label: item.path,
            });
        }
    }
    let budget = std::sync::atomic::AtomicU64::new(crate::library::MAX_EXPANDED_BYTES);
    if !tasks.is_empty() {
        report(PackProgress { stage: "files", completed: 0, total: tasks.len() as u64 });
        crate::mojang::download_batch(&pack_client()?, tasks, 16, Some(&budget), Some(&cancel), |done, total, _| {
            report(PackProgress { stage: "files", completed: done as u64, total: total as u64 });
        }).await?;
    }
    report(PackProgress { stage: "extracting", completed: 0, total: 0 });
    let worker_cancel = cancel.clone();
    let stage = tokio::task::spawn_blocking(move || {
        extract_overrides(stage.path(), archive_bytes.as_ref(), budget.into_inner(), &worker_cancel)?;
        Ok::<_, anyhow::Error>(stage)
    }).await.context("Override extraction worker failed")??;

    anyhow::ensure!(!*cancel.borrow(), "Cancelled");
    report(PackProgress { stage: "finishing", completed: 0, total: 0 });
    std::fs::rename(stage.path(), paths.profile_dir(&profile_id)?)?;
    Ok(Profile {
        id: profile_id,
        folder: None,
        name: custom_profile_name.unwrap_or(index.name),
        icon: "crafting-table".to_string(),
        banner_screenshot: None,
        mc_version,
        loader,
        loader_version,
        auto_update_loader: false,
        allocated_ram_mb: default_ram_mb,
        fullscreen_override: None,
        custom_jvm_args: Vec::new(),
        created_at: chrono::Utc::now().to_rfc3339(),
        last_played: None,
        horizon: false,
        horizon_native: false,
        linked_modpack_id: project_id.map(str::to_owned),
        linked_version_id: None,
        settings_source: None,
    })
}

pub(crate) fn safe_pack_path(name: &str) -> bool {
    !name.is_empty() && !name.contains(['\\', ':']) && name.split('/').all(|s| !matches!(s, "" | "." | ".."))
}


fn staging_root(paths: &LauncherPaths) -> Result<PathBuf> {
    let root = paths.root.join(".modpack-staging");
    std::fs::create_dir_all(&root)?;
    anyhow::ensure!(crate::paths::is_plain_dir(&root.symlink_metadata()?), "Invalid modpack staging directory");
    Ok(root)
}

/// Only call at startup under the launcher data lock, before imports can start.
pub fn cleanup_interrupted_imports(paths: &LauncherPaths) -> Result<()> {
    for entry in std::fs::read_dir(staging_root(paths)?)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(".import-")
            && crate::paths::is_plain_dir(&entry.path().symlink_metadata()?)
        {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

fn read_index(paths: &LauncherPaths, archive_bytes: &[u8]) -> Result<(tempfile::TempDir, MrpackIndex)> {
    let root = staging_root(paths)?;
    let stage = tempfile::Builder::new().prefix(".import-").tempdir_in(root)?;
    for sub in crate::paths::PROFILE_DIRS {
        std::fs::create_dir(stage.path().join(sub))?;
    }

    anyhow::ensure!(archive_bytes.len() as u64 <= crate::library::MAX_LOCAL_PACK_BYTES, "Pack exceeds 512 MiB");
    let cursor = std::io::Cursor::new(archive_bytes);
    let mut zip_arch = zip::ZipArchive::new(cursor)?;

    let index: MrpackIndex = {
        let idx_file = zip_arch
            .by_name("modrinth.index.json")
            .context(".mrpack is missing modrinth.index.json")?;
        let mut raw = String::new();
        anyhow::ensure!(idx_file.size() <= 16 << 20, "Pack index too large");
        idx_file.take((16 << 20) + 1).read_to_string(&mut raw)?;
        anyhow::ensure!(raw.len() <= 16 << 20, "Pack index too large");
        serde_json::from_str(&raw)?
    };

    anyhow::ensure!(index.format_version == 1 && index.game == "minecraft", "Unsupported modpack format");
    anyhow::ensure!(index.dependencies.contains_key("minecraft") && index.dependencies.values().all(|v|
        !v.is_empty() && !v.starts_with('.') && v.bytes().all(|c| c.is_ascii_alphanumeric() || b".-+_".contains(&c))), "Invalid game or loader version");
    anyhow::ensure!(zip_arch.len() <= crate::library::MAX_PACK_ENTRIES, "Too many archive entries");
    Ok((stage, index))
}

fn extract_overrides(root: &Path, bytes: &[u8], remaining: u64, cancel: &watch::Receiver<bool>) -> Result<()> {
    let mut zip_arch = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let mut expanded = 0u64;
    for prefix in ["overrides/", "client-overrides/"] {
        for i in 0..zip_arch.len() {
            anyhow::ensure!(!*cancel.borrow(), "Cancelled");
            let entry = zip_arch.by_index(i)?;
            let entry_name = entry.name()?.into_owned();
            let Some(clean_rel) = entry_name.strip_prefix(prefix) else { continue };
            if clean_rel.is_empty() {
                continue;
            }
            anyhow::ensure!(safe_pack_path(clean_rel.trim_end_matches('/')), "Invalid override path");
            let Ok(out_path) = LauncherPaths::resolve_inside_dir(root, Path::new(clean_rel)) else {
                continue;
            };
            expanded = expanded.saturating_add(entry.size());
            anyhow::ensure!(expanded <= remaining, "Archive exceeds the unpacked size limit");
            if entry.is_dir() {
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(p) = out_path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut out_file = std::fs::File::create(&out_path)?;
                let size = entry.size();
                anyhow::ensure!(std::io::copy(&mut entry.take(size + 1), &mut out_file)? == size, "Invalid archive entry size");
            }
        }
    }

    Ok(())
}

#[tokio::test]
async fn pack_staging_stays_private_and_cleans_up_on_cancel() -> Result<()> {
    use std::fs;
    let root = tempfile::tempdir()?;
    let paths = LauncherPaths::from_root(root.path().canonicalize()?)?;
    let mut state = crate::load_or_init_state(&paths)?;
    let source = Profile::default();
    paths.save_profile(&mut state, source.clone(), false)?;
    let bytes = fs::read(crate::library::export(&paths, &source, vec!["config".into()])?)?;
    let mut stages = Vec::new();
    let (tx, cancel) = watch::channel(false);
    let result = import_with_progress(&paths, bytes.clone(), None, None, 4096, cancel, |event| {
        assert!(paths.recoverable_folders(&state).unwrap().is_empty());
        assert_eq!(event.stage, "extracting");
        tx.send(true).unwrap();
    }).await;
    assert_eq!(result.unwrap_err().to_string(), "Cancelled");
    let staging = staging_root(&paths)?;
    assert_eq!(fs::read_dir(&staging)?.count(), 0);
    assert_eq!(fs::read_dir(paths.instances_dir())?.count(), 1);
    fs::create_dir_all(staging.join(".import-interrupted/mods"))?;
    fs::create_dir(staging.join("other"))?;
    fs::create_dir(paths.instances_dir().join(".import-user"))?;
    cleanup_interrupted_imports(&paths)?;
    assert!(!staging.join(".import-interrupted").exists());
    assert!(staging.join("other").is_dir());
    assert!(paths.instances_dir().join(".import-user").is_dir());
    let (_tx, cancel) = watch::channel(false);
    let profile = import_with_progress(&paths, bytes, None, None, 4096, cancel, |e| stages.push(e.stage)).await?;
    assert_eq!(stages, ["extracting", "finishing"]);
    assert!(paths.checked_profile_dir(&profile.id)?.is_dir());
    Ok(())
}
