//! Markers the user placed on a museum map.
//!
//! A museum entry is read-only, so nothing here touches the world: markers live
//! in Twilight's own cache folder, one JSON file per entry, named by a hash of
//! that entry's key. Every field came from the user's own typing.

use std::path::PathBuf;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::paths::LauncherPaths;

/// Folder under the launcher's cache root.
const FOLDER: &str = "world-museum-markers";
/// Markers one entry may hold. Beyond this the list stops being a map legend.
const MAX_MARKERS: usize = 200;
/// Longest marker name accepted, in characters.
const MAX_NAME: usize = 48;
/// Longest dimension source accepted. A custom dimension under
/// `dimensions/<namespace>/<path>/region` is longer than a vanilla folder.
const MAX_DIMENSION: usize = 128;
/// Serialises the read-modify-write of every entry, so two overlapping requests
/// cannot each load the same list and overwrite the other's edit.
static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Largest distance from the world centre a marker may sit at, in blocks.
const MAX_COORDINATE: f64 = 30_000_000.0;
/// Longest entry key accepted, so a caller cannot name an arbitrary file.
const MAX_KEY: usize = 300;

/// One point the user placed, in block coordinates.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct ManualMarker {
    /// Stable identifier, so a marker can be removed by name-independent handle.
    pub id: String,
    /// The name the user typed.
    pub name: String,
    /// The dimension folder it belongs to: `region`, `DIM-1`, `DIM1`, or a
    /// `dimensions/<namespace>/<path>` source.
    pub dimension: String,
    pub x: f64,
    pub z: f64,
}

impl ManualMarker {
    /// Where the point falls on the chunk coordinates the map is drawn in.
    pub fn chunk(&self) -> (i64, i64) {
        (
            (self.x / 16.0).floor() as i64,
            (self.z / 16.0).floor() as i64,
        )
    }
}

/// The key a profile world's markers are stored under.
pub fn key_for_world(profile_id: &str, world: &str) -> String {
    format!("world:{profile_id}:{world}")
}

/// The key a backup's markers are stored under.
pub fn key_for_backup(id: uuid::Uuid) -> String {
    format!("backup:{id}")
}

fn file(paths: &LauncherPaths, key: &str) -> PathBuf {
    let hash = format!("{:x}", Sha256::digest(key.as_bytes()));
    paths
        .cache_dir()
        .join(FOLDER)
        .join(format!("{}.json", &hash[..16]))
}

/// Every marker this entry has, plus a warning when its file could not be read.
///
/// A missing file is not a problem: it means the user placed nothing yet. A file
/// that exists but cannot be read is reported, and `add`/`remove` refuse to touch
/// it, so a broken file can never be replaced by an empty list.
pub fn load(paths: &LauncherPaths, key: &str) -> (Vec<ManualMarker>, Vec<String>) {
    match read(paths, key) {
        Ok(markers) => (markers, Vec::new()),
        Err(ReadError::Missing) => (Vec::new(), Vec::new()),
        Err(ReadError::Unreadable(message)) => (Vec::new(), vec![message]),
    }
}

/// Why a marker file could not be used.
enum ReadError {
    /// No file yet: nothing has been placed.
    Missing,
    /// A file is there, but what it holds cannot be trusted.
    Unreadable(String),
}

fn read(paths: &LauncherPaths, key: &str) -> Result<Vec<ManualMarker>, ReadError> {
    let path = file(paths, key);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ReadError::Missing);
        }
        Err(error) => {
            return Err(ReadError::Unreadable(format!(
                "The markers saved for this world could not be read ({error})."
            )));
        }
    };
    match serde_json::from_str::<Vec<ManualMarker>>(&text) {
        Ok(markers) => Ok(markers.into_iter().take(MAX_MARKERS).collect()),
        Err(error) => Err(ReadError::Unreadable(format!(
            "The markers saved for this world could not be read ({error}). Clear or repair that file before placing another."
        ))),
    }
}

/// The markers an edit starts from: refusing to continue over a broken file.
fn editable(paths: &LauncherPaths, key: &str) -> Result<Vec<ManualMarker>> {
    match read(paths, key) {
        Ok(markers) => Ok(markers),
        Err(ReadError::Missing) => Ok(Vec::new()),
        Err(ReadError::Unreadable(message)) => Err(anyhow::anyhow!(message)),
    }
}

/// Place one marker and return every marker the entry now has.
pub fn add(
    paths: &LauncherPaths,
    key: &str,
    name: &str,
    dimension: &str,
    x: f64,
    z: f64,
) -> Result<Vec<ManualMarker>> {
    ensure!(
        !key.is_empty() && key.len() <= MAX_KEY,
        "This entry has no marker store"
    );
    let name = name.trim();
    ensure!(!name.is_empty(), "A marker needs a name");
    ensure!(
        name.chars().count() <= MAX_NAME,
        "A marker name is at most {MAX_NAME} characters"
    );
    ensure!(
        !dimension.is_empty()
            && dimension.len() <= MAX_DIMENSION
            && dimension
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-' | '.' | '/')),
        "That is not a dimension the map draws"
    );
    ensure!(x.is_finite() && z.is_finite(), "A marker needs a position");
    ensure!(
        x.abs() <= MAX_COORDINATE && z.abs() <= MAX_COORDINATE,
        "That position is outside any world"
    );
    let _guard = WRITES.lock().map_err(|_| anyhow::anyhow!("The marker list is busy"))?;
    let mut markers = editable(paths, key)?;
    ensure!(
        markers.len() < MAX_MARKERS,
        "This world already has {MAX_MARKERS} markers"
    );
    markers.push(ManualMarker {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.to_string(),
        dimension: dimension.to_string(),
        x,
        z,
    });
    store(paths, key, &markers)?;
    Ok(markers)
}

