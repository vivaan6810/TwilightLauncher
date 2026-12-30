mod horizon;
mod failure_logs;
mod library;
mod content;
mod updates;
mod worldmap;
mod microsoft;
mod errors;
mod secrets;
mod accounts;
mod wardrobe;
mod sisu;
mod cloud;
use std::collections::HashMap;
use std::sync::{atomic::{AtomicBool, AtomicI64, Ordering}, Arc, Mutex, Weak};
use base64::Engine;
use tauri::{AppHandle, Emitter, Manager, State};

use twilight_core::models::{
    DatapackInstallTarget, FileNode, JavaRuntimeInfo,
    LauncherSettings, LauncherStateSnapshot, ModLoaderKind, ModrinthContentKind,
    Profile, ScreenshotItem, WindowLaunchAction,
};
use twilight_core::paths::LauncherPaths;

#[tauri::command]
fn launcher_platform() -> &'static str { std::env::consts::OS }

/// What the Linux gaming toggles can actually reach on this machine.
#[tauri::command]
fn linux_gaming_status() -> twilight_core::linux_gaming::Toolchain {
    twilight_core::linux_gaming::Toolchain::detect()
}

#[tauri::command]
fn can_uninstall_launcher() -> bool { updates::can_uninstall_launcher() }

#[tauri::command]
async fn uninstall_launcher(ctx: State<'_, AppContext>, delete_data: bool) -> Result<(), String> {
    updates::uninstall_launcher(&ctx, delete_data).await?;
    if let Some(app) = ctx.app.get().cloned() {
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            app.exit(0);
        });
    }
    Ok(())
}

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
        twilight_core::platform::physical_memory_mb()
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
    /// Uninstall and updates that close Twilight require exclusive access.
    lifecycle: tokio::sync::RwLock<()>,
    uninstalling: AtomicBool,
    microsoft: Mutex<Option<(String, tokio::sync::oneshot::Sender<()>)>>,
    active_games: Mutex<HashMap<String, tokio::sync::oneshot::Sender<()>>>,
    profile_activity: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    pub wardrobe_fs_lock: tokio::sync::Mutex<()>,
    pub skin_sync_lock: tokio::sync::Mutex<()>,
    pub java_sessions: Mutex<HashMap<String, microsoft::CachedJavaSession>>,
    pub secrets: Box<dyn secrets::SecretStore>,
    /// Serializes keychain writes and deletions (src/secrets.rs).
    pub keychain_lock: tokio::sync::Mutex<()>,
    /// Messages for the user raised outside a command, collected by `take_launcher_notices`.
    pub notices: Mutex<Vec<String>>,
    /// An earlier version replaced the state file with defaults. Taken
    /// by `take_state_recovery`, so the window can say so once, in full.
    state_recovery: Mutex<Option<String>>,
    pub app: std::sync::OnceLock<AppHandle>,
}

impl AppContext {
    /// Reserve activity against uninstall and reject new work after uninstall has been scheduled.
    pub(crate) fn activity_guard(&self) -> Result<tokio::sync::RwLockReadGuard<'_, ()>, String> {
        if self.uninstalling.load(Ordering::Acquire) {
            return Err("Uninstall is in progress.".into());
        }
        let guard = self.lifecycle.try_read().map_err(|_| "A launcher update or uninstall is in progress.")?;
        if self.uninstalling.load(Ordering::Acquire) {
            return Err("Uninstall is in progress.".into());
        }
        Ok(guard)
    }
}

/// Queue a message for the user and tell the window to collect it.
pub(crate) fn notify(ctx: &AppContext, message: String) {
    if let Ok(mut notices) = ctx.notices.lock() { notices.push(message); }
    if let Some(app) = ctx.app.get() { let _ = app.emit("twilight://notices", ()); }
}

pub(crate) fn notify_on_error(ctx: &AppContext, result: Result<(), secrets::Unsaved>) {
    if let Err(problem) = result { notify(ctx, problem.message); }
}

#[tauri::command]
fn take_launcher_notices(ctx: State<'_, AppContext>) -> Vec<String> {
    ctx.notices.lock().map(|mut notices| std::mem::take(&mut *notices)).unwrap_or_default()
}

/// The one-shot notice that this launch replaced an unreadable state file with
/// defaults, naming the copy that was kept. Taken once, so a reload does not repeat it.
#[tauri::command]
fn take_state_recovery(ctx: State<'_, AppContext>) -> Option<String> {
    ctx.state_recovery.lock().ok().and_then(|mut notice| notice.take())
}

// A game launch and an archive operation must never write/read the same world concurrently.
fn reserve_profile(ctx: &AppContext, id: &str) -> Result<tokio::sync::OwnedMutexGuard<()>, String> {
    let mut locks = ctx.profile_activity.lock().map_err(|e| e.to_string())?;
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = locks.get(id).and_then(Weak::upgrade).unwrap_or_default();
    locks.insert(id.to_owned(), Arc::downgrade(&lock));
    lock.try_lock_owned().map_err(|_| "Profile is in use. Close the game or wait for the save to finish.".into())
}

/// Lock key for the one game folder every shared profile uses. The
/// leading control character keeps it out of the profile-id namespace.
const SHARED_GAME_LOCK: &str = "\u{1}shared-game";

/// Reserve the shared game folder itself for a shared profile: launches
/// mirror content into it and world writes land in it, so those must be
/// exclusive across *all* sharing profiles, not just the acting one.
/// Always taken after the profile lock (same order everywhere) and only
/// ever try-locked, so it cannot deadlock.
fn reserve_shared_game(ctx: &AppContext, profile_id: &str, follow_marker: bool) -> Result<Option<tokio::sync::OwnedMutexGuard<()>>, String> {
    // `follow_marker` picks the signal set. Save-resolving commands pass
    // true: saves resolution follows the marker, so a stale marker on an
    // isolated profile still resolves into the shared saves folder and
    // must be locked too (and vice versa). Launch passes false: it syncs
    // the marker from the flag before resolving anything, so the flag
    // alone decides there — a stale marker must not block an isolated
    // launch behind a running shared game.
    // Read the flag under a blocking lock: a try_lock that happens to
    // miss while another command holds state would silently drop the
    // flag signal and skip the lock. Callers never hold the state lock
    // when reserving (the profile lock is taken first, and same-profile
    // writers are excluded by it), and other holders only keep it briefly.
    // When the flag cannot be read, the marker is the fallback either way.
    let flag_shared = ctx.state.lock().ok()
        .and_then(|state| state.profiles.iter().find(|p| p.id == profile_id)
            .map(|p| !p.isolated_game_dir && !p.horizon));
    let shared = match flag_shared {
        Some(flag) if follow_marker => flag || ctx.paths.uses_shared_game_dir(profile_id),
        Some(flag) => flag,
        None => ctx.paths.uses_shared_game_dir(profile_id),
    };
    if shared {
        reserve_profile(ctx, SHARED_GAME_LOCK).map(Some)
            .map_err(|_| "Another profile is using the shared game folder. Close that game first.".to_string())
    } else {
        Ok(None)
    }
}

