//! Read-only, block-resolution terrain. All coordinates are in blocks unless labelled tiles.
use crate::paths::LauncherPaths;
use conic_worldmap::{RenderOptions, RenderRequest, WorldError, WorldMap};
use serde::{Deserialize, Serialize};
use std::{
    io::ErrorKind,
    path::{Component, Path, PathBuf},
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
    _view: Option<tempfile::TempDir>,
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
    // same_path, not ==: canonicalize returns the on-disk case (and a verbatim
    // prefix on Windows), so a plain comparison can reject the real folder.
    if !crate::paths::same_path(&path.canonicalize().map_err(io)?, path) {
        return Err("Linked map files are unsupported.".into());
    }
    Ok(())
}
pub fn folder(paths: &LauncherPaths, id: &str, world: &str) -> Result<PathBuf, String> {
    if !matches!(Path::new(world).components().next(),Some(Component::Normal(name)) if name == world)
        || world.contains('\0')
        || (cfg!(windows) && world.contains(':'))
    {
        return Err(GONE.into());
    }
    let dir = crate::snapshots::world_path(paths, id, world).map_err(|e| e.to_string())?;
    check(&dir)?;
    Ok(dir)
}

fn regions(dir: &Path, dim: &str) -> Result<PathBuf, String> {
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
    let named = dir
        .join("dimensions")
        .join(namespace)
        .join(name)
        .join("region");
    let path = if named.is_dir() {
        named
    } else {
        match dim {
            OVERWORLD => dir.join("region"),
            "minecraft:the_nether" => dir.join("DIM-1/region"),
            "minecraft:the_end" => dir.join("DIM1/region"),
            _ => return Err(EMPTY.into()),
        }
    };
    if !path.is_dir() {
        return Err(EMPTY.into());
    }
    check(&path)?;
    Ok(path)
}

