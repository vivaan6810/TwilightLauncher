//! Account commands: offline accounts, switching, removal, and Horizon sign-out recovery.
use tauri::{AppHandle, Manager, State};
use twilight_core::models::LauncherStateSnapshot;
use twilight_core::paths::LauncherPaths;

use crate::errors::CommandError;
use crate::{microsoft, public_snapshot, AppContext};

#[tauri::command]
pub(crate) fn create_offline_account_cmd(
    ctx: State<'_, AppContext>,
    username: String,
    external_yggdrasil_url: Option<String>,
) -> Result<LauncherStateSnapshot, CommandError> {
    let _lifecycle = ctx.activity_guard().map_err(|error| CommandError::new("uninstall_in_progress", error))?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    twilight_core::auth::validate_offline_name(&username, &guard.accounts)
        .map_err(|e| CommandError::new("invalid_offline_name", e.to_string()))?;
    let mut acct = twilight_core::auth::create_offline_account(&username);
    acct.external_yggdrasil_url = external_yggdrasil_url;
    let mut next = guard.clone();
    for a in &mut next.accounts {
        a.active = false;
    }
    next.accounts.push(acct);
    twilight_core::save_state(&ctx.paths, &next).map_err(CommandError::storage)?;
    *guard = next.clone();
    Ok(public_snapshot(next))
}

#[tauri::command]
pub(crate) fn set_active_account(
    ctx: State<'_, AppContext>,
    account_id: String,
) -> Result<LauncherStateSnapshot, CommandError> {
    let _lifecycle = ctx.activity_guard().map_err(|error| CommandError::new("uninstall_in_progress", error))?;
    let mut attempt = ctx.microsoft.lock().map_err(|_| "Sign-in unavailable.")?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    if !guard.accounts.iter().any(|a| a.id == account_id) { return Err(CommandError::account_removed()); }
    let mut next = guard.clone();
    for acct in &mut next.accounts {
        acct.active = acct.id == account_id;
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(CommandError::storage)?;
    *guard = next.clone();
    attempt.take();
    Ok(public_snapshot(next))
}

pub(crate) fn pending_horizon_sign_out(paths: &LauncherPaths) -> std::path::PathBuf {
    paths.root.join("horizon-account").join("pending-sign-out")
}

pub(crate) fn write_pending_horizon_sign_out(paths: &LauncherPaths, uuid: &str) -> Result<(), String> {
    let uuid = uuid::Uuid::parse_str(uuid).map_err(|_| "Invalid linked account ID")?.simple().to_string();
    let path = pending_horizon_sign_out(paths);
    let directory = path.parent().ok_or("Invalid Horizon account directory")?;
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut pending = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    std::io::Write::write_all(pending.as_file_mut(), uuid.as_bytes()).map_err(|e| e.to_string())?;
    pending.persist(path).map_err(|e| e.error.to_string())?;
    Ok(())
}

pub(crate) fn clear_pending_horizon_sign_out(paths: &LauncherPaths) {
    let _ = std::fs::remove_file(pending_horizon_sign_out(paths));
}

pub(crate) async fn reconcile_pending_horizon_sign_out(app: AppHandle) {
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
pub(crate) async fn remove_account(
    ctx: State<'_, AppContext>,
    account_id: String,
) -> Result<LauncherStateSnapshot, CommandError> {
    let _lifecycle = ctx.activity_guard().map_err(|error| CommandError::new("uninstall_in_progress", error))?;
    let _skin_sync = ctx.skin_sync_lock.lock().await;
    let _renewal = ctx.renewal.lock().await;
    let linked_uuid = account_id.strip_prefix(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
    microsoft::forget_java_session(&ctx, Some(&account_id));
    let (removed, removed_index, next) = {
        let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
        let removed_index = state.accounts.iter().position(|account| account.id == account_id)
            .ok_or_else(CommandError::account_removed)?;
        let removed = state.accounts[removed_index].clone();
        if let Some(uuid) = linked_uuid { write_pending_horizon_sign_out(&ctx.paths, uuid).map_err(CommandError::storage)?; }
        let mut next = state.clone();
        next.accounts.retain(|account| account.id != account_id);
        if !next.accounts.iter().any(|account| account.active) {
            if let Some(first) = next.accounts.first_mut() {
                first.active = true;
            }
        }
        if let Err(error) = twilight_core::save_state(&ctx.paths, &next) {
            if linked_uuid.is_some() { clear_pending_horizon_sign_out(&ctx.paths); }
            return Err(CommandError::storage(error));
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
            twilight_core::save_state(&ctx.paths, &restored).map_err(|rollback| CommandError::new("storage",
                format!("Horizon sign-out failed ({error}); restoring the Twilight account also failed: {rollback}")))?;
            *state = restored;
            clear_pending_horizon_sign_out(&ctx.paths);
            return Err(CommandError::new("helper_error",
                format!("Horizon sign-out failed; the Twilight account was kept so you can retry: {error}")));
        }
        clear_pending_horizon_sign_out(&ctx.paths);
    }
    if removed.secrets_in_keychain {
        crate::secrets::remove(&ctx, &removed.id).await;
    }
    Ok(public_snapshot(next))
}
