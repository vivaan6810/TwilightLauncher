//! A small on-disk cache for the museum's coloured tiles.
//!
//! Sampling a world means inflating chunks, which is the one part of the museum
//! that costs real time. The window is a pure function of the region files it
//! read, so it is cached under the launcher's own root and reused until one of
//! those files changes. The world is never written to: the cache lives beside
//! `state.json`, not inside the save.
//!
//! Each source (one world folder, one backup ZIP) gets its own folder, so a
//! newer window can replace the older one instead of piling up beside it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::surface::SurfaceWindow;
use crate::paths::LauncherPaths;

/// Bumped whenever sampling changes, so an old cache is ignored, not kept.
const CACHE_VERSION: u32 = 2;
/// One folder per source under this one.
const CACHE_FOLDER: &str = "world-museum";

/// Name, length and modification time of one file a window depends on.
pub(super) type Part = (String, u64, u64);

#[derive(Deserialize, Serialize)]
struct Cached {
    version: u32,
    window: SurfaceWindow,
    /// Kept with the window: a cached map with gaps must still explain them.
    warnings: Vec<String>,
}

/// A cached window and the warnings that belong to it.
pub(super) struct Entry {
    pub window: SurfaceWindow,
    pub warnings: Vec<String>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The fingerprint of everything a window depends on.
fn key(parts: &[Part]) -> String {
    let mut material = String::new();
    for (name, length, modified) in parts {
        material.push_str(name);
        material.push(':');
        material.push_str(&length.to_string());
        material.push(':');
        material.push_str(&modified.to_string());
        material.push('|');
    }
    digest(material.as_bytes())
}

fn folder(paths: &LauncherPaths, source: &str) -> PathBuf {
    let hash = digest(source.as_bytes());
    paths.cache_dir().join(CACHE_FOLDER).join(&hash[..16])
}

/// The window recorded for this source and fingerprint, if it is still current.
pub(super) fn load(paths: &LauncherPaths, source: &str, parts: &[Part]) -> Option<Entry> {
    let path = folder(paths, source).join(format!("{}.json", key(parts)));
    let text = std::fs::read_to_string(path).ok()?;
    let cached: Cached = serde_json::from_str(&text).ok()?;
    (cached.version == CACHE_VERSION).then(|| Entry {
        window: cached.window,
        warnings: cached.warnings,
    })
}

/// Record a window, replacing this source's previous one. A cache that cannot be
/// written is not an error: the museum simply samples again next time.
pub(super) fn store(
    paths: &LauncherPaths,
    source: &str,
    parts: &[Part],
    window: &SurfaceWindow,
    warnings: &[String],
) {
    let dir = folder(paths, source);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let name = format!("{}.json", key(parts));
    let cached = Cached {
        version: CACHE_VERSION,
        window: window.clone(),
        warnings: warnings.to_vec(),
    };
    let Ok(text) = serde_json::to_string(&cached) else {
        return;
    };
    if std::fs::write(dir.join(&name), text).is_err() {
        return;
    }
    // A source only needs its newest window: an older fingerprint describes a
    // world that no longer exists on disk.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy() == name {
                continue;
            }
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_museum::surface::SurfaceCell;

    fn window(colour: &str) -> SurfaceWindow {
        SurfaceWindow {
            cells: vec![SurfaceCell {
                x: 0,
                z: 0,
                color: colour.to_string(),
            }],
            sampled: 1,
            available: 1,
            regions: 1,
            min_chunk_x: 0,
            max_chunk_x: 0,
            min_chunk_z: 0,
            max_chunk_z: 0,
            markers: Vec::new(),
        }
    }

    fn parts(modified: u64) -> Vec<Part> {
        vec![("r.0.0.mca".to_string(), 8192, modified)]
    }

    fn files(paths: &LauncherPaths, source: &str) -> usize {
        std::fs::read_dir(folder(paths, source))
            .map(|entries| entries.flatten().count())
            .unwrap_or(0)
    }

    #[test]
    fn a_window_and_its_warnings_survive_a_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let warnings = vec!["3 chunks could not be coloured.".to_string()];

        assert!(load(&paths, "world:/saves/Harbour", &parts(10)).is_none());
        store(
            &paths,
            "world:/saves/Harbour",
            &parts(10),
            &window("#747478"),
            &warnings,
        );
        let entry = load(&paths, "world:/saves/Harbour", &parts(10)).expect("cached");
        assert_eq!(entry.window, window("#747478"));
        assert_eq!(entry.warnings, warnings);
    }

    #[test]
    fn touching_a_region_file_misses_the_cache() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        store(&paths, "world", &parts(10), &window("#747478"), &[]);

        assert!(load(&paths, "world", &parts(11)).is_none());
    }

    #[test]
    fn a_cache_from_another_source_is_not_served() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        store(&paths, "world:/saves/Harbour", &parts(7), &window("#747478"), &[]);
        assert!(load(&paths, "backup:/world-saves/x.zip", &parts(7)).is_none());
    }

    #[test]
    fn a_newer_window_replaces_the_one_before_it() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        store(&paths, "world", &parts(10), &window("#747478"), &[]);
        store(&paths, "world", &parts(12), &window("#6a9c3a"), &[]);

        assert_eq!(files(&paths, "world"), 1);
        assert!(load(&paths, "world", &parts(10)).is_none());
        assert_eq!(
            load(&paths, "world", &parts(12)).expect("newest").window,
            window("#6a9c3a")
        );
    }
}
