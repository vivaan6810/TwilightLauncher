//! Surface colours sampled from a world's own block data.
//!
//! A chunk stores paletted block states, so the topmost non-air block of every
//! column can be found without any block-entity or entity data. Reading every
//! chunk of every region would take as long as the game itself, so this samples
//! a bounded window around the world's first region and says exactly how much it
//! looked at. Colours are Twilight's own: the palette is presentation, not data.
//!
//! The window is sampled from region headers the counting pass already read, so
//! the grid and the window always describe the same snapshot of the world, and
//! so a backup ZIP can be coloured from the same code as a save folder.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use flate2::read::{GzDecoder, ZlibDecoder};
use serde::{Deserialize, Serialize};

use super::nbt_tree::{self, Nbt};

/// One region file sector, the unit every chunk offset is counted in.
pub(super) const SECTOR: u64 = 4096;
/// The location table at the start of a region file.
pub(super) const HEADER_BYTES: usize = 4096;
/// How many regions the window covers, nearest to the world's first region.
pub(super) const WINDOW_REGIONS: usize = 9;
/// How many chunks are sampled per region.
const SAMPLE_PER_REGION: usize = 32;
/// Largest chunk payload accepted after inflating.
const MAX_CHUNK_BYTES: usize = 4 * 1024 * 1024;
/// Sections are 16 blocks tall; more than this is not a world.
const MAX_SECTIONS: usize = 64;
/// Palette entries per section.
const MAX_PALETTE: usize = 4096;
/// Markers kept for one window; a world with more is not a map any more.
const MAX_MARKERS: usize = 64;

/// One sampled chunk and the colour of its surface.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct SurfaceCell {
    /// Chunk coordinates.
    pub x: i32,
    pub z: i32,
    /// `#rrggbb`, from the topmost block of every column.
    pub color: String,
}

/// One recorded point on the surface window. Never a name Twilight invented:
/// either the save's own label (`Spawn`, the player) or a structure id the world
/// recorded itself.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct SurfaceMarker {
    /// `spawn`, `player` or `structure`.
    pub kind: String,
    /// What the world calls it.
    pub name: String,
    /// Block coordinates, so a marker can sit between two chunk centres.
    pub x: f64,
    pub z: f64,
}

/// A bounded window of coloured chunks.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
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
    /// Structures the sampled chunks recorded, at most `MAX_MARKERS` of them.
    pub markers: Vec<SurfaceMarker>,
}

/// One region whose header was already read by the pass that counted it.
pub(super) struct RegionImage<'a> {
    pub x: i32,
    pub z: i32,
    pub header: Vec<u8>,
    pub body: Body<'a>,
}

