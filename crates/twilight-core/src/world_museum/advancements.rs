//! Read-only advancement progress for one world.
//!
//! Vanilla keeps it beside the level data in `advancements/<player>.json`: one
//! entry per advancement, with `done: true` once the player completed it. Only
//! those flags are counted. Twilight does not download the game's advancement
//! list, so it reports what the file records and never a fraction of the whole
//! game.

use std::fs::File;
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use zip::ZipArchive;

use super::single_file::{self, Picked};

/// Largest advancements file accepted. A vanilla file is a few kilobytes.
const MAX_ADVANCEMENTS_BYTES: usize = 4 * 1024 * 1024;
/// One entry per advancement; a file with more than this is not believable.
const MAX_ADVANCEMENTS: usize = 20_000;
/// Completed advancements named in the museum's grid. A vanilla file comes
/// nowhere near this; the cap only bounds what one response can carry.
const MAX_LISTED: usize = 300;

/// Progress recorded in one `advancements/<player>.json`.
#[derive(Debug, PartialEq, Serialize)]
pub struct AdvancementFacts {
    /// Advancements the file records as done.
    pub completed: i64,
    /// Every advancement the file has progress for, done or not.
    pub recorded: i64,
    /// Identifiers of the completed advancements, in identifier order, at most
    /// `MAX_LISTED` of them. The museum draws these as its icon grid.
    pub completed_ids: Vec<String>,
    /// `advancements/<player>.json`.
    pub read_from: String,
}

/// Advancement progress for a world in a profile's save folder.
pub(super) fn world_advancements(dir: &Path) -> (Option<AdvancementFacts>, Vec<String>) {
    let mut warnings = Vec::new();
    let picked = single_file::pick(&dir.join("advancements"));
    match picked {
        Picked::Absent => (None, warnings),
        Picked::Unreadable(message) => {
            warnings.push(message);
            (None, warnings)
        }
        Picked::Many => {
            warnings.push(
                "This world records advancements for more than one player, so no set is shown."
                    .to_string(),
            );
            (None, warnings)
        }
        Picked::One { path, name } => {
            let read_from = format!("advancements/{name}");
            let (facts, mut more) = read_one(&path, &read_from);
            warnings.append(&mut more);
            (facts, warnings)
        }
    }
}

/// Advancement progress from a backup ZIP.
pub(super) fn backup_advancements(
    archive: &mut ZipArchive<File>,
) -> (Option<AdvancementFacts>, Vec<String>) {
    let mut names = Vec::new();
    let mut warnings = Vec::new();
    let mut incomplete = false;
    for index in 0..archive.len() {
        let entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(error) => {
                warnings.push(format!("Part of the backup could not be read ({error})."));
                incomplete = true;
                continue;
            }
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        let name = name.replace('\\', "/");
        if let Some(rest) = name.strip_prefix("advancements/") {
            if single_file::is_player_file(rest) {
                names.push(name);
            }
        }
    }
    if incomplete {
        // An unreadable entry could have been another player's file.
        return (None, warnings);
    }
    match names.len() {
        0 => (None, warnings),
        1 => {
            let name = names.remove(0);
            let read = super::read_zip_entry(archive, &name, MAX_ADVANCEMENTS_BYTES)
                .and_then(|bytes| parse_document(&bytes, &name));
            match read {
                Ok(facts) => (Some(facts), warnings),
                Err(error) => {
                    warnings.push(format!("{name} could not be read ({error:#})."));
                    (None, warnings)
                }
            }
        }
        _ => {
            warnings.push(
                "This backup records advancements for more than one player, so no set is shown."
                    .to_string(),
            );
            (None, warnings)
        }
    }
}

fn read_one(path: &Path, read_from: &str) -> (Option<AdvancementFacts>, Vec<String>) {
    let bytes = match super::read_bounded(path, MAX_ADVANCEMENTS_BYTES, read_from) {
        Ok(bytes) => bytes,
        Err(error) => {
            return (
                None,
                vec![format!("{read_from} could not be read ({error:#}).")],
            )
        }
    };
    match parse_document(&bytes, read_from) {
        Ok(facts) => (Some(facts), Vec::new()),
        Err(error) => (
            None,
            vec![format!("{read_from} could not be read ({error:#}).")],
        ),
    }
}

