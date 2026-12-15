//! Surface colours sampled from a world's own block data.
//!
//! A chunk stores paletted block states, so the topmost non-air block of every
//! column can be found without any block-entity or entity data. Reading every
//! chunk of every region would take as long as the game itself, so this samples
//! a bounded window around the world's first region and says exactly how much it
//! looked at. Colours are Twilight's own: the palette is presentation, not data.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Result};
use flate2::read::{GzDecoder, ZlibDecoder};
use serde::Serialize;

use super::chunks::region_coordinates;
use super::nbt_tree::{self, Nbt};

/// One region file sector, the unit every chunk offset is counted in.
const SECTOR: u64 = 4096;
/// The location table at the start of a region file.
const HEADER_BYTES: usize = 4096;
/// How many regions the window covers, nearest to the world's first region.
const WINDOW_REGIONS: usize = 9;
/// How many chunks are sampled per region.
const SAMPLE_PER_REGION: usize = 32;
/// Largest chunk payload accepted before and after inflating.
const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024;
/// Sections are 16 blocks tall; more than this is not a world.
const MAX_SECTIONS: usize = 64;
/// Palette entries per section.
const MAX_PALETTE: usize = 4096;

/// One sampled chunk and the colour of its surface.
#[derive(Debug, PartialEq, Serialize)]
pub struct SurfaceCell {
    /// Chunk coordinates.
    pub x: i32,
    pub z: i32,
    /// `#rrggbb`, from the topmost block of every column.
    pub color: String,
}

/// A bounded window of coloured chunks.
#[derive(Debug, PartialEq, Serialize)]
pub struct SurfaceWindow {
    pub cells: Vec<SurfaceCell>,
    /// Chunks whose blocks were read.
    pub sampled: i64,
    /// Chunks present in the sampled regions, so the museum can say how much of
    /// the window it coloured.
    pub available: i64,
    /// Regions the window covers.
    pub regions: i64,
    pub min_chunk_x: i32,
    pub max_chunk_x: i32,
    pub min_chunk_z: i32,
    pub max_chunk_z: i32,
}

/// Colour the surface of the chunks near the world's first region.
pub(super) fn sample(dir: &Path) -> (Option<SurfaceWindow>, Vec<String>) {
    let folder = dir.join("region");
    match folder.symlink_metadata() {
        Ok(meta) if meta.is_dir() && !meta.is_symlink() => {}
        _ => return (None, Vec::new()),
    }
    match folder.canonicalize() {
        Ok(resolved) if resolved == folder => {}
        _ => return (None, Vec::new()),
    }
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(_) => return (None, Vec::new()),
    };
    let mut regions: Vec<(i32, i32, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some((x, z)) = region_coordinates(name) else {
            continue;
        };
        let path = entry.path();
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        regions.push((x, z, path));
    }
    if regions.is_empty() {
        return (None, Vec::new());
    }
    // The window is the regions nearest to the first one by name order, which is
    // where a world usually started and stays the same between opens.
    regions.sort_by_key(|(x, z, _)| (x.abs().saturating_add(z.abs()), *x, *z));
    regions.truncate(WINDOW_REGIONS);

    let mut warnings = Vec::new();
    let mut cells = Vec::new();
    let mut available = 0i64;
    let mut skipped = 0usize;
    for (region_x, region_z, path) in &regions {
        let header = match read_header(path) {
            Ok(header) => header,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let present: Vec<usize> = (0..1024).filter(|index| is_recorded(&header, *index)).collect();
        available += present.len() as i64;
        for index in present.into_iter().take(SAMPLE_PER_REGION) {
            let chunk_x = region_x * 32 + (index as i32 % 32);
            let chunk_z = region_z * 32 + (index as i32 / 32);
            match read_chunk(path, &header, index).and_then(|bytes| spread(&bytes)) {
                Ok(color) => cells.push(SurfaceCell { x: chunk_x, z: chunk_z, color }),
                Err(_) => skipped += 1,
            }
        }
    }
    // No coloured chunk at all means no surface window, and then a warning about
    // gaps in it would describe something the museum does not show.
    if cells.is_empty() {
        return (None, Vec::new());
    }
    if skipped > 0 {
        warnings.push(format!(
            "{skipped} chunks could not be coloured, so the surface window has gaps."
        ));
    }
    let min_chunk_x = cells.iter().map(|cell| cell.x).min().unwrap_or(0);
    let max_chunk_x = cells.iter().map(|cell| cell.x).max().unwrap_or(0);
    let min_chunk_z = cells.iter().map(|cell| cell.z).min().unwrap_or(0);
    let max_chunk_z = cells.iter().map(|cell| cell.z).max().unwrap_or(0);
    cells.sort_by(|a, b| a.z.cmp(&b.z).then_with(|| a.x.cmp(&b.x)));
    (
        Some(SurfaceWindow {
            sampled: cells.len() as i64,
            available,
            regions: regions.len() as i64,
            cells,
            min_chunk_x,
            max_chunk_x,
            min_chunk_z,
            max_chunk_z,
        }),
        warnings,
    )
}

