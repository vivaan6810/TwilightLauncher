//! Read-only player statistics for one world.
//!
//! Vanilla stores them beside the level data in `stats/<player>.json`. Only the
//! totals that file records are read: nothing is estimated, and a file that
//! cannot be read produces a warning instead of a zero. A world or backup that
//! records more than one player's statistics shows none of them, because
//! picking one would be a guess.

use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::{Map, Value};
use zip::ZipArchive;

/// Largest statistics file accepted. A vanilla file is a few kilobytes.
const MAX_STATS_BYTES: usize = 4 * 1024 * 1024;
/// Counting a per-block map is only worth it while it stays small; a larger one
/// is reported as not counted rather than silently truncated.
const MAX_COUNTED_ENTRIES: usize = 100_000;

/// Totals recorded in one `stats/<player>.json`.
#[derive(Debug, PartialEq, Serialize)]
pub struct WorldStats {
    /// Ticks played, at 20 ticks to the second.
    pub play_ticks: Option<i64>,
    pub deaths: Option<i64>,
    /// Centimetres walked, as Minecraft records them.
    pub walk_centimetres: Option<i64>,
    /// Every block broken, added up from the per-block counts.
    pub blocks_mined: Option<i64>,
    pub mobs_killed: Option<i64>,
    pub jumps: Option<i64>,
    /// `stats/<player>.json`, the file these numbers came from.
    pub read_from: String,
}

/// Statistics for a world in a profile's save folder, plus any warnings.
pub(super) fn world_stats(dir: &Path) -> (Option<WorldStats>, Vec<String>) {
    let folder = dir.join("stats");
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return (None, Vec::new());
    };
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !is_stats_name(name) {
            continue;
        }
        let path = entry.path();
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        files.push(path);
    }
    match files.len() {
        0 => (None, Vec::new()),
        1 => read_one(
            &files[0],
            &format!("stats/{}", file_name(&files[0])),
        ),
        count => (
            None,
            vec![format!(
                "This world records statistics for {count} players, so no single set is shown."
            )],
        ),
    }
}

/// Statistics from a backup ZIP, plus any warnings.
pub(super) fn backup_stats(archive: &mut ZipArchive<File>) -> (Option<WorldStats>, Vec<String>) {
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let Ok(entry) = archive.by_index(index) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        let name = name.replace('\\', "/");
        if let Some(rest) = name.strip_prefix("stats/") {
            if is_stats_name(rest) {
                names.push(name);
            }
        }
    }
    match names.len() {
        0 => (None, Vec::new()),
        1 => {
            let name = names.remove(0);
            match super::read_zip_entry(archive, &name, MAX_STATS_BYTES) {
                Ok(bytes) => match parse_document(&bytes, &name) {
                    Ok((stats, warnings)) => (Some(stats), warnings),
                    Err(error) => (None, vec![format!("{name} could not be read ({error:#}).")]),
                },
                Err(error) => (None, vec![format!("{name} could not be read ({error:#}).")]),
            }
        }
        count => (
            None,
            vec![format!(
                "This backup records statistics for {count} players, so no single set is shown."
            )],
        ),
    }
}

fn read_one(path: &Path, read_from: &str) -> (Option<WorldStats>, Vec<String>) {
    let bytes = match super::read_bounded(path, MAX_STATS_BYTES, read_from) {
        Ok(bytes) => bytes,
        Err(error) => {
            return (
                None,
                vec![format!("{read_from} could not be read ({error:#}).")],
            )
        }
    };
    match parse_document(&bytes, read_from) {
        Ok((stats, warnings)) => (Some(stats), warnings),
        Err(error) => (
            None,
            vec![format!("{read_from} could not be read ({error:#}).")],
        ),
    }
}

/// Only `stats/<player>.json` at the top of the folder is a statistics file.
fn is_stats_name(name: &str) -> bool {
    name.ends_with(".json")
        && !name.contains(['/', '\\'])
        && name.len() > ".json".len()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string()
}

