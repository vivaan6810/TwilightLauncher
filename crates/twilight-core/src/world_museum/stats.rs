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
/// Largest total the museum shows. Beyond this a JSON number stops being exact
/// in the browser, so printing it as a whole number would be a lie.
const MAX_EXACT_TOTAL: i64 = 9_007_199_254_740_991;
/// How many entries a breakdown lists. The rest are recorded, just not shown.
const TOP_ENTRIES: usize = 5;

/// One recorded entry of a breakdown, exactly as the file names it.
#[derive(Debug, PartialEq, Serialize)]
pub struct StatEntry {
    /// The recorded identifier, e.g. `minecraft:stone`.
    pub id: String,
    pub count: i64,
}

/// Totals recorded in one `stats/<player>.json`.
///
/// Only this crate builds it, and the attribute keeps a later field from
/// breaking an out-of-tree literal.
#[non_exhaustive]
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
    /// The busiest recorded blocks, longest first.
    pub mined_top: Vec<StatEntry>,
    /// The most killed recorded mobs, longest first.
    pub killed_top: Vec<StatEntry>,
    /// `stats/<player>.json`, the file these numbers came from.
    pub read_from: String,
}

/// Statistics for a world in a profile's save folder, plus any warnings.
pub(super) fn world_stats(dir: &Path) -> (Option<WorldStats>, Vec<String>) {
    let folder = dir.join("stats");
    let mut warnings = Vec::new();
    match folder.symlink_metadata() {
        Ok(meta) if meta.is_symlink() => return (None, vec![linked_folder_warning()]),
        Ok(meta) if meta.is_dir() => {}
        _ => return (None, Vec::new()),
    }
    // The world folder itself is canonical, so a folder that resolves elsewhere
    // is a link even when the entry above does not look like one.
    match folder.canonicalize() {
        Ok(resolved) if resolved == folder => {}
        Ok(_) => return (None, vec![linked_folder_warning()]),
        Err(_) => return (None, Vec::new()),
    }
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) => {
            return (
                None,
                vec![format!("The statistics folder could not be listed ({error}).")],
            )
        }
    };
    // Only zero, one, or more than one matters, so stop at the second file
    // instead of holding every path a folder could contain.
    let mut single: Option<PathBuf> = None;
    let mut found = 0usize;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                warnings.push(format!(
                    "Part of the statistics folder could not be read ({error})."
                ));
                continue;
            }
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_stats_name(name) {
            continue;
        }
        let path = entry.path();
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        found += 1;
        if found == 1 {
            single = Some(path);
        } else {
            break;
        }
    }
    let Some(path) = single.filter(|_| found == 1) else {
        if found > 1 {
            warnings.push(
                "This world records statistics for more than one player, so no single set is shown."
                    .to_string(),
            );
        }
        return (None, warnings);
    };
    let read_from = format!("stats/{}", file_name(&path));
    let (stats, mut stats_warnings) = read_one(&path, &read_from);
    warnings.append(&mut stats_warnings);
    (stats, warnings)
}

fn linked_folder_warning() -> String {
    "The statistics folder is a link, so statistics are not shown.".to_string()
}

/// Statistics from a backup ZIP, plus any warnings.
pub(super) fn backup_stats(archive: &mut ZipArchive<File>) -> (Option<WorldStats>, Vec<String>) {
    let mut names = Vec::new();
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
        if let Some(rest) = name.strip_prefix("stats/") {
            if is_stats_name(rest) {
                names.push(name);
            }
        }
    }
    if names.len() > 1 {
        warnings.push(
            "This backup records statistics for more than one player, so no single set is shown."
                .to_string(),
        );
        return (None, warnings);
    }
    let Some(name) = names.pop() else {
        return (None, warnings);
    };
    let read = super::read_zip_entry(archive, &name, MAX_STATS_BYTES)
        .and_then(|bytes| parse_document(&bytes, &name));
    match read {
        Ok((stats, mut stats_warnings)) => {
            warnings.append(&mut stats_warnings);
            (Some(stats), warnings)
        }
        Err(error) => {
            warnings.push(format!("{name} could not be read ({error:#})."));
            (None, warnings)
        }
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
    let (blocks_mined, mined_top) = mined_breakdown(stats, &mut warnings);
    let killed_top = killed_breakdown(stats, &mut warnings);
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
            mined_top,
            killed_top,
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
    (0..=MAX_EXACT_TOTAL).contains(&number).then_some(number)
}