fn read_header(path: &Path) -> Result<Vec<u8>> {
    let mut header = Vec::with_capacity(HEADER_BYTES);
    File::open(path)?
        .take(HEADER_BYTES as u64)
        .read_to_end(&mut header)?;
    ensure!(header.len() == HEADER_BYTES, "this is not a region file");
    Ok(header)
}

fn is_recorded(header: &[u8], index: usize) -> bool {
    let entry = &header[index * 4..index * 4 + 4];
    entry[3] >= 1 && u32::from_be_bytes([0, entry[0], entry[1], entry[2]]) >= 2
}

/// Inflate one chunk out of a region file.
fn read_chunk(path: &Path, header: &[u8], index: usize) -> Result<Vec<u8>> {
    let entry = &header[index * 4..index * 4 + 4];
    let sectors = u64::from(entry[3]);
    let offset = u64::from(u32::from_be_bytes([0, entry[0], entry[1], entry[2]])) * SECTOR;
    ensure!(sectors >= 1 && offset >= 2 * SECTOR, "the chunk is not recorded");
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut head = [0u8; 5];
    file.read_exact(&mut head)?;
    let length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
    ensure!(
        length >= 1 && length <= sectors * SECTOR,
        "the chunk length is impossible"
    );
    let mut compressed = Vec::new();
    file.by_ref()
        .take(length - 1)
        .read_to_end(&mut compressed)?;
    ensure!(
        compressed.len() as u64 == length - 1,
        "the chunk ended early"
    );
    let mut raw = Vec::new();
    match head[4] {
        1 => {
            GzDecoder::new(&compressed[..])
                .take(MAX_CHUNK_BYTES as u64)
                .read_to_end(&mut raw)?;
        }
        2 => {
            ZlibDecoder::new(&compressed[..])
                .take(MAX_CHUNK_BYTES as u64)
                .read_to_end(&mut raw)?;
        }
        3 => raw = compressed,
        other => bail!("the chunk uses compression {other}, which Twilight does not read"),
    }
    ensure!(!raw.is_empty(), "the chunk is empty");
    Ok(raw)
}

/// Average colour of the chunk's surface, shaded a little by its height.
fn spread(bytes: &[u8]) -> Result<String> {
    colour_of_chunk(&nbt_tree::parse(bytes)?)
}

fn colour_of_chunk(chunk: &Nbt) -> Result<String> {
    let sections = sections(chunk);
    ensure!(!sections.is_empty(), "the chunk stores no block sections");
    let mut columns: Vec<Option<(String, i32)>> = vec![None; 256];
    for section in sections.iter().rev() {
        for z in 0..16usize {
            for x in 0..16usize {
                let column = z * 16 + x;
                if columns[column].is_some() {
                    continue;
                }
                let Some(name) = block_at(section, x, z) else {
                    continue;
                };
                if is_air(name) {
                    continue;
                }
                columns[column] = Some((name.to_string(), section.y.saturating_mul(16)));
            }
        }
    }
    let mut red = 0u32;
    let mut green = 0u32;
    let mut blue = 0u32;
    let mut counted = 0u32;
    let mut height = 0i64;
    for (name, y) in columns.iter().flatten() {
        let (r, g, b) = colour_of(name);
        red += u32::from(r);
        green += u32::from(g);
        blue += u32::from(b);
        height += i64::from(*y);
        counted += 1;
    }
    ensure!(counted > 0, "the chunk surface is only air");
    let shade = shade_for(height as f64 / f64::from(counted));
    let mix = |sum: u32| {
        let average = f64::from(sum) / f64::from(counted) * shade;
        average.clamp(0.0, 255.0).round() as u8
    };
    Ok(format!("#{:02x}{:02x}{:02x}", mix(red), mix(green), mix(blue)))
}

/// A little lighter high up, a little darker deep down.
fn shade_for(height: f64) -> f64 {
    (0.8 + height / 400.0).clamp(0.8, 1.2)
}

struct Section {
    y: i32,
    palette: Vec<String>,
    data: Vec<i64>,
}

