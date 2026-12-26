use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::fetch_json;
use crate::models::{ModLoaderKind, Profile};
use crate::mojang::{download_verified_batch, maven_coord_to_path, DownloadTask};
use crate::paths::LauncherPaths;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoaderVersionOption {
    pub version: String,
    pub stable: bool,
    pub loader: ModLoaderKind,
}

#[derive(Debug, Deserialize)]
struct LoaderEntry {
    loader: LoaderMeta,
}

#[derive(Debug, Deserialize)]
struct LoaderMeta {
    version: String,
    stable: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct NeoForgeMavenVersions {
    versions: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ForgePromotionsSlim {
    promos: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct LoaderProfileJson {
    #[serde(rename = "mainClass")]
    pub main_class: String,
    pub libraries: Vec<LoaderProfileLib>,
}

#[derive(Debug, Deserialize)]
pub struct LoaderProfileLib {
    pub name: String,
    pub url: Option<String>,
}

/// Computes the exact NeoForge version prefix for both `1.x[.y]` and `26.x[.y]` Minecraft releases.
/// - `"1.21"`    -> `"21.0."`
/// - `"1.21.11"` -> `"21.11."`
/// - `"26.3"`    -> `"26.3.0."`
/// - `"26.1.2"`  -> `"26.1.2."`
pub fn neoforge_version_prefix_for_mc(mc_version: &str) -> String {
    let base = mc_version.split('-').next().unwrap_or(mc_version).trim();
    let version = base.strip_prefix("1.").unwrap_or(base);
    if base.matches('.').count() == 1 {
        format!("{version}.0.")
    } else {
        format!("{version}.")
    }
}

/// Checks whether a NeoForge version string matches a given Minecraft version.
/// - For snapshot versions (`"<base>-snapshot-<n>"`), requires `<prefix>...+snapshot-<n>`.
/// - For release versions, requires `<prefix>...` and excludes `+snapshot-` builds.
pub fn neoforge_matches_mc_version(neoforge_ver: &str, mc_version: &str) -> bool {
    neoforge_filter(mc_version)(neoforge_ver)
}

fn neoforge_filter(mc: &str) -> impl Fn(&str) -> bool {
    let prefix = neoforge_version_prefix_for_mc(mc);
    let snapshot = mc.trim().split_once("-snapshot-").map(|(_, n)| format!("+snapshot-{n}"));
    move |version| version.starts_with(&prefix) && match &snapshot {
        Some(suffix) => version.ends_with(suffix),
        None => !version.contains("+snapshot-"),
    }
}

/// Compares two loader version strings in newest-first SemVer 2.0.0 order:
/// - Excludes `+build` metadata from precedence.
/// - Compares dot-separated core identifiers numerically when numeric, else lexically.
/// - Places stable releases ahead of prereleases for the same core version.
/// - Compares prerelease dot-separated identifiers per SemVer 2.0.0 §11.4 (numeric < textual;
///   both numeric compared numerically; both textual compared lexically in ASCII order).
pub fn compare_loader_versions_desc(a: &str, b: &str) -> Ordering {
    fn split(v: &str) -> (&str, Option<&str>) {
        let clean = v.split('+').next().unwrap_or(v);
        clean.split_once('-').map_or((clean, None), |(core, pre)| (core, Some(pre)))
    }
    fn compare_parts(a: &str, b: &str, pre: bool) -> Ordering {
        let mut left = a.split('.');
        let mut right = b.split('.');
        loop {
            let (a, b) = match (left.next(), right.next()) {
                (None, None) => return Ordering::Equal,
                (None, Some(_)) if pre => return Ordering::Less,
                (Some(_), None) if pre => return Ordering::Greater,
                (a, b) => (a.unwrap_or("0"), b.unwrap_or("0")),
            };
            let numeric = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
            let order = match (numeric(a), numeric(b)) {
                (true, true) => {
                    // Compare arbitrary-length identifiers without integer overflow.
                    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
                    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
                }
                (true, false) if pre => Ordering::Less,
                (false, true) if pre => Ordering::Greater,
                _ => a.cmp(b),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
    }

    let (left, pre_left) = split(b);
    let (right, pre_right) = split(a);
    compare_parts(left, right, false).then_with(|| match (pre_left, pre_right) {
        (Some(x), Some(y)) => compare_parts(x, y, true),
        _ => pre_right.is_some().cmp(&pre_left.is_some()),
    })
}

fn loader_url(loader: ModLoaderKind, mc: &str) -> String {
    let host = match loader {
        ModLoaderKind::Fabric => "meta.fabricmc.net/v2",
        ModLoaderKind::Quilt => "meta.quiltmc.org/v3",
        _ => unreachable!(),
    };
    format!("https://{host}/versions/loader/{mc}")
}

fn forge_versions(mc: &str, builds: Vec<String>, promos: HashMap<String, String>) -> Vec<LoaderVersionOption> {
    let recommended = promos.get(&format!("{mc}-recommended"));
    let option = |version, stable| LoaderVersionOption { version, stable, loader: ModLoaderKind::Forge };
    if builds.is_empty() {
        let latest = promos.get(&format!("{mc}-latest")).filter(|v| Some(*v) != recommended);
        return recommended.into_iter().chain(latest).enumerate()
            .map(|(i, v)| option(v.clone(), i == 0)).collect();
    }
    let prefix = format!("{mc}-");
    builds.into_iter().map(|entry| {
        let version = entry.strip_prefix(&prefix).unwrap_or(&entry);
        let stable = recommended.map_or_else(|| !version.contains("beta"), |rec| rec == version);
        option(version.to_owned(), stable)
    }).collect()
}

#[test]
fn forge_prefers_recommended_and_deduplicates_promotions() {
    let promos = HashMap::from([("1.21-recommended".into(), "2".into()), ("1.21-latest".into(), "2".into())]);
    let fallback = forge_versions("1.21", vec![], promos.clone());
    assert_eq!(fallback.len(), 1);
    assert!(fallback[0].stable);
    let builds = forge_versions("1.21", vec!["1.21-2".into(), "3".into()], promos);
    assert_eq!(builds[0].version, "2");
    assert!(builds[0].stable && !builds[1].stable);
}

/// Fabric keeps the API's ordering. Forge prefers the recommended promotion when metadata is missing.
pub async fn list_loader_versions(
    client: &reqwest::Client,
    loader: ModLoaderKind,
    mc_version: &str,
) -> Result<Vec<LoaderVersionOption>> {
    use ModLoaderKind::{Fabric, Forge, Neoforge, Quilt};
    let option = |version: String, stable: Option<bool>| LoaderVersionOption {
        stable: stable.unwrap_or_else(|| !version.contains('-') && !version.contains("beta") && !version.contains("alpha")),
        version, loader,
    };
    let mut versions: Vec<_> = match loader {
        ModLoaderKind::None => return Ok(Vec::new()),
        Fabric | Quilt => {
            let url = loader_url(loader, mc_version);
            let entries: Vec<LoaderEntry> = fetch_json(client, &url).await?;
            entries.into_iter().map(|entry| {
                let stable = (loader == Fabric).then_some(entry.loader.stable.unwrap_or(true));
                option(entry.loader.version, stable)
            }).collect()
        }
        Neoforge => {
            let url = "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge";
            let data: NeoForgeMavenVersions = fetch_json(client, url).await?;
            let matches = neoforge_filter(mc_version);
            data.versions.into_iter().filter(|v| matches(v)).map(|v| option(v, None)).collect()
        }
        Forge => {
            let base = "https://files.minecraftforge.net/net/minecraftforge/forge";
            let promos = fetch_json::<ForgePromotionsSlim>(client, &format!("{base}/promotions_slim.json"))
                .await.map(|p| p.promos).unwrap_or_default();
            let builds = fetch_json::<HashMap<String, Vec<String>>>(client, &format!("{base}/maven-metadata.json"))
                .await.ok().and_then(|mut map| map.remove(mc_version)).unwrap_or_default();
            if builds.is_empty() {
                return Ok(forge_versions(mc_version, builds, promos));
            }
            forge_versions(mc_version, builds, promos)
        }
    };
    if loader != Fabric {
        versions.sort_by(|a, b| compare_loader_versions_desc(&a.version, &b.version));
    }
    Ok(versions)
}

/// Resolves the concrete loader version for a profile.
/// If `profile.auto_update_loader` is true OR `profile.loader_version == "latest"`,
/// resolves to the newest stable loader version automatically.
pub async fn resolve_and_auto_update_loader_version(
    client: &reqwest::Client,
    profile: &mut Profile,
) -> Result<Option<String>> {
    if profile.loader == ModLoaderKind::None {
        return Ok(None);
    }

    if profile.auto_update_loader
        || profile.loader_version.trim().is_empty()
        || profile.loader_version.eq_ignore_ascii_case("latest")
    {
        let versions = list_loader_versions(client, profile.loader, &profile.mc_version).await?;
        let chosen = versions
            .iter()
            .find(|v| v.stable)
            .or_else(|| versions.first())
            .with_context(|| {
                format!(
                    "No {} loader builds found for Minecraft {}",
                    profile.loader.as_str(),
                    profile.mc_version
                )
            })?;
        profile.loader_version = chosen.version.clone();
    }

    Ok(Some(profile.loader_version.clone()))
}

/// Installs mod-loader JARs into `loaders/<loader>/<mc>-<loader_version>/` —
/// strictly isolated from `shared/vanilla/` so mod loaders never pollute Vanilla or each other.
pub async fn prepare_isolated_loader(
    client: &reqwest::Client,
    paths: &LauncherPaths,
    loader: ModLoaderKind,
    mc_version: &str,
    loader_version: &str,
    concurrency: usize,
) -> Result<Option<(String, Vec<PathBuf>)>> {
    if loader == ModLoaderKind::None {
        return Ok(None);
    }

    let iso_dir = paths.isolated_loader_dir(loader, mc_version, loader_version);
    tokio::fs::create_dir_all(&iso_dir).await?;

    match loader {
        ModLoaderKind::Fabric | ModLoaderKind::Quilt => {
            let url = format!("{}/{loader_version}/profile/json", loader_url(loader, mc_version));
            let meta: LoaderProfileJson = fetch_json(client, &url).await?;
            let mut tasks = Vec::new();
            let mut jars = Vec::new();
            for lib in meta.libraries {
                let rel = maven_coord_to_path(&lib.name);
                let base_repo = lib
                    .url
                    .unwrap_or_else(|| "https://libraries.minecraft.net/".to_string());
                let full_url = format!("{}/{rel}", base_repo.trim_end_matches('/'));
                let dest = iso_dir.join("libraries").join(&rel);
                jars.push(dest.clone());
                tasks.push(DownloadTask {
                    url: full_url,
                    destination: dest,
                    expected_sha1: None,
                    label: lib.name,
                });
            }

            download_verified_batch(client, tasks, concurrency, |_, _, _| {}).await?;
            Ok(Some((meta.main_class, jars)))
        }
        ModLoaderKind::Neoforge | ModLoaderKind::Forge => {
            // Downloads installer artifact into isolated loader directory (never into shared/vanilla)
            let (installer_url, main_class) = if loader == ModLoaderKind::Neoforge {
                (
                    format!(
                        "https://maven.neoforged.net/releases/net/neoforged/neoforge/{loader_version}/neoforge-{loader_version}-installer.jar"
                    ),
                    "cpw.mods.bootstraplauncher.BootstrapLauncher".to_string(),
                )
            } else {
                let combo = format!("{mc_version}-{loader_version}");
                (
                    format!(
                        "https://maven.minecraftforge.net/net/minecraftforge/forge/{combo}/forge-{combo}-installer.jar"
                    ),
                    "cpw.mods.bootstraplauncher.BootstrapLauncher".to_string(),
                )
            };

            let installer_dest = iso_dir.join("installer.jar");
            download_verified_batch(
                client,
                vec![DownloadTask {
                    url: installer_url,
                    destination: installer_dest.clone(),
                    expected_sha1: None,
                    label: format!("{}-{loader_version}-installer.jar", loader.as_str()),
                }],
                1,
                |_, _, _| {},
            )
            .await?;

            Ok(Some((main_class, vec![installer_dest])))
        }
        ModLoaderKind::None => Ok(None),
    }
}