/// Read the totals out of one statistics document.
pub(super) fn parse_document(bytes: &[u8], read_from: &str) -> Result<(WorldStats, Vec<String>)> {
    ensure!(
        bytes.len() <= MAX_STATS_BYTES,
        "{read_from} is larger than 4 MiB"
    );
    let document: Value =
        serde_json::from_slice(bytes).with_context(|| format!("Reading {read_from}"))?;
    let stats = document
        .get("stats")
        .and_then(Value::as_object)
        .with_context(|| format!("{read_from} does not record statistics"))?;
    // Modern files keep the totals in `minecraft:custom`; older ones list the
    // same numbers at the top of `stats` as `stat.*` keys.
    let custom = stats
        .get("minecraft:custom")
        .and_then(Value::as_object)
        .unwrap_or(stats);
    let mut warnings = Vec::new();
    let blocks_mined = match stats.get("minecraft:mined").and_then(Value::as_object) {
        Some(mined) => count_entries(mined, &mut warnings),
        None => count_legacy_mined(stats, &mut warnings),
    };
    Ok((
        WorldStats {
            play_ticks: custom_int(
                custom,
                &[
                    "minecraft:play_time",
                    "minecraft:play_one_minute",
                    "stat.playOneMinute",
                ],
            ),
            deaths: custom_int(custom, &["minecraft:deaths", "stat.deaths"]),
            walk_centimetres: custom_int(custom, &["minecraft:walk_one_cm", "stat.walkOneCm"]),
            blocks_mined,
            mobs_killed: custom_int(custom, &["minecraft:mob_kills", "stat.mobKills"]),
            jumps: custom_int(custom, &["minecraft:jump", "stat.jump"]),
            read_from: read_from.to_string(),
        },
        warnings,
    ))
}

/// The first recorded, non-negative integer among the given keys.
fn custom_int(custom: &Map<String, Value>, keys: &[&str]) -> Option<i64> {
    keys.iter()
        .find_map(|key| custom.get(*key).and_then(non_negative))
}

fn non_negative(value: &Value) -> Option<i64> {
    let number = value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|number| i64::try_from(number).ok()))?;
    (number >= 0).then_some(number)
}

fn too_many_blocks(warnings: &mut Vec<String>) {
    warnings.push(format!(
        "More than {MAX_COUNTED_ENTRIES} blocks are listed, so mined blocks are not shown."
    ));
}

/// Add up a per-block map, refusing to count an unreasonably long one.
fn count_entries(entries: &Map<String, Value>, warnings: &mut Vec<String>) -> Option<i64> {
    if entries.len() > MAX_COUNTED_ENTRIES {
        too_many_blocks(warnings);
        return None;
    }
    let mut total: i64 = 0;
    for value in entries.values() {
        if let Some(count) = non_negative(value) {
            total = total.saturating_add(count);
        }
    }
    Some(total)
}

