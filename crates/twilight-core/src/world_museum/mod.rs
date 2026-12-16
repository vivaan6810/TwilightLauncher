//! Read-only facts for one world: a profile's save folder or a backup ZIP.
//!
//! Only what the files themselves record is returned. Nothing here writes, and
//! a world whose level data cannot be read produces an error with both reasons
//! instead of guessed values.

pub mod advancements;
pub mod chunks;
pub mod markers;
mod nbt;
mod nbt_tree;
mod single_file;
pub mod stats;
pub mod surface;
mod tiles;

/// The acceptance matrix: every museum row, on every fixture. Test builds only.
#[cfg(test)]
mod acceptance;

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use serde::Serialize;
use uuid::Uuid;
use zip::ZipArchive;

use crate::paths::LauncherPaths;

use self::nbt::LevelData;

/// Largest world icon accepted, before base64 encoding.
const MAX_ICON_BYTES: usize = 128 * 1024;
/// Largest icon surface accepted, so a tiny file cannot ask the renderer for
/// gigabytes of pixels.
const MAX_ICON_PIXELS: u64 = 4096 * 4096;
/// A backup ZIP is indexed before any entry is read, so refuse an archive that
/// could make that index expensive.
const MAX_BACKUP_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_BACKUP_ENTRIES: usize = 50_000;

