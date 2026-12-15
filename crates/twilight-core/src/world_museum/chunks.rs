//! Which chunks a world has generated, read from region headers only.
//!
//! A region file starts with a 4 KiB table of chunk locations. A zero entry
//! means that chunk was never written, and an entry whose sector pointer or
//! length is impossible never was either, so the table alone says where a world
//! has been without reading a single block. Each dimension is kept apart: the
//! overworld and the nether can both have `r.0.0.mca`.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};

use super::surface::{self, SurfaceWindow};
use serde::Serialize;
use zip::ZipArchive;

/// Chunks along one edge of a region, in the vanilla format.
const REGION_CHUNKS: i32 = 32;
/// The location table at the start of a region file.
const HEADER_BYTES: usize = 4096;
/// The largest map the museum will read. Every region costs one 4 KiB read, so
/// this bounds the work at 8 MiB whatever the world contains.
const MAX_MAPPED_REGIONS: usize = 2048;
/// How many region folders are looked at, `dimensions/<namespace>/<path>` included.
const MAX_DIMENSION_FOLDERS: usize = 32;
/// Longest list of unreadable file names put into one warning.
const MAX_NAMED_FILES: usize = 900;

/// One drawn square: a region and how many of its chunks were written.
#[derive(Debug, PartialEq, Serialize)]
pub struct RegionCell {
    /// Region coordinates, not chunk coordinates.
    pub x: i32,
    pub z: i32,
    /// Chunks with a usable location entry in this region.
    pub chunks: i32,
}

/// Where one dimension has generated chunks.
#[derive(Debug, PartialEq, Serialize)]
pub struct DimensionMap {
    /// The folder the regions came from, e.g. `region` or `DIM-1/region`.
    pub source: String,
    pub regions: Vec<RegionCell>,
    /// Every chunk counted in this dimension.
    pub chunks: i64,
    /// Bounds in chunk coordinates, so the museum can size its grid.
    pub min_chunk_x: i32,
    pub max_chunk_x: i32,
    pub min_chunk_z: i32,
    pub max_chunk_z: i32,
}

/// Every dimension a world has generated chunks in.
#[derive(Debug, PartialEq, Serialize)]
pub struct ChunkMap {
    /// Overworld first, then the rest as the folders were found.
    pub dimensions: Vec<DimensionMap>,
    pub chunks: i64,
    pub regions: i64,
    /// Coloured chunks from the world's own block data, when they could be read.
    pub surface: Option<SurfaceWindow>,
}

impl DimensionMap {
    fn new(source: String) -> Self {
        Self {
            source,
            regions: Vec::new(),
            chunks: 0,
            min_chunk_x: i32::MAX,
            max_chunk_x: i32::MIN,
            min_chunk_z: i32::MAX,
            max_chunk_z: i32::MIN,
        }
    }

    /// Count the usable chunks of one region and fold in its bounds.
    fn absorb(&mut self, region_x: i32, region_z: i32, header: &[u8]) {
        let mut chunks = 0;
        for index in usable_chunks(header) {
            chunks += 1;
            let index = i32::try_from(index).unwrap_or(0);
            let chunk_x = region_x
                .saturating_mul(REGION_CHUNKS)
                .saturating_add(index % REGION_CHUNKS);
            let chunk_z = region_z
                .saturating_mul(REGION_CHUNKS)
                .saturating_add(index / REGION_CHUNKS);
            self.min_chunk_x = self.min_chunk_x.min(chunk_x);
            self.max_chunk_x = self.max_chunk_x.max(chunk_x);
            self.min_chunk_z = self.min_chunk_z.min(chunk_z);
            self.max_chunk_z = self.max_chunk_z.max(chunk_z);
        }
        if chunks > 0 {
            self.chunks = self.chunks.saturating_add(i64::from(chunks));
            self.regions.push(RegionCell {
                x: region_x,
                z: region_z,
                chunks,
            });
        }
    }

    fn finish(mut self) -> Option<Self> {
        if self.regions.is_empty() {
            return None;
        }
        self.regions.sort_by(|a, b| a.z.cmp(&b.z).then_with(|| a.x.cmp(&b.x)));
        Some(self)
    }
}

/// Chunk indices whose location entry is possible: an offset inside the file
/// after the two header sectors, and a non-zero length.
fn usable_chunks(header: &[u8]) -> impl Iterator<Item = usize> + '_ {
    header.chunks_exact(4).enumerate().filter_map(|(index, entry)| {
        let sectors = entry[3];
        let offset = u32::from_be_bytes([0, entry[0], entry[1], entry[2]]);
        (sectors >= 1 && offset >= 2).then_some(index)
    })
}

