use crate::{reserve_profile, reserve_shared_game, snapshot_profile, AppContext};
use tauri::State;
use twilight_core::modrinth::content::{
    BrowserEntry, CheckResult, Choice, Edit, Folder, Selection,
};

pub(crate) fn recover(ctx: &AppContext, profile_id: &str) -> Result<(), String> {
    let root = ctx
        .paths
        .profile_dir(profile_id)
        .map_err(|e| e.to_string())?;
    twilight_core::modrinth::content::recover_profile(&root).map_err(|e| e.to_string())
}

fn open(ctx: &AppContext, profile_id: &str, folder: &str) -> Result<Folder, String> {
    let profile = snapshot_profile(ctx, profile_id)?;
    let root = ctx
        .paths
        .profile_dir(profile_id)
        .map_err(|e| e.to_string())?;
    Folder::open(&root, &profile, folder).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn modrinth_inventory(
    ctx: State<'_, AppContext>,
    profile_id: String,
    folder: String,
    project_id: Option<String>,
) -> Result<std::collections::HashMap<String, BrowserEntry>, String> {
    let _lifecycle = ctx.activity_guard()?;
    let inventory = {
        let _activity = reserve_profile(&ctx, &profile_id)?;
        let root = ctx
            .paths
            .profile_dir(&profile_id)
            .map_err(|e| e.to_string())?;
        if !matches!(folder.as_str(), "mods" | "resourcepacks" | "shaderpacks") {
            return Err("Unsupported inventory folder".into());
        }
        if !root.join(&folder).try_exists().map_err(|e| e.to_string())? {
            return Ok(Default::default());
        }
        open(&ctx, &profile_id, &folder)?
            .browser_inventory()
            .await
            .map_err(|e| e.to_string())?
    };
    inventory
        .projects(&ctx.http, project_id.as_deref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_content_updates(
    ctx: State<'_, AppContext>,
    profile_id: String,
    folder: String,
) -> Result<CheckResult, String> {
    let _lifecycle = ctx.activity_guard()?;
    let inventory = {
        let _activity = reserve_profile(&ctx, &profile_id)?;
        open(&ctx, &profile_id, &folder)?
            .browser_inventory()
            .await
            .map_err(|e| e.to_string())?
    };
    let rows = inventory
        .check(&ctx.http)
        .await
        .map_err(|e| e.to_string())?;
    Ok(CheckResult {
        rows,
        fingerprint: inventory.fingerprint(),
    })
}

#[tauri::command]
pub async fn content_fingerprint(
    ctx: State<'_, AppContext>,
    profile_id: String,
    folder: String,
) -> Result<String, String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let inventory = open(&ctx, &profile_id, &folder)?
        .browser_inventory()
        .await
        .map_err(|e| e.to_string())?;
    Ok(inventory.fingerprint())
}

#[tauri::command]
pub async fn content_versions(
    ctx: State<'_, AppContext>,
    profile_id: String,
    folder: String,
    name: String,
) -> Result<Vec<Choice>, String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile_id)?;
    open(&ctx, &profile_id, &folder)?
        .choices(&ctx.http, &name)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn apply_content_updates(
    ctx: State<'_, AppContext>,
    profile_id: String,
    folder: String,
    selections: Vec<Selection>,
) -> Result<usize, String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let _shared_game = reserve_shared_game(&ctx, &profile_id, true)?;
    open(&ctx, &profile_id, &folder)?
        .apply(&ctx.http, selections)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn edit_content(
    ctx: State<'_, AppContext>,
    profile_id: String,
    folder: String,
    names: Vec<String>,
    action: Edit,
) -> Result<(), String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let _shared_game = reserve_shared_game(&ctx, &profile_id, true)?;
    let folder = open(&ctx, &profile_id, &folder)?;
    tokio::task::spawn_blocking(move || {
        let _reservation = _activity;
        let _shared_game = _shared_game;
        folder.edit(names, action).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

use twilight_core::modrinth::content::diagnostics::{Report, Trial};

#[tauri::command]
pub async fn inspect_mods(ctx: State<'_, AppContext>, profile_id: String) -> Result<Report, String> {
    let _guards = crate::profile_guards(&ctx, &profile_id)?;
    let inventory = open(&ctx, &profile_id, "mods")?.browser_inventory().await.map_err(|e| e.to_string())?;
    let root = ctx.paths.profile_dir(&profile_id).map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let report = inventory.diagnostics();
        if report.litematica() {
            // Report a folder error on opening the manager without hiding other mod tools.
            let _ = twilight_core::modrinth::content::diagnostics::ensure_schematics(&root);
        }
        report
    }).await.map_err(|e| e.to_string())
}

pub(crate) async fn begin_trial(ctx: &AppContext, id: &str, trial: Trial) -> Result<(), String> {
    let inventory = open(ctx, id, "mods")?.browser_inventory().await.map_err(|e| e.to_string())?;
    inventory.begin_trial(trial).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn manage_schematics(
    ctx: State<'_, AppContext>,
    profile_id: String,
    provider: String,
    action: twilight_core::modrinth::content::diagnostics::SchematicAction,
) -> Result<Vec<String>, String> {
    let _guards = crate::profile_guards(&ctx, &profile_id)?;
    let folder = open(&ctx, &profile_id, "mods")?;
    tokio::task::spawn_blocking(move || {
        folder.schematics(&provider, action).map_err(|e| e.to_string())
    }).await.map_err(|e| e.to_string())?
}
