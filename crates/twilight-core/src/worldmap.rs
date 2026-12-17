//! Read-only, block-resolution terrain. All coordinates are in blocks unless labelled tiles.
use crate::paths::LauncherPaths;
use conic_worldmap::{RenderOptions, RenderRequest, WorldError, WorldMap};
use serde::{Deserialize, Serialize};
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::SystemTime,
};

const GONE: &str = "That world is no longer there. Pick another from Worlds.";
const EMPTY: &str = "This world has no generated terrain yet — play it once before mapping it.";
const ACCESS: &str = "Twilight cannot read this world folder. Check its permissions.";
const OVERWORLD: &str = "minecraft:overworld";
pub const TILE: i32 = 512;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub water: bool,
    pub shading: bool,
    pub altitude_shading: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            water: true,
            shading: true,
            altitude_shading: true,
        }
    }
}
#[derive(Serialize, Clone)]
pub struct Info {
    pub name: String,
    pub version: Option<String>,
    pub data_version: i32,
    pub supported: bool,
    pub color_version: String,
    pub spawn: (i32, i32),
    pub dimensions: Vec<String>,
    pub dimension: String,
}
#[derive(Serialize)]
pub struct Column {
    pub y: Option<i32>,
    pub biome: Option<String>,
    pub block: Option<String>,
    pub water_depth: u16,
}
pub struct Handle {
    map: WorldMap,
    region: PathBuf,
    stamp: Option<SystemTime>,
    // Only reuse Conic's decoded chunks while their region files are unchanged.
    sources: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, (SystemTime, u64)>>>,
    pub info: Info,
}

fn io(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => GONE,
        ErrorKind::PermissionDenied => ACCESS,
        _ => "Could not read the world files.",
    }
    .into()
}
fn explain(e: WorldError) -> String {
    match e {
        WorldError::Io(e) => io(e),
        WorldError::Unsupported(_) => "This world does not have that dimension.".into(),
        WorldError::Nbt(_) | WorldError::Region(_) => {
            "The saved Minecraft data is incomplete or damaged.".into()
        }
        WorldError::Color(_) => "The terrain colours could not be loaded.".into(),
        WorldError::InvalidArgument(_) => "Could not draw this part of the map.".into(),
    }
}
fn check(path: &Path) -> Result<(), String> {
    if path.canonicalize().map_err(io)? != path {
        return Err("Linked map files are unsupported.".into());
    }
    Ok(())
}
pub fn folder(paths: &LauncherPaths, id: &str, world: &str) -> Result<PathBuf, String> {
    if world.is_empty() || world.contains(['/', '\\', ':', '\0']) || matches!(world, "." | "..") {
        return Err(GONE.into());
    }
    let home = paths.real_profile_dir(id).map_err(|_| GONE)?;
    let root = paths.instances_dir().canonicalize().map_err(io)?;
    if home != root.join(id) {
        return Err(ACCESS.into());
    }
    let rel = Path::new("saves").join(world);
    let dir = paths
        .resolve_inside_profile_path(id, &rel)
        .map_err(|_| ACCESS)?;
    if dir != home.join(rel) || !dir.is_dir() {
        return Err(GONE.into());
    }
    check(&dir)?;
    check(&dir.join("level.dat"))?;
    Ok(dir)
}

fn regions(dir: &Path, dim: &str) -> Result<PathBuf, String> {
    let legacy = dir.join("region");
    if legacy.is_dir() {
        if dim != OVERWORLD {
            return Err("This world only has an Overworld.".into());
        }
        check(&legacy)?;
        return Ok(legacy);
    }
    let (namespace, name) = dim.split_once(':').ok_or(EMPTY)?;
    let valid = |s: &str| {
        !s.is_empty()
            && !matches!(s, "." | "..")
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
    };
    if !valid(namespace) || !valid(name) {
        return Err("Invalid dimension.".into());
    }
    let path = dir
        .join("dimensions")
        .join(namespace)
        .join(name)
        .join("region");
    if !path.is_dir() {
        return Err(EMPTY.into());
    }
    check(&path)?;
    Ok(path)
}

