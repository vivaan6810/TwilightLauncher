use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use anyhow::{Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tokio::io::AsyncWriteExt;


use crate::paths::LauncherPaths;

pub const MOJANG_MANIFEST_V2_URL: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
pub const MOJANG_RESOURCES_BASE: &str = "https://resources.download.minecraft.net";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionManifest {
    pub latest: LatestVersions,
    pub versions: Vec<MinecraftVersionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestVersions {
    pub release: String,
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinecraftVersionEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub url: String,
    pub time: String,
    #[serde(rename = "releaseTime")]
    pub release_time: String,
    pub sha1: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionDetail {
    #[serde(default)]
    pub arguments: serde_json::Value,
    pub id: String,
    #[serde(rename = "mainClass")]
    pub main_class: String,
    #[serde(rename = "assetIndex")]
    pub asset_index: AssetIndexRef,
    pub downloads: VersionDownloads,
    pub libraries: Vec<LibraryEntry>,
    #[serde(rename = "javaVersion")]
    pub java_version: Option<JavaVersionSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JavaVersionSpec {
    #[serde(rename = "majorVersion")]
    pub major_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndexRef {
    pub id: String,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionDownloads {
    pub client: DownloadArtifact,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadArtifact {
    pub path: Option<String>,
    pub sha1: String,
    pub size: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub name: String,
    pub downloads: Option<LibraryDownloads>,
    pub rules: Option<Vec<OsRule>>,
    /// `{"windows": "natives-windows", "linux": "natives-linux"}` (1.13 - 1.18).
    /// Ignored by serde before, which is why those versions launched without natives.
    pub natives: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryDownloads {
    pub artifact: Option<DownloadArtifact>,
    /// `{"natives-linux": {...}}` — where pre-1.19 native jars are listed.
    pub classifiers: Option<HashMap<String, DownloadArtifact>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsRule {
    pub action: String,
    pub os: Option<OsConstraint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OsConstraint {
    pub name: Option<String>,
    pub arch: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetIndexFile {
    pub objects: HashMap<String, AssetObject>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub destination: PathBuf,
    pub expected_sha1: Option<String>,
    pub label: String,
}

/// Fetches Mojang's live version manifest so newly released versions & snapshots
/// appear automatically without updating TwilightLauncher.
pub async fn fetch_live_version_manifest(client: &reqwest::Client) -> Result<VersionManifest> {
    let resp = client
        .get(MOJANG_MANIFEST_V2_URL)
        .send()
        .await
        .context("Failed to contact Mojang version manifest CDN")?
        .error_for_status()
        .context("Mojang version manifest returned HTTP error")?;

    resp.json::<VersionManifest>()
        .await
        .context("Invalid Mojang version_manifest_v2 JSON")
}

pub fn current_mojang_os_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

/// Mojang spells CPU architectures its own way (`x86`, `x86_64`, `arm64`).
pub fn current_mojang_arch_name() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" | "amd64" => "x86_64",
        "x86" | "i686" => "x86",
        "aarch64" | "arm64" => "arm64",
        other => other,
    }
}

pub fn library_allowed_on_host(rules: &Option<Vec<OsRule>>) -> bool {
    let Some(rule_list) = rules else {
        return true;
    };
    let host_os = current_mojang_os_name();
    let host_arch = current_mojang_arch_name();
    let mut allowed = false;
    for rule in rule_list {
        let os_matches = match &rule.os {
            None => true,
            Some(os) => {
                let os_matches = os.name.as_deref().map_or(true, |n| n == host_os);
                // Ignoring `arch` pulled in both the x86_64 and arm64 native sets on
                // Apple Silicon, so a rule only counts when the arch matches too.
                let arch_matches = os.arch.as_deref().map_or(true, |a| a == host_arch);
                os_matches && arch_matches
            }
        };
        if os_matches {
            allowed = rule.action == "allow";
        }
    }
    allowed
}

pub fn compute_file_sha1(path: &Path) -> Result<String> {
    // Stream the file: these can be multi-hundred-megabyte pack files, so reading
    // them whole just to hash them spiked memory for no reason.
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha1::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

pub async fn download_verified_batch<F>(
    client: &reqwest::Client,
    tasks: Vec<DownloadTask>,
    concurrency: usize,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(usize, usize, String) + Send,
{
    download_batch(client, tasks, concurrency, None, None, &mut on_progress).await
}

pub(crate) async fn download_batch<F>(
    client: &reqwest::Client, tasks: Vec<DownloadTask>, concurrency: usize,
    budget: Option<&AtomicU64>, cancel: Option<&tokio::sync::watch::Receiver<bool>>, mut on_progress: F,
) -> Result<()> where F: FnMut(usize, usize, String) + Send {
    let total = tasks.len();
    let mut jobs = futures_util::stream::iter(tasks).map(|task| async move {
        download_with_budget(client, &task, budget, cancel.cloned()).await?;
        Ok::<_, anyhow::Error>(task.label)
    }).buffer_unordered(concurrency.max(1));
    let mut completed = 0;
    while let Some(result) = jobs.next().await {
        if cancel.is_some_and(|rx| *rx.borrow()) {
            // Drain writes already in flight before the importer removes the stage.
            while jobs.next().await.is_some() {}
            anyhow::bail!("Cancelled");
        }
        let label = result?;
        completed += 1;
        on_progress(completed, total, label);
    }
    Ok(())
}

async fn download_single_verified(client: &reqwest::Client, task: &DownloadTask) -> Result<()> {
    download_with_budget(client, task, None, None).await
}

async fn download_with_budget(
    client: &reqwest::Client, task: &DownloadTask, budget: Option<&AtomicU64>,
    mut cancel: Option<tokio::sync::watch::Receiver<bool>>,
) -> Result<()> {
    if cancel.as_ref().is_some_and(|rx| *rx.borrow()) { anyhow::bail!("Cancelled"); }
    let cancelled = async {
        match &mut cancel {
            Some(rx) => { let _ = rx.changed().await; }
            None => std::future::pending().await,
        }
    };
    tokio::pin!(cancelled);
    if task.destination.exists() {
        if let Some(expected) = &task.expected_sha1 {
            if let Ok(actual) = compute_file_sha1(&task.destination) {
                if actual.eq_ignore_ascii_case(expected) {
                    return Ok(());
                }
            }
        } else {
            return Ok(());
        }
    }

    if let Some(parent) = task.destination.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let parent = task.destination.parent().unwrap_or(std::path::Path::new("."));
    let temp = tempfile::NamedTempFile::new_in(parent)?;
    let (output, tmp_path) = temp.into_parts();

    let write_and_verify = async {
        let resp = tokio::select! {
            biased;
            _ = &mut cancelled => anyhow::bail!("Cancelled"),
            response = client.get(&task.url).send() => response,
        }.with_context(|| format!("Failed GET {}", task.url))?
            .error_for_status()?;

        let mut stream = resp.bytes_stream();
        let mut file = tokio::fs::File::from_std(output);
        let mut written = 0u64;
        let mut hasher = Sha1::new();

        loop {
            let chunk = tokio::select! {
                biased;
                _ = &mut cancelled => {
                    file.flush().await?;
                    anyhow::bail!("Cancelled");
                }
                chunk = stream.next() => chunk,
            };
            let Some(chunk) = chunk else { break };
            let data = chunk?;
            if let Some(remaining) = budget {
                written += data.len() as u64;
                anyhow::ensure!(written <= crate::library::MAX_LOCAL_PACK_BYTES, "Pack file exceeds 512 MiB");
                take_budget(remaining, data.len() as u64)?;
            }
            hasher.update(&data);
            file.write_all(&data).await?;
        }
        file.flush().await?;
        drop(file);

        if let Some(expected) = &task.expected_sha1 {
            let digest = hex::encode(hasher.finalize());
            anyhow::ensure!(
                digest.eq_ignore_ascii_case(expected),
                "SHA-1 mismatch for {}: expected {}, got {}",
                task.label,
                expected,
                digest
            );
        }

        // The only way a destination still exists here is a file whose checksum did
        // not match. Windows refuses to rename onto an existing file, so a corrupt
        // archive could never be repaired; drop it first.
        if task.destination.try_exists()? {
            tokio::fs::remove_file(&task.destination)
                .await
                .with_context(|| format!("Could not replace {}", task.label))?;
        }
        tokio::fs::rename(&tmp_path, &task.destination).await?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    if let Err(err) = write_and_verify {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(err);
    }

    Ok(())
}

#[tokio::test]
async fn cancelling_stalled_pack_downloads_drains_pending_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/pack", server.local_addr()?);
    let tasks = (0..3).map(|i| DownloadTask {
        url: url.clone(), destination: root.path().join(i.to_string()),
        expected_sha1: None, label: i.to_string(),
    }).collect();
    let client = reqwest::Client::builder().no_proxy().build()?;
    let (tx, rx) = tokio::sync::watch::channel(false);
    let batch = download_batch(&client, tasks, 2, None, Some(&rx), |_, _, _| panic!("Completed"));
    let cancel = async {
        let _first = server.accept().await.unwrap();
        let _second = server.accept().await.unwrap();
        tx.send(true).unwrap();
        (_first, _second)
    };
    let (result, _) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::join!(batch, cancel)
    }).await?;
    assert_eq!(result.unwrap_err().to_string(), "Cancelled");
    assert_eq!(std::fs::read_dir(root.path())?.count(), 0);
    Ok(())
}

/// Ensures pure Vanilla base files (`shared/vanilla/` & `shared/assets/`) are downloaded
/// and verified. Shared safely across Vanilla, Fabric, Quilt, NeoForge, and Forge.
pub async fn prepare_shared_vanilla_engine<F>(
    client: &reqwest::Client,
    paths: &LauncherPaths,
    mc_version: &str,
    concurrency: usize,
    mut on_progress: F,
) -> Result<(VersionDetail, Vec<PathBuf>)>
where
    F: FnMut(usize, usize, String) + Send,
{
    let manifest = fetch_live_version_manifest(client).await?;
    let entry = manifest
        .versions
        .iter()
        .find(|v| v.id == mc_version)
        .with_context(|| format!("Minecraft version '{mc_version}' not found in Mojang manifest"))?;

    let version_json_path = paths.vanilla_version_json(mc_version);
    download_single_verified(
        client,
        &DownloadTask {
            url: entry.url.clone(),
            destination: version_json_path.clone(),
            expected_sha1: entry.sha1.clone(),
            label: format!("{mc_version}.json"),
        },
    )
    .await?;

    let raw_json = tokio::fs::read_to_string(&version_json_path).await?;
    let detail: VersionDetail = serde_json::from_str(&raw_json)?;

    let mut tasks = Vec::new();
    let mut classpath_jars = Vec::new();

    // 1. Base unmodified client.jar
    let client_jar = paths.vanilla_client_jar(mc_version);
    tasks.push(DownloadTask {
        url: detail.downloads.client.url.clone(),
        destination: client_jar.clone(),
        expected_sha1: Some(detail.downloads.client.sha1.clone()),
        label: format!("client-{mc_version}.jar"),
    });

    // 2. Pure Vanilla Maven libraries
    for lib in &detail.libraries {
        if !library_allowed_on_host(&lib.rules) {
            continue;
        }
        if let Some(downloads) = &lib.downloads {
            if let Some(artifact) = &downloads.artifact {
                let rel_path = artifact
                    .path
                    .clone()
                    .unwrap_or_else(|| maven_coord_to_path(&lib.name));
                anyhow::ensure!(
                    is_safe_relative_path(&rel_path),
                    "Library entry has an unsafe path: {}",
                    lib.name
                );
                let dest = paths.shared_vanilla_libraries_dir().join(&rel_path);
                classpath_jars.push(dest.clone());
                tasks.push(DownloadTask {
                    url: artifact.url.clone(),
                    destination: dest,
                    expected_sha1: Some(artifact.sha1.clone()),
                    label: lib.name.clone(),
                });
            }
        }
    }

    // 2b. Native libraries. 1.13 - 1.18 declare them as `natives` + `downloads.
    // classifiers` instead of ordinary libraries, so they were never downloaded and
    // the game died on the first LWJGL call. LWJGL 3 loads natives from the
    // classpath; LWJGL 2 needs them extracted and handed over as a library path.
    let native_os = current_mojang_os_name();
    let native_arch = if current_mojang_arch_name() == "x86" { "32" } else { "64" };
    let natives_dir = paths.shared_dir().join("natives").join(mc_version);
    let mut native_jars: Vec<PathBuf> = Vec::new();
    for lib in &detail.libraries {
        if !library_allowed_on_host(&lib.rules) {
            continue;
        }
        let Some(natives) = &lib.natives else { continue };
        let Some(classifier) = natives.get(native_os) else { continue };
        let classifier = classifier.replace("${arch}", native_arch);
        let Some(artifact) = lib
            .downloads
            .as_ref()
            .and_then(|downloads| downloads.classifiers.as_ref())
            .and_then(|classifiers| classifiers.get(&classifier))
        else {
            continue;
        };
        let rel_path = artifact
            .path
            .clone()
            .unwrap_or_else(|| maven_coord_to_path(&lib.name));
        anyhow::ensure!(
            is_safe_relative_path(&rel_path),
            "Native entry has an unsafe path: {}",
            lib.name
        );
        let dest = paths.shared_vanilla_libraries_dir().join(&rel_path);
        classpath_jars.push(dest.clone());
        native_jars.push(dest.clone());
        tasks.push(DownloadTask {
            url: artifact.url.clone(),
            destination: dest,
            expected_sha1: Some(artifact.sha1.clone()),
            label: lib.name.clone(),
        });
    }

    classpath_jars.push(client_jar);

    // 3. Shared Asset Index + Objects
    let index_dest = paths
        .shared_assets_dir()
        .join("indexes")
        .join(format!("{}.json", detail.asset_index.id));
    download_single_verified(
        client,
        &DownloadTask {
            url: detail.asset_index.url.clone(),
            destination: index_dest.clone(),
            expected_sha1: Some(detail.asset_index.sha1.clone()),
            label: format!("assets-index-{}", detail.asset_index.id),
        },
    )
    .await?;

    let asset_index_raw = tokio::fs::read_to_string(&index_dest).await?;
    let asset_index: AssetIndexFile = serde_json::from_str(&asset_index_raw)?;
    for (name, obj) in asset_index.objects {
        // Slicing an unvalidated hash panicked (`[0..2]`), and a hash containing
        // separators would have escaped the asset folder.
        anyhow::ensure!(
            obj.hash.len() == 40 && obj.hash.bytes().all(|c| c.is_ascii_hexdigit()),
            "Asset index contains an invalid object hash for {name}"
        );
        let prefix = &obj.hash[..2];
        let dest = paths
            .shared_assets_dir()
            .join("objects")
            .join(prefix)
            .join(&obj.hash);
        tasks.push(DownloadTask {
            url: format!("{MOJANG_RESOURCES_BASE}/{prefix}/{}", obj.hash),
            destination: dest,
            expected_sha1: Some(obj.hash.clone()),
            label: name,
        });
    }

    download_verified_batch(client, tasks, concurrency, &mut on_progress).await?;

    // Extract the native libraries for LWJGL 2 (<= 1.12.2), which cannot load them
    // from the classpath. Failures here must not block a modern launch.
    if !native_jars.is_empty() {
        let dir = natives_dir.clone();
        let jars = native_jars.clone();
        let _ = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            // A game already running on this version may have these mapped, so a
            // published file is never replaced. Each launch stages in its own
            // temporary directory, so two simultaneous launches cannot delete or
            // half-write each other's files, and the marker is only written once
            // every library actually reached the published directory.
            let marker = dir.join(".complete");
            if marker.is_file() {
                return Ok(());
            }
            std::fs::create_dir_all(&dir)?;
            let stage = tempfile::Builder::new().prefix(".staging-").tempdir_in(&dir)?;
            let mut complete = true;
            for jar in jars {
                let Ok(file) = std::fs::File::open(&jar) else { complete = false; continue };
                let Ok(mut archive) = zip::ZipArchive::new(file) else { complete = false; continue };
                for index in 0..archive.len() {
                    let Ok(mut entry) = archive.by_index(index) else { continue };
                    let Some(path) = entry.enclosed_name() else { continue };
                    let Some(leaf) = path.file_name().and_then(|name| name.to_str()) else { continue };
                    if !(leaf.ends_with(".so") || leaf.ends_with(".dll") || leaf.ends_with(".dylib")) {
                        continue;
                    }
                    let mut out = std::fs::File::create(stage.path().join(leaf))?;
                    std::io::copy(&mut entry, &mut out)?;
                }
            }
            let mut staged = 0usize;
            let mut published = 0usize;
            for entry in std::fs::read_dir(stage.path())? {
                let entry = entry?;
                staged += 1;
                let target = dir.join(entry.file_name());
                // A hard link fails instead of replacing, so a library another
                // process holds open is left exactly as it is.
                if std::fs::hard_link(entry.path(), &target).is_ok() {
                    published += 1;
                } else if let (Ok(theirs), Ok(ours)) =
                    (compute_file_sha1(&target), compute_file_sha1(&entry.path()))
                {
                    // An interrupted or simultaneous launch already published this
                    // exact file. Counting it lets a retry finish and write the
                    // marker instead of re-extracting on every start.
                    if theirs == ours {
                        published += 1;
                    }
                }
            }
            if complete && staged > 0 && published == staged {
                std::fs::write(&marker, b"ok")?;
            }
            Ok(())
        })
        .await;
    }

    Ok((detail, classpath_jars))
}

/// Rejects `..`, absolute and drive-qualified paths coming from remote manifests.
pub fn is_safe_relative_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', ':'])
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

pub fn maven_coord_to_path(coord: &str) -> String {
    let parts: Vec<&str> = coord.split(':').collect();
    if parts.len() < 3 {
        return coord.replace(':', "/");
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    format!("{group}/{artifact}/{version}/{artifact}-{version}.jar")
}

/// Reserve `amount` bytes from a shared download budget, failing once it would go below zero.
fn take_budget(remaining: &std::sync::atomic::AtomicU64, amount: u64) -> anyhow::Result<()> {
    let mut current = remaining.load(Ordering::Relaxed);
    loop {
        let next = current.checked_sub(amount)
            .ok_or_else(|| anyhow::anyhow!("Pack downloads exceed the unpacked size limit"))?;
        match remaining.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(()),
            Err(actual) => current = actual,
        }
    }
}

#[cfg(test)]
mod budget_tests {
    use super::take_budget;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn a_download_budget_never_goes_below_zero() {
        let budget = AtomicU64::new(10);
        take_budget(&budget, 4).unwrap();
        take_budget(&budget, 6).unwrap();
        assert!(take_budget(&budget, 1).is_err());
        assert_eq!(budget.load(Ordering::Relaxed), 0);
    }
}