/// Count the entries of one advancements document.
pub(super) fn parse_document(bytes: &[u8], read_from: &str) -> Result<AdvancementFacts> {
    ensure!(
        bytes.len() <= MAX_ADVANCEMENTS_BYTES,
        "{read_from} is larger than 4 MiB"
    );
    let document: Value =
        serde_json::from_slice(bytes).with_context(|| format!("Reading {read_from}"))?;
    let entries = document
        .as_object()
        .with_context(|| format!("{read_from} is not an advancements file"))?;
    ensure!(
        entries.len() <= MAX_ADVANCEMENTS,
        "{read_from} lists more than {MAX_ADVANCEMENTS} advancements"
    );
    let mut completed = 0i64;
    let mut recorded = 0i64;
    let mut completed_ids = Vec::new();
    for (key, value) in entries {
        // The file also carries a top-level `DataVersion`; that is not progress.
        if key == "DataVersion" {
            continue;
        }
        let Some(progress) = value.as_object() else {
            continue;
        };
        if !progress.contains_key("criteria") && !progress.contains_key("done") {
            continue;
        }
        recorded += 1;
        if progress.get("done") == Some(&Value::Bool(true)) {
            completed += 1;
            if completed_ids.len() < MAX_LISTED {
                completed_ids.push(key.clone());
            }
        }
    }
    // Sorted, so the grid does not depend on the order a JSON parser happens to
    // walk the object in.
    completed_ids.sort();
    Ok(AdvancementFacts {
        completed,
        recorded,
        completed_ids,
        read_from: read_from.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::LauncherPaths;

    fn write_world_advancements(paths: &LauncherPaths, world: &str, name: &str, bytes: &[u8]) {
        let folder = paths
            .saves_dir("p1")
            .unwrap()
            .join(world)
            .join("advancements");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), bytes).unwrap();
    }

    #[test]
    fn counts_completed_and_recorded_advancements() {
        let document = br#"{"DataVersion":3953,"minecraft:story/root":{"criteria":{"crafting_table":"2026-01-01 00:00:00 +0000"},"done":true},"minecraft:story/mine_stone":{"criteria":{"get_stone":"2026-01-02 00:00:00 +0000"},"done":true},"minecraft:story/smelt_iron":{"criteria":{},"done":false}}"#;
        let facts = parse_document(document, "advancements/a.json").unwrap();
        assert_eq!(facts.completed, 2);
        assert_eq!(facts.recorded, 3);
        // The grid draws what was finished, in a stable order.
        assert_eq!(
            facts.completed_ids,
            vec!["minecraft:story/mine_stone", "minecraft:story/root"]
        );
        assert_eq!(facts.read_from, "advancements/a.json");
    }

    #[test]
    fn ignores_entries_that_are_not_progress() {
        let document = br#"{"DataVersion":1,"minecraft:story/root":{"done":true},"notes":"hello"}"#;
        let facts = parse_document(document, "advancements/b.json").unwrap();
        assert_eq!(facts.completed, 1);
        assert_eq!(facts.recorded, 1);
    }

    #[test]
    fn a_large_file_lists_a_bounded_number_of_icons() {
        let mut entries = String::from("{");
        for index in 0..(MAX_LISTED + 40) {
            entries.push_str(&format!("\"minecraft:story/{index}\":{{\"done\":true}},"));
        }
        entries.push_str("\"x\":\"y\"}");
        let facts = parse_document(entries.as_bytes(), "advancements/big.json").unwrap();
        assert_eq!(facts.completed, (MAX_LISTED + 40) as i64);
        assert_eq!(facts.completed_ids.len(), MAX_LISTED);
    }

    #[test]
    fn refuses_a_document_that_is_not_an_advancements_file() {
        assert!(parse_document(b"[]", "advancements/c.json").is_err());
        assert!(parse_document(b"not json", "advancements/c.json").is_err());
    }

    #[test]
    fn refuses_an_oversized_file() {
        let mut document = br#"{"minecraft:story/root":{"done":true}}"#.to_vec();
        document.resize(MAX_ADVANCEMENTS_BYTES + 1, b' ');
        assert!(parse_document(&document, "advancements/d.json").is_err());
    }

    #[test]
    fn reads_the_only_advancements_file_in_a_world() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        write_world_advancements(
            &paths,
            "Harbour",
            "069a.json",
            br#"{"minecraft:story/root":{"done":true}}"#,
        );
        let (facts, warnings) =
            world_advancements(&paths.saves_dir("p1").unwrap().join("Harbour"));
        let facts = facts.unwrap();
        assert_eq!(facts.completed, 1);
        assert_eq!(facts.read_from, "advancements/069a.json");
        assert!(warnings.is_empty());
    }

    #[test]
    fn refuses_to_pick_between_two_players() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        write_world_advancements(&paths, "Harbour", "a.json", br#"{}"#);
        write_world_advancements(&paths, "Harbour", "b.json", br#"{}"#);
        let (facts, warnings) =
            world_advancements(&paths.saves_dir("p1").unwrap().join("Harbour"));
        assert!(facts.is_none());
        assert_eq!(warnings.len(), 1);
    }

    #[test]
    fn a_world_without_advancements_has_none() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let world = paths.saves_dir("p1").unwrap().join("Harbour");
        std::fs::create_dir_all(&world).unwrap();
        let (facts, warnings) = world_advancements(&world);
        assert!(facts.is_none());
        assert!(warnings.is_empty());
    }
}