#[derive(Debug, PartialEq, Serialize)]
pub struct SpawnPoint {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// Fields recorded in `level.dat`, plus how the museum obtained them.
///
/// Only this crate builds it; the attribute keeps a later field from breaking an
/// out-of-tree caller that constructs it.
#[non_exhaustive]
#[derive(Debug, PartialEq, Serialize)]
pub struct WorldFacts {
    pub level_name: Option<String>,
    pub version_name: Option<String>,
    pub game_mode: Option<String>,
    pub hardcore: Option<bool>,
    pub spawn: Option<SpawnPoint>,
    /// Player totals from `stats/<player>.json`, when exactly one is recorded.
    pub stats: Option<stats::WorldStats>,
    /// Progress from `advancements/<player>.json`, when exactly one is recorded.
    pub advancements: Option<advancements::AdvancementFacts>,
    /// Where the world has generated chunks, from region headers only.
    pub chunks: Option<chunks::ChunkMap>,
    /// Points the world records: its spawn and where the player stood. Present
    /// even when no chunk map could be built, because they do not depend on one.
    pub markers: Vec<surface::SurfaceMarker>,
    /// Markers the user placed on the map, kept in Twilight's own cache folder.
    /// Unlike `markers`, these are the user's own points, not the world's.
    pub manual_markers: Vec<markers::ManualMarker>,
    /// The key `manual_markers` is stored under, unchanged from what the world is
    /// called: the UI needs it to place and remove one.
    pub markers_key: String,
    /// `data:image/png;base64,…` when the save carries an icon.
    pub icon: Option<String>,
    /// `level.dat` or `level.dat_old`.
    pub read_from: String,
    /// True when the newer file was unusable and the older copy was read instead.
    pub recovered: bool,
    pub warnings: Vec<String>,
}

/// Facts for a world in a profile's save folder.
pub fn world_facts(paths: &LauncherPaths, profile_id: &str, world: &str) -> Result<WorldFacts> {
    let dir = world_directory(paths, profile_id, world)?;
    let (level, read_from, recovered, mut warnings) = match read_local_level(&dir, "level.dat") {
        Ok(level) => (level, "level.dat", false, Vec::new()),
        Err(primary) => match read_local_level(&dir, "level.dat_old") {
            Ok(level) => (
                level,
                "level.dat_old",
                true,
                vec![format!(
                    "level.dat could not be read ({primary:#}). Showing the older level.dat_old copy."
                )],
            ),
            Err(secondary) => bail!(
                "This world has no readable level data. level.dat: {primary:#}. level.dat_old: {secondary:#}"
            ),
        },
    };
    let mut icon = level.icon_base64.as_deref().and_then(png_data_url);
    if icon.is_none() {
        icon = read_icon_file(&dir.join("icon.png"));
    }
    let (stats, stats_warnings) = stats::world_stats(&dir);
    warnings.extend(stats_warnings);
    let (advanced, advancement_warnings) = advancements::world_advancements(&dir);
    warnings.extend(advancement_warnings);
    warnings.extend(mixed_player_warning(&stats, &advanced));
    let (chunks, chunk_warnings) = chunks::world_chunks(paths, &dir);
    warnings.extend(chunk_warnings);
    let markers = surface::markers_from_level(&level);
    let markers_key = markers::key_for_world(profile_id, world);
    let (manual_markers, marker_warnings) = markers::load(paths, &markers_key);
    warnings.extend(marker_warnings);
    Ok(facts_from(
        level,
        read_from,
        recovered,
        Extras {
            icon,
            stats,
            advancements: advanced,
            chunks,
            markers,
            manual_markers,
            markers_key,
        },
        warnings,
    ))
}

/// Facts for a world stored in a backup ZIP.
pub fn backup_facts(paths: &LauncherPaths, id: Uuid) -> Result<WorldFacts> {
    let path = paths.root_path().join("world-saves").join(format!("{id}.zip"));
    ensure!(
        path.symlink_metadata().is_ok_and(|meta| meta.is_file()),
        "This backup is no longer available"
    );
    let mut archive = open_backup(&path)?;
    let (level, read_from, recovered, mut warnings) = match read_zip_level(&mut archive, "level.dat") {
        Ok(level) => (level, "level.dat", false, Vec::new()),
        Err(primary) => match read_zip_level(&mut archive, "level.dat_old") {
            Ok(level) => (
                level,
                "level.dat_old",
                true,
                vec![format!(
                    "level.dat in this backup could not be read ({primary:#}). Showing the older level.dat_old copy."
                )],
            ),
            Err(secondary) => bail!(
                "This backup has no readable level data. level.dat: {primary:#}. level.dat_old: {secondary:#}"
            ),
        },
    };
    let mut icon = level.icon_base64.as_deref().and_then(png_data_url);
    if icon.is_none() {
        icon = read_zip_entry(&mut archive, "icon.png", MAX_ICON_BYTES)
            .ok()
            .and_then(|bytes| png_bytes_data_url(&bytes));
    }
    let (stats, stats_warnings) = stats::backup_stats(&mut archive);
    warnings.extend(stats_warnings);
    let (advanced, advancement_warnings) = advancements::backup_advancements(&mut archive);
    warnings.extend(advancement_warnings);
    warnings.extend(mixed_player_warning(&stats, &advanced));
    let (chunks, chunk_warnings) = chunks::backup_chunks(paths, &path, &mut archive);
    warnings.extend(chunk_warnings);
    let markers = surface::markers_from_level(&level);
    let markers_key = markers::key_for_backup(id);
    let (manual_markers, marker_warnings) = markers::load(paths, &markers_key);
    warnings.extend(marker_warnings);
    Ok(facts_from(
        level,
        read_from,
        recovered,
        Extras {
            icon,
            stats,
            advancements: advanced,
            chunks,
            markers,
            manual_markers,
            markers_key,
        },
        warnings,
    ))
}

fn open_backup(path: &Path) -> Result<ZipArchive<File>> {
    ensure!(
        path.metadata()?.len() <= MAX_BACKUP_BYTES,
        "This backup is larger than 8 GiB"
    );
    let archive = ZipArchive::new(File::open(path)?).context("Opening the backup")?;
    ensure!(
        archive.len() <= MAX_BACKUP_ENTRIES,
        "This backup stores more than 50,000 entries"
    );
    Ok(archive)
}

/// Everything the museum read beside the level data.
#[derive(Default)]
struct Extras {
    markers: Vec<surface::SurfaceMarker>,
    manual_markers: Vec<markers::ManualMarker>,
    markers_key: String,
    icon: Option<String>,
    stats: Option<stats::WorldStats>,
    advancements: Option<advancements::AdvancementFacts>,
    chunks: Option<chunks::ChunkMap>,
}

fn facts_from(
    level: LevelData,
    read_from: &str,
    recovered: bool,
    extras: Extras,
    warnings: Vec<String>,
) -> WorldFacts {
    WorldFacts {
        level_name: level.level_name,
        version_name: level.version_name,
        game_mode: level.game_type.and_then(game_mode_name).map(str::to_string),
        hardcore: level.hardcore,
        spawn: level.spawn.map(|[x, y, z]| SpawnPoint { x, y, z }),
        stats: extras.stats,
        advancements: extras.advancements,
        chunks: extras.chunks,
        markers: extras.markers,
        manual_markers: extras.manual_markers,
        markers_key: extras.markers_key,
        icon: extras.icon,
        read_from: read_from.to_string(),
        recovered,
        warnings,
    }
}

/// The museum shows one player's statistics and one player's advancements. A world
/// that keeps two different players on disk would otherwise have those rows
/// describe two different people without saying so.
fn mixed_player_warning(
    stats: &Option<stats::WorldStats>,
    advancements: &Option<advancements::AdvancementFacts>,
) -> Option<String> {
    let stats = stats.as_ref()?;
    let advancements = advancements.as_ref()?;
    let stats_file = stats.read_from.rsplit('/').next()?;
    let advancement_file = advancements.read_from.rsplit('/').next()?;
    (stats_file != advancement_file).then(|| {
        format!(
            "These rows are two players: statistics from {} and advancements from {}.",
            stats.read_from, advancements.read_from
        )
    })
}

fn game_mode_name(kind: i32) -> Option<&'static str> {
    match kind {
        0 => Some("Survival"),
        1 => Some("Creative"),
        2 => Some("Adventure"),
        3 => Some("Spectator"),
        _ => None,
    }
}