fn sections(chunk: &Nbt) -> Vec<Section> {
    let mut out = Vec::new();
    let Some(list) = chunk.get("sections").and_then(Nbt::as_list) else {
        return out;
    };
    for value in list.iter().take(MAX_SECTIONS) {
        let Some(blocks) = value.get("block_states") else {
            continue;
        };
        let Some(palette) = blocks.get("palette").and_then(Nbt::as_list) else {
            continue;
        };
        let names: Vec<String> = palette
            .iter()
            .filter_map(|entry| entry.get("Name").and_then(Nbt::as_str).map(str::to_string))
            .take(MAX_PALETTE)
            .collect();
        if names.is_empty() {
            continue;
        }
        let data = blocks
            .get("data")
            .and_then(Nbt::as_longs)
            .map(<[i64]>::to_vec)
            .unwrap_or_default();
        let y = value
            .get("Y")
            .and_then(Nbt::as_byte)
            .map(i32::from)
            .unwrap_or(0);
        out.push(Section {
            y,
            palette: names,
            data,
        });
    }
    out.sort_by_key(|section| section.y);
    out
}

/// The topmost block of a column inside one section.
fn block_at(section: &Section, x: usize, z: usize) -> Option<&str> {
    // A one-entry palette means the whole section is that block, with no data.
    if section.palette.len() == 1 {
        return section.palette.first().map(String::as_str);
    }
    let bits = bits_for(section.palette.len());
    let per_long = 64 / bits;
    let mask = (1u64 << bits) - 1;
    for local_y in (0..16usize).rev() {
        let index = (local_y * 16 + z) * 16 + x;
        let Some(long) = section.data.get(index / per_long) else {
            return None;
        };
        let shift = (index % per_long) * bits;
        let value = usize::try_from(((*long as u64) >> shift) & mask).ok()?;
        if let Some(name) = section.palette.get(value) {
            if !is_air(name) {
                return Some(name);
            }
        }
    }
    None
}

fn bits_for(len: usize) -> usize {
    let mut bits = 4;
    while (1usize << bits) < len && bits < 32 {
        bits += 1;
    }
    bits
}