fn too_many_mobs(warnings: &mut Vec<String>) {
    warnings.push(format!(
        "More than {MAX_COUNTED_ENTRIES} mobs are listed, so the most killed are not shown."
    ));
}

fn too_many_blocks(warnings: &mut Vec<String>) {
    warnings.push(format!(
        "More than {MAX_COUNTED_ENTRIES} blocks are listed, so mined blocks are not shown."
    ));
}

/// The mined total and the busiest blocks, in one place so the entry cap is
/// applied to both. An oversized map yields neither.
fn mined_breakdown(
    stats: &Map<String, Value>,
    warnings: &mut Vec<String>,
) -> (Option<i64>, Vec<StatEntry>) {
    match stats.get("minecraft:mined").and_then(Value::as_object) {
        Some(mined) if mined.len() <= MAX_COUNTED_ENTRIES => (
            sum_exact(mined.values(), warnings),
            top_entries(mined.iter().map(|(id, value)| (id.clone(), value))),
        ),
        Some(_) => {
            too_many_blocks(warnings);
            (None, Vec::new())
        }
        None => {
            if legacy_entries(stats, "stat.mineBlock.").count() > MAX_COUNTED_ENTRIES {
                too_many_blocks(warnings);
                return (None, Vec::new());
            }
            let total = sum_exact(
                legacy_entries(stats, "stat.mineBlock.").map(|(_, value)| value),
                warnings,
            );
            (total, top_entries(legacy_entries(stats, "stat.mineBlock.")))
        }
    }
}

/// The busiest killed mobs, refusing an unreasonably long map the same way.
fn killed_breakdown(stats: &Map<String, Value>, warnings: &mut Vec<String>) -> Vec<StatEntry> {
    match stats.get("minecraft:killed").and_then(Value::as_object) {
        Some(killed) if killed.len() <= MAX_COUNTED_ENTRIES => {
            top_entries(killed.iter().map(|(id, value)| (id.clone(), value)))
        }
        Some(_) => {
            too_many_mobs(warnings);
            Vec::new()
        }
        None => {
            if legacy_entries(stats, "stat.killEntity.").count() > MAX_COUNTED_ENTRIES {
                too_many_mobs(warnings);
                return Vec::new();
            }
            top_entries(legacy_entries(stats, "stat.killEntity."))
        }
    }
}

/// Entries of the older flat layout whose keys start with `prefix`, keyed by the
/// rest of the key.
fn legacy_entries<'a>(
    stats: &'a Map<String, Value>,
    prefix: &'static str,
) -> impl Iterator<Item = (String, &'a Value)> {
    stats
        .iter()
        .filter_map(move |(key, value)| {
            key.strip_prefix(prefix).map(|rest| (rest.to_string(), value))
        })
}

/// The busiest recorded entries, longest first, ties by identifier so the same
/// file always reads the same. Entries with no positive count are left out.
fn top_entries<'a>(entries: impl Iterator<Item = (String, &'a Value)>) -> Vec<StatEntry> {
    let mut counted: Vec<StatEntry> = entries
        .filter_map(|(id, value)| {
            let count = non_negative(value)?;
            (count > 0).then_some(StatEntry { id, count })
        })
        .collect();
    counted.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.id.cmp(&b.id)));
    counted.truncate(TOP_ENTRIES);
    counted
}