impl Handle {
    pub fn open(dir: PathBuf, dim: &str) -> Result<Self, String> {
        let region = regions(&dir, dim)?;
        let mut generated = false;
        for entry in std::fs::read_dir(&region).map_err(io)? {
            let entry = entry.map_err(io)?;
            if entry.path().extension().is_some_and(|s| s == "mca")
                && entry.file_type().map_err(io)?.is_file()
            {
                generated = true;
                break;
            }
        }
        if !generated {
            return Err(EMPTY.into());
        }
        let stamp = std::fs::metadata(dir.join("level.dat"))
            .map_err(io)?
            .modified()
            .ok();
        let map = WorldMap::open_dimension(&dir, dim).map_err(explain)?;
        let level = map.level();
        let dimensions = map
            .available_dimensions()
            .into_iter()
            .filter(|id| regions(&dir, id).is_ok())
            .collect();
        let info = Info {
            name: level.level_name.clone().unwrap_or_default(),
            version: level.version_name.clone(),
            data_version: level.data_version,
            supported: conic_worldmap::supports_data_version(level.data_version),
            color_version: map.color_mapping_version().into(),
            spawn: map.spawn(),
            dimensions,
            dimension: dim.into(),
        };
        Ok(Self {
            map,
            region,
            info,
            stamp,
            sources: std::sync::Mutex::new(Some(Default::default())),
        })
    }
    pub fn fresh(&self, dir: &Path, dim: &str) -> bool {
        self.map.world_dir() == dir
            && self.sources.lock().is_ok_and(|files| {
                files.as_ref().is_some_and(|entries| {
                    entries.iter().all(|(path, (time, len))| {
                        path.symlink_metadata().is_ok_and(|m| {
                            m.is_file() && m.len() == *len && m.modified().ok() == Some(*time)
                        })
                    })
                })
            })
            && self.info.dimension == dim
            && self.stamp.is_some()
            && self.stamp
                == std::fs::metadata(dir.join("level.dat"))
                    .and_then(|m| m.modified())
                    .ok()
    }
    fn validate(&self, tx: i32, tz: i32) -> Result<(), String> {
        if tx.unsigned_abs() > 60000 || tz.unsigned_abs() > 60000 {
            return Err("Outside Minecraft’s coordinate range.".into());
        }
        check(&self.region)?;
        let path = self.region.join(format!("r.{tx}.{tz}.mca"));
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => {
                check(&path)?;
                let mut sources = self.sources.lock().map_err(|_| ACCESS)?;
                if let Some(files) = sources.as_mut() {
                    if let Ok(time) = metadata.modified() {
                        files.entry(path).or_insert((time, metadata.len()));
                    } else {
                        *sources = None;
                    }
                }
                if sources.as_ref().is_some_and(|files| files.len() > 64) {
                    *sources = None
                }
                Ok(())
            }
            Ok(_) => Err(ACCESS.into()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(e)),
        }
    }
    pub fn tile(
        &self,
        x: i32,
        z: i32,
        size: u32,
        opts: Options,
    ) -> Result<(Vec<u8>, Vec<String>), String> {
        if size != TILE as u32 {
            return Err("Map tiles must be 512 blocks square.".into());
        }
        self.validate(x, z)?;
        let request = RenderRequest::new(x * TILE + TILE / 2, z * TILE + TILE / 2, size, size);
        let result = self
            .map
            .render(
                &request,
                &RenderOptions {
                    water: opts.water,
                    shading: opts.shading,
                    altitude_shading: opts.altitude_shading,
                    columns: false,
                },
            )
            .map_err(explain)?;
        Ok((result.pixels, result.unknown_blocks))
    }
    pub fn column(&self, x: i32, z: i32) -> Result<Option<Column>, String> {
        self.validate(x.div_euclid(TILE), z.div_euclid(TILE))?;
        Ok(self.map.column(x, z).map(|c| Column {
            y: c.surface_y,
            biome: c.biome,
            block: c.block.map(|s| s.name),
            water_depth: c.water_depth,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    fn fixture() -> (tempfile::TempDir, LauncherPaths, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().canonicalize().unwrap()).unwrap();
        let dir = paths.profile_dir("test").unwrap().join("saves/Oak 湖");
        std::fs::create_dir_all(dir.join("region")).unwrap();
        for file in ["level.dat", "region/r.0.0.mca"] {
            std::fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../tests/fixtures/world-1.21")
                    .join(file),
                dir.join(file),
            )
            .unwrap();
        }
        (temp, paths, dir)
    }
    fn digest(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        walkdir::WalkDir::new(dir)
            .sort_by_file_name()
            .into_iter()
            .map(|e| {
                let p = e.unwrap().into_path();
                let hash = if p.is_file() {
                    Sha256::digest(std::fs::read(&p).unwrap()).to_vec()
                } else {
                    vec![]
                };
                (p, hash)
            })
            .collect()
    }
    #[test]
    fn full_resolution_and_read_only() {
        fn thread_safe<T: Send + Sync>() {}
        thread_safe::<Handle>();
        let (_temp, paths, dir) = fixture();
        let before = digest(&dir);
        let map = Handle::open(folder(&paths, "test", "Oak 湖").unwrap(), OVERWORLD).unwrap();
        assert_eq!(map.info.spawn, (8, 8));
        assert_eq!(map.info.dimensions, [OVERWORLD]);
        assert_eq!(map.info.name, "Oak Hollow");
        let (pixels, unknown) = map.tile(0, 0, 512, Options::default()).unwrap();
        assert!(unknown.is_empty());
        assert_eq!(pixels.len(), 512 * 512 * 4);
        assert_eq!(pixels.chunks_exact(4).filter(|p| p[3] > 0).count(), 4 * 256);
        assert_eq!(pixels[3], 255);
        assert_eq!(pixels[32 * 4 + 3], 0);
        assert_eq!(pixels.last(), Some(&255));
        assert_eq!(
            map.column(8, 8).unwrap().unwrap().block.as_deref(),
            Some("minecraft:grass_block")
        );
        assert_eq!(pixels, map.tile(0, 0, 512, Options::default()).unwrap().0);
        assert_eq!(before, digest(&dir));
    }
    #[test]
    fn bounds_and_paths() {
        let (_temp, paths, dir) = fixture();
        for name in ["absent", "..", "../outside", "X:\\Windows", "a/b"] {
            assert!(folder(&paths, "test", name).is_err())
        }
        let map = Handle::open(dir, OVERWORLD).unwrap();
        for size in [0, 65, 4096] {
            assert!(map.tile(0, 0, size, Options::default()).is_err())
        }
        assert!(map.tile(i32::MAX, 0, 512, Options::default()).is_err());
        for version in [169, 3700, 5136] {
            assert!(conic_worldmap::supports_data_version(version))
        }
        for version in [0, 168, 5137] {
            assert!(!conic_worldmap::supports_data_version(version))
        }
    }
    #[test]
    fn changed_region_invalidates_cached_map() {
        let (_temp, _, dir) = fixture();
        let map = Handle::open(dir.clone(), OVERWORLD).unwrap();
        map.column(8, 8).unwrap();
        assert!(map.fresh(&dir, OVERWORLD));
        std::fs::write(dir.join("region/r.0.0.mca"), b"changed").unwrap();
        assert!(!map.fresh(&dir, OVERWORLD));
    }

    #[test]
    fn modern_dimensions_and_legacy_restrictions() {
        let (_temp, _, dir) = fixture();
        assert!(Handle::open(dir.clone(), "minecraft:the_nether").is_err());
        let dims = dir.join("dimensions");
        for name in ["minecraft/overworld", "custom/luna"] {
            let dest = dims.join(name).join("region");
            std::fs::create_dir_all(&dest).unwrap();
            std::fs::copy(dir.join("region/r.0.0.mca"), dest.join("r.0.0.mca")).unwrap();
        }
        std::fs::rename(dir.join("region"), dir.join("old")).unwrap();
        let map = Handle::open(dir.clone(), "custom:luna").unwrap();
        assert_eq!(map.info.dimensions, ["custom:luna", OVERWORLD]);
        assert!(Handle::open(dir, "../evil:dim").is_err());
    }
    #[cfg(unix)]
    #[test]
    fn linked_region_file_is_refused() {
        let (_temp, _, dir) = fixture();
        let map = Handle::open(dir.clone(), OVERWORLD).unwrap();
        std::os::unix::fs::symlink(dir.join("level.dat"), dir.join("region/r.-1.0.mca")).unwrap();
        assert!(map.column(-1, 0).is_err());
        assert!(map.tile(-1, 0, 512, Options::default()).is_err());
    }
    #[test]
    fn reader_has_no_write_operations() {
        let reader = include_str!("worldmap.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap();
        for op in [
            "create_dir_all",
            "File::create",
            "OpenOptions",
            "remove_file",
            "remove_dir_all",
            "rename",
        ] {
            assert!(!reader.contains(op))
        }
    }
}