/// Remove one marker by its identifier and return the rest.
pub fn remove(paths: &LauncherPaths, key: &str, id: &str) -> Result<Vec<ManualMarker>> {
    ensure!(
        !key.is_empty() && key.len() <= MAX_KEY,
        "This entry has no marker store"
    );
    let _guard = WRITES.lock().map_err(|_| anyhow::anyhow!("The marker list is busy"))?;
    let mut markers = editable(paths, key)?;
    let before = markers.len();
    markers.retain(|marker| marker.id != id);
    ensure!(markers.len() != before, "That marker is no longer there");
    store(paths, key, &markers)?;
    Ok(markers)
}

fn store(paths: &LauncherPaths, key: &str, markers: &[ManualMarker]) -> Result<()> {
    let path = file(paths, key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("Creating the markers folder")?;
    }
    let text = serde_json::to_string_pretty(markers).context("Writing the markers")?;
    // Written beside the real file and renamed over it, so an interrupted save
    // cannot leave half a marker list behind.
    let staged = path.with_extension("json.part");
    std::fs::write(&staged, text).context("Writing the markers")?;
    // `rename` replaces an existing file on Unix but not on Windows, where it
    // fails with "already exists"; removing first keeps the staged write and
    // works on both.
    if std::fs::rename(&staged, &path).is_err() {
        let _ = std::fs::remove_file(&path);
        std::fs::rename(&staged, &path).context("Saving the markers")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> (tempfile::TempDir, LauncherPaths) {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        (temp, paths)
    }

    const KEY: &str = "world:p1:Harbour";

    #[test]
    fn a_marker_is_written_and_read_back() {
        let (_temp, paths) = root();
        let placed = add(&paths, KEY, "  Base  ", "region", 128.5, -96.25).unwrap();
        assert_eq!(placed.len(), 1);
        assert_eq!(placed[0].name, "Base");
        assert_eq!(placed[0].dimension, "region");
        assert_eq!((placed[0].x, placed[0].z), (128.5, -96.25));
        assert_eq!(placed[0].chunk(), (8, -7));

        let (loaded, warnings) = load(&paths, KEY);
        assert!(warnings.is_empty());
        assert_eq!(loaded, placed);
    }

    #[test]
    fn two_worlds_do_not_share_markers() {
        let (_temp, paths) = root();
        add(&paths, KEY, "Base", "region", 0.0, 0.0).unwrap();
        add(
            &paths,
            &key_for_world("p1", "Elsewhere"),
            "Port",
            "region",
            8.0,
            8.0,
        )
        .unwrap();
        assert_eq!(load(&paths, KEY).0.len(), 1);
        assert_eq!(
            load(&paths, &key_for_world("p1", "Elsewhere")).0[0].name,
            "Port"
        );
        // A backup's key is its own too, and is not a world's.
        let backup = key_for_backup(uuid::Uuid::new_v4());
        assert!(load(&paths, &backup).0.is_empty());
    }

    #[test]
    fn removing_a_marker_keeps_the_others() {
        let (_temp, paths) = root();
        let first = add(&paths, KEY, "One", "region", 0.0, 0.0).unwrap();
        let both = add(&paths, KEY, "Two", "region", 16.0, 0.0).unwrap();
        assert_eq!(both.len(), 2);
        let rest = remove(&paths, KEY, &first[0].id).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].name, "Two");
        // Removing it again is a message, not a silent success.
        assert!(remove(&paths, KEY, &first[0].id).is_err());
    }

    #[test]
    fn a_marker_needs_a_name_and_a_position_inside_a_world() {
        let (_temp, paths) = root();
        assert!(add(&paths, KEY, "   ", "region", 0.0, 0.0).is_err());
        assert!(add(&paths, KEY, &"x".repeat(MAX_NAME + 1), "region", 0.0, 0.0).is_err());
        assert!(add(&paths, KEY, "Far", "region", f64::INFINITY, 0.0).is_err());
        assert!(add(&paths, KEY, "Far", "region", MAX_COORDINATE + 1.0, 0.0).is_err());
        assert!(add(&paths, KEY, "Nowhere", "", 0.0, 0.0).is_err());
        assert!(add(&paths, KEY, "Nowhere", "region; drop table", 0.0, 0.0).is_err());
        assert!(load(&paths, KEY).0.is_empty());
    }

    #[test]
    fn a_broken_file_is_reported_and_never_replaced() {
        let (_temp, paths) = root();
        let path = file(&paths, KEY);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "not json").unwrap();
        // Reading says so, and an edit refuses to throw the file away.
        assert_eq!(load(&paths, KEY).1.len(), 1);
        assert!(add(&paths, KEY, "One", "region", 0.0, 0.0).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    }

    #[test]
    fn a_custom_dimension_path_is_a_valid_dimension() {
        let (_temp, paths) = root();
        let source = "dimensions/twilight/village/surface/region";
        let placed = add(&paths, KEY, "Port", source, 8.0, 8.0).unwrap();
        assert_eq!(placed[0].dimension, source);
    }

    #[test]
    fn an_unreadable_file_is_reported_and_creates_nothing() {
        let (_temp, paths) = root();
        let path = file(&paths, KEY);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "not json").unwrap();
        let (markers, warnings) = load(&paths, KEY);
        assert!(markers.is_empty());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn the_marker_list_is_bounded() {
        let (_temp, paths) = root();
        for index in 0..MAX_MARKERS {
            add(&paths, KEY, &format!("Point {index}"), "region", 0.0, 0.0).unwrap();
        }
        assert_eq!(load(&paths, KEY).0.len(), MAX_MARKERS);
        assert!(add(&paths, KEY, "One more", "region", 0.0, 0.0).is_err());
    }
}