fn profile_guards<'a>(ctx: &'a AppContext, id: &str)
    -> Result<(tokio::sync::RwLockReadGuard<'a, ()>, tokio::sync::OwnedMutexGuard<()>, Option<tokio::sync::OwnedMutexGuard<()>>), String>
{
    Ok((ctx.activity_guard()?, reserve_profile(ctx, id)?, reserve_shared_game(ctx, id, true)?))
}

fn snapshot_profile(ctx: &AppContext, id: &str) -> Result<Profile, String> {
    ctx.state.lock().map_err(|e| e.to_string())?.profiles.iter()
        .find(|p| p.id == id).cloned().ok_or_else(|| "Profile not found".to_string())
}

#[tauri::command]
async fn profile_worlds(ctx: State<'_, AppContext>, profile_id: String) -> Result<Vec<twilight_core::snapshots::ProfileWorld>, String> {
    let profile = snapshot_profile(&ctx, &profile_id)?;
    // Best effort: align the marker with the stored flag so the listing
    // reads the same saves folder a launch would use, even if an earlier
    // save-time sync failed or state predates the marker.
    let _ = ctx.paths.sync_shared_marker(&profile);
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || twilight_core::snapshots::worlds(&paths, &profile.id))
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn delete_world(ctx: State<'_, AppContext>, profile_id: String, world: String, backup: bool) -> Result<(), String> {
    let (_lifecycle, activity, shared_game) = profile_guards(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    ctx.paths.sync_shared_marker(&profile).map_err(|e| e.to_string())?;
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        let _shared_game = shared_game;
        twilight_core::snapshots::delete_world(&paths, &profile.id, &profile.name, &world, backup)
    }).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn save_world(ctx: State<'_, AppContext>, profile_id: String, world: String) -> Result<twilight_core::snapshots::WorldSave, String> {
    let (_lifecycle, activity, shared_game) = profile_guards(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    ctx.paths.sync_shared_marker(&profile).map_err(|e| e.to_string())?;
    let paths = ctx.paths.clone();
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        let _shared_game = shared_game;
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
async fn delete_world_save(ctx: State<'_, AppContext>, id: String) -> Result<(), String> {
    let _lifecycle = ctx.activity_guard()?;
    let paths = ctx.paths.clone();
    let id = id.parse().map_err(|_| "Invalid snapshot ID".to_string())?;
    tokio::task::spawn_blocking(move || twilight_core::snapshots::delete_backup(&paths, id))
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn restore_world_save(ctx: State<'_, AppContext>, profile_id: String, id: String) -> Result<String, String> {
    let (_lifecycle, activity, shared_game) = profile_guards(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    ctx.paths.sync_shared_marker(&profile).map_err(|e| e.to_string())?;
    let paths = ctx.paths.clone();
    let id = id.parse().map_err(|_| "Invalid snapshot ID".to_string())?;
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        let _shared_game = shared_game;
        twilight_core::snapshots::restore(&paths, &profile.id, id)
    })
        .await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_world_saves_folder(ctx: State<'_, AppContext>, profile_id: Option<String>, world: Option<String>) -> Result<(), String> {
    let dir = match (profile_id, world) {
        (Some(id), Some(name)) => {
            let profile = snapshot_profile(&ctx, &id)?;
            let _ = ctx.paths.sync_shared_marker(&profile);
            twilight_core::worldmap::folder(&ctx.paths, &profile.id, &name)?
        }
        (None, None) => twilight_core::snapshots::directory(&ctx.paths).map_err(|e| e.to_string())?,
        _ => return Err("Choose a world.".into()),
    };
    finish_folder_open(start_folder_open(&dir)?).await
}

#[tauri::command]
async fn open_profile_directory(ctx: State<'_, AppContext>, profile_id: String) -> Result<(), String> {
    finish_folder_open(show_profile_directory(&ctx, &profile_id, false)?).await
}

#[tauri::command]
async fn open_profile_logs_directory(ctx: State<'_, AppContext>, profile_id: String) -> Result<(), String> {
    finish_folder_open(show_profile_directory(&ctx, &profile_id, true)?).await
}

fn show_profile_directory(ctx: &AppContext, profile_id: &str, logs: bool) -> Result<Option<tokio::process::Child>, String> {
    // Keep renames and deletion out while allowing access during play.
    let state = ctx.state.lock().map_err(|e| e.to_string())?;
    let profile = state.profiles.iter().find(|p| p.id == profile_id)
        .ok_or_else(|| "Profile not found".to_string())?;
    // Sync under the state lock so the logs decision below cannot race a
    // concurrent share toggle rewriting the marker.
    ctx.paths.sync_shared_marker(profile).map_err(|e| e.to_string())?;
    let mut dir = ctx.paths.checked_profile_dir(profile_id).map_err(|e| e.to_string())?;
    if logs {
        // A shared profile's game logs land in the shared game folder.
        if ctx.paths.uses_shared_game_dir(profile_id) {
            dir = ctx.paths.shared_game_dir();
        }
        dir.push("logs");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    }
    start_folder_open(&dir)
}

#[cfg(not(windows))]
fn start_folder_open(dir: &std::path::Path) -> Result<Option<tokio::process::Child>, String> {
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    tokio::process::Command::new(opener).arg(dir).spawn().map(Some)
        .map_err(|e| format!("Could not start the file manager: {e}"))
}

#[cfg(windows)]
fn start_folder_open(dir: &std::path::Path) -> Result<Option<tokio::process::Child>, String> {
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    // Explorer may reuse an existing window. Check the shell dispatch directly.
    let path: Vec<u16> = dunce::simplified(dir).as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: path is NUL-terminated and remains live throughout the call.
    let result = unsafe {
        ShellExecuteW(ptr::null_mut(), windows_sys::w!("open"), path.as_ptr(),
            ptr::null(), ptr::null(), SW_SHOWNORMAL)
    } as isize;
    if result <= 32 {
        return Err(format!("Could not open the folder (Windows shell error {result})."));
    }
    Ok(None)
}

// Wait after releasing the state lock so a slow file manager cannot block the launcher.
async fn finish_folder_open(child: Option<tokio::process::Child>) -> Result<(), String> {
    if let Some(mut child) = child {
        let status = child.wait().await.map_err(|e| format!("Could not wait for the file manager: {e}"))?;
        if !status.success() {
            return Err(format!("Could not open the folder ({status})."));
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn folder_opener_reports_failure_and_reaps_the_child() {
    for (command, success) in [("true", true), ("false", false)] {
        let child = tokio::process::Command::new(command).spawn().unwrap();
        #[cfg(target_os = "linux")]
        let pid = child.id().unwrap();
        assert_eq!(finish_folder_open(Some(child)).await.is_ok(), success);
        #[cfg(target_os = "linux")]
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
    }
}

fn public_snapshot(mut snapshot: LauncherStateSnapshot) -> LauncherStateSnapshot {
    for account in &mut snapshot.accounts {
        twilight_core::auth::redact_tokens(account);
    }
    snapshot
}

#[tauri::command]
async fn play_history(ctx: State<'_, AppContext>, profile_id: String) -> Result<Vec<twilight_core::activity::Visit>, String> {
    let root = ctx.paths.root.clone();
    tokio::task::spawn_blocking(move || {
        let mut visits = twilight_core::activity::history(&root).map_err(|error| error.to_string())?;
        visits.retain(|visit| visit.profile == profile_id);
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
    let _lifecycle = ctx.activity_guard()?;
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

/// Record an announcement as seen (dismissed, closed, or its action used)
/// so it is never shown again for this version. Returns the saved settings
/// so the UI can refresh its seen list without a full state reload.
#[tauri::command]
fn mark_announcement_seen(
    ctx: State<'_, AppContext>,
    announcement: twilight_core::announcements::Announcement,
) -> Result<twilight_core::models::LauncherSettings, String> {
    let _lifecycle = ctx.activity_guard()?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = guard.clone();
    if !twilight_core::announcements::mark_seen(&mut next.settings.seen_announcements, &announcement) {
        return Ok(guard.settings.clone());
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *guard = next;
    Ok(guard.settings.clone())
}

#[tauri::command]
fn recoverable_folders(ctx: State<'_, AppContext>) -> Result<Vec<String>, String> {
    let state = ctx.state.lock().map_err(|e| e.to_string())?;
    ctx.paths
        .recoverable_folders(&state)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn reconnect_profile(
    ctx: State<'_, AppContext>,
    profile: Profile,
    folder: String,
) -> Result<Vec<Profile>, String> {
    let _exclusive = ctx
        .lifecycle
        .try_write()
        .map_err(|_| "Finish running operations before reconnecting a profile.")?;
    if ctx.uninstalling.load(Ordering::Acquire) {
        return Err("Uninstall is in progress.".into());
    }
    let _activity = reserve_profile(&ctx, &profile.id)?;
    let _folder = reserve_profile(&ctx, &folder)?;
    let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
    twilight_core::library::validate_settings_source(&profile, &state.profiles)
        .map_err(|e| e.to_string())?;
    ctx.paths
        .reconnect_profile(&mut state, profile, folder)
        .map_err(|e| e.to_string())?;
    Ok(state.profiles.clone())
}

#[tauri::command]
fn upsert_profile(
    ctx: State<'_, AppContext>,
    profile: Profile,
) -> Result<Vec<Profile>, String> {
    let _lifecycle = ctx.activity_guard()?;
    let _activity = reserve_profile(&ctx, &profile.id)?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    twilight_core::library::validate_settings_source(&profile, &guard.profiles).map_err(|e| e.to_string())?;
    ctx.paths.save_profile(&mut guard, profile, false).map_err(|e| format!("{e:#}"))?;
    Ok(guard.profiles.clone())
}

#[tauri::command]
async fn delete_profile(
    ctx: State<'_, AppContext>,
    profile_id: String,
) -> Result<Vec<Profile>, String> {
    let _guards = profile_guards(&ctx, &profile_id)?;
    let folder = {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let profile = guard.profiles.iter().find(|p| p.id == profile_id)
            .ok_or_else(|| "Profile not found".to_string())?
            .clone();
        // Resolve before forgetting, without the recovery block: a profile
        // locked pending recovery must still be deletable.
        let folder = ctx.paths.profile_dir_for_delete(&profile);
        let mut next = guard.clone();
        next.profiles.retain(|p| p.id != profile_id);
        for p in &mut next.profiles {
            if p.settings_source.as_ref() == Some(&profile_id) { p.settings_source = None; }
        }
        // Commit the deletion before touching the disk: if the state file cannot be
        // written the profile must stay usable, and a leftover folder is better than
        // an entry whose folder is already gone.
        twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
        *guard = next;
        folder
    };
    ctx.paths.forget_folder(&profile_id);
    if let Some(dir) = folder {
        // Windows keeps brief locks (antivirus, the indexer, a game that just
        // exited) on freshly written files, so a single remove_dir_all often
        // fails at first. Retry briefly instead of orphaning the folder, and
        // tell the player if it still cannot be removed.
        let for_remove = dir.clone();
        let removed = tokio::task::spawn_blocking(move || {
            for attempt in 0..12 {
                match std::fs::remove_dir_all(&for_remove) {
                    Ok(()) => return true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
                    Err(_) if attempt + 1 < 12 => std::thread::sleep(std::time::Duration::from_millis(150)),
                    Err(_) => return false,
                }
            }
            false
        }).await.unwrap_or(false);
        if !removed {
            notify(&ctx, format!("Profile removed from the library, but its folder could not be deleted yet: {}. Delete it manually when nothing is using it.", dir.display()));
        }
    }
    Ok(ctx.state.lock().map_err(|e| e.to_string())?.profiles.clone())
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
async fn modrinth_details(
    ctx: State<'_, AppContext>, resource: String, id: String,
) -> Result<serde_json::Value, String> {
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Invalid Modrinth ID".into());
    }
    let path = match resource.as_str() {
        "project" => format!("project/{id}"),
        "versions" => format!("project/{id}/version"),
        "version" => format!("version/{id}"),
        _ => return Err("Unknown Modrinth resource".into()),
    };
    let mut response = ctx.http.get(format!("https://api.modrinth.com/v2/{path}"))
        .timeout(std::time::Duration::from_secs(25)).send().await
        .and_then(reqwest::Response::error_for_status).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > 32 << 20 { return Err("Modrinth response too large".into()); }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

#[tauri::command]
async fn open_project_link(url: String) -> Result<(), String> {
    let link = reqwest::Url::parse(&url).map_err(|e| e.to_string())?;
    if link.scheme() != "https" || !link.username().is_empty() || link.password().is_some() {
        return Err("Only HTTPS links can be opened.".into());
    }
    let mut child = microsoft::open_browser(link.as_str())?;
    tokio::spawn(async move { let _ = child.wait().await; });
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallRequest {
    project_id: String,
    kind: ModrinthContentKind,
    version_id: Option<String>,
    datapack_target: Option<DatapackInstallTarget>,
    #[serde(default)]
    approved: Vec<twilight_core::modrinth::content::Replacement>,
}

#[tauri::command]
async fn install_modrinth_to_profile_cmd(
    ctx: State<'_, AppContext>, profile_id: String, request: InstallRequest,
    progress: tauri::ipc::Channel<(usize, usize, String)>,
) -> Result<Vec<twilight_core::modrinth::content::Replacement>, String> {
    use ModrinthContentKind::*;
    let _guards = profile_guards(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    if profile.horizon { return Err("Use Add content in the Rust Edition profile".into()); }
    content::recover(&ctx, &profile_id)?;
    let version = request.version_id.as_deref();
    let folder = match request.kind {
        Mod => "mods",
        Resourcepack => "resourcepacks",
        Shader => "shaderpacks",
        Modpack => return Err("Install modpacks in a new profile".into()),
        Datapack => {
            twilight_core::modrinth::install_datapack(&ctx.http, &ctx.paths, &profile,
                &request.project_id, version, request.datapack_target).await.map_err(|e| e.to_string())?;
            return Ok(Vec::new());
        }
    };
    let root = ctx.paths.ensure_profile_layout(&profile_id).map_err(|e| e.to_string())?;
    twilight_core::modrinth::content::Folder::open(&root, &profile, folder)
        .map_err(|e| e.to_string())?
        .install(&ctx.http, &request.project_id, version, &request.approved,
            |done, total, file| { let _ = progress.send((done, total, file)); })
        .await.map_err(|e| e.to_string())
}

const BUILTIN_PROFILE_ICONS: &[&str] = &[
    "backpack", "beacon", "blue-shark", "bookshelf", "brown-bear", "cake", "campfire",
    "chest", "cogwheel", "command-block", "cooking-pot", "couch", "crafting-table",
    "creeper", "enchanting-table", "ender-chest", "ender-dragon", "engine", "fabric",
    "forge", "image-2", "image-3", "image-4", "image-5", "image-6", "image-7",
    "image-8", "image-9", "image-10", "image-11", "image-12", "image-13", "image-14",
    "image-15", "image-16", "image-17", "image-18", "image-19", "image-20", "image-21",
    "globe", "mountain", "pickaxe", "mr-pack", "quilt", "redstone-block", "sculk-sensor", "space-helmet", "sticky-piston",
    "terminal", "tiny-potato", "zombie",
];

#[derive(Default)]
struct PackDownloads(Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>);

#[tauri::command]
fn cancel_modpack(downloads: State<'_, PackDownloads>, request_id: String) -> Result<(), String> {
    if let Some(cancel) = downloads.0.lock().map_err(|e| e.to_string())?.get(&request_id) {
        let _ = cancel.send(true);
    }
    Ok(())
}

#[tauri::command]
async fn install_modpack_new_profile_cmd(
    ctx: State<'_, AppContext>,
    downloads: State<'_, PackDownloads>,
    project_id: String,
    version_id: String,
    request_id: String,
    progress: tauri::ipc::Channel<twilight_core::modrinth::PackProgress>,
    custom_name: Option<String>,
    icon: Option<String>,
) -> Result<Option<Profile>, String> {
    use twilight_core::modrinth::{self, PackProgress};
    let _lifecycle = ctx.activity_guard()?;
    let ram = ctx.state.lock().map_err(|e| e.to_string())?.settings.default_memory_mb;
    let (cancel, mut cancelled) = tokio::sync::watch::channel(false);
    {
        let mut active = downloads.0.lock().map_err(|e| e.to_string())?;
        if active.contains_key(&request_id) {
            return Err("Duplicate modpack request".into());
        }
        active.insert(request_id.clone(), cancel);
    }
    let _ = progress.send(PackProgress { stage: "preparing", completed: 0, total: 0 });
    // Only network requests can be dropped. Keep the lifecycle guard through worker cleanup.
    let result = async {
        let version = tokio::select! {
            biased;
            _ = cancelled.changed() => return Err("Cancelled".to_string()),
            version = modrinth::fetch_pack_version(&ctx.http, &project_id, &version_id) => version.map_err(|e| e.to_string())?,
        };
        modrinth::install_pack_with_progress(&ctx.paths, &version, custom_name, ram, cancelled.clone(), |event| {
            let _ = progress.send(event);
        }).await.map_err(|e| e.to_string())
    }.await;
    downloads.0.lock().map_err(|e| e.to_string())?.remove(&request_id);
    let mut new_profile = match result {
        Ok(profile) => profile,
        Err(_) if *cancelled.borrow() => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };

    if let Some(icon) = icon.filter(|value| {
        value.len() <= 2_000_000
            && (value.starts_with("data:image/") || BUILTIN_PROFILE_ICONS.contains(&value.as_str()))
    }) {
        new_profile.icon = icon;
    }
    library::register(&ctx, new_profile).map(Some)
}

// --- Built-in Directory Explorer, Config Editor & Screenshots ---

#[tauri::command]
fn explorer_list_dir(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_dir: String,
) -> Result<Vec<FileNode>, String> {
    // Recover before displaying the first Content listing after an interruption.
    // Never compete with a running game or another mutation for recovery.
    if let Ok(_activity) = reserve_profile(&ctx, &profile_id) {
        let root = ctx.paths.profile_dir(&profile_id).map_err(|e| e.to_string())?;
        twilight_core::modrinth::content::recover_listing(&root, &relative_dir)
            .map_err(|e| e.to_string())?;
    }
    twilight_core::files::list_profile_directory(&ctx.paths, &profile_id, &relative_dir)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_create_dir(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_dir: String,
) -> Result<(), String> {
    let _guards = profile_guards(&ctx, &profile_id)?;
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
    let _guards = profile_guards(&ctx, &profile_id)?;
    let raw_b64 = base64_bytes.rsplit(',').next().unwrap_or_default();
    // The whole upload arrives as one string, so refuse it before decoding rather
    // than letting a multi-gigabyte pick exhaust memory.
    const LIMIT: usize = 128 << 20;
    const TOO_LARGE: &str = "That file is larger than the 128 MiB upload limit.";
    if raw_b64.len() > LIMIT.div_ceil(3) * 4 {
        return Err(TOO_LARGE.into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw_b64)
        .map_err(|e| e.to_string())?;

    if bytes.len() > LIMIT { return Err(TOO_LARGE.into()); }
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
    let _guards = profile_guards(&ctx, &profile_id)?;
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
    let _guards = profile_guards(&ctx, &profile_id)?;
    twilight_core::files::rename_or_move_profile_entry(&ctx.paths, &profile_id, &from_rel, &to_rel)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn explorer_delete_entry(
    ctx: State<'_, AppContext>,
    profile_id: String,
    relative_path: String,
) -> Result<(), String> {
    let _guards = profile_guards(&ctx, &profile_id)?;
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
    let _guards = profile_guards(&ctx, &profile_id)?;
    twilight_core::files::write_profile_text_file(&ctx.paths, &profile_id, &relative_path, &content)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_profile_worlds_cmd(
    ctx: State<'_, AppContext>,
    profile_id: String,
) -> Result<Vec<String>, String> {
    if let Ok(profile) = snapshot_profile(&ctx, &profile_id) {
        let _ = ctx.paths.sync_shared_marker(&profile);
    }
    twilight_core::files::list_profile_worlds(&ctx.paths, &profile_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn list_profile_screenshots_cmd(
    ctx: State<'_, AppContext>,
    profile_id: String,
) -> Result<Vec<ScreenshotItem>, String> {
    if let Ok(profile) = snapshot_profile(&ctx, &profile_id) {
        let _ = ctx.paths.sync_shared_marker(&profile);
    }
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
    ctx: State<'_, AppContext>,
    major_version: u32,
) -> Result<JavaRuntimeInfo, String> {
    let _lifecycle = ctx.activity_guard()?;
    twilight_core::java_manager::ensure_portable_java(&ctx.http, &ctx.paths, major_version)
        .await.map_err(|e| e.to_string())
}

#[tauri::command]
fn stop_profile(ctx: State<'_, AppContext>, profile_id: String) -> Result<(), String> {
    if let Some(stop) = ctx.active_games.lock().map_err(|e| e.to_string())?.remove(&profile_id) {
        let _ = stop.send(());
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaunchOptions {
    world: Option<String>,
    server: Option<String>,
    trial: Option<twilight_core::modrinth::content::diagnostics::Trial>,
    /// A server join binds the launch to this exact account (the ticket's
    /// owner), regardless of which account becomes active afterwards.
    #[serde(default)]
    account_id: Option<String>,
    /// Cloud server to fetch a fresh join ticket for, inside this launch.
    #[serde(default)]
    cloud_server_id: Option<String>,
}

fn cloud_join_intent(
    account_id: Option<&str>,
    cloud_server_id: Option<&str>,
    has_server: bool,
    is_horizon: bool,
) -> Result<Option<(String, String)>, String> {
    match (account_id, cloud_server_id) {
        (None, None) => Ok(None),
        (Some(account_id), Some(server_id)) if has_server && !is_horizon => {
            Ok(Some((account_id.to_string(), server_id.to_string())))
        }
        (None, Some(_)) => Err("Cloud server joins require an account.".into()),
        (Some(_), Some(_)) if is_horizon => {
            Err("Cloud server joins are not supported for Rust Edition.".into())
        }
        (Some(_), Some(_)) => Err("Cloud server joins require a server address.".into()),
        (Some(_), None) => Ok(None),
    }
}

fn ensure_join_ticket_fresh(expires_at: i64, now: i64) -> std::io::Result<()> {
    if expires_at <= now {
        return Err(std::io::Error::other(
            "Cloud join ticket expired before Minecraft could start. Try again while online.",
        ));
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
    options: LaunchOptions,
) -> Result<Option<i32>, String> {
    let LaunchOptions { world, server, trial, account_id, cloud_server_id } = options;
    if trial.is_some() && (world.is_some() || server.is_some()) {
        return Err("Mod tests must start at the title screen".into());
    }
    // Launch reserves by flag only (follow_marker = false): the marker is
    // synced from the flag below, before anything resolves saves through
    // it, so a stale marker on an isolated profile must not block this
    // launch behind a running shared game. Save-resolving commands keep
    // marker-based locking through profile_guards.
    let _guards = (ctx.activity_guard()?, reserve_profile(&ctx, &profile_id)?,
        reserve_shared_game(&ctx, &profile_id, false)?);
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
        } else if let Some(id) = &account_id {
            guard.accounts.iter().find(|a| &a.id == id).cloned()
        } else {
            guard.accounts.iter().find(|a| a.active).or_else(|| guard.accounts.first()).cloned()
        };
        (guard.settings.clone(), prof, acct)
    };
    let join_intent = cloud_join_intent(
        account_id.as_deref(),
        cloud_server_id.as_deref(),
        server.is_some(),
        profile.horizon,
    )?;

    // Align the marker with the stored flag before anything resolves
    // paths through it (join tickets above all: they go to game_dir).
    ctx.paths.sync_shared_marker(&profile)
        .map_err(|e| format!("Could not sync shared-folder marker: {e}"))?;
    if !profile.horizon { content::recover(&ctx, &profile_id)?; }
    if let Some(source) = &profile.settings_source {
        // Tolerate stale state (e.g. profiles saved by older builds): a
        // self-referencing or dangling source must not block the launch.
        // Existence is re-checked under the reservation, so a source
        // deleted mid-launch is skipped instead of failing the sync
        // (delete_profile reserves the same lock).
        if source != &profile.id && !profile.horizon {
            match reserve_profile(&ctx, source) {
                Ok(source_lock) => {
                    if snapshot_profile(&ctx, source).is_ok_and(|source_profile| !source_profile.horizon) {
                        twilight_core::library::sync_options(&ctx.paths, source, &profile.id)
                            .map_err(|e| format!("Settings sync failed: {e}"))?;
                    }
                    drop(source_lock);
                }
                Err(_) if snapshot_profile(&ctx, source).is_ok_and(|source_profile| !source_profile.horizon) => {
                    return Err("Settings source profile is in use. Close its game first.".to_string());
                }
                Err(_) => {} // source deleted before we could reserve it: skip sync
            }
        }
    }
    let _ = output.send("Checking account session…".into());
    if !profile.horizon && account_id.is_some() && account.is_none() {
        return Err("That account is no longer available".into());
    }
    let account = if profile.horizon {
        Some(account.ok_or("Sign in with Microsoft in Twilight Accounts before launching Rust Edition")?)
    } else {
        let account = account.ok_or("No active account configured")?;
        Some(microsoft::current_account(&ctx, &account.id).await?)
    };

    // Execute user's configured WindowLaunchAction when game starts
    let app_for_prog = app.clone();
    let testing = trial.is_some();
    let window_action = if testing { WindowLaunchAction::KeepOpen } else { settings.window_launch_action };
    if let Some(trial) = trial {
        content::begin_trial(&ctx, &profile_id, trial).await?;
    }

    let progress_output = output.clone();
    let mut last_percent = None;
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
    ctx.active_games.lock().unwrap_or_else(|e| e.into_inner()).insert(profile_id.clone(), stop_tx);
    let game_started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let started_flag = game_started.clone();
    // Keep the latest server-provided expiry so a slow launch cannot start
    // with an expired ticket if refreshing it failed during downloads.
    let join_ticket_expiry = Arc::new(AtomicI64::new(0));
    let requires_ticket = join_intent.is_some();
    let mut ticket_refresh: Option<(
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        tauri::async_runtime::JoinHandle<()>,
    )> = None;
    if let Some((join_account, join_server)) = join_intent {
        let _ = output.send("Preparing verified server ticket…".into());
        let expiry =
            match cloud::prepare_cloud_join_for(&ctx, &join_account, &join_server, &profile_id)
                .await
            {
                Ok(expiry) => expiry,
                Err(error) => {
                    let message = format!(
                        "Could not prepare a verified Cloud join ticket: {}",
                        error.message
                    );
                    let _ = output.send(message.clone());
                    ctx.active_games
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&profile_id);
                    return Err(message);
                }
            };
        join_ticket_expiry.store(expiry, Ordering::SeqCst);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_flag = stop.clone();
        let ticket_started = game_started.clone();
        let refreshed_expiry = join_ticket_expiry.clone();
        let handle = app.clone();
        let log_output = output.clone();
        let join_profile = profile_id.clone();
        ticket_refresh = Some((
            stop,
            tauri::async_runtime::spawn(async move {
                let mut warned = false;
                loop {
                    // Refresh well inside the 60s ticket lifetime; the
                    // first attempt already landed above.
                    for _ in 0..60 {
                        if stop_flag.load(std::sync::atomic::Ordering::SeqCst)
                            || ticket_started.load(std::sync::atomic::Ordering::SeqCst)
                        {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    }
                    if stop_flag.load(std::sync::atomic::Ordering::SeqCst)
                        || ticket_started.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        break;
                    }
                    let ctx = handle.state::<AppContext>();
                    match cloud::prepare_cloud_join_for(
                        &ctx,
                        &join_account,
                        &join_server,
                        &join_profile,
                    )
                    .await
                    {
                        Ok(expiry) => refreshed_expiry.store(expiry, Ordering::SeqCst),
                        Err(error) => {
                            if !warned {
                                warned = true;
                                let _ = log_output.send(format!(
                                    "Cloud join ticket refresh failed: {}",
                                    error.message
                                ));
                            }
                            if matches!(
                                error.code,
                                "session_expired"
                                    | "cloud_not_configured"
                                    | "cloud_not_eligible"
                                    | "validation_error"
                                    | "account_removed"
                            ) {
                                break;
                            }
                        }
                    }
                }
            }),
        ));
    }
    let expiry_for_spawn = join_ticket_expiry.clone();
    let exit_code = twilight_core::launch::launch_destination(
        &ctx.http,
        &ctx.paths,
        &settings,
        &mut profile,
        account.as_ref(),
        world.as_deref(),
        server.as_deref(),
        stop_rx,
        move || {
            if requires_ticket {
                ensure_join_ticket_fresh(
                    expiry_for_spawn.load(Ordering::SeqCst),
                    chrono::Utc::now().timestamp(),
                )?;
            }
            Ok(())
        },
        move |status, progress| {
            let percent = (progress * 100.0) as u32;
            if last_percent == Some(percent) && status.starts_with("Verifying ") { return; }
            let _ = progress_output.send(format!("[{percent}%] {status}"));
            last_percent = Some(percent);
            // Applying the window action twice would hide the launcher again after
            // the player already brought it back (or chose "Browse anyway").
            if progress >= 1.0 && !started_flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let _ = started.send(true);
                if let Some(win) = app_for_prog.get_webview_window("main") {
                    match window_action {
                        WindowLaunchAction::Minimize => {
                            let _ = win.minimize();
                        }
                        WindowLaunchAction::MinimizeToTray | WindowLaunchAction::Close => {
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
    ctx.active_games.lock().unwrap_or_else(|e| e.into_inner()).remove(&profile_id);
    if let Some((stop, task)) = ticket_refresh {
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        task.abort();
    }
    if testing {
        content::recover(&ctx, &profile_id).map_err(|e| format!("Test ended. Mod restoration needs attention: {e}"))?;
    }
    if !matches!(&exit_code, Ok(Some(0))) || settings.restore_on_game_close {
        if let Some(win) = app.get_webview_window("main") {
            let _ = win.show();
            let _ = win.unminimize();
            let _ = win.set_focus();
        }
    }

    let exit_code = exit_code.map_err(|e| format!("{e:#}"))?;
    if exit_code == Some(0) && window_action == WindowLaunchAction::Close && !settings.restore_on_game_close {
        if let Some(window) = app.get_webview_window("main") { let _ = window.close(); }
    }

    // A failed preparation never changes the profile’s recent-play time.
    if game_started.load(std::sync::atomic::Ordering::SeqCst) {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        if let Some(p) = guard.profiles.iter_mut().find(|p| p.id == profile.id) {
            p.loader_version = profile.loader_version;
            p.last_played = Some(chrono::Utc::now().to_rfc3339());
        }
        let _ = twilight_core::save_state(&ctx.paths, &guard);
    }

    Ok(exit_code)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
mod shortcut;

pub fn run() {
    // A second launch carrying only a twilight:// deep link (or no args) is
    // handed to the running instance; anything else (shortcut launches)
    // falls through to normal startup and its data-directory lock.
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    if cloud::forward_args_to_running_instance(cli_args) {
        return;
    }
    let requested = shortcut::requested();
    let paths = LauncherPaths::resolve_default().expect("Failed initializing TwilightLauncher directories");
    let Some(_data_lock) = paths.lock_data_dir().expect("Failed locking TwilightLauncher data") else {
        if requested.is_some() {
            rfd::MessageDialog::new().set_title("TwilightLauncher")
                .set_description("TwilightLauncher is already open. Start the instance from your library.").show();
        }
        eprintln!("TwilightLauncher is already using this data directory.");
        return;
    };
    // Installers that Windows setup needed are deleted once setup has let go of them.
    updates::signed::sweep_kept(&paths.root);
    if let Err(error) = twilight_core::modrinth::cleanup_interrupted_imports(&paths) {
        eprintln!("Could not clean up interrupted modpack installs: {error}");
    }
    let initial_state = match twilight_core::load_or_init_state(&paths) {
        Ok(state) => state,
        Err(error) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Twilight could not load your library")
                .set_description(format!(
                    "{error}\n\nTwilight stopped instead of resetting your data. Back up this folder before attempting recovery.\n{}",
                    paths.root.display()
                ))
                .show();
            return;
        }
    };
    let state_recovery = twilight_core::take_state_recovery_note(&paths).map(|backup| {
        format!("An earlier version reset the library. It kept the previous index at {}.", backup.display())
    });
    let http = reqwest::Client::builder()
        .user_agent(concat!("TwilightLauncher/", env!("CARGO_PKG_VERSION"), " (github.com/vivaan6810/TwilightLauncher)"))
        .build()
        .expect("Failed building HTTP client");

    let mut context = tauri::generate_context!();
    if requested.is_some() {
        context.config_mut().app.windows.clear();
    }
    tauri::Builder::default()
        .manage(worldmap::Maps::default())
        .manage(updates::signed::Pending::default())
        .manage(updates::DownloadControl::default())
        .manage(PackDownloads::default())
        .manage(library::ImportSources::default())
        .manage(AppContext {
            paths,
            http,
            state: Mutex::new(initial_state),
            updating: Default::default(),
            lifecycle: Default::default(),
            uninstalling: AtomicBool::new(false),
            microsoft: Mutex::new(None),
            renewal: tokio::sync::Mutex::new(()),
            active_games: Mutex::new(HashMap::new()),
            profile_activity: Mutex::new(HashMap::new()),
            wardrobe_fs_lock: tokio::sync::Mutex::new(()),
            skin_sync_lock: tokio::sync::Mutex::new(()),
            java_sessions: Mutex::new(HashMap::new()),
            secrets: secrets::system(),
            keychain_lock: tokio::sync::Mutex::new(()),
            notices: Mutex::new(Vec::new()),
            state_recovery: Mutex::new(state_recovery),
            app: std::sync::OnceLock::new(),
        })
        .setup(move |app| {
            // A `twilight://auth-complete?code=…` launch argument (when the
            // scheme is registered with the OS) hands its code to a pending
            // linking attempt; polling remains the primary flow.
            cloud::store_auth_code_from_args(std::env::args_os().filter_map(|arg| arg.into_string().ok()));
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(accounts::reconcile_pending_horizon_sign_out(handle.clone()));
            let _ = app.state::<AppContext>().app.set(handle.clone());
            tauri::async_runtime::spawn(async move {
                let ctx = handle.state::<AppContext>();
                cloud::register_scheme();
                cloud::spawn_instance_listener(handle.clone());
                for notice in secrets::startup(&ctx).await { notify(&ctx, notice); }
                if let Some(id) = requested { shortcut::play(handle, id).await; }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            failure_logs::save_failure_log,
            failure_logs::read_failure_log,
            open_profile_directory,
            open_profile_logs_directory,
            horizon::horizon_action,
            horizon::sign_in_for_twilight,
            horizon::open_horizon_sign_in_page,
            library::recent_destinations,
            library::linked_versions,
            content::modrinth_inventory,
            content::check_content_updates,
            content::content_fingerprint,
            content::apply_content_updates,
            content::content_versions,
            content::edit_content,
            content::inspect_mods,
            content::manage_schematics,
            library::switch_version,
            library::duplicate_profile,
            library::import_pack,
            library::scan_launchers,
            library::copy_launcher_profile,
            library::import_world,
            library::export_pack,
            get_launcher_state,
            take_launcher_notices,
            take_state_recovery,
            play_history,
            updates::signed::restart_to_update,
            updates::check_update,
            updates::download_windows_updater,
            updates::install_update,
            updates::cancel_update,
            updates::can_restore_appimage,
            updates::restore_appimage,
            can_uninstall_launcher,
            uninstall_launcher,
            system_memory_mb,
            launcher_platform,
            shortcut::create_shortcut,
            linux_gaming_status,
            profile_worlds,
            worldmap::world_map_open,
            worldmap::world_map_tile,
            worldmap::world_map_column,
            worldmap::world_map_cancel,
            worldmap::world_map_export,
            delete_world,
            save_world,
            list_world_saves,
            delete_world_save,
            restore_world_save,
            open_world_saves_folder,
            update_launcher_settings,
            mark_announcement_seen,
            recoverable_folders,
            reconnect_profile,
            upsert_profile,
            delete_profile,
            fetch_mc_versions,
            fetch_loader_versions,
            accounts::create_offline_account_cmd,
            microsoft::sign_in_microsoft,
            microsoft::refresh_wardrobe,
            microsoft::cancel_microsoft,
            accounts::set_active_account,
            accounts::remove_account,
            wardrobe::import_and_equip_wardrobe_png,
            wardrobe::equip_existing_wardrobe_item,
            wardrobe::remove_wardrobe_item,
            wardrobe::rename_wardrobe_skin,
            wardrobe::select_official_cape_cmd,
            wardrobe::fetch_player_textures,
            cloud::linked_account,
            cloud::link_account,
            cloud::cancel_account_link,
            cloud::unlink_account,
            cloud::save_cloud_item,
            cloud::restore_cloud_item,
            cloud::set_cloud_public,
            cloud::delete_cloud_item,
            cloud::list_cloud_servers,
            cloud::latest_announcement,
            cloud::prepare_cloud_join,
            search_modrinth_cmd,
            modrinth_details,
            open_project_link,
            install_modrinth_to_profile_cmd,
            library::modpack_versions,
            cancel_modpack,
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
            stop_profile,
            launch_profile_cmd,
        ])
        .build(context)
        .expect("error while building TwilightLauncher")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) { updates::signed::on_exit(app); }
        });
}

#[cfg(test)]
mod launch_gate_tests {
    use super::*;

    #[test]
    fn cloud_joins_require_complete_java_join_options() {
        assert_eq!(
            cloud_join_intent(Some("account"), Some("server"), true, false).unwrap(),
            Some(("account".into(), "server".into()))
        );
        assert_eq!(cloud_join_intent(None, None, false, false).unwrap(), None);
        assert_eq!(cloud_join_intent(Some("account"), None, true, false).unwrap(), None);
        assert!(cloud_join_intent(None, Some("server"), true, false).is_err());
        assert!(cloud_join_intent(Some("account"), Some("server"), false, false).is_err());
        assert!(cloud_join_intent(Some("account"), Some("server"), true, true).is_err());
    }

    #[test]
    fn launch_rejects_missing_or_expired_cloud_tickets() {
        assert!(ensure_join_ticket_fresh(1_001, 1_000).is_ok());
        assert!(ensure_join_ticket_fresh(1_000, 1_000).is_err());
        assert!(ensure_join_ticket_fresh(999, 1_000).is_err());
    }
}

#[cfg(test)]
mod shared_reservation_tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use twilight_core::models::Profile;

    fn ctx_with(root: &tempfile::TempDir, profiles: Vec<Profile>) -> (LauncherPaths, AppContext) {
        let paths = LauncherPaths::from_root(root.path().to_owned()).unwrap();
        let mut state = twilight_core::load_or_init_state(&paths).unwrap();
        state.profiles = profiles;
        let ctx = AppContext {
            paths: paths.clone(), http: reqwest::Client::new(), state: Mutex::new(state),
            updating: Default::default(), lifecycle: Default::default(),
            uninstalling: std::sync::atomic::AtomicBool::new(false),
            microsoft: Mutex::new(None), renewal: tokio::sync::Mutex::new(()),
            active_games: Mutex::new(HashMap::new()), profile_activity: Mutex::new(HashMap::new()),
            wardrobe_fs_lock: tokio::sync::Mutex::new(()), skin_sync_lock: tokio::sync::Mutex::new(()),
            java_sessions: Mutex::new(HashMap::new()),
            secrets: Box::new(std::sync::Arc::new(crate::secrets::MemoryStore::default())),
            keychain_lock: tokio::sync::Mutex::new(()), notices: Mutex::new(Vec::new()),
            app: std::sync::OnceLock::new(), state_recovery: Mutex::new(None),
        };
        (paths, ctx)
    }

    #[test]
    fn launch_reservation_ignores_a_stale_marker() {
        let root = tempfile::tempdir().unwrap();
        let isolated = Profile { id: "iso".into(), isolated_game_dir: true, ..Profile::default() };
        let (paths, ctx) = ctx_with(&root, vec![isolated.clone()]);
        // Stale marker: created while the profile was shared, never removed
        // after the flag flipped to isolated.
        let was_shared = Profile { isolated_game_dir: false, ..isolated.clone() };
        paths.sync_shared_marker(&was_shared).unwrap();
        assert!(paths.uses_shared_game_dir("iso"));
        // A running shared game holds the shared-folder lock.
        let _running = reserve_profile(&ctx, SHARED_GAME_LOCK).unwrap();
        // Launch (flag only) must not be blocked behind it...
        assert!(reserve_shared_game(&ctx, "iso", false).unwrap().is_none());
        // ...but save-resolving commands still follow the marker and are.
        assert!(reserve_shared_game(&ctx, "iso", true).is_err());
    }

    #[test]
    fn launch_reservation_still_locks_for_shared_profiles() {
        let root = tempfile::tempdir().unwrap();
        let shared = Profile { id: "shr".into(), isolated_game_dir: false, ..Profile::default() };
        let (_paths, ctx) = ctx_with(&root, vec![shared]);
        let _running = reserve_profile(&ctx, SHARED_GAME_LOCK).unwrap();
        assert!(reserve_shared_game(&ctx, "shr", false).is_err());
    }
}
