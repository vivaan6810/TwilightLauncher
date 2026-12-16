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

use super::surface::{self, Body, RegionImage, SurfaceWindow, WINDOW_REGIONS};
use super::tiles;
use crate::paths::LauncherPaths;
use serde::Serialize;
use zip::ZipArchive;

/// Chunks along one edge of a region, in the vanilla format.
const REGION_CHUNKS: i32 = 32;
/// The location table at the start of a region file.
const HEADER_BYTES: usize = 4096;
/// Largest single region image read out of a backup to colour it.
const MAX_REGION_BYTES: u64 = 16 * 1024 * 1024;
/// Largest total handed to one sampling pass of a backup.
const MAX_TILE_BYTES: u64 = 64 * 1024 * 1024;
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
    /// The dimension folder `surface` was sampled from. A world can hold regions
    /// in both the legacy and the modern overworld folder, and only one of them
    /// was sampled, so the map has to know which tab the colours belong to.
    pub surface_source: Option<String>,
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
pub(super) fn world_chunks(
    paths: &LauncherPaths,
    dir: &Path,
) -> (Option<ChunkMap>, Vec<String>) {
    let mut map = MapBuilder::new();
    for (source, folder) in dimension_folders(dir) {
        if let Err(error) = map.add_world_folder(&source, &folder) {
            return (None, vec![error]);
        }
    }
    let (built, mut warnings, captured) = map.finish(Vec::new());
    let Some(mut built) = built else {
        return (None, warnings);
    };
    let source = format!("world:{}", dir.display());
    let fingerprint = fingerprints(&captured);
    match tiles::load(paths, &source, &fingerprint) {
        Some(entry) => {
            warnings.extend(entry.warnings);
            built.surface = Some(entry.window);
        }
        None => {
            let images: Vec<RegionImage> = captured
                .iter()
                .filter_map(|item| match &item.at {
                    Where::File(path) => Some(RegionImage {
                        x: item.x,
                        z: item.z,
                        header: item.header.clone(),
                        body: Body::File(path),
                    }),
                    Where::Zip(_) => None,
                })
                .collect();
            let (window, sampling) = surface::sample_regions(&images);
            if fingerprints(&captured) != fingerprint {
                // The game wrote a region while it was being sampled, so the
                // header and the bytes no longer describe one file state.
                warnings.push(
                    "The world changed while its chunks were read, so the coloured surface was left out. Open it again to retry.".to_string(),
                );
                warnings.extend(sampling);
            } else {
                if let Some(window) = &window {
                    tiles::store(paths, &source, &fingerprint, window, &sampling);
                }
                warnings.extend(sampling);
                built.surface = window;
            }
        }
    }
    (Some(built), warnings)
}

/// The map for a world stored in a backup ZIP, coloured from the same archive.
pub(super) fn backup_chunks(
    paths: &LauncherPaths,
    archive_path: &Path,
    archive: &mut ZipArchive<File>,
) -> (Option<ChunkMap>, Vec<String>) {
    let mut map = MapBuilder::new();
    if let Err(error) = map.add_backup(archive) {
        return (None, vec![error]);
    }
    let (built, mut warnings, captured) = map.finish(Vec::new());
    let Some(mut built) = built else {
        return (None, warnings);
    };
    // A backup ZIP never changes in place, so its own length, timestamp and
    // nanosecond precision are enough to know the cached window still describes it.
    let source = format!("backup:{}", archive_path.display());
    let fingerprint = vec![fingerprint(archive_path)];
    if let Some(entry) = tiles::load(paths, &source, &fingerprint) {
        warnings.extend(entry.warnings);
        built.surface = Some(entry.window);
        return (Some(built), warnings);
    }
    let mut owned: Vec<(i32, i32, Vec<u8>, Vec<u8>)> = Vec::new();
    let mut surface_warnings: Vec<String> = Vec::new();
    let mut too_large: Vec<String> = Vec::new();
    let mut unreadable: Vec<String> = Vec::new();
    let mut budget = MAX_TILE_BYTES;
    for item in &captured {
        let index = match &item.at {
            Where::Zip(index) => *index,
            Where::File(_) => continue,
        };
        let name = format!("r.{}.{}.mca", item.x, item.z);
        match read_zip_region(archive, index, budget) {
            Ok(bytes) => {
                budget = budget.saturating_sub(bytes.len() as u64);
                owned.push((item.x, item.z, bytes, item.header.clone()));
            }
            Err(RegionError::TooLarge) => too_large.push(name),
            Err(RegionError::Unreadable) => unreadable.push(name),
        }
    }
    if !too_large.is_empty() {
        surface_warnings.push(format!(
            "{} regions in this backup are too large to colour ({}), so the surface window covers less of it.",
            too_large.len(),
            name_list(&too_large)
        ));
    }
    if !unreadable.is_empty() {
        surface_warnings.push(format!(
            "{} regions in this backup could not be read ({}), so the surface window has gaps.",
            unreadable.len(),
            name_list(&unreadable)
        ));
    }
    let images: Vec<RegionImage> = owned
        .iter()
        .map(|(x, z, bytes, header)| RegionImage {
            x: *x,
            z: *z,
            header: header.clone(),
            body: Body::Bytes(bytes),
        })
        .collect();
    warnings.extend(surface_warnings.iter().cloned());
    if images.is_empty() {
        return (Some(built), warnings);
    }
    let (window, sampling) = surface::sample_regions(&images);
    if let Some(window) = &window {
        let cached: Vec<String> = surface_warnings.iter().chain(sampling.iter()).cloned().collect();
        tiles::store(paths, &source, &fingerprint, window, &cached);
    }
    warnings.extend(sampling);
    built.surface = window;
    (Some(built), warnings)
}

