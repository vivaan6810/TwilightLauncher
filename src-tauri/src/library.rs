use crate::{reserve_profile, snapshot_profile, AppContext};
use tauri::{ipc::{InvokeBody, Request}, State};
use twilight_core::{library, models::Profile};
use twilight_core::modrinth;

fn content_loader<'a>(profile: &'a Profile, folder: &str) -> Result<(&'a str, &'static str), String> {
    if profile.horizon || profile.linked_modpack_id.is_some() {
        return Err("Use the linked pack's version picker to update managed content.".into());
    }
    match folder {
        "mods" if profile.loader != twilight_core::models::ModLoaderKind::None => Ok((profile.loader.as_str(), ".jar")),
        "resourcepacks" => Ok(("minecraft", ".zip")),
        "shaderpacks" => Ok(("iris", ".zip")),
        "datapacks_global" => Ok(("datapack", ".zip")),
        _ => Err("This content location is unsupported.".into()),
    }
}

fn is_content_archive(name: &str, extension: &str) -> bool {
    !name.starts_with('.') && !name.contains(['/', '\\', ':'])
        && has_content_extension(name.strip_suffix(".disabled").unwrap_or(name), extension)
}

fn has_content_extension(name: &str, extension: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(extension.trim_start_matches('.')))
}

fn content_directory(ctx: &AppContext, profile_id: &str, folder: &str) -> Result<std::path::PathBuf, String> {
    let root = ctx.paths.profile_dir(profile_id).and_then(|path| Ok(path.canonicalize()?))
        .map_err(|e| e.to_string())?;
    let directory = root.join(folder);
    let actual = directory.canonicalize().map_err(|e| e.to_string())?;
    if actual != directory || !actual.is_dir() {
        return Err("Content directory must be a regular directory inside the profile.".into());
    }
    Ok(actual)
}

#[tauri::command]
pub async fn check_content_updates(ctx: State<'_, AppContext>, profile_id: String, folder: String)
    -> Result<std::collections::HashMap<String, ContentUpdate>, String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let (loader, extension) = content_loader(&profile, &folder)?;
    let directory = content_directory(&ctx, &profile_id, &folder)?;
    let files = tokio::task::spawn_blocking(move || {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(directory).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_content_archive(&name, extension) { continue; }
            let kind = entry.file_type().map_err(|error| format!("Could not inspect {name}: {error}"))?;
            if !kind.is_file() { continue; }
            let hash = modrinth::content_sha1(&entry.path())
                .map_err(|error| format!("Could not read {name}: {error}"))?;
            files.push((name, hash));
        }
        Ok::<_, String>(files)
    }).await.map_err(|e| e.to_string())??;
    let mut result = std::collections::HashMap::new();
    for batch in files.chunks(100) {
        let hashes = batch.iter().map(|(_, hash)| hash.clone()).collect::<Vec<_>>();
        let updates = modrinth::content_updates(&ctx.http, &profile, &hashes, loader).await.map_err(|e| e.to_string())?;
        for (name, hash) in batch {
            if let Some(version) = updates.get(hash).filter(|version| is_direct_update(version, hash, extension)) {
                result.insert(name.clone(), ContentUpdate { id: version.id.clone(), label: version.version_number.clone() });
            }
        }
    }
    Ok(result)
}

#[derive(serde::Serialize)]
pub struct ContentUpdate { id: String, label: String }

fn is_direct_update(version: &modrinth::ModrinthProjectVersion, hash: &str, extension: &str) -> bool {
    !version.dependencies.iter().any(|dependency| matches!(dependency.dependency_type.as_str(), "required" | "incompatible"))
        && !version.files.iter().any(|file| file.hashes.sha1.as_deref() == Some(hash))
        && version.files.iter().any(|file| has_content_extension(&file.filename, extension))
}