fn is_air(name: &str) -> bool {
    matches!(name, "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
}

/// Twilight's own surface palette: what the block is, not what the game calls it.
fn colour_of(name: &str) -> (u8, u8, u8) {
    let key = name.strip_prefix("minecraft:").unwrap_or(name);
    match key {
        "stone" | "andesite" | "diorite" | "granite" | "tuff" => (139, 139, 143),
        "deepslate" | "cobbled_deepslate" | "bedrock" => (74, 74, 79),
        "dirt" | "coarse_dirt" | "rooted_dirt" | "podzol" => (134, 96, 67),
        "grass_block" | "mycelium" | "moss_block" => (106, 156, 58),
        "sand" | "sandstone" | "red_sand" | "red_sandstone" => (219, 203, 139),
        "gravel" => (138, 133, 128),
        "water" => (58, 110, 165),
        "ice" | "packed_ice" | "blue_ice" | "frosted_ice" => (168, 207, 224),
        "snow" | "snow_block" | "powder_snow" => (242, 247, 247),
        "lava" | "magma_block" => (224, 106, 27),
        "clay" => (160, 166, 179),
        "netherrack" => (114, 47, 47),
        "soul_sand" | "soul_soil" => (85, 66, 55),
        "obsidian" | "crying_obsidian" => (21, 18, 30),
        "cobblestone" | "mossy_cobblestone" => (122, 122, 122),
        "farmland" => (96, 64, 40),
        "mushroom_stem" => (200, 194, 180),
        "terracotta" => (160, 106, 74),
        "sculk" | "sculk_catalyst" => (30, 42, 48),
        "prismarine" | "prismarine_bricks" => (99, 171, 158),
        _ => {
            if key.contains("leaves") {
                (74, 122, 42)
            } else if key.contains("_log") || key.contains("_wood") || key == "log" {
                (107, 74, 42)
            } else if key.contains("terracotta") {
                (160, 106, 74)
            } else if key.contains("concrete") {
                (150, 150, 150)
            } else if key.contains("wool") {
                (200, 200, 200)
            } else if key.contains("ore") {
                (120, 120, 120)
            } else if key.contains("water") {
                (58, 110, 165)
            } else if key.contains("lava") {
                (224, 106, 27)
            } else {
                // Unknown blocks are drawn neutral, not guessed at.
                (128, 128, 128)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(y: i8, blocks: &[&str]) -> Nbt {
        let palette = blocks
            .iter()
            .map(|name| {
                Nbt::Compound(vec![("Name".to_string(), Nbt::String((*name).to_string()))])
            })
            .collect();
        Nbt::Compound(vec![
            ("Y".to_string(), Nbt::Byte(y)),
            (
                "block_states".to_string(),
                Nbt::Compound(vec![
                    ("palette".to_string(), Nbt::List(palette)),
                    ("data".to_string(), Nbt::LongArray(Vec::new())),
                ]),
            ),
        ])
    }

    fn chunk(layers: Vec<Nbt>) -> Nbt {
        Nbt::Compound(vec![("sections".to_string(), Nbt::List(layers))])
    }

    #[test]
    fn colours_a_chunk_from_its_top_block() {
        let colour = colour_of_chunk(&chunk(vec![section(0, &["minecraft:stone"])])).unwrap();
        // Stone at y=0, shaded down for being at the bottom of the world.
        assert_eq!(colour, "#6f6f72");
    }

    #[test]
    fn the_highest_section_wins() {
        let colour = colour_of_chunk(&chunk(vec![
            section(0, &["minecraft:stone"]),
            section(4, &["minecraft:grass_block"]),
        ]))
        .unwrap();
        assert!(colour.starts_with('#'));
        assert_ne!(colour, "#6f6f72");
    }

    #[test]
    fn a_chunk_of_air_is_not_coloured() {
        assert!(colour_of_chunk(&chunk(vec![section(0, &["minecraft:air"])])).is_err());
    }

    #[test]
    fn a_chunk_without_sections_is_an_error() {
        assert!(colour_of_chunk(&Nbt::Compound(Vec::new())).is_err());
    }

    #[test]
    fn packing_widths_follow_the_palette() {
        assert_eq!(bits_for(1), 4);
        assert_eq!(bits_for(16), 4);
        assert_eq!(bits_for(17), 5);
        assert_eq!(bits_for(4096), 12);
    }

    #[test]
    fn unknown_blocks_are_neutral_and_named_ones_are_not() {
        assert_eq!(colour_of("minecraft:twilight_block"), (128, 128, 128));
        assert_eq!(colour_of("minecraft:oak_leaves"), (74, 122, 42));
        assert_eq!(colour_of("minecraft:water"), (58, 110, 165));
    }

    /// A chunk payload with one section of stone at y = 0, as NBT bytes.
    fn chunk_payload() -> Vec<u8> {
        fn string(out: &mut Vec<u8>, value: &str) {
            out.extend_from_slice(&(value.len() as i16).to_be_bytes());
            out.extend_from_slice(value.as_bytes());
        }
        fn named(out: &mut Vec<u8>, tag: u8, name: &str) {
            out.push(tag);
            string(out, name);
        }
        let mut out = vec![10];
        string(&mut out, "");
        named(&mut out, 9, "sections");
        out.push(10);
        out.extend_from_slice(&1i32.to_be_bytes());
        named(&mut out, 1, "Y");
        out.push(0);
        named(&mut out, 10, "block_states");
        named(&mut out, 9, "palette");
        out.push(10);
        out.extend_from_slice(&1i32.to_be_bytes());
        named(&mut out, 8, "Name");
        string(&mut out, "minecraft:stone");
        out.extend_from_slice(&[0, 0, 0, 0]);
        out
    }

    #[test]
    fn colours_a_chunk_out_of_a_region_file() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&chunk_payload()).unwrap();
        let compressed = encoder.finish().unwrap();

        // Two header sectors, then the chunk at sector 2 claiming one sector.
        let mut file = vec![0u8; SECTOR as usize * 2];
        file[2] = 2;
        file[3] = 1;
        let mut body = Vec::new();
        body.extend_from_slice(&((compressed.len() + 1) as u32).to_be_bytes());
        body.push(2);
        body.extend_from_slice(&compressed);
        assert!(body.len() < SECTOR as usize);
        file.extend_from_slice(&body);

        let temp = tempfile::tempdir().unwrap();
        let region = temp.path().join("region");
        std::fs::create_dir(&region).unwrap();
        std::fs::write(region.join("r.0.0.mca"), &file).unwrap();

        let (window, warnings) = sample(temp.path());
        let window = window.expect("the region has one readable chunk");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(window.regions, 1);
        assert_eq!(window.available, 1);
        assert_eq!(window.sampled, 1);
        assert_eq!(window.cells.len(), 1);
        assert_eq!((window.cells[0].x, window.cells[0].z), (0, 0));
        assert_eq!(window.cells[0].color, "#6f6f72");
    }

    #[test]
    fn a_region_without_readable_chunks_warns_about_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let region = temp.path().join("region");
        std::fs::create_dir(&region).unwrap();
        // An entry that claims a chunk the file does not contain.
        let mut header = vec![0u8; SECTOR as usize];
        header[2] = 2;
        header[3] = 1;
        std::fs::write(region.join("r.0.0.mca"), &header).unwrap();

        let (window, warnings) = sample(temp.path());
        assert!(window.is_none());
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_missing_region_folder_is_simply_absent() {
        let temp = tempfile::tempdir().unwrap();
        let (window, warnings) = sample(temp.path());
        assert!(window.is_none());
        assert!(warnings.is_empty());
    }
}
