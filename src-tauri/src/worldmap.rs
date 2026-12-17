use super::{snapshot_profile, AppContext};
use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, Weak,
    },
};
use tauri::{
    ipc::{Channel, InvokeBody, Request, Response},
    Manager, State,
};
use twilight_core::worldmap::{self, Column, Handle, Info, Options};

struct Session {
    map: Handle,
    profile: String,
    cancelled: AtomicU64,
}
type Reservation = tokio::sync::OwnedMutexGuard<()>;
#[derive(Default)]
pub struct Maps {
    sessions: Mutex<VecDeque<(String, Arc<Session>)>>,
    reservations: Mutex<HashMap<String, Weak<Reservation>>>,
}
static COLUMNS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
const EXPIRED: &str = "Map closed. Reopen the world to refresh.";
static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

impl Maps {
    // Concurrent readers share the profile lock only while doing I/O.
    fn reserve(&self, ctx: &AppContext, profile: &str) -> Result<Arc<Reservation>, String> {
        let mut locks = self.reservations.lock().map_err(|_| EXPIRED)?;
        locks.retain(|_, v| v.strong_count() > 0);
        if let Some(lock) = locks.get(profile).and_then(Weak::upgrade) {
            return Ok(lock);
        }
        let lock = Arc::new(super::reserve_profile(ctx, profile)?);
        locks.insert(profile.into(), Arc::downgrade(&lock));
        Ok(lock)
    }
    fn get(&self, id: &str) -> Result<Arc<Session>, String> {
        self.sessions
            .lock()
            .map_err(|_| EXPIRED)?
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, map)| map.clone())
            .ok_or_else(|| EXPIRED.into())
    }
}
#[tauri::command]
pub async fn world_map_open(
    ctx: State<'_, AppContext>,
    maps: State<'_, Maps>,
    profile_id: String,
    world: String,
    dimension: String,
    request_id: String,
) -> Result<Info, String> {
    uuid::Uuid::parse_str(&request_id).map_err(|_| EXPIRED)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    if profile.horizon {
        return Err("Maps require a Java world.".into());
    }
    let reservation = maps.reserve(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    let handle = tokio::task::spawn_blocking(move || {
        let _guard = reservation;
        let dir = worldmap::folder(&paths, &profile_id, &world)?;
        let map = Handle::open(dir, &dimension)?;
        Ok::<_, String>(Arc::new(Session {
            map,
            profile: profile_id,
            cancelled: AtomicU64::new(0),
        }))
    })
    .await
    .map_err(|_| "Could not open this world.")??;
    let info = handle.map.info.clone();
    let mut cache = maps.sessions.lock().map_err(|_| EXPIRED)?;
    cache.retain(|(id, _)| id != &request_id);
    cache.push_front((request_id, handle));
    if cache.len() > 4 {
        if let Some((_, old)) = cache.pop_back() {
            old.cancelled.store(u64::MAX, Ordering::Relaxed);
        }
    }
    Ok(info)
}
#[tauri::command]
pub fn world_map_cancel(
    maps: State<'_, Maps>,
    request_id: String,
    through: Option<u64>,
) -> Result<(), String> {
    let mut sessions = maps.sessions.lock().map_err(|_| EXPIRED)?;
    if let Some(i) = sessions.iter().position(|(id, _)| id == &request_id) {
        sessions[i]
            .1
            .cancelled
            .fetch_max(through.unwrap_or(u64::MAX), Ordering::Relaxed);
        if through.is_none() {
            sessions.remove(i);
        }
    }
    Ok(())
}
#[tauri::command]
pub async fn world_map_tile(
    maps: State<'_, Maps>,
    ctx: State<'_, AppContext>,
    run: u64,
    request_id: String,
    tile_x: i32,
    tile_z: i32,
    size: u32,
    options: Options,
    unknown: Channel<Vec<String>>,
) -> Result<Response, String> {
    let permit = WORKERS.acquire().await.map_err(|_| EXPIRED)?;
    let map = maps.get(&request_id)?;
    if run <= map.cancelled.load(Ordering::Relaxed) {
        return Err(EXPIRED.into());
    }
    let reservation = maps.reserve(&ctx, &map.profile)?;
    let (rgba, names) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = reservation;
        map.map.tile(tile_x, tile_z, size, options, || {
            run <= map.cancelled.load(Ordering::Relaxed)
        })
    })
    .await
    .map_err(|_| "Could not draw this part of the map.")??;
    if run <= maps.get(&request_id)?.cancelled.load(Ordering::Relaxed) {
        return Err(EXPIRED.into());
    }
    if !names.is_empty() {
        let _ = unknown.send(names);
    }
    Ok(Response::new(rgba))
}
#[tauri::command]
pub async fn world_map_column(
    ctx: State<'_, AppContext>,
    maps: State<'_, Maps>,
    request_id: String,
    x: i32,
    z: i32,
) -> Result<Option<Column>, String> {
    let map = maps.get(&request_id)?;
    let permit = COLUMNS.try_acquire().map_err(|_| "Block lookup busy.")?;
    let reservation = maps.reserve(&ctx, &map.profile)?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = reservation;
        map.map.column(x, z)
    })
    .await
    .map_err(|_| "Could not read the block.")?
}

/// The webview supplies only the visible PNG, never a destination path.
#[tauri::command]
pub async fn world_map_export(
    app: tauri::AppHandle,
    request: Request<'_>,
) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected a PNG.".into());
    };
    if bytes.len() > 64 * 1024 * 1024 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Invalid or oversized PNG.".into());
    }
    let data = bytes.clone();
    let dir = app
        .path()
        .picture_dir()
        .or_else(|_| app.path().download_dir())
        .map_err(|_| "Pictures folder unavailable.")?;
    tokio::task::spawn_blocking(move || {
        std::fs::create_dir_all(&dir).map_err(|_| "Cannot open Pictures.")?;
        let dest = dir.join(format!(
            "Twilight Map {}.png",
            chrono::Local::now().format("%Y-%m-%d %H-%M-%S-%f")
        ));
        let mut file =
            tempfile::NamedTempFile::new_in(&dir).map_err(|_| "Cannot write to Pictures.")?;
        file.write_all(&data)
            .map_err(|_| "Could not save the map.")?;
        file.persist_noclobber(&dest)
            .map_err(|_| "Could not finish saving the map.")?;
        Ok(dest.display().to_string())
    })
    .await
    .map_err(|_| "Could not export the map.")?
}
