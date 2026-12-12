mod horizon;
mod failure_logs;
mod library;
mod updates;
mod microsoft;
mod sisu;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use twilight_core::models::{
    AccountType, CrashDiagnosis, DatapackInstallTarget, FileNode, JavaRuntimeInfo,
    LauncherSettings, LauncherStateSnapshot, ModLoaderKind, ModrinthContentKind,
    Profile, ScreenshotItem, SkinVariant, WardrobeAssetKind, WardrobeItem, WindowLaunchAction,
};
use twilight_core::paths::LauncherPaths;

#[tauri::command]
fn launcher_platform() -> &'static str { std::env::consts::OS }

#[tauri::command]
async fn system_memory_mb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let info = tokio::fs::read_to_string("/proc/meminfo").await.ok()?;
        let kb: u64 = info.lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))?
            .split_whitespace().next()?.parse().ok()?;
        Some(kb / 1024)
    }
    #[cfg(windows)]
    {
        let output = tokio::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory"])
            .output().await.ok()?;
        let bytes: u64 = std::str::from_utf8(&output.stdout).ok()?.trim().parse().ok()?;
        output.status.success().then_some(bytes / 1_048_576)
    }
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "hw.memsize"]).output().await.ok()?;
        let bytes: u64 = std::str::from_utf8(&output.stdout).ok()?.trim().parse().ok()?;
        output.status.success().then_some(bytes / 1_048_576)
    }
    #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
    { None }
}