/// Older files record `stat.mineBlock.<block>` keys at the top of `stats`.
fn count_legacy_mined(stats: &Map<String, Value>, warnings: &mut Vec<String>) -> Option<i64> {
    let mined: Vec<&Value> = stats
        .iter()
        .filter(|(key, _)| key.starts_with("stat.mineBlock."))
        .map(|(_, value)| value)
        .collect();
    if mined.is_empty() {
        return None;
    }
    if mined.len() > MAX_COUNTED_ENTRIES {
        too_many_blocks(warnings);
        return None;
    }
    let mut total: i64 = 0;
    for value in mined {
        if let Some(count) = non_negative(value) {
            total = total.saturating_add(count);
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::LauncherPaths;

    fn modern(play_ticks: i64, deaths: i64, walk: i64) -> Vec<u8> {
        format!(
            r#"{{"stats":{{"minecraft:custom":{{"minecraft:play_time":{play_ticks},"minecraft:deaths":{deaths},"minecraft:walk_one_cm":{walk},"minecraft:jump":42,"minecraft:mob_kills":7}},"minecraft:mined":{{"minecraft:stone":64,"minecraft:dirt":36}}}},"DataVersion":3953}}"#
        )
        .into_bytes()
    }

    fn stats_dir(paths: &LauncherPaths, world: &str) -> PathBuf {
        let dir = paths.saves_dir("p1").unwrap().join(world).join("stats");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_the_recorded_totals() {
        let (stats, warnings) = parse_document(&modern(24000, 3, 1500), "stats/a.json").unwrap();
        assert_eq!(stats.play_ticks, Some(24000));
        assert_eq!(stats.deaths, Some(3));
        assert_eq!(stats.walk_centimetres, Some(1500));
        assert_eq!(stats.blocks_mined, Some(100));
        assert_eq!(stats.mobs_killed, Some(7));
        assert_eq!(stats.jumps, Some(42));
        assert_eq!(stats.read_from, "stats/a.json");
        assert!(warnings.is_empty());
    }

    #[test]
    fn reads_the_older_flat_layout() {
        let document = br#"{"stats":{"stat.playOneMinute":1200,"stat.deaths":1,"stat.walkOneCm":950,"stat.jump":9,"stat.mobKills":2,"stat.mineBlock.minecraft.stone":5,"stat.mineBlock.minecraft.dirt":4}}"#;
        let (stats, warnings) = parse_document(document, "stats/b.json").unwrap();
        assert_eq!(stats.play_ticks, Some(1200));
        assert_eq!(stats.deaths, Some(1));
        assert_eq!(stats.walk_centimetres, Some(950));
        assert_eq!(stats.blocks_mined, Some(9));
        assert_eq!(stats.mobs_killed, Some(2));
        assert_eq!(stats.jumps, Some(9));
        assert!(warnings.is_empty());
    }

    #[test]
    fn ignores_values_that_are_not_counts() {
        let document = br#"{"stats":{"minecraft:custom":{"minecraft:deaths":-1,"minecraft:jump":"many"}}}"#;
        let (stats, _) = parse_document(document, "stats/c.json").unwrap();
        assert_eq!(stats.deaths, None);
        assert_eq!(stats.jumps, None);
        assert_eq!(stats.play_ticks, None);
    }

    #[test]
    fn a_document_without_stats_is_an_error() {
        assert!(parse_document(b"{\"DataVersion\":1}", "stats/d.json").is_err());
        assert!(parse_document(b"not json", "stats/d.json").is_err());
    }

    #[test]
    fn refuses_an_oversized_statistics_file() {
        let document = vec![b' '; MAX_STATS_BYTES + 1];
        assert!(parse_document(&document, "stats/e.json").is_err());
    }

    #[test]
    fn counts_a_map_that_is_too_long_as_not_counted() {
        let mut entries = Map::new();
        for index in 0..=MAX_COUNTED_ENTRIES {
            entries.insert(format!("minecraft:block{index}"), Value::from(1));
        }
        let mut warnings = Vec::new();
        assert_eq!(count_entries(&entries, &mut warnings), None);
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn uses_the_only_statistics_file_in_a_world() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let folder = stats_dir(&paths, "Harbour");
        std::fs::write(folder.join("069a79f4.json"), modern(400, 2, 300)).unwrap();

        let (stats, warnings) = world_stats(&paths.saves_dir("p1").unwrap().join("Harbour"));
        let stats = stats.unwrap();
        assert_eq!(stats.read_from, "stats/069a79f4.json");
        assert_eq!(stats.deaths, Some(2));
        assert!(warnings.is_empty());
    }

    #[test]
    fn refuses_to_pick_between_two_statistics_files() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let folder = stats_dir(&paths, "Harbour");
        std::fs::write(folder.join("a.json"), modern(400, 2, 300)).unwrap();
        std::fs::write(folder.join("b.json"), modern(800, 6, 900)).unwrap();

        let (stats, warnings) = world_stats(&paths.saves_dir("p1").unwrap().join("Harbour"));
        assert!(stats.is_none());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_world_without_statistics_has_none() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let world = paths.saves_dir("p1").unwrap().join("Harbour");
        std::fs::create_dir_all(&world).unwrap();
        let (stats, warnings) = world_stats(&world);
        assert!(stats.is_none());
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_broken_statistics_file_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let folder = stats_dir(&paths, "Harbour");
        std::fs::write(folder.join("a.json"), b"not json").unwrap();

        let (stats, warnings) = world_stats(&paths.saves_dir("p1").unwrap().join("Harbour"));
        assert!(stats.is_none());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("stats/a.json"));
    }

    #[test]
    fn ignores_files_that_are_not_statistics() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let folder = stats_dir(&paths, "Harbour");
        std::fs::write(folder.join("notes.txt"), b"hello").unwrap();
        let (stats, warnings) = world_stats(&paths.saves_dir("p1").unwrap().join("Harbour"));
        assert!(stats.is_none());
        assert!(warnings.is_empty());
    }
}