/// The map for a world in a profile's save folder.
pub(super) fn world_chunks(dir: &Path) -> (Option<ChunkMap>, Vec<String>) {
    let warnings = Vec::new();
    let mut map = MapBuilder::new();
    for (source, folder) in dimension_folders(dir) {
        if let Err(error) = map.add_world_folder(&source, &folder) {
            return (None, vec![error]);
        }
    }
    let (built, mut warnings) = map.finish(warnings);
    let (surface, surface_warnings) = surface::sample(dir);
    warnings.extend(surface_warnings);
    (built.map(|mut built| {
        built.surface = surface;
        built
    }), warnings)
}

/// The map for a world stored in a backup ZIP.
pub(super) fn backup_chunks(archive: &mut ZipArchive<File>) -> (Option<ChunkMap>, Vec<String>) {
    let warnings = Vec::new();
    let mut map = MapBuilder::new();
    if let Err(error) = map.add_backup(archive) {
        return (None, vec![error]);
    }
    map.finish(warnings)
}

/// Folds region files from every source into one map, with the caps applied
/// while scanning rather than after.
struct MapBuilder {
    dimensions: Vec<DimensionMap>,
    unreadable: Vec<String>,
    scanned: usize,
}

impl MapBuilder {
    fn new() -> Self {
        Self {
            dimensions: Vec::new(),
            unreadable: Vec::new(),
            scanned: 0,
        }
    }

    fn dimension(&mut self, source: &str) -> &mut DimensionMap {
        if let Some(index) = self.dimensions.iter().position(|item| item.source == source) {
            return &mut self.dimensions[index];
        }
        self.dimensions.push(DimensionMap::new(source.to_string()));
        self.dimensions.last_mut().expect("just pushed")
    }

    fn count(&mut self) -> Result<(), String> {
        self.scanned += 1;
        if self.scanned > MAX_MAPPED_REGIONS {
            return Err(format!(
                "More than {MAX_MAPPED_REGIONS} regions, more than Twilight maps."
            ));
        }
        Ok(())
    }

    fn add_world_folder(&mut self, source: &str, folder: &Path) -> Result<(), String> {
        match folder.symlink_metadata() {
            Ok(meta) if meta.is_symlink() => {
                return Err(format!("{} is a link, so it is not read.", folder.display()))
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                return Err(format!("{} could not be read ({error}).", folder.display()));
            }
        }
        match folder.canonicalize() {
            Ok(resolved) if resolved == folder => {}
            Ok(_) => return Err(format!("{} is a link, so it is not read.", folder.display())),
            Err(error) => {
                return Err(format!("{} could not be read ({error}).", folder.display()));
            }
        }
        let entries = std::fs::read_dir(folder)
            .map_err(|error| format!("{} could not be listed ({error}).", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                format!("Part of {} could not be read ({error}).", folder.display())
            })?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some((region_x, region_z)) = region_coordinates(name) else {
                continue;
            };
            let path: PathBuf = entry.path();
            if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
                continue;
            }
            self.count()?;
            match read_header(&path) {
                Ok(header) => self.dimension(source).absorb(region_x, region_z, &header),
                Err(_) => self.unreadable.push(name.to_string()),
            }
        }
        Ok(())
    }

    fn add_backup(&mut self, archive: &mut ZipArchive<File>) -> Result<(), String> {
        let mut found: Vec<(String, i32, i32, usize)> = Vec::new();
        let mut seen: HashSet<(String, i32, i32)> = HashSet::new();
        for index in 0..archive.len() {
            let entry = archive
                .by_index(index)
                .map_err(|error| format!("Part of the backup could not be read ({error})."))?;
            let name = entry
                .name()
                .map_err(|error| format!("Part of the backup could not be read ({error})."))?
                .replace('\\', "/");
            let Some((source, file)) = name.rsplit_once('/') else {
                continue;
            };
            let source = source.to_string();
            if !source.ends_with("region") || source.matches('/').count() > 2 {
                continue;
            }
            let Some((region_x, region_z)) = region_coordinates(file) else {
                continue;
            };
            if !seen.insert((source.clone(), region_x, region_z)) {
                // A ZIP can list the same path twice; one square, one count.
                continue;
            }
            self.count()?;
            found.push((source, region_x, region_z, index));
        }
        for (source, region_x, region_z, index) in found {
            match read_zip_header(archive, index) {
                Ok(header) => self.dimension(&source).absorb(region_x, region_z, &header),
                Err(_) => self.unreadable.push(format!("{source}/r.{region_x}.{region_z}.mca")),
            }
        }
        Ok(())
    }

    fn finish(self, mut warnings: Vec<String>) -> (Option<ChunkMap>, Vec<String>) {
        if !self.unreadable.is_empty() {
            let mut listed = self.unreadable.join(", ");
            if listed.len() > MAX_NAMED_FILES {
                let cut = listed
                    .char_indices()
                    .take(MAX_NAMED_FILES)
                    .last()
                    .map(|(index, _)| index)
                    .unwrap_or(0);
                listed.truncate(cut);
                listed.push('…');
            }
            warnings.push(format!(
                "{} region files could not be read: {listed}.",
                self.unreadable.len()
            ));
        }
        let dimensions: Vec<DimensionMap> = self
            .dimensions
            .into_iter()
            .filter_map(DimensionMap::finish)
            .collect();
        if dimensions.is_empty() {
            return (None, warnings);
        }
        let chunks: i64 = dimensions.iter().map(|dimension| dimension.chunks).sum();
        let regions: i64 = dimensions
            .iter()
            .map(|dimension| dimension.regions.len() as i64)
            .sum();
        (
            Some(ChunkMap {
                dimensions,
                chunks,
                regions,
                surface: None,
            }),
            warnings,
        )
    }
}

