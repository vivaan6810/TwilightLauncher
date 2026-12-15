//! Which chunks a world has generated, read from region headers only.
//!
//! A region file starts with a 4 KiB table of chunk locations. A zero entry
//! means that chunk was never written, so the table alone says where a world has
//! been without reading a single block. The museum draws one square per region
//! and says how many chunks each one holds; block colours come later.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use zip::ZipArchive;

/// Chunks along one edge of a region, in the vanilla format.
const REGION_CHUNKS: i32 = 32;
/// The location table at the start of a region file.
const HEADER_BYTES: usize = 4096;
/// The largest map the museum will read. Every region costs one 4 KiB read, so
/// this bounds the work at 8 MiB whatever the world contains.
const MAX_MAPPED_REGIONS: usize = 2048;
/// How many unreadable regions are named before the rest are only counted.
const MAX_REGION_WARNINGS: usize = 3;

/// One drawn square: a region and how many of its chunks were written.
#[derive(Debug, PartialEq, Serialize)]
pub struct RegionCell {
    /// Region coordinates, not chunk coordinates.
    pub x: i32,
    pub z: i32,
    /// Chunks with a location entry in this region.
    pub chunks: i32,
}

/// Where a world has generated chunks, in region squares.
#[derive(Debug, PartialEq, Serialize)]
pub struct ChunkMap {
    pub regions: Vec<RegionCell>,
    /// Every chunk counted, added up.
    pub chunks: i64,
    /// Bounds in chunk coordinates, so the museum can size its grid.
    pub min_chunk_x: i32,
    pub max_chunk_x: i32,
    pub min_chunk_z: i32,
    pub max_chunk_z: i32,
}

impl ChunkMap {
    fn new() -> Self {
        Self {
            regions: Vec::new(),
            chunks: 0,
            min_chunk_x: i32::MAX,
            max_chunk_x: i32::MIN,
            min_chunk_z: i32::MAX,
            max_chunk_z: i32::MIN,
        }
    }

    /// Count the occupied chunks of one region and fold in its bounds.
    fn absorb(&mut self, region_x: i32, region_z: i32, header: &[u8]) {
        let mut chunks = 0;
        for (index, entry) in header.chunks_exact(4).enumerate() {
            if entry.iter().all(|byte| *byte == 0) {
                continue;
            }
            chunks += 1;
            let index = index_as_i32(index);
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

fn index_as_i32(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(0)
}

/// The map for a world in a profile's save folder.
pub(super) fn world_chunks(dir: &Path) -> (Option<ChunkMap>, Vec<String>) {
    let folder = dir.join("region");
    let mut warnings = Vec::new();
    match folder.symlink_metadata() {
        Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
        _ => return (None, Vec::new()),
    }
    match folder.canonicalize() {
        Ok(resolved) if resolved == folder => {}
        Ok(_) => return (None, Vec::new()),
        Err(_) => return (None, Vec::new()),
    }
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) => {
            return (
                None,
                vec![format!("The region folder could not be listed ({error}).")],
            )
        }
    };
    let mut named: Vec<(i32, i32, std::path::PathBuf)> = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                warnings.push(format!("Part of the region folder could not be read ({error})."));
                continue;
            }
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some((region_x, region_z)) = region_coordinates(name) else {
            continue;
        };
        let path = entry.path();
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        named.push((region_x, region_z, path));
    }
    if named.len() > MAX_MAPPED_REGIONS {
        return (
            None,
            vec![format!(
                "This world has more than {MAX_MAPPED_REGIONS} regions, more than Twilight maps."
            )],
        );
    }
    let mut map = ChunkMap::new();
    let mut unreadable = 0usize;
    for (region_x, region_z, path) in named {
        match read_header(&path) {
            Ok(header) => map.absorb(region_x, region_z, &header),
            Err(error) => {
                unreadable += 1;
                if unreadable <= MAX_REGION_WARNINGS {
                    warnings.push(format!(
                        "{} could not be read ({error:#}).",
                        path.file_name().and_then(|name| name.to_str()).unwrap_or("A region file")
                    ));
                }
            }
        }
    }
    if unreadable > MAX_REGION_WARNINGS {
        warnings.push(format!(
            "{unreadable} region files could not be read, so the map is incomplete."
        ));
    }
    (map.finish(), warnings)
}

