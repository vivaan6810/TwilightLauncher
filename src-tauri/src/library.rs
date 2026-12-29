use crate::{reserve_profile, reserve_shared_game, snapshot_profile, AppContext};
use tauri::{ipc::{InvokeBody, Request}, State};
use twilight_core::{library, models::Profile, snapshots};

pub(crate) fn register(ctx: &AppContext, mut profile: Profile) -> Result<Profile, String> {
    let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
    if state.profiles.iter().any(|p| p.id == profile.id) { return Err("Duplicate profile ID".into()); }
    // Sanitize stale references instead of failing the registration: a
    // self-reference, a dangling id, or a source chain that only fails
    // validation because of stale state (cycle, Rust Edition source)
    // all degrade to "no sync" rather than blocking the import.
    if profile.settings_source.as_deref() == Some(profile.id.as_str())
        || profile.settings_source.as_ref().is_some_and(|id| !state.profiles.iter().any(|p| &p.id == id)) {
        profile.settings_source = None;
    }
    if library::validate_settings_source(&profile, &state.profiles).is_err() {
        profile.settings_source = None;
    }
    let id = profile.id.clone();
    ctx.paths.save_profile(&mut state, profile, true)
        .map_err(|error| {
            // A blocked rollback no longer owns the old staging path.
            if let Ok(stage) = ctx.paths.checked_profile_dir(&id) {
                let _ = std::fs::remove_dir_all(stage);
            }
            format!("{error:#}")
        })
}

#[tauri::command]
pub async fn import_world(
    window: tauri::WebviewWindow,
    ctx: State<'_, AppContext>,
    profile_id: Option<String>,
    folder: bool,
) -> Result<Option<String>, String> {
    // Only the native picker can supply a source path.
    let dialog = rfd::AsyncFileDialog::new().set_parent(&window);
    let selected = if folder {
        dialog.set_title("Select the world folder containing level.dat").pick_folder().await
    } else {
        dialog.set_title("Select a world ZIP").add_filter("World ZIP", &["zip"]).pick_file().await
    };
    let Some(selected) = selected else { return Ok(None) };
    let _lifecycle = ctx.activity_guard()?;
    let (reservation, shared_reservation, profile) = if let Some(id) = &profile_id {
        let guard = reserve_profile(&ctx, id)?;
        let shared = reserve_shared_game(&ctx, id, true)?;
        (Some(guard), shared, Some(snapshot_profile(&ctx, id)?))
    } else { (None, None, None) };
    if let Some(profile) = &profile {
        ctx.paths.sync_shared_marker(profile).map_err(|e| e.to_string())?;
    }
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let _reservation = reservation;
        let _shared_reservation = shared_reservation;
        snapshots::import_world(&paths, profile.as_ref(), selected.path())
    }).await.map_err(|e| e.to_string())?.map(Some).map_err(|e| format!("{e:#}"))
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
    let _lifecycle = ctx.activity_guard()?;
    // Reserve first, snapshot second: snapshotting before the reservation
    // lets a concurrent delete/edit slip in between and makes the copy
    // resurrect (or clone) a profile that no longer matches state.
    let lock = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    let copy = tokio::task::spawn_blocking(move || {
        let _lock = lock;
        library::duplicate(&paths, &profile)
    }).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    register(&ctx, copy)
}