pub struct AppContext {
    pub paths: LauncherPaths,
    pub http: reqwest::Client,
    pub state: Mutex<LauncherStateSnapshot>,
    renewal: tokio::sync::Mutex<()>,
    updating: tokio::sync::Mutex<()>,
    microsoft: Mutex<Option<(String, tokio::sync::oneshot::Sender<()>)>>,
    active_games: Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    profile_activity: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    pub wardrobe_fs_lock: tokio::sync::Mutex<()>,
    pub skin_sync_lock: tokio::sync::Mutex<()>,
    pub skin_sync_seq: Mutex<std::collections::HashMap<String, u64>>,
    pub java_sessions: Mutex<HashMap<String, microsoft::CachedJavaSession>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IslandEventPayload {
    pub status: String,
    pub progress: f32,
    pub active: bool,
}

// A game launch and an archive operation must never write/read the same world concurrently.
fn reserve_profile(ctx: &AppContext, id: &str) -> Result<tokio::sync::OwnedMutexGuard<()>, String> {
    let mut locks = ctx.profile_activity.lock().map_err(|e| e.to_string())?;
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = locks.get(id).and_then(Weak::upgrade).unwrap_or_default();
    locks.insert(id.to_owned(), Arc::downgrade(&lock));
    lock.try_lock_owned().map_err(|_| "Profile is in use. Close the game or wait for the save to finish.".into())
}

fn snapshot_profile(ctx: &AppContext, id: &str) -> Result<Profile, String> {
    ctx.state.lock().map_err(|e| e.to_string())?.profiles.iter()
        .find(|p| p.id == id).cloned().ok_or_else(|| "Profile not found".to_string())
}

#[tauri::command]
async fn save_world(ctx: State<'_, AppContext>, profile_id: String, world: String) -> Result<twilight_core::snapshots::WorldSave, String> {
    let activity = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        twilight_core::snapshots::save(&paths, &profile.id, &profile.name, &world)
    })
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_world_saves(ctx: State<'_, AppContext>) -> Result<Vec<twilight_core::snapshots::WorldSave>, String> {
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || twilight_core::snapshots::list(&paths))
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn restore_world_save(ctx: State<'_, AppContext>, profile_id: String, id: String) -> Result<String, String> {
    let activity = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    let id = id.parse().map_err(|_| "Invalid snapshot ID".to_string())?;
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        twilight_core::snapshots::restore(&paths, &profile.id, id)
    })
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
fn open_world_saves_folder(ctx: State<'_, AppContext>) -> Result<(), String> {
    let dir = twilight_core::snapshots::directory(&ctx.paths).map_err(|e| e.to_string())?;
    let opener = if cfg!(target_os = "windows") { "explorer.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(opener).arg(dir).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

fn public_snapshot(mut snapshot: LauncherStateSnapshot) -> LauncherStateSnapshot {
    for account in &mut snapshot.accounts {
        account.access_token = None;
        account.refresh_token = None;
    }
    snapshot
}

#[tauri::command]
async fn play_history(ctx: State<'_, AppContext>) -> Result<Vec<twilight_core::activity::Visit>, String> {
    let root = ctx.paths.root.clone();
    tokio::task::spawn_blocking(move || {
        let mut visits = twilight_core::activity::history(&root).map_err(|error| error.to_string())?;
        for visit in visits.iter_mut().filter(|visit| visit.kind == "server") {
            if let Some(address) = twilight_core::recent::logged_address(&visit.name) {
                visit.name = address;
            }
        }
        Ok(visits)
    }).await.map_err(|error| error.to_string())?
}

#[tauri::command]
fn get_launcher_state(ctx: State<'_, AppContext>) -> Result<LauncherStateSnapshot, String> {
    let guard = ctx.state.lock().map_err(|e| e.to_string())?;
    Ok(public_snapshot(guard.clone()))
}

fn merge_settings(current: &mut serde_json::Value, previous: &serde_json::Value, requested: serde_json::Value) {
    if previous == &requested { return; }
    match (current, previous, requested) {
        (serde_json::Value::Object(current), serde_json::Value::Object(previous), serde_json::Value::Object(requested)) => {
            for (key, value) in requested {
                let old = previous.get(&key).unwrap_or(&serde_json::Value::Null);
                merge_settings(current.entry(key).or_insert(serde_json::Value::Null), old, value);
            }
        }
        (current, _, requested) => *current = requested,
    }
}

#[tauri::command]
fn update_launcher_settings(
    ctx: State<'_, AppContext>,
    settings: LauncherSettings,
    previous: Option<LauncherSettings>,
) -> Result<LauncherSettings, String> {
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = guard.clone();
    next.settings = if let Some(previous) = previous {
        let encode = |s: &LauncherSettings| serde_json::to_value(s).map_err(|e| e.to_string());
        let mut current = encode(&next.settings)?;
        merge_settings(&mut current, &encode(&previous)?, encode(&settings)?);
        serde_json::from_value(current).map_err(|e| e.to_string())?
    } else { settings };
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *guard = next;
    Ok(guard.settings.clone())
}

#[tauri::command]
fn upsert_profile(
    ctx: State<'_, AppContext>,
    profile: Profile,
) -> Result<Vec<Profile>, String> {
    let _activity = reserve_profile(&ctx, &profile.id)?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    twilight_core::library::validate_settings_source(&profile, &guard.profiles).map_err(|e| e.to_string())?;
    ctx.paths.ensure_profile_layout(&profile.id).map_err(|e| e.to_string())?;
    let mut next = guard.clone();
    if let Some(existing) = next.profiles.iter_mut().find(|p| p.id == profile.id) {
        *existing = profile;
    } else {
        next.profiles.push(profile);
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *guard = next;
    Ok(guard.profiles.clone())
}

#[tauri::command]
fn delete_profile(
    ctx: State<'_, AppContext>,
    profile_id: String,
) -> Result<Vec<Profile>, String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    if !guard.profiles.iter().any(|profile| profile.id == profile_id) {
        return Err("Profile not found".into());
    }
    let prof_dir = ctx.paths.profile_dir(&profile_id).map_err(|e| e.to_string())?;
    match std::fs::remove_dir_all(prof_dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    let mut next = guard.clone();
    next.profiles.retain(|p| p.id != profile_id);
    for profile in &mut next.profiles {
        if profile.settings_source.as_ref() == Some(&profile_id) { profile.settings_source = None; }
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *guard = next;
    Ok(guard.profiles.clone())
}

#[tauri::command]
async fn fetch_mc_versions(
    ctx: State<'_, AppContext>,
) -> Result<twilight_core::mojang::VersionManifest, String> {
    twilight_core::mojang::fetch_live_version_manifest(&ctx.http)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn fetch_loader_versions(
    ctx: State<'_, AppContext>,
    loader: ModLoaderKind,
    mc_version: String,
) -> Result<Vec<twilight_core::loaders::LoaderVersionOption>, String> {
    twilight_core::loaders::list_loader_versions(&ctx.http, loader, &mc_version)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn create_offline_account_cmd(
    ctx: State<'_, AppContext>,
    username: String,
    external_yggdrasil_url: Option<String>,
) -> Result<LauncherStateSnapshot, String> {
    let mut acct = twilight_core::auth::create_offline_account(&username);
    acct.external_yggdrasil_url = external_yggdrasil_url;

    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    for a in &mut guard.accounts {
        a.active = false;
    }
    guard.accounts.push(acct);
    twilight_core::save_state(&ctx.paths, &guard).map_err(|e| e.to_string())?;
    Ok(public_snapshot(guard.clone()))
}

#[tauri::command]
fn set_active_account(
    ctx: State<'_, AppContext>,
    account_id: String,
) -> Result<LauncherStateSnapshot, String> {
    let mut attempt = ctx.microsoft.lock().map_err(|_| "Sign-in unavailable.")?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    if !guard.accounts.iter().any(|a| a.id == account_id) { return Err("Account removed.".into()); }
    let mut next = guard.clone();
    for acct in &mut next.accounts {
        acct.active = acct.id == account_id;
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *guard = next.clone();
    attempt.take();
    Ok(public_snapshot(next))
}

fn pending_horizon_sign_out(paths: &LauncherPaths) -> std::path::PathBuf {
    paths.root.join("horizon-account").join("pending-sign-out")
}

fn write_pending_horizon_sign_out(paths: &LauncherPaths, uuid: &str) -> Result<(), String> {
    let uuid = uuid::Uuid::parse_str(uuid).map_err(|_| "Invalid linked account ID")?.simple().to_string();
    let path = pending_horizon_sign_out(paths);
    let directory = path.parent().ok_or("Invalid Horizon account directory")?;
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut pending = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    std::io::Write::write_all(pending.as_file_mut(), uuid.as_bytes()).map_err(|e| e.to_string())?;
    pending.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

fn clear_pending_horizon_sign_out(paths: &LauncherPaths) {
    let _ = std::fs::remove_file(pending_horizon_sign_out(paths));
}

async fn reconcile_pending_horizon_sign_out(app: AppHandle) {
    let ctx = app.state::<AppContext>();
    let path = pending_horizon_sign_out(&ctx.paths);
    let Ok(uuid) = std::fs::read_to_string(&path) else { return };
    let Ok(uuid) = uuid::Uuid::parse_str(uuid.trim()) else { return };
    let uuid = uuid.simple().to_string();
    let _skin_sync = ctx.skin_sync_lock.lock().await;
    let _renewal = ctx.renewal.lock().await;
    if twilight_core::horizon::ensure_helper(&ctx.http, &ctx.paths, &|_| {}).await.is_err()
        || twilight_core::horizon::sign_out(&ctx.paths, &uuid).await.is_err() { return; }
    let id = format!("{}{uuid}", twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
    microsoft::forget_java_session(&ctx, Some(&id));
    let Ok(mut state) = ctx.state.lock() else { return };
    let mut next = state.clone();
    next.accounts.retain(|account| account.id != id);
    if !next.accounts.iter().any(|account| account.active) {
        if let Some(first) = next.accounts.first_mut() { first.active = true; }
    }
    if twilight_core::save_state(&ctx.paths, &next).is_ok() {
        *state = next;
        clear_pending_horizon_sign_out(&ctx.paths);
    }
}

#[tauri::command]
async fn remove_account(
    ctx: State<'_, AppContext>,
    account_id: String,
) -> Result<LauncherStateSnapshot, String> {
    let _skin_sync = ctx.skin_sync_lock.lock().await;
    let _renewal = ctx.renewal.lock().await;
    let linked_uuid = account_id.strip_prefix(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
    microsoft::forget_java_session(&ctx, Some(&account_id));
    let (removed, removed_index, next) = {
        let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
        let removed_index = state.accounts.iter().position(|account| account.id == account_id)
            .ok_or("Account removed.")?;
        let removed = state.accounts[removed_index].clone();
        if let Some(uuid) = linked_uuid { write_pending_horizon_sign_out(&ctx.paths, uuid)?; }
        let mut next = state.clone();
        next.accounts.retain(|account| account.id != account_id);
        if !next.accounts.iter().any(|account| account.active) {
            if let Some(first) = next.accounts.first_mut() {
                first.active = true;
            }
        }
        if let Err(error) = twilight_core::save_state(&ctx.paths, &next) {
            if linked_uuid.is_some() { clear_pending_horizon_sign_out(&ctx.paths); }
            return Err(error.to_string());
        }
        *state = next.clone();
        (removed, removed_index, next)
    };
    if let Some(uuid) = linked_uuid {
        if let Err(error) = twilight_core::horizon::sign_out(&ctx.paths, uuid).await {
            let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
            let mut restored = state.clone();
            if !restored.accounts.iter().any(|account| account.id == removed.id) {
                let mut removed = removed;
                if restored.accounts.iter().any(|account| account.active) { removed.active = false; }
                restored.accounts.insert(removed_index.min(restored.accounts.len()), removed);
            }
            twilight_core::save_state(&ctx.paths, &restored).map_err(|rollback| {
                format!("Horizon sign-out failed ({error}); restoring the Twilight account also failed: {rollback}")
            })?;
            *state = restored;
            clear_pending_horizon_sign_out(&ctx.paths);
            return Err(format!("Horizon sign-out failed; the Twilight account was kept so you can retry: {error}"));
        }
        clear_pending_horizon_sign_out(&ctx.paths);
    }
    Ok(public_snapshot(next))
}

#[tauri::command]
async fn import_and_equip_wardrobe_png(
    ctx: State<'_, AppContext>,
    account_id: String,
    name: String,
    base64_png: String,
    kind: WardrobeAssetKind,
    variant: SkinVariant,
) -> Result<LauncherStateSnapshot, String> {
    let _serial = ctx.skin_sync_lock.lock().await;
    let clean_b64 = base64_png
        .split(',')
        .last()
        .unwrap_or(&base64_png);
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(clean_b64)
        .map_err(|e| format!("Invalid base64 PNG: {e}"))?;

    let sync_seq = {
        let _fs_guard = ctx.wardrobe_fs_lock.lock().await;

        let mut item: WardrobeItem = twilight_core::auth::import_png_to_wardrobe(
            &ctx.paths,
            &png_bytes,
            &name,
            kind,
            variant,
        )
        .map_err(|e| e.to_string())?;

        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut staged = guard.clone();
        if let Some(existing) = staged
            .wardrobe
            .iter_mut()
            .find(|w| w.sha256 == item.sha256 && w.kind == item.kind)
        {
            if kind == WardrobeAssetKind::Skin {
                existing.variant = variant;
            }
        } else {
            if kind == WardrobeAssetKind::Skin {
                let next = staged.wardrobe.iter().filter(|item| item.kind == WardrobeAssetKind::Skin)
                    .filter_map(|item| item.name.strip_prefix("Skin ")?.parse::<u32>().ok())
                    .max().unwrap_or(0).saturating_add(1);
                item.name = format!("Skin {next}");
            }
            staged.wardrobe.insert(0, item.clone());
        }
        let mut needs_sync = false;
        if let Some(acct) = staged.accounts.iter_mut().find(|a| a.id == account_id) {
            match kind {
                WardrobeAssetKind::Skin => {
                    acct.skin_sha256 = Some(item.sha256.clone());
                    acct.skin_variant = variant;
                    if acct.account_type == AccountType::Microsoft {
                        acct.pending_skin_upload = true;
                        needs_sync = acct.access_token.is_some() || acct.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
                    }
                }
                WardrobeAssetKind::Cape => {
                    acct.custom_cape_sha256 = Some(item.sha256.clone());
                }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(|e| e.to_string())?;
        *guard = staged;
        if needs_sync {
            let mut seq_map = ctx.skin_sync_seq.lock().map_err(|e| e.to_string())?;
            let entry = seq_map.entry(account_id.clone()).or_insert(0);
            *entry += 1;
            Some(*entry)
        } else {
            None
        }
    };

    if let Some(my_seq) = sync_seq {
        sync_latest_premium_skin(&ctx, &account_id, my_seq).await?;
    }

    let guard = ctx.state.lock().map_err(|e| e.to_string())?;
    Ok(public_snapshot(guard.clone()))
}

async fn sync_latest_premium_skin(
    ctx: &AppContext,
    account_id: &str,
    my_seq: u64,
) -> Result<(), String> {
    let upload_info = {
        let guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let seq_map = ctx.skin_sync_seq.lock().map_err(|e| e.to_string())?;
        let latest_seq = seq_map.get(account_id).copied().unwrap_or(0);
        if latest_seq != my_seq {
            return Ok(());
        }
        guard
            .accounts
            .iter()
            .find(|a| a.id == account_id && a.account_type == AccountType::Microsoft)
            .and_then(|acct| {
                let sha = acct.skin_sha256.clone()?;
                if sha.is_empty() {
                    return None;
                }
                Some((
                    ctx.paths.wardrobe_skins_dir().join(format!("{sha}.png")),
                    acct.skin_variant,
                ))
            })
    };

    if let Some((skin_path, active_variant)) = upload_info {
        let png_bytes = std::fs::read(&skin_path).map_err(|err| {
            format!(
                "Skin selected locally, but reading local PNG for Mojang sync failed (select again to retry): {err}"
            )
        })?;
        microsoft::with_java_session(ctx, account_id, "mojang_skin_upload", "uploading your skin", |token| {
            let http = ctx.http.clone();
            let png = png_bytes.clone();
            async move { twilight_core::auth::upload_skin_to_mojang_premium(&http, &token, png, active_variant).await }
        })
        .await
        .map_err(|err| format!("Skin saved locally, but it was not applied to Minecraft yet. {err}"))?;
        let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut next = state.clone();
        if let Some(a) = next.accounts.iter_mut().find(|a| a.id == account_id) {
            a.pending_skin_upload = false;
            twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
            *state = next;
        }
    }
    Ok(())
}

#[tauri::command]
async fn equip_existing_wardrobe_item(
    ctx: State<'_, AppContext>,
    account_id: String,
    sha256: String,
    kind: WardrobeAssetKind,
    variant: SkinVariant,
) -> Result<LauncherStateSnapshot, String> {
    let _serial = ctx.skin_sync_lock.lock().await;
    if !sha256.is_empty() && !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid wardrobe asset hash".to_string());
    }
    let sync_seq = {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut staged = guard.clone();
        let mut needs_sync = false;
        if let Some(acct) = staged.accounts.iter_mut().find(|a| a.id == account_id) {
            match kind {
                WardrobeAssetKind::Skin => {
                    if let Some(skin) = staged
                        .wardrobe
                        .iter_mut()
                        .find(|w| w.kind == WardrobeAssetKind::Skin && w.sha256 == sha256)
                    {
                        skin.variant = variant;
                    }
                    acct.skin_sha256 = if sha256.is_empty() {
                        acct.pending_skin_upload = false;
                        None
                    } else {
                        if acct.account_type == AccountType::Microsoft {
                            acct.pending_skin_upload = true;
                            needs_sync = acct.access_token.is_some() || acct.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
                        }
                        Some(sha256)
                    };
                    acct.skin_variant = variant;
                }
                WardrobeAssetKind::Cape => {
                    acct.custom_cape_sha256 = if sha256.is_empty() {
                        None
                    } else {
                        Some(sha256)
                    };
                }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(|e| e.to_string())?;
        *guard = staged;
        if needs_sync {
            let mut seq_map = ctx.skin_sync_seq.lock().map_err(|e| e.to_string())?;
            let entry = seq_map.entry(account_id.clone()).or_insert(0);
            *entry += 1;
            Some(*entry)
        } else {
            None
        }
    };

    if let Some(my_seq) = sync_seq {
        sync_latest_premium_skin(&ctx, &account_id, my_seq).await?;
    }

    let guard = ctx.state.lock().map_err(|e| e.to_string())?;
    Ok(public_snapshot(guard.clone()))
}

#[tauri::command]
async fn rename_wardrobe_skin(ctx: State<'_, AppContext>, sha256: String, name: String) -> Result<LauncherStateSnapshot, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Enter a skin name of 1 to 64 characters.".into());
    }
    let _fs = ctx.wardrobe_fs_lock.lock().await;
    let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = state.clone();
    let skin = next.wardrobe.iter_mut().find(|item| item.kind == WardrobeAssetKind::Skin && item.sha256 == sha256)
        .ok_or("Skin not found")?;
    skin.name = name.to_owned();
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *state = next;
    Ok(public_snapshot(state.clone()))
}

#[tauri::command]
async fn remove_wardrobe_item(
    ctx: State<'_, AppContext>,
    sha256: String,
    kind: WardrobeAssetKind,
) -> Result<LauncherStateSnapshot, String> {
    let _serial = ctx.skin_sync_lock.lock().await;
    if sha256.is_empty() || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("Invalid wardrobe asset hash".to_string());
    }
    let _fs_guard = ctx.wardrobe_fs_lock.lock().await;
    let asset_path = match kind {
        WardrobeAssetKind::Skin => ctx.paths.wardrobe_skins_dir().join(format!("{sha256}.png")),
        WardrobeAssetKind::Cape => ctx.paths.wardrobe_capes_dir().join(format!("{sha256}.png")),
    };

    let committed = {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut staged = guard.clone();
        staged
            .wardrobe
            .retain(|w| !(w.sha256 == sha256 && w.kind == kind));
        for acct in &mut staged.accounts {
            match kind {
                WardrobeAssetKind::Skin => {
                    if acct.skin_sha256.as_deref() == Some(sha256.as_str()) {
                        acct.skin_sha256 = None;
                        acct.pending_skin_upload = false;
                    }
                }
                WardrobeAssetKind::Cape => {
                    if acct.custom_cape_sha256.as_deref() == Some(sha256.as_str()) {
                        acct.custom_cape_sha256 = None;
                    }
                }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(|e| e.to_string())?;
        *guard = staged.clone();
        staged
    };

    if asset_path.exists() {
        let _ = std::fs::remove_file(asset_path);
    }
    Ok(public_snapshot(committed))
}

#[tauri::command]
async fn select_official_cape_cmd(
    ctx: State<'_, AppContext>,
    account_id: String,
    cape_id: Option<String>,
) -> Result<LauncherStateSnapshot, String> {
    let _serial = ctx.skin_sync_lock.lock().await;
    let action = if cape_id.is_some() { "changing your cape" } else { "hiding your cape" };
    microsoft::with_java_session(&ctx, &account_id, "mojang_cape", action, |token| {
        let http = ctx.http.clone();
        let cape = cape_id.clone();
        async move { twilight_core::auth::select_official_mojang_cape(&http, &token, cape.as_deref()).await }
    })
    .await?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = guard.clone();
    let acct = next.accounts.iter_mut().find(|a| a.id == account_id).ok_or("Account removed.")?;
    for cape in &mut acct.official_capes {
        cape.state = if cape_id.as_deref() == Some(cape.id.as_str()) { "ACTIVE" } else { "INACTIVE" }.into();
    }
    acct.official_cape_id = cape_id;
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| format!("Cape updated on Minecraft. Could not save the local selection: {e}"))?;
    *guard = next.clone();
    Ok(public_snapshot(next))
}

#[tauri::command]
async fn search_modrinth_cmd(
    ctx: State<'_, AppContext>,
    query: String,
    kind: ModrinthContentKind,
    mc_version: Option<String>,
    loader: Option<ModLoaderKind>,
    offset: u32,
) -> Result<twilight_core::modrinth::ModrinthSearchResponse, String> {
    twilight_core::modrinth::search_modrinth(
        &ctx.http,
        &query,
        kind,
        mc_version.as_deref(),
        loader,
        20,
        offset,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn install_modrinth_to_profile_cmd(
    app: AppHandle,
    ctx: State<'_, AppContext>,
    profile_id: String,
    project_id: String,
    kind: ModrinthContentKind,
    datapack_target: Option<DatapackInstallTarget>,
) -> Result<Vec<String>, String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let profile = {
        let guard = ctx.state.lock().map_err(|e| e.to_string())?;
        guard
            .profiles
            .iter()
            .find(|p| p.id == profile_id)
            .cloned()
            .ok_or_else(|| "Target profile not found".to_string())?
    };

    if profile.horizon { return Err("Use Add content in the Rust Edition profile".into()); }
    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: format!("Installing into {}...", profile.name),
            progress: 0.35,
            active: true,
        },
    );

    let res = twilight_core::modrinth::install_content_into_profile(
        &ctx.http,
        &ctx.paths,
        &profile,
        &project_id,
        kind,
        datapack_target,
    )
    .await
    .map_err(|e| e.to_string())?;

    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: format!("Installed {} file(s)", res.len()),
            progress: 1.0,
            active: false,
        },
    );
    Ok(res)
}

#[tauri::command]
async fn install_modpack_new_profile_cmd(
    app: AppHandle,
    ctx: State<'_, AppContext>,
    project_id: String,
    custom_name: Option<String>,
    icon: Option<String>,
) -> Result<Profile, String> {
    let default_ram = {
        let guard = ctx.state.lock().map_err(|e| e.to_string())?;
        guard.settings.default_memory_mb
    };

    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: "Creating profile & unpacking .mrpack...".to_string(),
            progress: 0.4,
            active: true,
        },
    );

    let mut new_profile = twilight_core::modrinth::install_modpack_as_new_profile(
        &ctx.http,
        &ctx.paths,
        &project_id,
        custom_name,
        default_ram,
    )
    .await
    .map_err(|e| e.to_string())?;

    if let Some(icon) = icon.filter(|v| v.len() <= 2_000_000 && v.starts_with("data:image/")) { new_profile.icon = icon; }
    let new_profile = library::register(&ctx, new_profile)?;

    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: format!("Modpack ready: {}", new_profile.name),
            progress: 1.0,
            active: false,
        },
    );

    Ok(new_profile)
}

// --- Built-in Directory Explorer, Config Editor & Screenshots ---

#[tauri::command]
fn explorer_list_dir(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_dir: String,
) -> Result<Vec<FileNode>, String> {
    twilight_core::files::list_profile_directory(&ctx.paths, &profile_id, &relative_dir)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_create_dir(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_dir: String,
) -> Result<(), String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    twilight_core::files::create_profile_subfolder(&ctx.paths, &profile_id, &relative_dir)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_upload_file(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_dir: String,
    file_name: String,
    base64_bytes: String,
) -> Result<(), String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let raw_b64 = base64_bytes.split(',').last().unwrap_or(&base64_bytes);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|e| e.to_string())?;

    twilight_core::files::write_uploaded_bytes_into_profile(
        &ctx.paths,
        &profile_id,
        &relative_dir,
        &file_name,
        &bytes,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_extract_archive(
    ctx: State<'_, AppContext>,
    profile_id: String,
    archive_relative_path: String,
) -> Result<usize, String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    twilight_core::files::extract_archive_inside_profile(
        &ctx.paths,
        &profile_id,
        &archive_relative_path,
        None,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_rename_or_move(
    ctx: State<'_, AppContext>,
    profile_id: String,
    from_rel: String,
    to_rel: String,
) -> Result<(), String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    twilight_core::files::rename_or_move_profile_entry(&ctx.paths, &profile_id, &from_rel, &to_rel)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_delete_entry(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_path: String,
) -> Result<(), String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    twilight_core::files::delete_profile_entry(&ctx.paths, &profile_id, &relative_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn config_read_text(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_path: String,
) -> Result<String, String> {
    twilight_core::files::read_profile_text_file(&ctx.paths, &profile_id, &relative_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn config_write_text(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_path: String,
    content: String,
) -> Result<(), String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    twilight_core::files::write_profile_text_file(&ctx.paths, &profile_id, &relative_path, &content)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_profile_worlds_cmd(
    ctx: State<'_, AppContext>,
    profile_id: String,
) -> Result<Vec<String>, String> {
    twilight_core::files::list_profile_worlds(&ctx.paths, &profile_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_profile_screenshots_cmd(
    ctx: State<'_, AppContext>,
    profile_id: String,
) -> Result<Vec<ScreenshotItem>, String> {
    twilight_core::files::list_profile_screenshots(&ctx.paths, &profile_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_portable_javas_cmd(ctx: State<'_, AppContext>) -> Vec<JavaRuntimeInfo> {
    twilight_core::java_manager::list_installed_portable_javas(&ctx.paths)
}

#[tauri::command]
async fn list_available_java_majors_cmd(ctx: State<'_, AppContext>) -> Result<Vec<u32>, String> {
    Ok(twilight_core::java_manager::fetch_available_java_majors(&ctx.http).await)
}

#[tauri::command]
async fn install_portable_java_cmd(
    app: AppHandle,
    ctx: State<'_, AppContext>,
    major_version: u32,
) -> Result<JavaRuntimeInfo, String> {
    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: format!("Downloading Portable OpenJDK {major_version}..."),
            progress: 0.45,
            active: true,
        },
    );
    let info =
        twilight_core::java_manager::ensure_portable_java(&ctx.http, &ctx.paths, major_version)
            .await
            .map_err(|e| e.to_string())?;
    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: format!("OpenJDK {major_version} Ready"),
            progress: 1.0,
            active: false,
        },
    );
    Ok(info)
}

#[tauri::command]
fn diagnose_crash_cmd(raw_log: String) -> CrashDiagnosis {
    twilight_core::crash_doctor::analyze_crash_log(&raw_log)
}

#[tauri::command]
async fn share_crash_log_cmd(
    ctx: State<'_, AppContext>,
    raw_log: String,
) -> Result<String, String> {
    twilight_core::crash_doctor::upload_sanitized_log_to_mclogs(&ctx.http, &raw_log)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_profile(ctx: State<'_, AppContext>, profile_id: String) -> Result<(), String> {
    if let Some(stop) = ctx.active_games.lock().map_err(|e| e.to_string())?.remove(&profile_id) {
        let _ = stop.send(());
    }
    Ok(())
}

#[tauri::command]
async fn launch_profile_cmd(
    app: AppHandle,
    ctx: State<'_, AppContext>,
    profile_id: String,
    output: tauri::ipc::Channel<String>,
    started: tauri::ipc::Channel<bool>,
    world: Option<String>,
    server: Option<String>,
) -> Result<Option<i32>, String> {
    let _activity = reserve_profile(&ctx, &profile_id)?;
    let (settings, mut profile, account) = {
        let guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let prof = guard
            .profiles
            .iter()
            .find(|p| p.id == profile_id)
            .cloned()
            .ok_or_else(|| "Profile not found".to_string())?;
        let acct = if prof.horizon {
            guard.accounts.iter().find(|a| a.active && a.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX))
                .or_else(|| guard.accounts.iter().find(|a| a.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX))).cloned()
        } else {
            guard.accounts.iter().find(|a| a.active).or_else(|| guard.accounts.first()).cloned()
        };
        (guard.settings.clone(), prof, acct)
    };

    if let Some(source) = &profile.settings_source {
        let source_lock = reserve_profile(&ctx, source)?;
        snapshot_profile(&ctx, source)?;
        twilight_core::library::sync_options(&ctx.paths, source, &profile.id)
            .map_err(|e| format!("Settings sync failed: {e}"))?;
        drop(source_lock);
    }
    let _ = output.send("Checking account session…".into());
    let account = if profile.horizon {
        Some(account.ok_or("Sign in with Microsoft in Twilight Accounts before launching Rust Edition")?)
    } else {
        let account = account.ok_or("No active account configured")?;
        Some(microsoft::current_account(&ctx, &account.id).await?)
    };

    // Execute user's configured WindowLaunchAction when game starts
    let app_for_prog = app.clone();
    let window_action = settings.window_launch_action;

    let progress_output = output.clone();
    let mut last_percent = None;
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
    ctx.active_games.lock().map_err(|e| e.to_string())?.insert(profile_id.clone(), stop_tx);
    let mut game_started = false;
    let started_flag = &mut game_started;
    let exit_code = twilight_core::launch::launch_destination(
        &ctx.http,
        &ctx.paths,
        &settings,
        &mut profile,
        account.as_ref(),
        world.as_deref(),
        server.as_deref(),
        stop_rx,
        move |status, progress| {
            let percent = (progress * 100.0) as u32;
            if last_percent == Some(percent) && status.starts_with("Verifying ") { return; }
            let _ = progress_output.send(format!("[{percent}%] {status}"));
            last_percent = Some(percent);
            let _ = app_for_prog.emit(
                "twilight://island",
                IslandEventPayload {
                    status: status.clone(),
                    progress,
                    active: true,
                },
            );
            if progress >= 1.0 {
                *started_flag = true;
                let _ = started.send(true);
                if let Some(win) = app_for_prog.get_webview_window("main") {
                    match window_action {
                        WindowLaunchAction::Minimize => {
                            let _ = win.minimize();
                        }
                        WindowLaunchAction::MinimizeToTray => {
                            let _ = win.hide();
                        }
                        WindowLaunchAction::Close => {
                            let _ = win.hide();
                        }
                        WindowLaunchAction::KeepOpen => {}
                    }
                }
            }
        },
        move |line| {
            let _ = output.send(line);
        },
    )
    .await;
    ctx.active_games.lock().map_err(|e| e.to_string())?.remove(&profile_id);
    if !matches!(&exit_code, Ok(Some(0))) || settings.restore_on_game_close {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }

    let exit_code = exit_code.map_err(|e| {
        let _ = app.emit("twilight://island", IslandEventPayload { status: "Launch failed".into(), progress: 0.0, active: false });
        format!("{e:#}")
    })?;
    if exit_code == Some(0) && window_action == WindowLaunchAction::Close && !settings.restore_on_game_close {
        if let Some(window) = app.get_webview_window("main") { let _ = window.close(); }
    }

    // A failed preparation never changes the profile’s recent-play time.
    if game_started {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        if let Some(p) = guard.profiles.iter_mut().find(|p| p.id == profile.id) {
            p.loader_version = profile.loader_version;
            p.last_played = Some(chrono::Utc::now().to_rfc3339());
        }
        let _ = twilight_core::save_state(&ctx.paths, &guard);
    }

    let _ = app.emit(
        "twilight://island",
        IslandEventPayload {
            status: exit_code.map_or_else(|| "Minecraft stopped".into(), |code| format!("Minecraft exited (code {code})")),
            progress: 1.0,
            active: false,
        },
    );

    Ok(exit_code)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = LauncherPaths::resolve_default().expect("Failed initializing TwilightLauncher directories");
    let initial_state = twilight_core::load_or_init_state(&paths).expect("Failed loading TwilightLauncher state");
    let http = reqwest::Client::builder()
        .user_agent(concat!("TwilightLauncher/", env!("CARGO_PKG_VERSION"), " (github.com/vivaan6810/TwilightLauncher)"))
        .build()
        .expect("Failed building HTTP client");

    tauri::Builder::default()
        .manage(AppContext {
            paths,
            http,
            state: Mutex::new(initial_state),
            updating: Default::default(),
            microsoft: Mutex::new(None),
            renewal: tokio::sync::Mutex::new(()),
            active_games: Mutex::new(HashMap::new()),
            profile_activity: Mutex::new(HashMap::new()),
            wardrobe_fs_lock: tokio::sync::Mutex::new(()),
            skin_sync_lock: tokio::sync::Mutex::new(()),
            java_sessions: Mutex::new(HashMap::new()),
            skin_sync_seq: Mutex::new(std::collections::HashMap::new()),
        })
        .setup(|app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(reconcile_pending_horizon_sign_out(handle));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            failure_logs::save_failure_log,
            failure_logs::open_failure_log,
            horizon::horizon_action,
            horizon::sign_in_for_twilight,
            horizon::open_horizon_sign_in_page,
            library::recent_destinations,
            library::linked_versions,
            library::switch_version,
            library::duplicate_profile,
            library::import_pack,
            library::export_pack,
            get_launcher_state,
            play_history,
            updates::check_update,
            updates::install_update,
            updates::can_restore_appimage,
            updates::restore_appimage,
            system_memory_mb,
            launcher_platform,
            save_world,
            list_world_saves,
            restore_world_save,
            open_world_saves_folder,
            update_launcher_settings,
            upsert_profile,
            delete_profile,
            fetch_mc_versions,
            fetch_loader_versions,
            create_offline_account_cmd,
            microsoft::sign_in_microsoft,
            microsoft::refresh_wardrobe,
            microsoft::cancel_microsoft,
            set_active_account,
            remove_account,
            import_and_equip_wardrobe_png,
            equip_existing_wardrobe_item,
            remove_wardrobe_item,
            rename_wardrobe_skin,
            select_official_cape_cmd,
            search_modrinth_cmd,
            install_modrinth_to_profile_cmd,
            install_modpack_new_profile_cmd,
            explorer_list_dir,
            explorer_create_dir,
            explorer_upload_file,
            explorer_extract_archive,
            explorer_rename_or_move,
            explorer_delete_entry,
            config_read_text,
            config_write_text,
            list_profile_worlds_cmd,
            list_profile_screenshots_cmd,
            list_portable_javas_cmd,
            list_available_java_majors_cmd,
            install_portable_java_cmd,
            diagnose_crash_cmd,
            share_crash_log_cmd,
            stop_profile,
            launch_profile_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TwilightLauncher");
}