/// A region header kept from the counting pass, so the surface window is sampled
/// from the same snapshot of the world the counts describe.
struct Captured {
    source: String,
    x: i32,
    z: i32,
    at: Where,
    header: Vec<u8>,
}

/// Where the overworld's regions live, newest layout first. Modern worlds moved
/// the overworld under `dimensions/minecraft/overworld`, where the old `region`
/// folder used to be enough.
const OVERWORLD_SOURCES: [&str; 2] = ["region", "dimensions/minecraft/overworld/region"];

/// Where a captured region's bytes still live.
enum Where {
    File(PathBuf),
    Zip(usize),
}

/// Name, length and modification time of one file the window depends on.
fn fingerprint(path: &Path) -> (String, u64, u64) {
    let name = path.to_string_lossy().into_owned();
    match std::fs::metadata(path) {
        Ok(meta) => (
            name,
            meta.len(),
            // Nanoseconds, because a region rewritten inside the same second
            // keeps its length and would otherwise look unchanged.
            meta.modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|since| u64::try_from(since.as_nanos()).unwrap_or(u64::MAX))
                .unwrap_or(0),
        ),
        Err(_) => (name, 0, 0),
    }
}

/// Fingerprints of every region file a window was sampled from.
fn fingerprints(captured: &[Captured]) -> Vec<tiles::Part> {
    captured
        .iter()
        .filter_map(|item| match &item.at {
            Where::File(path) => Some(fingerprint(path)),
            Where::Zip(_) => None,
        })
        .collect()
}

/// A few names out of a list, for a warning that stays readable.
fn name_list(names: &[String]) -> String {
    const SHOWN: usize = 6;
    let mut listed = names.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if names.len() > SHOWN {
        listed.push_str(", …");
    }
    listed
}

/// Why one region of a backup was left out of a sampling pass.
enum RegionError {
    /// Larger than this pass will hold in memory.
    TooLarge,
    /// Present but not readable as a region file.
    Unreadable,
}

