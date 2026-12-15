//! A small on-disk cache for the museum's coloured tiles.
//!
//! Sampling a world means inflating chunks, which is the one part of the museum
//! that costs real time. The window is a pure function of the region files it
//! read, so it is cached under the launcher's own root and reused until one of
//! those files changes. The world is never written to: the cache lives beside
//! `state.json`, not inside the save.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::surface::SurfaceWindow;
use crate::paths::LauncherPaths;

/// Bumped whenever sampling changes, so an old cache is ignored, not kept.
const CACHE_VERSION: u32 = 1;
/// One JSON file per world, named by its fingerprint.
const CACHE_FOLDER: &str = "world-museum";

#[derive(Deserialize, Serialize)]
struct Cached {
    version: u32,
    /// Repeated inside the file so a hash collision cannot serve the wrong world.
    key: String,
    window: SurfaceWindow,
}

/// A fingerprint of everything a window depends on: the source, then each region
/// file's name, length and modification time.
pub(super) fn key(prefix: &str, parts: impl IntoIterator<Item = (String, u64, u64)>) -> String {
    let mut material = String::from(prefix);
    for (name, length, modified) in parts {
        material.push('|');
        material.push_str(&name);
        material.push(':');
        material.push_str(&length.to_string());
        material.push(':');
        material.push_str(&modified.to_string());
    }
    format!("{:x}", Sha256::digest(material.as_bytes()))
}

fn path_for(paths: &LauncherPaths, key: &str) -> std::path::PathBuf {
    paths.cache_dir().join(CACHE_FOLDER).join(format!("{key}.json"))
}

/// The window recorded for this fingerprint, if the cache still matches it.
pub(super) fn load(paths: &LauncherPaths, key: &str) -> Option<SurfaceWindow> {
    let text = std::fs::read_to_string(path_for(paths, key)).ok()?;
    let cached: Cached = serde_json::from_str(&text).ok()?;
    (cached.version == CACHE_VERSION && cached.key == key).then_some(cached.window)
}

/// Record a window. A cache that cannot be written is not an error: the museum
/// simply samples again next time.
pub(super) fn store(paths: &LauncherPaths, key: &str, window: &SurfaceWindow) {
    let path = path_for(paths, key);
    let Some(folder) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(folder).is_err() {
        return;
    }
    let Ok(text) = serde_json::to_string(&Cached {
        version: CACHE_VERSION,
        key: key.to_string(),
        window: window.clone(),
    }) else {
        return;
    };
    let _ = std::fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_museum::surface::{SurfaceCell, SurfaceWindow};

    fn window() -> SurfaceWindow {
        SurfaceWindow {
            cells: vec![SurfaceCell {
                x: 0,
                z: 0,
                color: "#747478".to_string(),
            }],
            sampled: 1,
            available: 1,
            regions: 1,
            min_chunk_x: 0,
            max_chunk_x: 0,
            min_chunk_z: 0,
            max_chunk_z: 0,
        }
    }

    fn parts() -> Vec<(String, u64, u64)> {
        vec![("r.0.0.mca".to_string(), 8192, 1_700_000_000)]
    }

    #[test]
    fn a_window_survives_a_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let key = key("world", parts());

        assert!(load(&paths, &key).is_none());
        store(&paths, &key, &window());
        assert_eq!(load(&paths, &key), Some(window()));
    }

    #[test]
    fn touching_a_region_file_misses_the_cache() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let original = key("world", parts());
        store(&paths, &original, &window());

        let changed = key(
            "world",
            vec![("r.0.0.mca".to_string(), 8192, 1_700_000_001)],
        );
        assert_ne!(original, changed);
        assert!(load(&paths, &changed).is_none());
    }

    #[test]
    fn a_cache_from_another_source_is_not_served() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let world = key("world:/saves/Harbour", parts());
        let backup = key("backup:/world-saves/x.zip", parts());
        store(&paths, &world, &window());
        assert!(load(&paths, &backup).is_none());
    }
}