fn world_directory(paths: &LauncherPaths, profile_id: &str, world: &str) -> Result<PathBuf> {
    ensure!(
        !profile_id.is_empty()
            && profile_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "Invalid profile"
    );
    ensure!(
        !world.contains(['/', '\\'])
            && Path::new(world).components().count() == 1
            && matches!(
                Path::new(world).components().next(),
                Some(Component::Normal(_))
            ),
        "Invalid world name"
    );
    let saves = paths.saves_dir(profile_id)?;
    ensure!(
        saves.canonicalize()? == saves,
        "Linked saves folders are unsupported"
    );
    let dir = saves.join(world);
    ensure!(
        dir.is_dir() && dir.canonicalize()? == dir,
        "World folder unavailable"
    );
    Ok(dir)
}

fn read_local_level(dir: &Path, name: &str) -> Result<LevelData> {
    let path = dir.join(name);
    ensure!(
        path.symlink_metadata().is_ok_and(|meta| meta.is_file()),
        "{name} is missing"
    );
    let bytes = read_bounded(&path, nbt::MAX_LEVEL_BYTES, name)?;
    nbt::parse_level_bytes(&bytes).with_context(|| format!("Reading {name}"))
}

fn read_zip_level(archive: &mut ZipArchive<File>, name: &str) -> Result<LevelData> {
    let bytes = read_zip_entry(archive, name, nbt::MAX_LEVEL_BYTES)?;
    nbt::parse_level_bytes(&bytes).with_context(|| format!("Reading {name}"))
}

fn read_bounded(path: &Path, limit: usize, label: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "{label} is larger than {} MiB", limit / (1024 * 1024));
    Ok(bytes)
}

fn read_zip_entry(archive: &mut ZipArchive<File>, name: &str, limit: usize) -> Result<Vec<u8>> {
    let mut entry = archive
        .by_name(name)
        .with_context(|| format!("{name} is missing from the backup"))?;
    ensure!(
        entry.size() <= limit as u64,
        "{name} is larger than {} MiB",
        limit / (1024 * 1024)
    );
    let mut bytes = Vec::new();
    entry.by_ref().take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= limit, "{name} is larger than {} MiB", limit / (1024 * 1024));
    Ok(bytes)
}

fn read_icon_file(path: &Path) -> Option<String> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_ICON_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    png_bytes_data_url(&bytes)
}