#[tauri::command]
pub async fn apply_content_update(ctx: State<'_, AppContext>, profile_id: String, folder: String, name: String, expected_version: String)
    -> Result<(), String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let (loader, extension) = content_loader(&profile, &folder)?;
    if !is_content_archive(&name, extension) { return Err("Invalid content filename.".into()); }
    let path = content_directory(&ctx, &profile_id, &folder)?.join(&name);
    if !std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
        return Err("Content file is unavailable.".into());
    }
    let old_path = path.clone();
    let hash = tokio::task::spawn_blocking(move || modrinth::content_sha1(&old_path))
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let updates = modrinth::content_updates(&ctx.http, &profile, std::slice::from_ref(&hash), loader)
        .await.map_err(|e| e.to_string())?;
    let version = updates.get(&hash).filter(|version| version.id == expected_version
        && is_direct_update(version, &hash, extension)).ok_or("Update changed; check again.")?;
    let mut files = version.files.iter().filter(|file| has_content_extension(&file.filename, extension));
    let first = files.next().ok_or("Update archive is unavailable.")?;
    let file = if first.primary { first } else { files.find(|file| file.primary).unwrap_or(first) };
    modrinth::replace_content_archive(&path, file, &hash).await.map_err(|e| e.to_string())
}

pub(crate) fn register(ctx: &AppContext, mut profile: Profile) -> Result<Profile, String> {
    let result = (|| {
        let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
        if profile.settings_source.as_ref().is_some_and(|id| !state.profiles.iter().any(|p| &p.id == id)) {
            profile.settings_source = None;
        }
        library::validate_settings_source(&profile, &state.profiles).map_err(|e| e.to_string())?;
        let mut next = state.clone();
        next.profiles.push(profile.clone());
        twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
        *state = next;
        Ok(())
    })();
    if let Err(e) = result {
        if let Ok(path) = ctx.paths.profile_dir(&profile.id) { let _ = std::fs::remove_dir_all(path); }
        return Err(e);
    }
    Ok(profile)
}

#[tauri::command]
pub async fn import_pack(ctx: State<'_, AppContext>, request: Request<'_>) -> Result<Profile, String> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("Select a .mrpack archive.".into()) };
    if bytes.len() as u64 > library::MAX_LOCAL_PACK_BYTES { return Err("Archive exceeds the 512 MiB import limit.".into()); }
    let ram = ctx.state.lock().map_err(|e| e.to_string())?.settings.default_memory_mb;
    let profile = twilight_core::modrinth::import_archive(&ctx.http, &ctx.paths, bytes.clone(), None, None, ram)
        .await.map_err(|e| e.to_string())?;
    register(&ctx, profile)
}

#[tauri::command]
pub async fn duplicate_profile(ctx: State<'_, AppContext>, profile_id: String) -> Result<Profile, String> {
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let lock = reserve_profile(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    let copy = tokio::task::spawn_blocking(move || {
        let _lock = lock;
        library::duplicate(&paths, &profile)
    }).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    register(&ctx, copy)
}

#[tauri::command]
pub async fn export_pack(ctx: State<'_, AppContext>, profile_id: String, folders: Vec<String>) -> Result<String, String> {
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let lock = reserve_profile(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        library::export(&paths, &profile, folders)
    }).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
pub struct RecentDestination {
    profile: String,
    kind: &'static str,
    name: String,
    target: String,
    modified: u64,
    icon: Option<String>,
}

#[tauri::command]
pub async fn recent_destinations(ctx: State<'_, AppContext>, visible_profile_ids: Vec<String>) -> Result<Vec<RecentDestination>, String> {
    use twilight_core::recent;
    let visible = visible_profile_ids.into_iter().collect::<std::collections::HashSet<_>>();
    let profiles = ctx.state.lock().map_err(|e| e.to_string())?.profiles.iter()
        .filter(|profile| visible.contains(&profile.id)).cloned().collect::<Vec<_>>();
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let mut visits = twilight_core::activity::history(&paths.root).map_err(|e| e.to_string())?;
        visits.sort_by_key(|visit| std::cmp::Reverse(visit.end));
        let mut result = Vec::new();
        for profile in profiles {
            let Ok(home) = paths.profile_dir(&profile.id).and_then(|path| Ok(path.canonicalize()?)) else { continue };
            let saves = home.join("saves");
            if let Ok(entries) = std::fs::read_dir(&saves) {
                let mut worlds = entries.flatten().filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    let time = library::world_timestamp(&saves, &name)?;
                    Some((name, time))
                }).collect::<Vec<_>>();
                worlds.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
                for (name, modified) in worlds.into_iter().take(6) {
                    result.push(RecentDestination {
                        profile: profile.id.clone(), kind: "world", target: name.clone(),
                        icon: recent::world_icon(&saves, &name), name, modified,
                    });
                }
            }
            let mut seen = std::collections::HashSet::new();
            let servers = visits.iter().filter(|visit| visit.profile == profile.id && visit.kind == "server")
                .filter_map(|visit| Some((recent::logged_address(&visit.name)?, u64::try_from(visit.end).ok()?)))
                .filter(|(address, _)| seen.insert(address.clone())).take(6).collect::<Vec<_>>();
            if servers.is_empty() { continue; }
            let saved = recent::saved_servers(&home);
            for (target, modified) in servers {
                let cached = saved.iter().find(|entry| entry.address == target);
                let name = cached.filter(|entry| !entry.name.is_empty()).map(|e| e.name.clone()).unwrap_or_else(|| target.clone());
                result.push(RecentDestination {
                    profile: profile.id.clone(), kind: "server", name, target, modified,
                    icon: cached.and_then(|entry| entry.icon.clone()),
                });
            }
        }
        result.sort_by_key(|item| std::cmp::Reverse(item.modified));
        result.truncate(48);
        Ok::<_, String>(result)
    }).await.map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