/// Where the rest of a region's bytes come from.
pub(super) enum Body<'a> {
    /// A region file in a world folder, read on demand.
    File(&'a Path),
    /// A region entry already in memory, as a backup ZIP hands it over.
    Bytes(&'a [u8]),
}

/// Colour the surface of the regions the caller captured.
pub(super) fn sample_regions(regions: &[RegionImage<'_>]) -> (Option<SurfaceWindow>, Vec<String>) {
    let mut cells = Vec::new();
    let mut markers: Vec<SurfaceMarker> = Vec::new();
    let mut available = 0i64;
    let mut skipped = 0usize;
    for region in regions {
        if region.header.len() != HEADER_BYTES {
            skipped += 1;
            continue;
        }
        let present: Vec<usize> = (0..1024)
            .filter(|index| is_recorded(&region.header, *index))
            .collect();
        available += present.len() as i64;
        for index in spread_out(&present) {
            let (Some(chunk_x), Some(chunk_z)) = (
                chunk_coordinate(region.x, index as i64 % 32),
                chunk_coordinate(region.z, index as i64 / 32),
            ) else {
                skipped += 1;
                continue;
            };
            let parsed = region
                .body
                .chunk(&region.header, index)
                .and_then(|bytes| nbt_tree::parse(&bytes));
            let chunk = match parsed {
                Ok(chunk) => chunk,
                Err(_) => {
                    skipped += 1;
                    continue;
                }
            };
            // A chunk that records a structure keeps that fact even when its
            // surface cannot be coloured.
            for marker in markers_of_chunk(&chunk) {
                if markers.len() < MAX_MARKERS && !markers.contains(&marker) {
                    markers.push(marker);
                }
            }
            match colour_of_chunk(&chunk) {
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
    let mut warnings = Vec::new();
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
            markers,
        }),
        warnings,
    )
}

impl Body<'_> {
    /// Inflate one chunk out of this region.
    fn chunk(&self, header: &[u8], index: usize) -> Result<Vec<u8>> {
        match self {
            Body::File(path) => chunk_from_file(path, header, index),
            Body::Bytes(bytes) => chunk_from_bytes(bytes, header, index),
        }
    }
}

/// The chunk coordinate a local position inside a region maps to, when it fits.
fn chunk_coordinate(region: i32, local: i64) -> Option<i32> {
    i32::try_from(i64::from(region) * 32 + local).ok()
}

/// Up to `SAMPLE_PER_REGION` of the recorded chunks, evenly spaced, so a sample
/// covers the region instead of its first row of chunks.
fn spread_out(present: &[usize]) -> Vec<usize> {
    if present.len() <= SAMPLE_PER_REGION {
        return present.to_vec();
    }
    (0..SAMPLE_PER_REGION)
        .map(|slot| present[slot * present.len() / SAMPLE_PER_REGION])
        .collect()
}

fn is_recorded(header: &[u8], index: usize) -> bool {
    let entry = &header[index * 4..index * 4 + 4];
    entry[3] >= 1 && u32::from_be_bytes([0, entry[0], entry[1], entry[2]]) >= 2
}

/// Where a chunk lives and how much room it claims, from the location table.
fn locate(header: &[u8], index: usize) -> Result<(u64, u64)> {
    let entry = &header[index * 4..index * 4 + 4];
    let sectors = u64::from(entry[3]);
    let offset = u64::from(u32::from_be_bytes([0, entry[0], entry[1], entry[2]])) * SECTOR;
    ensure!(sectors >= 1 && offset >= 2 * SECTOR, "the chunk is not recorded");
    Ok((offset, sectors))
}

/// A chunk's length counts the compression byte and the payload, but not its own
/// four bytes, and it has to stay inside the sectors it claims.
fn chunk_length(head: &[u8; 5], sectors: u64) -> Result<u64> {
    let length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
    ensure!(
        length >= 1 && length + 4 <= sectors * SECTOR,
        "the chunk length is impossible"
    );
    Ok(length)
}

fn chunk_from_file(path: &Path, header: &[u8], index: usize) -> Result<Vec<u8>> {
    let (offset, sectors) = locate(header, index)?;
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut head = [0u8; 5];
    file.read_exact(&mut head)?;
    let length = chunk_length(&head, sectors)?;
    let mut compressed = Vec::new();
    file.by_ref()
        .take(length - 1)
        .read_to_end(&mut compressed)?;
    ensure!(
        compressed.len() as u64 == length - 1,
        "the chunk ended early"
    );
    inflate(head[4], &compressed)
}

fn chunk_from_bytes(bytes: &[u8], header: &[u8], index: usize) -> Result<Vec<u8>> {
    let (offset, sectors) = locate(header, index)?;
    let start = usize::try_from(offset)?;
    let head: [u8; 5] = bytes
        .get(start..start + 5)
        .context("the chunk ended early")?
        .try_into()?;
    let length = chunk_length(&head, sectors)?;
    // Past the four-byte length and the one-byte compression type.
    let begin = start + 5;
    let end = begin + usize::try_from(length - 1)?;
    let compressed = bytes.get(begin..end).context("the chunk ended early")?;
    inflate(head[4], compressed)
}

fn inflate(compression: u8, compressed: &[u8]) -> Result<Vec<u8>> {
    let mut raw = Vec::new();
    match compression {
        1 => {
            GzDecoder::new(compressed)
                .take(MAX_CHUNK_BYTES as u64)
                .read_to_end(&mut raw)?;
        }
        2 => {
            ZlibDecoder::new(compressed)
                .take(MAX_CHUNK_BYTES as u64)
                .read_to_end(&mut raw)?;
        }
        3 => raw = compressed.to_vec(),
        other => bail!("the chunk uses compression {other}, which Twilight does not read"),
    }
    ensure!(!raw.is_empty(), "the chunk is empty");
    Ok(raw)
}

/// The points `level.dat` itself records: the spawn and where the player stood.
pub(super) fn markers_from_level(level: &super::nbt::LevelData) -> Vec<SurfaceMarker> {
    let mut out = Vec::new();
    if let Some([x, _, z]) = level.spawn {
        out.push(SurfaceMarker {
            kind: "spawn".to_string(),
            name: "Spawn".to_string(),
            x: f64::from(x),
            z: f64::from(z),
        });
    }
    if let Some([x, _, z]) = level.player {
        out.push(SurfaceMarker {
            kind: "player".to_string(),
            name: "Player".to_string(),
            x,
            z,
        });
    }
    out
}

/// Structures this chunk started, in either layout the game has used.
fn markers_of_chunk(chunk: &Nbt) -> Vec<SurfaceMarker> {
    let modern = chunk.get("structures").and_then(|held| held.get("starts"));
    let legacy = chunk
        .get("Level")
        .and_then(|level| level.get("Structures"))
        .and_then(|held| held.get("Starts"));
    let mut out = Vec::new();
    // 1.18+ keys starts by name in a compound at the root; 1.13-1.17 kept a list
    // of entries carrying their own `id` under Level.Structures.Starts.
    let starts = match (modern, legacy) {
        (Some(starts), _) => starts,
        (None, Some(starts)) => starts,
        (None, None) => return out,
    };
    if let Some(entries) = starts.entries() {
        for (name, value) in entries {
            if let Some(marker) = marker_of(name, value) {
                out.push(marker);
            }
        }
    } else if let Some(items) = starts.as_list() {
        for value in items {
            let Some(name) = value.get("id").and_then(Nbt::as_str) else {
                continue;
            };
            if let Some(marker) = marker_of(name, value) {
                out.push(marker);
            }
        }
    }
    out
}

fn marker_of(name: &str, value: &Nbt) -> Option<SurfaceMarker> {
    let chunk_x = value.get("ChunkX").and_then(Nbt::as_int)?;
    let chunk_z = value.get("ChunkZ").and_then(Nbt::as_int)?;
    Some(SurfaceMarker {
        kind: "structure".to_string(),
        name: name.to_string(),
        // The middle of the chunk holds the start of the structure.
        x: f64::from(chunk_x) * 16.0 + 8.0,
        z: f64::from(chunk_z) * 16.0 + 8.0,
    })
}

fn colour_of_chunk(chunk: &Nbt) -> Result<String> {
    let sections = sections(chunk)?;
    ensure!(!sections.is_empty(), "the chunk stores no block sections");
    let mut columns: Vec<Option<(&str, i32)>> = vec![None; 256];
    for section in sections.iter().rev() {
        for z in 0..16usize {
            for x in 0..16usize {
                let column = z * 16 + x;
                if columns[column].is_some() {
                    continue;
                }
                columns[column] = column_top(section, x, z)?;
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

fn sections(chunk: &Nbt) -> Result<Vec<Section>> {
    let modern = chunk.get("sections").and_then(Nbt::as_list);
    let legacy = chunk
        .get("Level")
        .and_then(|level| level.get("Sections"))
        .and_then(Nbt::as_list);
    let list = match (modern, legacy) {
        (Some(list), _) => list,
        (None, Some(list)) => list,
        (None, None) => return Ok(Vec::new()),
    };
    ensure!(
        list.len() <= MAX_SECTIONS,
        "the chunk stores more than {MAX_SECTIONS} sections"
    );
    let mut out = Vec::new();
    for (index, value) in list.iter().enumerate() {
        // 1.18+ keeps the palette under block_states; 1.13-1.17 keeps it on the
        // section itself. A section with neither is an empty one, not an error.
        let blocks = value.get("block_states");
        let palette = match blocks {
            Some(blocks) => blocks.get("palette"),
            None => value.get("Palette"),
        };
        let Some(palette) = palette.and_then(Nbt::as_list) else {
            continue;
        };
        ensure!(
            palette.len() <= MAX_PALETTE,
            "the chunk stores a palette of more than {MAX_PALETTE} blocks"
        );
        let mut names = Vec::with_capacity(palette.len());
        for entry in palette {
            let Some(name) = entry.get("Name").and_then(Nbt::as_str) else {
                bail!("the chunk stores a block without a name");
            };
            names.push(name.to_string());
        }
        if names.is_empty() {
            continue;
        }
        let data = match blocks {
            Some(blocks) => blocks.get("data"),
            None => value.get("BlockStates"),
        }
        .and_then(Nbt::as_longs)
        .map(<[i64]>::to_vec)
        .unwrap_or_default();
        // Older sections carry no height, so their place in the list has to do.
        let y = match value.get("Y").and_then(Nbt::as_byte) {
            Some(y) => i32::from(y),
            None => i32::try_from(index).unwrap_or(0),
        };
        out.push(Section {
            y,
            palette: names,
            data,
        });
    }
    out.sort_by_key(|section| section.y);
    Ok(out)
}

/// The topmost block of one column, and the height it sits at.
///
/// Block data that does not add up is an error rather than an absence: a chunk
/// with a truncated or out-of-range section must be skipped, not coloured from
/// whatever readable block happens to sit below the damage.
fn column_top(section: &Section, x: usize, z: usize) -> Result<Option<(&str, i32)>> {
    let base = section.y.saturating_mul(16);
    // A one-entry palette means the whole section is that block, with no data.
    if section.palette.len() == 1 {
        let name = section.palette[0].as_str();
        return Ok(if is_air(name) { None } else { Some((name, base + 15)) });
    }
    let bits = bits_for(section.palette.len());
    let per_long = 64 / bits;
    let mask = (1u64 << bits) - 1;
    for local_y in (0..16usize).rev() {
        let index = (local_y * 16 + z) * 16 + x;
        let Some(long) = section.data.get(index / per_long) else {
            bail!("the chunk stores less block data than its sections need");
        };
        let shift = (index % per_long) * bits;
        let value = usize::try_from(((*long as u64) >> shift) & mask)?;
        let Some(name) = section.palette.get(value) else {
            bail!("the chunk stores a block outside its palette");
        };
        if !is_air(name) {
            return Ok(Some((name, base + local_y as i32)));
        }
    }
    Ok(None)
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

/// A complete region file holding one zlib-compressed stone chunk at chunk 0,
/// so tests exercise the same path a real world does.
#[cfg(test)]
pub(crate) fn test_region_file() -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn string(out: &mut Vec<u8>, value: &str) {
        out.extend_from_slice(&(value.len() as u16).to_be_bytes());
        out.extend_from_slice(value.as_bytes());
    }
    fn named(out: &mut Vec<u8>, tag: u8, name: &str) {
        out.push(tag);
        string(out, name);
    }

    let mut payload = vec![10];
    string(&mut payload, "");
    named(&mut payload, 9, "sections");
    payload.push(10);
    payload.extend_from_slice(&1i32.to_be_bytes());
    named(&mut payload, 1, "Y");
    payload.push(0);
    named(&mut payload, 10, "block_states");
    named(&mut payload, 9, "palette");
    payload.push(10);
    payload.extend_from_slice(&1i32.to_be_bytes());
    named(&mut payload, 8, "Name");
    string(&mut payload, "minecraft:stone");
    payload.extend_from_slice(&[0, 0, 0, 0]);

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&payload).unwrap();
    let compressed = encoder.finish().unwrap();

    // Two header sectors, then the chunk at sector 2 claiming one sector.
    let mut file = vec![0u8; SECTOR as usize * 2];
    file[2] = 2;
    file[3] = 1;
    let mut body = Vec::new();
    body.extend_from_slice(&((compressed.len() + 1) as u32).to_be_bytes());
    body.push(2);
    body.extend_from_slice(&compressed);
    assert!(body.len() + 4 <= SECTOR as usize);
    file.extend_from_slice(&body);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette_of(names: &[&str]) -> Nbt {
        Nbt::List(
            names
                .iter()
                .map(|name| {
                    Nbt::Compound(vec![(
                        "Name".to_string(),
                        Nbt::String((*name).to_string()),
                    )])
                })
                .collect(),
        )
    }

    fn section(y: i8, blocks: &[&str]) -> Nbt {
        Nbt::Compound(vec![
            ("Y".to_string(), Nbt::Byte(y)),
            (
                "block_states".to_string(),
                Nbt::Compound(vec![
                    ("palette".to_string(), palette_of(blocks)),
                    ("data".to_string(), Nbt::LongArray(Vec::new())),
                ]),
            ),
        ])
    }

    fn chunk(layers: Vec<Nbt>) -> Nbt {
        Nbt::Compound(vec![("sections".to_string(), Nbt::List(layers))])
    }

    fn image<'a>(bytes: &'a [u8]) -> RegionImage<'a> {
        RegionImage {
            x: 0,
            z: 0,
            header: bytes[..HEADER_BYTES].to_vec(),
            body: Body::Bytes(bytes),
        }
    }

    #[test]
    fn colours_a_chunk_from_its_top_block() {
        let colour = colour_of_chunk(&chunk(vec![section(0, &["minecraft:stone"])])).unwrap();
        // Stone topping out at y = 15, shaded down for being at the bottom.
        assert_eq!(colour, "#747478");
    }

    #[test]
    fn the_highest_section_wins() {
        let colour = colour_of_chunk(&chunk(vec![
            section(0, &["minecraft:stone"]),
            section(4, &["minecraft:grass_block"]),
        ]))
        .unwrap();
        // Grass topping out at y = 79, near enough unshaded.
        assert_eq!(colour, "#6a9c3a");
    }

    #[test]
    fn reads_the_older_section_layout() {
        let stone = Nbt::Compound(vec![
            ("Palette".to_string(), palette_of(&["minecraft:stone"])),
            ("BlockStates".to_string(), Nbt::LongArray(Vec::new())),
        ]);
        let older = Nbt::Compound(vec![(
            "Level".to_string(),
            Nbt::Compound(vec![(
                "Sections".to_string(),
                Nbt::List(vec![Nbt::Compound(Vec::new()), Nbt::Compound(Vec::new()), stone]),
            )]),
        )]);
        // Two empty sections first, so the stone one sits at y = 32.
        assert_eq!(colour_of_chunk(&older).unwrap(), "#808083");
    }

    fn starts(value: Nbt) -> Nbt {
        Nbt::Compound(vec![(
            "structures".to_string(),
            Nbt::Compound(vec![("starts".to_string(), value)]),
        )])
    }

    #[test]
    fn reads_a_structure_from_a_modern_chunk() {
        let mut chunk = chunk(vec![section(0, &["minecraft:stone"])]);
        let Nbt::Compound(entries) = &mut chunk else { panic!("a compound") };
        let Nbt::Compound(held) = starts(Nbt::Compound(vec![(
            "minecraft:village".to_string(),
            Nbt::Compound(vec![
                ("ChunkX".to_string(), Nbt::Int(3)),
                ("ChunkZ".to_string(), Nbt::Int(-2)),
            ]),
        )])) else { panic!("a compound") };
        entries.extend(held);

        let found = markers_of_chunk(&chunk);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "minecraft:village");
        // Chunk (3, -2) puts its middle at block (56, -24).
        assert_eq!((found[0].x, found[0].z), (56.0, -24.0));
    }

    #[test]
    fn reads_a_structure_from_an_older_chunk() {
        let mut chunk = chunk(vec![section(0, &["minecraft:stone"])]);
        let Nbt::Compound(entries) = &mut chunk else { panic!("a compound") };
        // 1.13-1.17 nests the list under Level.Structures.Starts.
        let level = Nbt::Compound(vec![(
            "Structures".to_string(),
            Nbt::Compound(vec![(
                "Starts".to_string(),
                Nbt::List(vec![Nbt::Compound(vec![
                    ("id".to_string(), Nbt::String("minecraft:fortress".to_string())),
                    ("ChunkX".to_string(), Nbt::Int(1)),
                    ("ChunkZ".to_string(), Nbt::Int(2)),
                ])]),
            )]),
        )]);
        entries.push(("Level".to_string(), level));

        let found = markers_of_chunk(&chunk);
        assert_eq!(found[0].name, "minecraft:fortress");
        assert_eq!((found[0].x, found[0].z), (24.0, 40.0));
    }

    #[test]
    fn a_structure_survives_a_chunk_that_cannot_be_coloured() {
        // A chunk whose surface is only air still records where a village began.
        let mut air = chunk(vec![section(0, &["minecraft:air"])]);
        let Nbt::Compound(entries) = &mut air else { panic!("a compound") };
        let Nbt::Compound(held) = starts(Nbt::Compound(vec![(
            "minecraft:village".to_string(),
            Nbt::Compound(vec![
                ("ChunkX".to_string(), Nbt::Int(0)),
                ("ChunkZ".to_string(), Nbt::Int(0)),
            ]),
        )])) else { panic!("a compound") };
        entries.extend(held);
        assert!(colour_of_chunk(&air).is_err());
        assert_eq!(markers_of_chunk(&air).len(), 1);
    }

    #[test]
    fn a_chunk_without_structures_has_no_markers() {
        assert!(markers_of_chunk(&chunk(vec![section(0, &["minecraft:stone"])])).is_empty());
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
    fn shortened_block_data_rejects_the_chunk() {
        let broken = Nbt::Compound(vec![
            ("Y".to_string(), Nbt::Byte(0)),
            (
                "block_states".to_string(),
                Nbt::Compound(vec![
                    (
                        "palette".to_string(),
                        palette_of(&["minecraft:stone", "minecraft:dirt"]),
                    ),
                    ("data".to_string(), Nbt::LongArray(Vec::new())),
                ]),
            ),
        ]);
        assert!(colour_of_chunk(&chunk(vec![broken])).is_err());
    }

    #[test]
    fn a_palette_index_outside_the_palette_rejects_the_chunk() {
        let broken = Nbt::Compound(vec![
            ("Y".to_string(), Nbt::Byte(0)),
            (
                "block_states".to_string(),
                Nbt::Compound(vec![
                    (
                        "palette".to_string(),
                        palette_of(&["minecraft:stone", "minecraft:dirt"]),
                    ),
                    ("data".to_string(), Nbt::LongArray(vec![3i64; 256])),
                ]),
            ),
        ]);
        assert!(colour_of_chunk(&chunk(vec![broken])).is_err());
    }

    #[test]
    fn a_block_without_a_name_rejects_the_chunk() {
        let entry = Nbt::Compound(vec![("Properties".to_string(), Nbt::Compound(Vec::new()))]);
        let broken = Nbt::Compound(vec![
            ("Y".to_string(), Nbt::Byte(0)),
            (
                "block_states".to_string(),
                Nbt::Compound(vec![("palette".to_string(), Nbt::List(vec![entry]))]),
            ),
        ]);
        assert!(colour_of_chunk(&chunk(vec![broken])).is_err());
    }

    #[test]
    fn a_chunk_with_absurdly_many_sections_is_rejected() {
        let layers = (0..=MAX_SECTIONS).map(|_| Nbt::Compound(Vec::new())).collect();
        assert!(colour_of_chunk(&chunk(layers)).is_err());
    }

    #[test]
    fn packing_widths_follow_the_palette() {
        assert_eq!(bits_for(1), 4);
        assert_eq!(bits_for(16), 4);
        assert_eq!(bits_for(17), 5);
        assert_eq!(bits_for(4096), 12);
    }

    #[test]
    fn a_sample_is_spread_over_the_region() {
        let present: Vec<usize> = (0..256).collect();
        let picked = spread_out(&present);
        assert_eq!(picked.len(), SAMPLE_PER_REGION);
        assert!(picked.windows(2).all(|pair| pair[0] < pair[1]));
        // One row of a region is 32 chunks; a sample must reach past the first.
        assert!(picked.iter().any(|index| *index >= 32));
    }

    #[test]
    fn a_smaller_region_is_taken_whole() {
        let present = vec![3usize, 40, 900];
        assert_eq!(spread_out(&present), present);
    }

    #[test]
    fn unknown_blocks_are_neutral_and_named_ones_are_not() {
        assert_eq!(colour_of("minecraft:twilight_block"), (128, 128, 128));
        assert_eq!(colour_of("minecraft:oak_leaves"), (74, 122, 42));
        assert_eq!(colour_of("minecraft:water"), (58, 110, 165));
    }

    #[test]
    fn colours_a_chunk_out_of_region_bytes() {
        let bytes = test_region_file();
        let (window, warnings) = sample_regions(&[image(&bytes)]);
        let window = window.expect("one readable chunk");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(window.regions, 1);
        assert_eq!(window.available, 1);
        assert_eq!(window.sampled, 1);
        assert_eq!((window.cells[0].x, window.cells[0].z), (0, 0));
        assert_eq!(window.cells[0].color, "#747478");
    }

    #[test]
    fn colours_a_chunk_out_of_a_region_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("r.0.0.mca");
        let bytes = test_region_file();
        std::fs::write(&path, &bytes).unwrap();

        let region = RegionImage {
            x: 0,
            z: 0,
            header: bytes[..HEADER_BYTES].to_vec(),
            body: Body::File(&path),
        };
        let (window, warnings) = sample_regions(&[region]);
        let window = window.expect("one readable chunk");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(window.sampled, 1);
    }

    #[test]
    fn a_region_whose_chunk_bytes_are_missing_returns_no_window() {
        // A location entry that claims a chunk the region does not contain.
        let mut bytes = vec![0u8; HEADER_BYTES];
        bytes[2] = 2;
        bytes[3] = 1;
        let (window, warnings) = sample_regions(&[image(&bytes)]);
        assert!(window.is_none());
        assert!(warnings.is_empty());
    }
}