/// The map for a world stored in a backup ZIP.
pub(super) fn backup_chunks(archive: &mut ZipArchive<File>) -> (Option<ChunkMap>, Vec<String>) {
    let mut named: Vec<(i32, i32, String)> = Vec::new();
    let mut warnings = Vec::new();
    for index in 0..archive.len() {
        let entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(error) => {
                warnings.push(format!("Part of the backup could not be read ({error})."));
                continue;
            }
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        let name = name.replace('\\', "/");
        let Some(rest) = name.strip_prefix("region/") else {
            continue;
        };
        let Some((region_x, region_z)) = region_coordinates(rest) else {
            continue;
        };
        named.push((region_x, region_z, name));
    }
    if named.len() > MAX_MAPPED_REGIONS {
        return (
            None,
            vec![format!(
                "This backup has more than {MAX_MAPPED_REGIONS} regions, more than Twilight maps."
            )],
        );
    }
    let mut map = ChunkMap::new();
    let mut unreadable = 0usize;
    for (region_x, region_z, name) in named {
        match read_zip_header(archive, &name) {
            Ok(header) => map.absorb(region_x, region_z, &header),
            Err(error) => {
                unreadable += 1;
                if unreadable <= MAX_REGION_WARNINGS {
                    warnings.push(format!("{name} could not be read ({error:#})."));
                }
            }
        }
    }
    if unreadable > MAX_REGION_WARNINGS {
        warnings.push(format!(
            "{unreadable} region files could not be read, so the map is incomplete."
        ));
    }
    (map.finish(), warnings)
}

/// `r.<x>.<z>.mca`, the name vanilla gives a region file.
fn region_coordinates(name: &str) -> Option<(i32, i32)> {
    let rest = name.strip_prefix('r')?.strip_suffix(".mca")?;
    let mut parts = rest.trim_start_matches('.').split('.');
    let x = parts.next()?.parse().ok()?;
    let z = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((x, z))
}

fn read_header(path: &Path) -> Result<Vec<u8>> {
    let mut header = Vec::with_capacity(HEADER_BYTES);
    File::open(path)?
        .take(HEADER_BYTES as u64)
        .read_to_end(&mut header)?;
    ensure!(header.len() == HEADER_BYTES, "this is not a region file");
    Ok(header)
}

fn read_zip_header(archive: &mut ZipArchive<File>, name: &str) -> Result<Vec<u8>> {
    let mut entry = archive
        .by_name(name)
        .with_context(|| format!("{name} is missing from the backup"))?;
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

    /// A 4 KiB location table with the given chunk indices occupied.
    fn header(occupied: &[usize]) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_BYTES];
        for index in occupied {
            let offset = index * 4;
            bytes[offset + 2] = 1; // one sector, at sector 1
        }
        bytes
    }

    fn write_region(paths: &LauncherPaths, world: &str, name: &str, bytes: &[u8]) {
        let folder = paths.saves_dir("p1").unwrap().join(world).join("region");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), bytes).unwrap();
    }

    #[test]
    fn counts_the_occupied_chunks_of_a_region() {
        let mut map = ChunkMap::new();
        map.absorb(0, 0, &header(&[0, 1, 32]));
        let map = map.finish().unwrap();
        assert_eq!(map.chunks, 3);
        assert_eq!(map.regions.len(), 1);
        assert_eq!(map.regions[0].chunks, 3);
        assert_eq!(map.min_chunk_x, 0);
        assert_eq!(map.max_chunk_x, 1);
        assert_eq!(map.min_chunk_z, 0);
        assert_eq!(map.max_chunk_z, 1);
    }

    #[test]
    fn an_empty_region_file_is_not_drawn() {
        let mut map = ChunkMap::new();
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
    }

    #[test]
    fn maps_the_regions_of_a_world() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        write_region(&paths, "Harbour", "r.0.0.mca", &header(&[0, 33]));
        write_region(&paths, "Harbour", "r.-1.0.mca", &header(&[5]));

        let (map, warnings) = world_chunks(&paths.saves_dir("p1").unwrap().join("Harbour"));
        let map = map.unwrap();
        assert_eq!(map.chunks, 3);
        assert_eq!(map.regions.len(), 2);
        assert_eq!(map.min_chunk_x, -32 + 5);
        assert_eq!(map.max_chunk_z, 1);
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_region_that_is_not_a_header_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        write_region(&paths, "Harbour", "r.0.0.mca", b"short");
        write_region(&paths, "Harbour", "r.1.0.mca", &header(&[0]));

        let (map, warnings) = world_chunks(&paths.saves_dir("p1").unwrap().join("Harbour"));
        assert_eq!(map.unwrap().chunks, 1);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_world_without_regions_has_no_map() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let world = paths.saves_dir("p1").unwrap().join("Harbour");
        std::fs::create_dir_all(&world).unwrap();
        let (map, warnings) = world_chunks(&world);
        assert!(map.is_none());
        assert!(warnings.is_empty());
    }
}
