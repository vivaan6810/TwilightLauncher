use super::{snapshot_profile, AppContext};
use std::{
    collections::VecDeque,
    io::Write,
    sync::{Arc, Mutex},
};
use tauri::{
    ipc::{Channel, InvokeBody, Request, Response},
    Manager, State,
};
use twilight_core::worldmap::{self, Column, Handle, Info, Options};

#[derive(Default)]
pub struct Maps(Mutex<VecDeque<(String, Arc<Handle>)>>);
const EXPIRED: &str = "Map closed. Reopen the world to refresh.";
static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

impl Maps {
    fn get(&self, id: &str) -> Result<Arc<Handle>, String> {
        self.0
            .lock()
            .map_err(|_| EXPIRED)?
            .iter()
            .find(|(key, _)| !key.is_empty() && key == id)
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
    let reservation = super::reserve_profile(&ctx, &profile_id).ok();
    let paths = ctx.paths.clone();
    let candidates = maps
        .0
        .lock()
        .map_err(|_| EXPIRED)?
        .iter()
        .filter(|(id, _)| id.is_empty())
        .map(|(_, m)| m.clone())
        .collect::<Vec<_>>();
    let handle = tokio::task::spawn_blocking(move || {
        let guard = reservation;
        let dir = worldmap::folder(&paths, &profile_id, &world)?;
        if guard.is_some() {
            if let Some(m) = candidates.into_iter().find(|m| m.fresh(&dir, &dimension)) {
                return Ok(m);
            }
        }
        Handle::open(dir, &dimension).map(Arc::new)
    })
    .await
    .map_err(|_| "Could not open this world.")??;
    let info = handle.info.clone();
    let mut cache = maps.0.lock().map_err(|_| EXPIRED)?;
    cache.retain(|(id, m)| id != &request_id && !Arc::ptr_eq(m, &handle));
    cache.push_front((request_id, handle));
    cache.truncate(4);
    Ok(info)
}
#[tauri::command]
pub fn world_map_cancel(maps: State<'_, Maps>, request_id: String) -> Result<(), String> {
    if let Some((id, _)) = maps
        .0
        .lock()
        .map_err(|_| EXPIRED)?
        .iter_mut()
        .find(|(id, _)| id == &request_id)
    {
        id.clear()
    }
    Ok(())
}
#[tauri::command]
pub async fn world_map_tile(
    maps: State<'_, Maps>,
    request_id: String,
    tile_x: i32,
    tile_z: i32,
    size: u32,
    options: Options,
    unknown: Channel<Vec<String>>,
) -> Result<Response, String> {
    let permit = WORKERS.acquire().await.map_err(|_| EXPIRED)?;
    let map = maps.get(&request_id)?;
    let (rgba, names) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        map.tile(tile_x, tile_z, size, options)
    })
    .await
    .map_err(|_| "Could not draw this part of the map.")??;
    maps.get(&request_id)?;
    if !names.is_empty() {
        let _ = unknown.send(names);
    }
    Ok(Response::new(rgba))
}
#[tauri::command]
pub async fn world_map_column(
    maps: State<'_, Maps>,
    request_id: String,
    x: i32,
    z: i32,
) -> Result<Option<Column>, String> {
    let map = maps.get(&request_id)?;
    tokio::task::spawn_blocking(move || map.column(x, z))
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