/// A total only when at least one count was recorded and the sum stayed exact.
fn sum_exact<'a>(
    values: impl Iterator<Item = &'a Value>,
    warnings: &mut Vec<String>,
) -> Option<i64> {
    let mut total: Option<i64> = None;
    for value in values {
        let Some(count) = non_negative(value) else {
            continue;
        };
        total = match total {
            None => Some(count),
            Some(sum) => match sum.checked_add(count) {
                Some(next) if next <= MAX_EXACT_TOTAL => Some(next),
                _ => {
                    warnings.push(
                        "The recorded block count is larger than Twilight will show.".to_string(),
                    );
                    return None;
                }
            },
        };
    }
    total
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
    fn lists_the_busiest_mined_blocks() {
        let document = br#"{"stats":{"minecraft:mined":{"minecraft:stone":64,"minecraft:dirt":120,"minecraft:oak_log":120,"minecraft:sand":3,"minecraft:gravel":1,"minecraft:coal_ore":9,"minecraft:iron_ore":2}}}"#;
        let (stats, warnings) = parse_document(document, "stats/f.json").unwrap();
        let ids: Vec<&str> = stats.mined_top.iter().map(|entry| entry.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "minecraft:dirt",
                "minecraft:oak_log",
                "minecraft:stone",
                "minecraft:coal_ore",
                "minecraft:sand"
            ]
        );
        assert_eq!(stats.mined_top[0].count, 120);
        assert_eq!(stats.blocks_mined, Some(319));
        assert!(warnings.is_empty());
    }

    #[test]
    fn lists_the_most_killed_mobs_from_the_older_layout() {
        let document = br#"{"stats":{"stat.killEntity.Zombie":12,"stat.killEntity.Creeper":30,"stat.mobKills":42}}"#;
        let (stats, _) = parse_document(document, "stats/g.json").unwrap();
        assert_eq!(stats.killed_top.len(), 2);
        assert_eq!(stats.killed_top[0].id, "Creeper");
        assert_eq!(stats.killed_top[0].count, 30);
        assert_eq!(stats.mobs_killed, Some(42));
    }

    #[test]
    fn a_breakdown_leaves_out_entries_without_a_count() {
        let document = br#"{"stats":{"minecraft:killed":{"minecraft:zombie":0,"minecraft:skeleton":-2,"minecraft:creeper":4}}}"#;
        let (stats, _) = parse_document(document, "stats/h.json").unwrap();
        assert_eq!(stats.killed_top.len(), 1);
        assert_eq!(stats.killed_top[0].id, "minecraft:creeper");
        assert_eq!(stats.killed_top[0].count, 4);
    }

    #[test]
    fn a_document_without_stats_is_an_error() {
        assert!(parse_document(b"{\"DataVersion\":1}", "stats/d.json").is_err());
        assert!(parse_document(b"not json", "stats/d.json").is_err());
    }

    #[test]
    fn refuses_an_oversized_statistics_file() {
        // A valid document padded past the cap: without the size check this
        // parses, so the test only passes while the cap is enforced.
        let mut document = modern(400, 2, 300);
        document.resize(MAX_STATS_BYTES + 1, b' ');
        assert!(parse_document(&document, "stats/e.json").is_err());
    }

    #[test]
    fn a_map_without_a_count_has_no_total() {
        let mut stats = Map::new();
        stats.insert("minecraft:mined".to_string(), Value::Object(Map::new()));
        let mut ignored = Map::new();
        ignored.insert("minecraft:stone".to_string(), Value::from(-4));
        stats.insert("minecraft:dummy".to_string(), Value::Object(ignored));

        let mut warnings = Vec::new();
        let (total, top) = mined_breakdown(&stats, &mut warnings);
        assert_eq!(total, None);
        assert!(top.is_empty());
        assert!(warnings.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_linked_statistics_folder() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("a.json"), modern(400, 2, 300)).unwrap();
        let world = paths.saves_dir("p1").unwrap().join("Harbour");
        std::fs::create_dir_all(&world).unwrap();
        std::os::unix::fs::symlink(&outside, world.join("stats")).unwrap();

        let (stats, warnings) = world_stats(&world);
        assert!(stats.is_none());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn an_oversized_map_yields_no_total_and_no_breakdown() {
        let mut mined = Map::new();
        for index in 0..=MAX_COUNTED_ENTRIES {
            mined.insert(format!("minecraft:block{index}"), Value::from(1));
        }
        let mut stats = Map::new();
        stats.insert("minecraft:mined".to_string(), Value::Object(mined.clone()));
        stats.insert("minecraft:killed".to_string(), Value::Object(mined));

        let mut warnings = Vec::new();
        let (total, top) = mined_breakdown(&stats, &mut warnings);
        assert_eq!(total, None);
        assert!(top.is_empty());
        assert!(killed_breakdown(&stats, &mut warnings).is_empty());
        assert_eq!(warnings.len(), 2);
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