#[tauri::command]
pub async fn export_pack(ctx: State<'_, AppContext>, profile_id: String, folders: Vec<String>) -> Result<String, String> {
    let _lifecycle = ctx.activity_guard()?;
    let client = ctx.http.clone();
    // Reserve (profile, then shared folder) before snapshotting, for the
    // same reason as duplicate_profile. The shared lock also keeps a
    // running shared session from rewriting saves mid-export.
    let lock = reserve_profile(&ctx, &profile_id)?;
    let shared_game = reserve_shared_game(&ctx, &profile_id, true)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    ctx.paths.sync_shared_marker(&profile).map_err(|e| e.to_string())?;
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let _lock = lock;
        let _shared_game = shared_game;
        library::export(&paths, &profile, folders, &client)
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
        for profile in &profiles {
            let _ = paths.sync_shared_marker(profile);
        }
        let mut visits = twilight_core::activity::history(&paths.root).map_err(|e| e.to_string())?;
        visits.sort_by_key(|visit| std::cmp::Reverse(visit.end));
        let mut result = Vec::new();
        for profile in profiles {
            let Ok(home) = paths.profile_dir(&profile.id).and_then(|path| Ok(path.canonicalize()?)) else { continue };
            // Rust Edition keeps its worlds in Horizon's instance folder, not
            // directly under the profile; see `LauncherPaths::saves_dir`.
            if let Ok(Some(saves)) = paths.existing_saves_dir(&profile.id) {
                let entries = std::fs::read_dir(&saves).into_iter().flatten();
                let mut worlds = entries.flatten().filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    // Restored snapshots are library copies, not somewhere the
                    // player has been, so they never take a "recent" slot.
                    // Hidden folders are restore staging left behind by an
                    // interrupted copy, not worlds.
                    if name.starts_with('.') || snapshots::is_restored(&name) { return None; }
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
pub async fn modpack_versions(ctx: State<'_, AppContext>, project_id: String) -> Result<Vec<PackRelease>, String> {
    let versions = twilight_core::modrinth::fetch_compatible_versions(&ctx.http, &project_id, None, None)
        .await.map_err(|e| e.to_string())?;
    Ok(versions.into_iter()
        .filter(|v| v.project_id == project_id && v.files.iter().any(|f| f.filename.ends_with(".mrpack")))
        .map(|v| PackRelease {
            id: v.id,
            label: format!("{} · {} · {}", v.version_number, v.game_versions.join(", "), v.loaders.join(", ")),
            recommended: false,
        }).collect())
}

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
    if target.settings_source.as_deref() == Some(profile_id.as_str()) {
        target.settings_source = None;
    }
    let paths = ctx.paths.clone();
    // Worlds move out of the source saves folder, which for a shared
    // source is the shared folder every sharing profile uses: take the
    // shared lock (and align its marker) just for the transfer instead
    // of holding it across the downloads above.
    let shared_game = match reserve_shared_game(&ctx, &profile_id, true) {
        Ok(shared) => shared,
        Err(error) => {
            if let Ok(dir) = paths.profile_dir(&target.id) { let _ = std::fs::remove_dir_all(dir); }
            return Err(error);
        }
    };
    if let Err(error) = ctx.paths.sync_shared_marker(&source) {
        if let Ok(dir) = paths.profile_dir(&target.id) { let _ = std::fs::remove_dir_all(dir); }
        return Err(error.to_string());
    }
    let target = tokio::task::spawn_blocking(move || {
        let _shared_game = shared_game;
        if let Err(error) = library::transfer_worlds(&paths, &source, &target) {
            if let Ok(dir) = paths.profile_dir(&target.id) { let _ = std::fs::remove_dir_all(dir); }
            return Err(error.to_string());
        }
        Ok(target)
    }).await.map_err(|e| e.to_string())??;
    register(&ctx, target)
}

// Only the native picker and the known launcher roots can grant a copy source.
#[derive(Default)]
pub struct ImportSources(std::sync::Mutex<Vec<twilight_core::launcher_import::Source>>);

#[tauri::command]
pub async fn scan_launchers(
    window: tauri::WebviewWindow, sources: State<'_, ImportSources>, browse: bool,
) -> Result<Option<serde_json::Value>, String> {
    let root = if browse {
        let Some(folder) = rfd::AsyncFileDialog::new().set_parent(&window)
            .set_title("Choose a launcher or instance folder").pick_folder().await else { return Ok(None) };
        Some(folder.path().to_owned())
    } else { None };
    let found = tokio::task::spawn_blocking(move || twilight_core::launcher_import::discover(root))
        .await.map_err(|e| e.to_string())?;
    let data = serde_json::to_value(&found).map_err(|e| e.to_string())?;
    *sources.0.lock().map_err(|e| e.to_string())? = found;
    Ok(Some(data))
}

#[tauri::command]
pub async fn copy_launcher_profile(
    ctx: State<'_, AppContext>, sources: State<'_, ImportSources>, id: String,
) -> Result<Profile, String> {
    let _lifecycle = ctx.activity_guard()?;
    let mut source = {
        let mut items = sources.0.lock().map_err(|e| e.to_string())?;
        let index = items.iter().position(|s| s.profile.id == id).ok_or("Scan again to select this instance.")?;
        items.swap_remove(index)
    };
    if matches!(source.profile.mc_version.as_str(), "latest-release" | "latest-snapshot") {
        let latest = twilight_core::mojang::fetch_live_version_manifest(&ctx.http)
            .await.map_err(|e| e.to_string())?.latest;
        source.profile.mc_version = if source.profile.mc_version == "latest-release" { latest.release } else { latest.snapshot };
    }
    let paths = ctx.paths.clone();
    let profile = tokio::task::spawn_blocking(move || twilight_core::launcher_import::copy(&paths, source))
        .await.map_err(|e| e.to_string())?.map_err(|e| format!("{e:#}"))?;
    register(&ctx, profile)
}