/// Read one region entry out of a backup, within the caps of the pass.
fn read_zip_region(
    archive: &mut ZipArchive<File>,
    index: usize,
    budget: u64,
) -> std::result::Result<Vec<u8>, RegionError> {
    let mut entry = archive.by_index(index).map_err(|_| RegionError::Unreadable)?;
    let size = entry.size();
    if size < HEADER_BYTES as u64 {
        return Err(RegionError::Unreadable);
    }
    if size > MAX_REGION_BYTES || size > budget {
        return Err(RegionError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(size as usize);
    if entry.by_ref().take(size).read_to_end(&mut bytes).is_err() {
        return Err(RegionError::Unreadable);
    }
    if bytes.len() < HEADER_BYTES {
        return Err(RegionError::Unreadable);
    }
    Ok(bytes)
}

/// Folds region files from every source into one map, with the caps applied
/// while scanning rather than after.
struct MapBuilder {
    dimensions: Vec<DimensionMap>,
    unreadable: Vec<String>,
    scanned: usize,
    capture: Vec<Captured>,
}

impl MapBuilder {
    fn new() -> Self {
        Self {
            dimensions: Vec::new(),
            unreadable: Vec::new(),
            scanned: 0,
            capture: Vec::new(),
        }
    }

    /// Keep a region header for surface sampling. Every dimension is kept, capped
    /// per dimension, and the overworld is chosen once the scan is complete.
    fn keep(&mut self, source: &str, x: i32, z: i32, at: Where, header: &[u8]) {
        self.capture.push(Captured {
            source: source.to_string(),
            x,
            z,
            at,
            header: header.to_vec(),
        });
        let mut same: Vec<usize> = (0..self.capture.len())
            .filter(|index| self.capture[*index].source == source)
            .collect();
        if same.len() > WINDOW_REGIONS {
            same.sort_by_key(|index| {
                let item = &self.capture[*index];
                (i64::from(item.x).abs() + i64::from(item.z).abs(), item.x, item.z)
            });
            self.capture.remove(same[WINDOW_REGIONS]);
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
                Ok(header) => {
                    self.dimension(source).absorb(region_x, region_z, &header);
                    self.keep(source, region_x, region_z, Where::File(path), &header);
                }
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
            if !is_region_source(&source) {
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
                Ok(header) => {
                    self.dimension(&source).absorb(region_x, region_z, &header);
                    self.keep(&source, region_x, region_z, Where::Zip(index), &header);
                }
                Err(_) => self.unreadable.push(format!("{source}/r.{region_x}.{region_z}.mca")),
            }
        }
        Ok(())
    }

    fn finish(
        self,
        mut warnings: Vec<String>,
    ) -> (Option<ChunkMap>, Vec<String>, Vec<Captured>) {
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
            return (None, warnings, Vec::new());
        }
        let chunks: i64 = dimensions.iter().map(|dimension| dimension.chunks).sum();
        let regions: i64 = dimensions
            .iter()
            .map(|dimension| dimension.regions.len() as i64)
            .sum();
        // A folder that records no chunk is no reason to ignore one that does, so
        // the overworld is the present source with the most usable chunks; ties go
        // to the older layout, which is listed first.
        let mut overworld: Option<&str> = None;
        let mut best = 0usize;
        for name in OVERWORLD_SOURCES {
            if !self.capture.iter().any(|item| item.source == name) {
                continue;
            }
            let usable: usize = self
                .capture
                .iter()
                .filter(|item| item.source == name)
                .map(|item| usable_chunks(&item.header).count())
                .sum();
            if overworld.is_none() || usable > best {
                overworld = Some(name);
                best = usable;
            }
        }
        let surface_source = overworld.map(str::to_string);
        let mut capture: Vec<Captured> = match overworld {
            Some(source) => self
                .capture
                .into_iter()
                .filter(|item| item.source == source)
                .collect(),
            None => Vec::new(),
        };
        // Nearest to the origin first, so a budget spent over a backup colours
        // the middle of the world before its outskirts.
        capture.sort_by_key(|item| {
            (i64::from(item.x).abs() + i64::from(item.z).abs(), item.x, item.z)
        });
        capture.truncate(WINDOW_REGIONS);
        (
            Some(ChunkMap {
                dimensions,
                chunks,
                regions,
                surface: None,
                surface_source,
            }),
            warnings,
            capture,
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
/// A region folder a world actually uses: the three vanilla folders, or a
/// namespaced dimension under `dimensions/`. Anything else that happens to end
/// in `region` is not one.
fn is_region_source(source: &str) -> bool {
    if matches!(source, "region" | "DIM-1/region" | "DIM1/region") {
        return true;
    }
    let Some(rest) = source.strip_prefix("dimensions/") else {
        return false;
    };
    let Some(path) = rest.strip_suffix("/region") else {
        return false;
    };
    !path.is_empty() && path.split('/').all(|part| !part.is_empty())
}

fn dimension_folders(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut folders = Vec::new();
    // The canonical folders come first, so a world with many custom dimensions
    // cannot push its overworld past the cap before it is even looked at.
    for source in [
        "region",
        "DIM-1/region",
        "DIM1/region",
        "dimensions/minecraft/overworld/region",
        "dimensions/minecraft/the_nether/region",
        "dimensions/minecraft/the_end/region",
    ] {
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
                    "dimensions/{}/{}/region",
                    namespace.file_name().to_string_lossy(),
                    dimension.file_name().to_string_lossy()
                );
                // The canonical folders are already listed, so a namespace scan
                // must not add the same folder a second time.
                if folders.iter().any(|(known, _)| *known == source) {
                    continue;
                }
                folders.push((source, dimension.path().join("region")));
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

        let (map, warnings) = world_chunks(&paths, &world);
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

        let (map, _) = world_chunks(&paths, &world);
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

        let (map, warnings) = world_chunks(&paths, &world);
        assert_eq!(map.unwrap().chunks, 1);
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("r.0.0.mca"), "{warnings:?}");
        assert!(warnings[0].contains("r.1.0.mca"), "{warnings:?}");
    }

    #[test]
    fn a_world_without_regions_has_no_map() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        let (map, warnings) = world_chunks(&paths, &world);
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

        let (map, warnings) = world_chunks(&paths, &world);
        assert!(map.is_none());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("link"), "{warnings:?}");
    }

    #[test]
    fn colours_the_surface_of_a_save_folder() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        write_region(
            &paths,
            "Harbour",
            "region",
            "r.0.0.mca",
            &surface::test_region_file(),
        );

        let (map, warnings) = world_chunks(&paths, &world);
        let surface = map.unwrap().surface.expect("the world colours its chunk");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(surface.sampled, 1);
        assert_eq!(surface.cells[0].color, "#747478");
    }

    #[test]
    fn only_real_region_folders_count() {
        for source in [
            "region",
            "DIM-1/region",
            "DIM1/region",
            "dimensions/minecraft/overworld/region",
            "dimensions/mypack/village/surface/region",
        ] {
            assert!(is_region_source(source), "{source}");
        }
        for source in ["data/region", "regionx/region", "dimensions/region", "dimensions//region"] {
            assert!(!is_region_source(source), "{source}");
        }
    }

    #[test]
    fn an_empty_legacy_overworld_does_not_hide_the_modern_one() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        // A legacy region folder with nothing recorded in it …
        write_region(&paths, "Harbour", "region", "r.0.0.mca", &vec![0u8; 4096]);
        // … must not stand in for the modern overworld that does have chunks.
        write_region(
            &paths,
            "Harbour",
            "dimensions/minecraft/overworld/region",
            "r.0.0.mca",
            &surface::test_region_file(),
        );

        let (map, _) = world_chunks(&paths, &world);
        assert_eq!(map.unwrap().surface.expect("coloured").sampled, 1);
    }

    #[test]
    fn colours_the_modern_overworld_layout() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        // Newer worlds keep the overworld under dimensions/minecraft/overworld.
        write_region(
            &paths,
            "Harbour",
            "dimensions/minecraft/overworld/region",
            "r.0.0.mca",
            &surface::test_region_file(),
        );

        let (map, warnings) = world_chunks(&paths, &world);
        let map = map.unwrap();
        assert_eq!(map.dimensions[0].source, "dimensions/minecraft/overworld/region");
        let surface = map.surface.expect("the modern overworld is coloured");
        assert_eq!(surface.sampled, 1);
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_nether_only_world_is_not_coloured_as_a_surface() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        write_region(&paths, "Harbour", "DIM-1/region", "r.0.0.mca", &surface::test_region_file());

        let (map, _) = world_chunks(&paths, &world);
        assert!(map.unwrap().surface.is_none());
    }

    #[test]
    fn a_window_is_reused_from_the_cache() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        // A header claiming a chunk the file does not contain: sampling this
        // region can only ever produce no window, never a colour.
        let mut header = vec![0u8; 4096];
        header[2] = 2;
        header[3] = 1;
        write_region(&paths, "Harbour", "region", "r.0.0.mca", &header);
        assert!(world_chunks(&paths, &world).0.unwrap().surface.is_none());

        let path = world.join("region").join("r.0.0.mca");
        let forged = SurfaceWindow {
            cells: vec![surface::SurfaceCell {
                x: 0,
                z: 0,
                color: "#123456".to_string(),
            }],
            sampled: 1,
            available: 1,
            regions: 1,
            min_chunk_x: 0,
            max_chunk_x: 0,
            min_chunk_z: 0,
            max_chunk_z: 0,
        };
        tiles::store(
            &paths,
            &format!("world:{}", world.display()),
            &[fingerprint(&path)],
            &forged,
            &["a cached gap".to_string()],
        );

        let (map, warnings) = world_chunks(&paths, &world);
        let surface = map.unwrap().surface.expect("served from the cache");
        assert_eq!(surface.cells[0].color, "#123456");
        assert!(warnings.iter().any(|line| line == "a cached gap"));
    }

    #[test]
    fn colours_the_surface_of_a_backup() {
        let temp = tempfile::tempdir().unwrap();
        let (paths, world) = world_with(&temp);
        write_region(
            &paths,
            "Harbour",
            "region",
            "r.0.0.mca",
            &surface::test_region_file(),
        );
        let save = crate::snapshots::save(&paths, "p1", "Played", "Harbour").unwrap();
        let zip = paths
            .root_path()
            .join("world-saves")
            .join(format!("{}.zip", save.id));
        let mut archive = ZipArchive::new(File::open(&zip).unwrap()).unwrap();

        let (map, warnings) = backup_chunks(&paths, &zip, &mut archive);
        let surface = map.unwrap().surface.expect("the backup colours its chunk");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(surface.sampled, 1);
        assert_eq!(surface.cells[0].color, "#747478");
    }
}