/// `r.<x>.<z>.mca`, the name vanilla gives a region file.
pub(super) fn region_coordinates(name: &str) -> Option<(i32, i32)> {
    let rest = name.strip_prefix("r.")?.strip_suffix(".mca")?;
    let mut parts = rest.split('.');
    let x = parts.next()?.parse().ok()?;
    let z = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((x, z))
}

/// `region`, `DIM-1/region`, `DIM1/region`, and `dimensions/<namespace>/<path>/region`.
fn dimension_folders(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut folders = Vec::new();
    for source in ["region", "DIM-1/region", "DIM1/region"] {
        folders.push((source.to_string(), dir.join(source)));
    }
    let root = dir.join("dimensions");
    if let Ok(namespaces) = std::fs::read_dir(&root) {
        for namespace in namespaces.flatten() {
            let Ok(inner) = std::fs::read_dir(namespace.path()) else {
                continue;
            };
            for dimension in inner.flatten() {
                if folders.len() >= MAX_DIMENSION_FOLDERS {
                    return folders;
                }
                let source = format!(
                    "dimensions/{}/{}",
                    namespace.file_name().to_string_lossy(),
                    dimension.file_name().to_string_lossy()
                );
                folders.push((format!("{source}/region"), dimension.path().join("region")));
            }
        }
    }
    folders
}

fn read_header(path: &Path) -> Result<Vec<u8>> {
    let mut header = Vec::with_capacity(HEADER_BYTES);
    File::open(path)?
        .take(HEADER_BYTES as u64)
        .read_to_end(&mut header)?;
    ensure!(header.len() == HEADER_BYTES, "this is not a region file");
    Ok(header)
}

