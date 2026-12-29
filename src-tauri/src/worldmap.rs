use super::{reserve_profile, reserve_shared_game, snapshot_profile, AppContext};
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
#[allow(dead_code)]
struct Reservation {
    profile: tokio::sync::OwnedMutexGuard<()>,
    shared_game: Option<tokio::sync::OwnedMutexGuard<()>>,
}
#[derive(Default)]
struct Sessions {
    active: VecDeque<(String, Arc<Session>)>,
    opening: HashMap<String, u64>,
    generation: u64,
}

impl Sessions {
    fn begin(&mut self, id: &str) -> u64 {
        self.generation += 1;
        self.opening.insert(id.to_owned(), self.generation);
        self.generation
    }

    fn cancel(&mut self, id: &str, through: Option<u64>) {
        if through.is_none() {
            self.opening.remove(id);
        }
        if let Some(i) = self.active.iter().position(|(key, _)| key == id) {
            self.active[i]
                .1
                .cancelled
                .fetch_max(through.unwrap_or(u64::MAX), Ordering::Relaxed);
            if through.is_none() {
                self.active.remove(i);
            }
        }
    }

    // Check and publish under the same lock so a late open cannot replace a newer map.
    fn finish(&mut self, id: &str, generation: u64) -> Result<(), String> {
        if self.opening.get(id) != Some(&generation) {
            return Err(EXPIRED.into());
        }
        self.opening.remove(id);
        Ok(())
    }
}

#[derive(Default)]
pub struct Maps {
    sessions: Mutex<Sessions>,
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
        // Same lock order as everywhere else (profile, then shared game):
        // a shared profile's saves live in the shared folder, so another
        // sharing profile running the same world must exclude the map too.
        let reservation = Arc::new(Reservation {
            profile: reserve_profile(ctx, profile)?,
            shared_game: reserve_shared_game(ctx, profile, true)?,
        });
        locks.insert(profile.into(), Arc::downgrade(&reservation));
        Ok(reservation)
    }
    fn get(&self, id: &str) -> Result<Arc<Session>, String> {
        self.sessions
            .lock()
            .map_err(|_| EXPIRED)?
            .active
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
    // Reserve before the existence snapshot: checking first lets a delete
    // slip in between and leaves the map reading a profile that is gone.
    let reservation = maps.reserve(&ctx, &profile_id)?;
    snapshot_profile(&ctx, &profile_id)?;
    let paths = ctx.paths.clone();
    let generation = maps
        .sessions
        .lock()
        .map_err(|_| EXPIRED)?
        .begin(&request_id);
    let result = tokio::task::spawn_blocking(move || {
        let _guard = reservation;
        let dir = worldmap::folder(&paths, &profile_id, &world)?;
        let map = Handle::open(dir, &dimension)?;
        Ok::<_, String>(Arc::new(Session {
            map,
            profile: profile_id,
            cancelled: AtomicU64::new(0),
        }))
    })
    .await;
    let mut sessions = maps.sessions.lock().map_err(|_| EXPIRED)?;
    sessions.finish(&request_id, generation)?;
    let handle = result.map_err(|_| "Could not open this world.")??;
    let info = handle.map.info.clone();
    sessions.cancel(&request_id, None);
    let cache = &mut sessions.active;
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
    maps.sessions
        .lock()
        .map_err(|_| EXPIRED)?
        .cancel(&request_id, through);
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
    let current = Arc::clone(&map);
    let (rgba, names) = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let _guard = reservation;
        map.map.tile(tile_x, tile_z, size, options, || {
            run <= map.cancelled.load(Ordering::Relaxed)
        })
    })
    .await
    .map_err(|_| "Could not draw this part of the map.")??;
    if run <= current.cancelled.load(Ordering::Relaxed) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_invalidates_pending_opens_but_tile_cancellation_does_not() {
        let mut sessions = Sessions::default();
        let a = sessions.begin("a");
        let b = sessions.begin("b");
        sessions.cancel("a", None);
        sessions.cancel("b", Some(1));
        assert!(sessions.finish("a", a).is_err());
        sessions.finish("b", b).unwrap();
    }

    #[test]
    fn only_latest_open_can_publish() {
        let mut sessions = Sessions::default();
        let old = sessions.begin("map");
        let new = sessions.begin("map");
        assert!(sessions.finish("map", old).is_err());
        sessions.finish("map", new).unwrap();

        let old = sessions.begin("map");
        let new = sessions.begin("map");
        sessions.finish("map", new).unwrap();
        assert!(sessions.finish("map", old).is_err());
    }
}