fn png_data_url(encoded: &str) -> Option<String> {
    let trimmed = encoded.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ICON_BYTES * 2 {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(trimmed).ok()?;
    png_bytes_data_url(&bytes)
}

/// Width and height from a PNG's IHDR, or nothing when the header is not one.
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || &bytes[12..16] != b"IHDR"
    {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

fn png_bytes_data_url(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_ICON_BYTES {
        return None;
    }
    let (width, height) = png_dimensions(bytes)?;
    if u64::from(width) * u64::from(height) > MAX_ICON_PIXELS {
        return None;
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::LauncherPaths;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    /// Signature plus an IHDR chunk; the museum only reads that header.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend(13u32.to_be_bytes());
        out.extend(b"IHDR");
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([8u8, 6, 0, 0, 0]);
        out.extend([0u8; 4]);
        out
    }

    fn sample_png() -> Vec<u8> {
        png(16, 16)
    }

    pub(super) fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend((name.len() as u16).to_be_bytes());
        out.extend(name.as_bytes());
        out.extend(payload);
        out
    }

    pub(super) fn level_dat(fields: &[Vec<u8>]) -> Vec<u8> {
        let mut inner = Vec::new();
        for field in fields {
            inner.extend(field.clone());
        }
        let mut tree = vec![10u8, 0, 0];
        tree.extend(named(10, "Data", &{
            let mut data = inner.clone();
            data.push(0);
            data
        }));
        tree.push(0);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&tree).unwrap();
        encoder.finish().unwrap()
    }

    pub(super) fn string_field(name: &str, value: &str) -> Vec<u8> {
        let mut payload = (value.len() as u16).to_be_bytes().to_vec();
        payload.extend(value.as_bytes());
        named(8, name, &payload)
    }

    pub(super) fn int_field(name: &str, value: i32) -> Vec<u8> {
        named(3, name, &value.to_be_bytes())
    }

    pub(super) fn world_root() -> (tempfile::TempDir, LauncherPaths) {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        (temp, paths)
    }

    pub(super) fn write_world(paths: &LauncherPaths, world: &str, file: &str, bytes: &[u8]) -> PathBuf {
        let dir = paths.saves_dir("p1").unwrap().join(world);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), bytes).unwrap();
        dir
    }

    pub(super) fn write_stats(directory: &Path, name: &str, document: &str) {
        let folder = directory.join("stats");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), document).unwrap();
    }

    pub(super) fn icon_field() -> Vec<u8> {
        use base64::Engine;
        string_field(
            "Icon",
            &base64::engine::general_purpose::STANDARD.encode(sample_png()),
        )
    }

    #[test]
    fn reads_a_local_world() {
        let (_temp, paths) = world_root();
        let bytes = level_dat(&[
            string_field("LevelName", "Harbour"),
            int_field("GameType", 0),
            int_field("SpawnX", 12),
            int_field("SpawnY", 70),
            int_field("SpawnZ", -34),
            named(1, "hardcore", &[1]),
            icon_field(),
        ]);
        write_world(&paths, "Harbour", "level.dat", &bytes);

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        assert_eq!(facts.level_name.as_deref(), Some("Harbour"));
        assert_eq!(facts.game_mode.as_deref(), Some("Survival"));
        assert_eq!(facts.hardcore, Some(true));
        assert_eq!(facts.spawn, Some(SpawnPoint { x: 12, y: 70, z: -34 }));
        assert_eq!(facts.read_from, "level.dat");
        assert!(!facts.recovered);
        assert!(facts.warnings.is_empty());
        assert!(facts.icon.unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn falls_back_to_the_older_copy() {
        let (_temp, paths) = world_root();
        write_world(&paths, "Harbour", "level.dat", b"not gzip");
        let good = level_dat(&[string_field("LevelName", "Older Harbour")]);
        write_world(&paths, "Harbour", "level.dat_old", &good);

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        assert_eq!(facts.level_name.as_deref(), Some("Older Harbour"));
        assert_eq!(facts.read_from, "level.dat_old");
        assert!(facts.recovered);
        assert_eq!(facts.warnings.len(), 1);
    }

    #[test]
    fn reports_both_reasons_when_neither_copy_reads() {
        let (_temp, paths) = world_root();
        write_world(&paths, "Harbour", "level.dat", b"not gzip");
        let error = world_facts(&paths, "p1", "Harbour").unwrap_err().to_string();
        assert!(error.contains("level.dat"), "{error}");
        assert!(error.contains("level.dat_old"), "{error}");
    }

    #[test]
    fn rejects_unknown_worlds_and_paths() {
        let (_temp, paths) = world_root();
        write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        assert!(world_facts(&paths, "p1", "../Harbour").is_err());
        assert!(world_facts(&paths, "p1", "Missing").is_err());
        assert!(world_facts(&paths, "p/1", "Harbour").is_err());
    }

    #[test]
    fn refuses_an_oversized_level_file() {
        let (_temp, paths) = world_root();
        write_world(
            &paths,
            "Harbour",
            "level.dat",
            &vec![0u8; nbt::MAX_LEVEL_BYTES + 1],
        );
        assert!(world_facts(&paths, "p1", "Harbour").is_err());
    }

    #[test]
    fn reads_a_backup_archive() {
        let (_temp, paths) = world_root();
        let bytes = level_dat(&[
            string_field("LevelName", "Stored"),
            int_field("GameType", 1),
            icon_field(),
        ]);
        write_world(&paths, "Harbour", "level.dat", &bytes);
        let save = crate::snapshots::save(&paths, "p1", "Played", "Harbour").unwrap();

        let facts = backup_facts(&paths, save.id).unwrap();
        assert_eq!(facts.level_name.as_deref(), Some("Stored"));
        assert_eq!(facts.game_mode.as_deref(), Some("Creative"));
        assert_eq!(facts.read_from, "level.dat");
        assert!(facts.icon.is_some());
    }

    #[test]
    fn names_the_two_players_when_the_files_disagree() {
        let (_temp, paths) = world_root();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        write_stats(&dir, "069a.json", r#"{"stats":{"minecraft:custom":{"minecraft:deaths":3}}}"#);
        let folder = dir.join("advancements");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("8c1b.json"), r#"{"minecraft:story/root":{"done":true}}"#).unwrap();

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        assert!(facts.stats.is_some());
        assert!(facts.advancements.is_some());
        assert_eq!(facts.warnings.len(), 1, "{:?}", facts.warnings);
        assert!(facts.warnings[0].contains("two players"), "{:?}", facts.warnings);
        assert!(facts.warnings[0].contains("stats/069a.json"));
        assert!(facts.warnings[0].contains("advancements/8c1b.json"));
    }

    #[test]
    fn the_same_player_in_both_files_is_not_worth_a_warning() {
        let (_temp, paths) = world_root();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        write_stats(&dir, "069a.json", r#"{"stats":{"minecraft:custom":{"minecraft:deaths":3}}}"#);
        let folder = dir.join("advancements");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("069a.json"), r#"{"minecraft:story/root":{"done":true}}"#).unwrap();

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        assert!(facts.warnings.is_empty(), "{:?}", facts.warnings);
    }

    #[test]
    fn reads_the_statistics_recorded_beside_the_level() {
        let (_temp, paths) = world_root();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        write_stats(
            &dir,
            "069a.json",
            r#"{"stats":{"minecraft:custom":{"minecraft:play_time":72000,"minecraft:deaths":4},"minecraft:mined":{"minecraft:stone":64,"minecraft:dirt":36}}}"#,
        );

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        let stats = facts.stats.unwrap();
        assert_eq!(stats.play_ticks, Some(72_000));
        assert_eq!(stats.deaths, Some(4));
        assert_eq!(stats.blocks_mined, Some(100));
        assert_eq!(stats.mined_top[0].id, "minecraft:stone");
        assert_eq!(stats.mined_top[0].count, 64);
        assert_eq!(stats.read_from, "stats/069a.json");
        assert!(facts.warnings.is_empty());
    }

    #[test]
    fn reads_the_statistics_stored_in_a_backup_archive() {
        let (_temp, paths) = world_root();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        write_stats(
            &dir,
            "069a.json",
            r#"{"stats":{"minecraft:custom":{"minecraft:deaths":2,"minecraft:jump":5}}}"#,
        );
        let save = crate::snapshots::save(&paths, "p1", "Played", "Harbour").unwrap();

        let facts = backup_facts(&paths, save.id).unwrap();
        let stats = facts.stats.unwrap();
        assert_eq!(stats.deaths, Some(2));
        assert_eq!(stats.jumps, Some(5));
        assert_eq!(stats.read_from, "stats/069a.json");
    }

    #[test]
    fn reads_the_advancements_and_the_chunk_map_of_a_world() {
        let (_temp, paths) = world_root();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        let advanced = dir.join("advancements");
        std::fs::create_dir_all(&advanced).unwrap();
        std::fs::write(
            advanced.join("069a.json"),
            br#"{"minecraft:story/root":{"done":true}}"#,
        )
        .unwrap();
        let region = dir.join("region");
        std::fs::create_dir_all(&region).unwrap();
        let mut header = vec![0u8; 4096];
        header[2] = 2;
        header[3] = 1;
        std::fs::write(region.join("r.0.0.mca"), &header).unwrap();

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        assert_eq!(facts.advancements.unwrap().completed, 1);
        assert_eq!(facts.chunks.unwrap().chunks, 1);
        assert!(facts.warnings.is_empty());
    }

    #[test]
    fn reads_the_chunk_map_and_advancements_of_a_backup() {
        let (_temp, paths) = world_root();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
        let advanced = dir.join("advancements");
        std::fs::create_dir_all(&advanced).unwrap();
        std::fs::write(
            advanced.join("069a.json"),
            br#"{"minecraft:story/root":{"done":true},"minecraft:story/mine_stone":{"done":false}}"#,
        )
        .unwrap();
        let region = dir.join("region");
        std::fs::create_dir_all(&region).unwrap();
        let mut header = vec![0u8; 4096];
        header[2] = 2;
        header[3] = 1;
        header[6] = 2;
        header[7] = 1;
        std::fs::write(region.join("r.0.0.mca"), &header).unwrap();
        let save = crate::snapshots::save(&paths, "p1", "Played", "Harbour").unwrap();

        let facts = backup_facts(&paths, save.id).unwrap();
        let advanced = facts.advancements.unwrap();
        assert_eq!(advanced.completed, 1);
        assert_eq!(advanced.recorded, 2);
        assert_eq!(facts.chunks.unwrap().chunks, 2);
    }

    #[test]
    fn the_chunk_map_carries_the_recorded_points() {
        let (_temp, paths) = world_root();
        let dir = write_world(
            &paths,
            "Harbour",
            "level.dat",
            &level_dat(&[
                int_field("SpawnX", 128),
                int_field("SpawnY", 64),
                int_field("SpawnZ", -96),
            ]),
        );
        let region = dir.join("region");
        std::fs::create_dir_all(&region).unwrap();
        let mut header = vec![0u8; 4096];
        header[2] = 2;
        header[3] = 1;
        std::fs::write(region.join("r.0.0.mca"), &header).unwrap();

        let facts = world_facts(&paths, "p1", "Harbour").unwrap();
        assert_eq!(facts.markers.len(), 1);
        assert_eq!(facts.markers[0].kind, "spawn");
        assert_eq!((facts.markers[0].x, facts.markers[0].z), (128.0, -96.0));
    }

    #[test]
    fn missing_backup_is_an_error() {
        let (_temp, paths) = world_root();
        assert!(backup_facts(&paths, Uuid::new_v4()).is_err());
    }

    #[test]
    fn reads_the_icon_stored_in_a_backup_archive() {
        let (_temp, paths) = world_root();
        let icon = sample_png();
        let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[string_field("LevelName", "Harbour")]));
        std::fs::write(dir.join("icon.png"), &icon).unwrap();
        let save = crate::snapshots::save(&paths, "p1", "Played", "Harbour").unwrap();

        let facts = backup_facts(&paths, save.id).unwrap();
        assert_eq!(facts.icon.as_deref(), png_bytes_data_url(&icon).as_deref());
    }

    #[test]
    fn refuses_icons_with_absurd_dimensions() {
        use base64::Engine;
        let huge = png(100_000, 100_000);
        let field = string_field(
            "Icon",
            &base64::engine::general_purpose::STANDARD.encode(huge),
        );
        let (_temp, paths) = world_root();
        write_world(&paths, "Harbour", "level.dat", &level_dat(&[field]));

        assert_eq!(world_facts(&paths, "p1", "Harbour").unwrap().icon, None);
    }
}