pub struct PackRelease { id: String, label: String, recommended: bool }

#[tauri::command]
pub async fn linked_versions(ctx: State<'_, AppContext>, profile_id: String) -> Result<Vec<PackRelease>, String> {
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let project = profile.linked_modpack_id.ok_or("No linked project")?;
    let releases = twilight_core::modrinth::fetch_pack_releases(&ctx.http, &project)
        .await.map_err(|e| e.to_string())?;
    let recommended = releases.iter()
        .find(|release| Some(release.version.id.as_str()) == profile.linked_version_id.as_deref())
        .and_then(|installed| twilight_core::modrinth::recommended_pack_release(&releases, installed))
        .map(|release| release.id.clone());
    Ok(releases.into_iter().map(|release| release.version)
        .filter(|v| v.files.iter().any(|f| f.filename.ends_with(".mrpack")))
        .map(|v| PackRelease {
            recommended: recommended.as_ref() == Some(&v.id),
            id: v.id,
            label: v.version_number,
        }).collect())
}

#[tauri::command]
pub async fn switch_version(ctx: State<'_, AppContext>, profile_id: String, version_id: String) -> Result<Profile, String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let source = snapshot_profile(&ctx, &profile_id)?;
    let project = source.linked_modpack_id.as_deref().ok_or("No linked project")?;
    if source.linked_version_id.as_deref() == Some(&version_id) { return Err("Already using this release".into()); }
    let releases = twilight_core::modrinth::fetch_compatible_versions(&ctx.http, project, None, None)
        .await.map_err(|e| e.to_string())?;
    let release = releases.iter().find(|v| v.id == version_id).ok_or("Release is no longer available")?;
    let name = format!("{} ({})", source.name, release.version_number);
    let mut target = twilight_core::modrinth::install_pack_version(&ctx.http, &ctx.paths, release, Some(name), source.allocated_ram_mb)
        .await.map_err(|e| e.to_string())?;
    target.icon = source.icon.clone();
    target.fullscreen_override = source.fullscreen_override;
    target.custom_jvm_args = source.custom_jvm_args.clone();
    target.settings_source = source.settings_source.clone();
    let paths = ctx.paths.clone();
    let target = tokio::task::spawn_blocking(move || {
        if let Err(error) = library::transfer_worlds(&paths, &source, &target) {
            if let Ok(dir) = paths.profile_dir(&target.id) { let _ = std::fs::remove_dir_all(dir); }
            return Err(error.to_string());
        }
        Ok(target)
    }).await.map_err(|e| e.to_string())??;
    register(&ctx, target)
}