impl Handle {
    pub fn open(dir: PathBuf, dim: &str) -> Result<Self, String> {
        check(&dir.join("level.dat"))?;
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
        // Conic forces the Overworld when a root region folder exists. Project only
        // the selected region into a temporary view. No terrain is copied or edited.
        let root = dir.join("region");
        let needs_view =
            region != root && (root.is_dir() || !region.starts_with(dir.join("dimensions")));
        let (map, view) = if needs_view {
            let temp = tempfile::tempdir().map_err(io)?;
            std::fs::copy(dir.join("level.dat"), temp.path().join("level.dat")).map_err(io)?;
            let link = temp.path().join("region");
            #[cfg(unix)]
            std::os::unix::fs::symlink(&region, &link).map_err(io)?;
            #[cfg(windows)]
            junction::create(&region, &link).map_err(io)?;
            (WorldMap::open(temp.path()).map_err(explain)?, Some(temp))
        } else {
            (WorldMap::open_dimension(&dir, dim).map_err(explain)?, None)
        };
        let level = map.level();
        let mut dimensions = vec![
            OVERWORLD.to_owned(),
            "minecraft:the_nether".into(),
            "minecraft:the_end".into(),
        ];
        let dims = dir.join("dimensions");
        if dims.is_dir() {
            check(&dims)?;
            for ns in std::fs::read_dir(&dims).map_err(io)?.flatten() {
                if !ns.file_type().is_ok_and(|f| f.is_dir()) {
                    continue;
                }
                for folder in std::fs::read_dir(ns.path()).into_iter().flatten().flatten() {
                    dimensions.push(format!(
                        "{}:{}",
                        ns.file_name().to_string_lossy(),
                        folder.file_name().to_string_lossy()
                    ));
                }
            }
        }
        dimensions.retain(|id| regions(&dir, id).is_ok());
        dimensions.sort();
        dimensions.dedup();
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
            _view: view,
        })
    }
    fn validate(&self, tx: i32, tz: i32) -> Result<(), String> {
        if tx.unsigned_abs() > 60000 || tz.unsigned_abs() > 60000 {
            return Err("Outside Minecraft’s coordinate range.".into());
        }
        check(&self.region)?;
        let path = self.region.join(format!("r.{tx}.{tz}.mca"));
        match path.symlink_metadata() {
            Ok(metadata) if metadata.is_file() => check(&path),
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
        cancelled: impl Fn() -> bool,
    ) -> Result<(Vec<u8>, Vec<String>), String> {
        if size != TILE as u32 {
            return Err("Map tiles must be 512 blocks square.".into());
        }
        self.validate(x, z)?;
        let options = RenderOptions {
            water: opts.water,
            shading: opts.shading,
            altitude_shading: opts.altitude_shading,
            columns: false,
        };
        let mut pixels = Vec::with_capacity((TILE * TILE * 4) as usize);
        let mut unknown = std::collections::BTreeSet::new();
        // Conic is synchronous. Check cancellation after each chunk row. The
        // extra pixel either side preserves the slope gradient across strips.
        const ROW: i32 = 16;
        for row in (0..TILE).step_by(ROW as usize) {
            if cancelled() {
                return Err("Rendering cancelled.".into());
            }
            let start = (row - 1).max(0);
            let height = (row + ROW + 1).min(TILE) - start;
            let req = RenderRequest::new(
                x * TILE + TILE / 2,
                z * TILE + start + height / 2,
                size,
                height as u32,
            );
            let result = self.map.render(&req, &options).map_err(explain)?;
            let offset = ((row - start) * TILE * 4) as usize;
            pixels.extend_from_slice(&result.pixels[offset..offset + (ROW * TILE * 4) as usize]);
            unknown.extend(result.unknown_blocks);
        }
        Ok((pixels, unknown.into_iter().collect()))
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
        let (pixels, unknown) = map.tile(0, 0, 512, Options::default(), || false).unwrap();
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
        assert_eq!(
            pixels,
            map.map
                .render(
                    &RenderRequest::new(256, 256, 512, 512),
                    &RenderOptions {
                        water: true,
                        shading: true,
                        altitude_shading: true,
                        columns: false
                    }
                )
                .unwrap()
                .pixels
        );
        assert_eq!(before, digest(&dir));
    }
    #[test]
    fn horizon_map_reads_the_listed_world_and_nested_dimensions() {
        let (_temp, paths, original) = fixture();
        let home = paths.profile_dir("test").unwrap();
        let saves = home.join("instances/horizon/saves");
        std::fs::create_dir_all(&saves).unwrap();
        let dir = saves.join("Oak 湖");
        std::fs::rename(original, &dir).unwrap();
        let dims = dir.join("dimensions/minecraft");
        std::fs::create_dir_all(dims.join("overworld")).unwrap();
        std::fs::rename(dir.join("region"), dims.join("overworld/region")).unwrap();
        std::fs::create_dir_all(dims.join("the_nether/region")).unwrap();
        std::fs::copy(
            dims.join("overworld/region/r.0.0.mca"),
            dims.join("the_nether/region/r.1.0.mca"),
        )
        .unwrap();
        let before = digest(&dir);
        let worlds = crate::snapshots::worlds(&paths, "test").unwrap();
        assert_eq!(worlds.len(), 1);
        let listed = serde_json::to_value(&worlds[0]).unwrap();
        let name = listed["name"].as_str().unwrap();
        assert_eq!(name, "Oak 湖");
        let selected = folder(&paths, "test", name).unwrap();
        assert_eq!(selected, dir);
        let map = Handle::open(selected.clone(), OVERWORLD).unwrap();
        let (pixels, _) = map.tile(0, 0, 512, Options::default(), || false).unwrap();
        assert_eq!(pixels[3], 255);
        let nether = Handle::open(selected, "minecraft:the_nether").unwrap();
        assert!(nether.column(520, 8).unwrap().is_some());
        assert!(nether.column(8, 8).unwrap().is_none());
        assert_eq!(before, digest(&dir));
    }
    #[cfg(unix)]
    #[test]
    fn linked_saves_report_the_path_error() {
        let (_temp, paths, dir) = fixture();
        let saves = dir.parent().unwrap();
        let real = saves.with_file_name("real");
        std::fs::rename(saves, &real).unwrap();
        std::os::unix::fs::symlink(real, saves).unwrap();
        assert_eq!(
            folder(&paths, "test", "Oak 湖").unwrap_err(),
            "Linked saves folders are unsupported"
        );
    }
    #[test]
    fn bounds_and_paths() {
        let (_temp, paths, dir) = fixture();
        for name in ["absent", "..", "../outside", "X:\\Windows", "a/b"] {
            assert!(folder(&paths, "test", name).is_err())
        }
        let map = Handle::open(dir, OVERWORLD).unwrap();
        for size in [0, 65, 4096] {
            assert!(map.tile(0, 0, size, Options::default(), || false).is_err())
        }
        assert!(map
            .tile(i32::MAX, 0, 512, Options::default(), || false)
            .is_err());
        for version in [169, 3700, 5136] {
            assert!(conic_worldmap::supports_data_version(version))
        }
        for version in [0, 168, 5137] {
            assert!(!conic_worldmap::supports_data_version(version))
        }
    }
    #[test]
    fn reopened_world_reads_changed_and_new_regions() {
        let (_temp, _, dir) = fixture();
        let map = Handle::open(dir.clone(), OVERWORLD).unwrap();
        assert!(map.column(8, 8).unwrap().is_some());
        assert!(map.column(520, 8).unwrap().is_none());
        let original = dir.join("region/r.0.0.mca");
        let time = original.metadata().unwrap().modified().unwrap();
        std::fs::copy(&original, dir.join("region/r.1.0.mca")).unwrap();
        std::fs::write(
            &original,
            vec![0u8; original.metadata().unwrap().len() as usize],
        )
        .unwrap();
        std::fs::File::options()
            .write(true)
            .open(original)
            .unwrap()
            .set_modified(time)
            .unwrap();
        let reopened = Handle::open(dir, OVERWORLD).unwrap();
        assert!(reopened.column(8, 8).unwrap().is_none());
        assert!(reopened.column(520, 8).unwrap().is_some());
    }
    #[test]
    fn cancelled_tile_stops_before_next_strip() {
        let (_temp, _, dir) = fixture();
        let map = Handle::open(dir, OVERWORLD).unwrap();
        let checks = std::cell::Cell::new(0);
        let result = map.tile(0, 0, 512, Options::default(), || {
            checks.set(checks.get() + 1);
            checks.get() == 2
        });
        assert_eq!(result.unwrap_err(), "Rendering cancelled.");
        assert_eq!(checks.get(), 2);
    }
    #[test]
    fn recoverable_folder_can_be_revealed() {
        let (_temp, paths, dir) = fixture();
        std::fs::rename(dir.join("level.dat"), dir.join("level.dat_old")).unwrap();
        assert_eq!(folder(&paths, "test", "Oak 湖").unwrap(), dir);
        assert!(Handle::open(dir, OVERWORLD).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn colon_is_valid_on_unix() {
        let (_temp, paths, dir) = fixture();
        let renamed = dir.with_file_name("Oak:Lake");
        std::fs::rename(dir, &renamed).unwrap();
        Handle::open(folder(&paths, "test", "Oak:Lake").unwrap(), OVERWORLD).unwrap();
    }
    #[test]
    fn legacy_dimension_folders_are_selectable() {
        let (_temp, _, dir) = fixture();
        for (name, id) in [
            ("DIM-1", "minecraft:the_nether"),
            ("DIM1", "minecraft:the_end"),
        ] {
            let target = dir.join(name).join("region");
            std::fs::create_dir_all(&target).unwrap();
            std::fs::copy(dir.join("region/r.0.0.mca"), target.join("r.1.0.mca")).unwrap();
            let map = Handle::open(dir.clone(), id).unwrap();
            assert!(map.info.dimensions.iter().any(|dim| dim == id));
            assert!(map.column(520, 8).unwrap().is_some());
        }
    }
    #[test]
    fn mixed_dimensions_read_the_selected_region() {
        let (_temp, _, dir) = fixture();
        assert!(Handle::open(dir.clone(), "minecraft:the_nether").is_err());
        let dims = dir.join("dimensions");
        for name in ["minecraft/overworld", "custom/luna"] {
            let dest = dims.join(name).join("region");
            std::fs::create_dir_all(&dest).unwrap();
            std::fs::copy(dir.join("region/r.0.0.mca"), dest.join("r.0.0.mca")).unwrap();
        }
        std::fs::rename(
            dims.join("custom/luna/region/r.0.0.mca"),
            dims.join("custom/luna/region/r.1.0.mca"),
        )
        .unwrap();
        let before = digest(&dir);
        let mixed = Handle::open(dir.clone(), "custom:luna").unwrap();
        assert_eq!(mixed.info.dimensions, ["custom:luna", OVERWORLD]);
        assert!(mixed.column(8, 8).unwrap().is_none());
        assert!(mixed.column(520, 8).unwrap().is_some());
        drop(mixed);
        assert_eq!(before, digest(&dir));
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
        assert!(map.tile(-1, 0, 512, Options::default(), || false).is_err());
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
