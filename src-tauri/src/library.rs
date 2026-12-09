use crate::{reserve_profile, snapshot_profile, AppContext};
use tauri::{ipc::{InvokeBody, Request}, State};
use twilight_core::{library, models::Profile};

pub(crate) fn register(ctx: &AppContext, profile: Profile) -> Result<Profile, String> {
    let result = (|| {
        let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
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
pub struct RecentWorld { profile: String, name: String, modified: u64 }

#[tauri::command]
pub async fn recent_worlds(ctx: State<'_, AppContext>) -> Result<Vec<RecentWorld>, String> {
    let profiles = ctx.state.lock().map_err(|e| e.to_string())?.profiles.clone();
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let mut worlds = Vec::new();
        for profile in profiles {
            let Ok(dir) = paths.profile_dir(&profile.id) else { continue };
            let saves = dir.join("saves");
            let Ok(entries) = std::fs::read_dir(&saves) else { continue };
            for entry in entries.flatten() {
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
                if let Some(modified) = library::world_timestamp(&saves, &name) {
                    worlds.push(RecentWorld { profile: profile.id.clone(), name, modified });
                }
            }
        }
        worlds.sort_by_key(|w| std::cmp::Reverse(w.modified));
        worlds
    }).await.map_err(|e| e.to_string())
}