fn read_zip_header(archive: &mut ZipArchive<File>, index: usize) -> Result<Vec<u8>> {
    let mut entry = archive
        .by_index(index)
        .with_context(|| format!("entry {index} is missing from the backup"))?;
    ensure!(
        entry.size() >= HEADER_BYTES as u64,
        "this is not a region file"
    );
    let mut header = Vec::with_capacity(HEADER_BYTES);
    entry.by_ref().take(HEADER_BYTES as u64).read_to_end(&mut header)?;
    ensure!(header.len() == HEADER_BYTES, "this is not a region file");
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::LauncherPaths;

    /// A 4 KiB location table with the given chunk indices occupied by a valid
    /// one-sector chunk placed after the header.
    fn header(occupied: &[usize]) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_BYTES];
        for index in occupied {
            let offset = index * 4;
            bytes[offset] = 0;
            bytes[offset + 1] = 0;
            bytes[offset + 2] = 2; // sector 2: the first sector after the header
            bytes[offset + 3] = 1; // one sector long
        }
        bytes
    }

    fn write_region(paths: &LauncherPaths, world: &str, folder: &str, name: &str, bytes: &[u8]) {
        let dir = paths.saves_dir("p1").unwrap().join(world).join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), bytes).unwrap();
    }

    fn world_with(temp: &tempfile::TempDir) -> (LauncherPaths, PathBuf) {
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let world = paths.saves_dir("p1").unwrap().join("Harbour");
        std::fs::create_dir_all(&world).unwrap();
        (paths, world)
    }

    #[test]
    fn counts_the_usable_chunks_of_a_region() {
        let mut map = DimensionMap::new("region".to_string());
        map.absorb(0, 0, &header(&[0, 1, 32]));
        let map = map.finish().unwrap();
        assert_eq!(map.chunks, 3);
        assert_eq!(map.regions[0].chunks, 3);
        assert_eq!(map.min_chunk_x, 0);
        assert_eq!(map.max_chunk_x, 1);
        assert_eq!(map.min_chunk_z, 0);
        assert_eq!(map.max_chunk_z, 1);
    }

    #[test]
    fn impossible_location_entries_are_not_counted() {
        let mut header = vec![0u8; HEADER_BYTES];
        // Sector offset 1 is inside the header, so this entry cannot be a chunk.
        header[2] = 1;
        header[3] = 1;
        // A zero length is not a chunk either.
        header[6] = 2;
        header[7] = 0;
        let mut map = DimensionMap::new("region".to_string());
        map.absorb(0, 0, &header);
        assert!(map.finish().is_none());
    }

    #[test]
    fn an_empty_region_file_is_not_drawn() {
        let mut map = DimensionMap::new("region".to_string());
        map.absorb(4, -2, &header(&[]));
        assert!(map.finish().is_none());
    }

    #[test]
    fn reads_region_names_and_ignores_anything_else() {
        assert_eq!(region_coordinates("r.0.0.mca"), Some((0, 0)));
        assert_eq!(region_coordinates("r.-3.12.mca"), Some((-3, 12)));
        assert_eq!(region_coordinates("r.0.0.mca.bak"), None);
        assert_eq!(region_coordinates("region.mca"), None);
        assert_eq!(region_coordinates("r.0.mca"), None);
        assert_eq!(region_coordinates("r.0.0.0.mca"), None);
        assert_eq!(region_coordinates("r0.0.mca"), None);
        assert_eq!(region_coordinates("r...0.0.mca"), None);
    }

    #[test]
    fn keeps_each_dimension_apart() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        write_region(&paths, "Harbour", "region", "r.0.0.mca", &header(&[0, 33]));
        write_region(&paths, "Harbour", "DIM-1/region", "r.0.0.mca", &header(&[5]));
        std::fs::write(world.join("level.dat"), b"").unwrap();

        let (map, warnings) = world_chunks(&world);
        let map = map.unwrap();
        assert_eq!(map.dimensions.len(), 2);
        assert_eq!(map.dimensions[0].source, "region");
        assert_eq!(map.dimensions[1].source, "DIM-1/region");
        assert_eq!(map.dimensions[0].chunks, 2);
        assert_eq!(map.chunks, 3);
        assert_eq!(map.regions, 2);
        assert_eq!(map.dimensions[1].min_chunk_x, 5);
        assert!(warnings.is_empty());
    }

    #[test]
    fn maps_a_custom_dimension_folder() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        write_region(
            &paths,
            "Harbour",
            "dimensions/twilight/sky/region",
            "r.2.3.mca",
            &header(&[0]),
        );

        let (map, _) = world_chunks(&world);
        let map = map.unwrap();
        assert_eq!(map.dimensions[0].source, "dimensions/twilight/sky/region");
        assert_eq!(map.chunks, 1);
    }

    #[test]
    fn a_region_that_is_not_a_header_is_named() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        write_region(&paths, "Harbour", "region", "r.0.0.mca", b"short");
        write_region(&paths, "Harbour", "region", "r.1.0.mca", b"short too");
        write_region(&paths, "Harbour", "region", "r.2.0.mca", &header(&[0]));

        let (map, warnings) = world_chunks(&world);
        assert_eq!(map.unwrap().chunks, 1);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("r.0.0.mca"), "{warnings:?}");
        assert!(warnings[0].contains("r.1.0.mca"), "{warnings:?}");
    }

    #[test]
    fn a_world_without_regions_has_no_map() {
        let temp = tempfile::tempdir().unwrap();
        let (_paths, world) = world_with(&temp);
        let (map, warnings) = world_chunks(&world);
        assert!(map.is_none());
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_linked_region_folder_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("r.0.0.mca"), header(&[0])).unwrap();
        std::os::unix::fs::symlink(&outside, world.join("region")).unwrap();
        let _ = paths;

        let (map, warnings) = world_chunks(&world);
        assert!(map.is_none());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("link"), "{warnings:?}");
    }
}
