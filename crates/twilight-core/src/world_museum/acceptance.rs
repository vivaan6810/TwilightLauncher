//! The World Museum acceptance matrix: every row the museum draws, on every
//! fixture layout, read through the same entry points the app calls.
//!
//! A fixture is a world on disk or a backup ZIP of one. [`rows`] mirrors the fact
//! grid and [`body`] mirrors the text below it, in the order
//! `src/components/world-museum/WorldMuseum.tsx` draws them, so each test asserts
//! the whole museum as a list of lines instead of one field at a time. A row that
//! gains a value, loses one, or gains a wrong one changes exactly one expectation.
//!
//! The two facts that come from the entry rather than the world — `Edition` and
//! `Last modified` for a world, `Kind` and `Backed up` for a backup — are asserted
//! in `tests/museum_smoke.py`, because they belong to the list the museum was
//! opened from. `docs/museum-acceptance.md` is the same matrix as a table, and it
//! is what to update when a row changes.

use super::surface::SurfaceMarker;
use super::tests::{
    icon_field, int_field, level_dat, named, string_field, world_root, write_stats, write_world,
};
use super::{backup_facts, world_facts, WorldFacts};
use crate::paths::LauncherPaths;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// The component, as text
// ---------------------------------------------------------------------------

/// The fact grid, in the order the museum pushes rows: `Label: value`.
///
/// `title` is the name the museum was opened under and `edition` is the profile's
/// Minecraft version, because the component hides a version row that would only
/// repeat the edition it already shows.
fn rows(facts: &WorldFacts, title: &str, edition: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(version) = &facts.version_name {
        if Some(version.as_str()) != edition {
            out.push(format!("Minecraft version: {version}"));
        }
    }
    // `Read from` names every file behind the rows, in the order they were read.
    let mut sources: Vec<&str> = vec![facts.read_from.as_str()];
    if let Some(stats) = &facts.stats {
        sources.push(&stats.read_from);
    }
    if let Some(advancements) = &facts.advancements {
        sources.push(&advancements.read_from);
    }
    let mut unique: Vec<&str> = Vec::new();
    for source in sources {
        if !unique.contains(&source) {
            unique.push(source);
        }
    }
    let mut listed: Vec<String> = unique.iter().map(|source| source.to_string()).collect();
    if facts.recovered {
        if let Some(first) = listed.first_mut() {
            *first = format!("{first} (older copy)");
        }
    }
    out.push(format!("Read from: {}", listed.join(", ")));
    if let Some(name) = &facts.level_name {
        if name != title {
            out.push(format!("Level name: {name}"));
        }
    }
    match &facts.game_mode {
        Some(mode) if facts.hardcore == Some(true) => {
            out.push(format!("Game mode: {mode} · Hardcore"));
        }
        Some(mode) => out.push(format!("Game mode: {mode}")),
        // The game type can be missing or unknown; the recorded flag cannot.
        None if facts.hardcore == Some(true) => out.push("Hardcore: On".to_string()),
        None => {}
    }
    if let Some(spawn) = &facts.spawn {
        out.push(format!("Spawn point: {}, {}, {}", spawn.x, spawn.y, spawn.z));
    }
    out
}

/// The statistics containers, in the order Settings-shaped groups hold them.
fn groups(facts: &WorldFacts) -> Vec<String> {
    let Some(stats) = &facts.stats else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut activity = Vec::new();
    if let Some(ticks) = stats.play_ticks {
        activity.push(format!("Play time: {}", play_time(ticks)));
    }
    if let Some(deaths) = stats.deaths {
        activity.push(format!("Deaths: {}", count(deaths)));
    }
    if let Some(jumps) = stats.jumps {
        activity.push(format!("Jumps: {}", count(jumps)));
    }
    if !activity.is_empty() {
        out.push("Activity".to_string());
        out.extend(activity);
    }
    if let Some(walked) = stats.walk_centimetres {
        out.push("Travel".to_string());
        out.push(format!("Distance walked: {}", distance(walked)));
    }
    if stats.blocks_mined.is_some() || !stats.mined_top.is_empty() {
        out.push("Mining".to_string());
        if let Some(mined) = stats.blocks_mined {
            out.push(format!("Blocks mined: {}", count(mined)));
        }
        if !stats.mined_top.is_empty() {
            out.push("Most mined blocks".to_string());
            for entry in &stats.mined_top {
                out.push(format!("{} {}", stat_id(&entry.id), count(entry.count)));
            }
        }
    }
    if stats.mobs_killed.is_some() || !stats.killed_top.is_empty() {
        out.push("Combat".to_string());
        if let Some(killed) = stats.mobs_killed {
            out.push(format!("Mobs killed: {}", count(killed)));
        }
        if !stats.killed_top.is_empty() {
            out.push("Most killed mobs".to_string());
            for entry in &stats.killed_top {
                out.push(format!("{} {}", stat_id(&entry.id), count(entry.count)));
            }
        }
    }
    out
}

/// The advancement grid: its counts, every tile it draws, then its source file.
fn advancements(facts: &WorldFacts) -> Vec<String> {
    let Some(facts) = &facts.advancements else {
        return Vec::new();
    };
    let mut out = vec![
        "Advancements".to_string(),
        format!(
            "{} of {} recorded",
            count(facts.completed),
            count(facts.recorded)
        ),
    ];
    if facts.completed_ids.is_empty() {
        out.push("The file records no completed advancements.".to_string());
    } else {
        for id in &facts.completed_ids {
            out.push(advancement_name(id));
        }
    }
    out.push(facts.read_from.clone());
    let hidden = facts.completed - facts.completed_ids.len() as i64;
    if hidden > 0 {
        out.push(format!(
            "{} recorded but not drawn.",
            plural(hidden, "further advancement is", "further advancements are")
        ));
    }
    out
}

/// Everything below the statistics: the closing lines of the left column, the
/// warnings, and then the map with its tabs, totals and points.
fn body(facts: &WorldFacts) -> Vec<String> {
    let mut out = Vec::new();
    if facts.chunks.is_none() {
        if !facts.markers.is_empty() {
            let listed: Vec<&SurfaceMarker> = facts.markers.iter().collect();
            out.push(format!("Recorded points: {}", points(&listed)));
        }
        if facts.warnings.is_empty() {
            out.push("No chunks recorded.".to_string());
        }
    }
    out.extend(facts.warnings.iter().cloned());
    let Some(map) = &facts.chunks else {
        out.push("No chunk map was recorded for this world.".to_string());
        return out;
    };
    // Every dimension with regions gets a tab; the first one is what is drawn.
    let layers: Vec<&super::chunks::DimensionMap> = map
        .dimensions
        .iter()
        .filter(|dimension| !dimension.regions.is_empty())
        .collect();
    if layers.is_empty() {
        out.push("No chunk map was recorded for this world.".to_string());
        return out;
    }
    out.push("World map".to_string());
    for dimension in &layers {
        out.push(dimension_name(&dimension.source));
    }
    let first = layers[0];
    // The sampler colours one source; a second tab that is also the overworld
    // must not claim those colours.
    let sampled = map.surface_source.as_deref().map_or_else(
        || dimension_name(&first.source) == "Overworld",
        |source| source == first.source,
    );
    match (sampled, &map.surface) {
        (true, Some(window)) => out.push(format!(
            "{} of {} coloured in {}. Colours are Twilight's own palette, read from this world's blocks.",
            count(window.sampled),
            plural(window.available, "chunk", "chunks"),
            plural(window.regions, "region", "regions")
        )),
        _ => out.push(format!(
            "{} in {}. No block colours could be read for this dimension.",
            plural(first.chunks, "chunk", "chunks"),
            plural(first.regions.len() as i64, "region", "regions")
        )),
    }
    if dimension_name(&first.source) == "Overworld" && !facts.markers.is_empty() {
        let listed: Vec<&SurfaceMarker> = facts.markers.iter().collect();
        out.push(points(&listed));
    }
    let placed: Vec<String> = facts
        .manual_markers
        .iter()
        .filter(|marker| marker.dimension == first.source)
        .map(|marker| {
            format!(
                "{} {}, {}",
                marker.name,
                count(js_round(marker.x) as i64),
                count(js_round(marker.z) as i64)
            )
        })
        .collect();
    if !placed.is_empty() {
        out.push(format!("Your markers: {}", placed.join(" · ")));
    }
    out
}

/// `minecraft:story/mine_stone` as the tile names it. Mirrors `formatAdvancementName`.
fn advancement_name(id: &str) -> String {
    stat_id(id)
        .split('/')
        // Every word of the identifier is titled: `mine_stone` is "Mine Stone".
        .map(|part| {
            part.split('_')
                .map(|word| {
                    let mut letters = word.chars();
                    match letters.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + letters.as_str(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<String>>()
                .join(" ")
        })
        .collect::<Vec<String>>()
        .join(" · ")
}

/// `Spawn 12, -34 · Player 40, 8`: the points the map draws, named by hover.
fn points(markers: &[&SurfaceMarker]) -> String {
    markers
        .iter()
        .map(|marker| {
            format!(
                "{} {}, {}",
                marker.name,
                count(js_round(marker.x) as i64),
                count(js_round(marker.z) as i64)
            )
        })
        .collect::<Vec<String>>()
        .join(" · ")
}

/// The dimension folder as a player knows it. Mirrors `formatDimension`.
fn dimension_name(source: &str) -> String {
    match source {
        "region" | "dimensions/minecraft/overworld/region" => "Overworld".to_string(),
        "DIM-1/region" | "dimensions/minecraft/the_nether/region" => "Nether".to_string(),
        "DIM1/region" | "dimensions/minecraft/the_end/region" => "The End".to_string(),
        _ => match source
            .strip_prefix("dimensions/")
            .and_then(|rest| rest.split_once('/'))
            .map(|(_, rest)| rest)
            .and_then(|rest| rest.strip_suffix("/region"))
        {
            Some(rest) => rest.replace('_', " "),
            None => source.to_string(),
        },
    }
}

/// A whole number with thousands separators. Mirrors `formatCount`.
fn count(value: i64) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    format!("{sign}{out}")
}

/// A count with its noun. Mirrors `counted`.
fn plural(value: i64, one: &str, many: &str) -> String {
    format!("{} {}", count(value), if value == 1 { one } else { many })
}

/// `Math.round`: the nearest whole number, with a half rounded upward. Rust's
/// `round` rounds a half away from zero, which differs for negative halves.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// Ticks at 20 to the second. Mirrors `formatPlayTime`.
fn play_time(ticks: i64) -> String {
    let minutes = ticks / 1200;
    if minutes < 1 {
        return "Less than a minute".to_string();
    }
    let days = minutes / 1440;
    let hours = (minutes % 1440) / 60;
    let rest = minutes % 60;
    if days > 0 {
        return if hours > 0 {
            format!("{days}d {hours}h")
        } else {
            format!("{days}d")
        };
    }
    if hours > 0 {
        return if rest > 0 {
            format!("{hours}h {rest}m")
        } else {
            format!("{hours}h")
        };
    }
    format!("{rest}m")
}

/// Centimetres as metres, or kilometres past a kilometre. Mirrors
/// `formatDistance`.
fn distance(centimetres: i64) -> String {
    if centimetres < 100 {
        return format!("{} cm", count(centimetres));
    }
    let metres = centimetres / 100;
    if metres < 1000 {
        return format!("{} m", count(metres));
    }
    let tenths = metres / 100;
    // `(tenths / 10).toFixed(1)` in the component: a plain number, no separators,
    // and a trailing `.0` trimmed away.
    if tenths % 10 == 0 {
        format!("{} km", tenths / 10)
    } else {
        format!("{}.{} km", tenths / 10, tenths % 10)
    }
}

/// The identifier without its namespace. Mirrors `formatStatId`.
fn stat_id(id: &str) -> String {
    id.strip_prefix("minecraft:")
        .or_else(|| id.strip_prefix("minecraft."))
        .unwrap_or(id)
        .to_string()
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

/// An NBT string: `u16` length, then the bytes.
fn string(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as u16).to_be_bytes());
    out.extend_from_slice(value.as_bytes());
}

/// A named tag header, appended: tag byte, `u16` name length, name.
fn push_named(out: &mut Vec<u8>, tag: u8, name: &str) {
    out.push(tag);
    string(out, name);
}

/// A region file with the given chunk indices pointing at one stone chunk, so a
/// window can hold more than one coloured square.
///
/// `village` adds the structure start 1.18+ records at the root of the chunk.
fn region_bytes(occupied: &[usize], village: bool) -> Vec<u8> {
    let mut payload = vec![10u8];
    string(&mut payload, "");
    push_named(&mut payload, 9, "sections");
    payload.push(10);
    payload.extend_from_slice(&1i32.to_be_bytes());
    push_named(&mut payload, 1, "Y");
    payload.push(0);
    push_named(&mut payload, 10, "block_states");
    push_named(&mut payload, 9, "palette");
    payload.push(10);
    payload.extend_from_slice(&1i32.to_be_bytes());
    push_named(&mut payload, 8, "Name");
    string(&mut payload, "minecraft:stone");
    // End the palette entry, the block states and the section.
    payload.extend_from_slice(&[0, 0, 0]);
    if village {
        push_named(&mut payload, 10, "structures");
        push_named(&mut payload, 10, "starts");
        push_named(&mut payload, 10, "minecraft:village");
        push_named(&mut payload, 3, "ChunkX");
        payload.extend_from_slice(&0i32.to_be_bytes());
        push_named(&mut payload, 3, "ChunkZ");
        payload.extend_from_slice(&0i32.to_be_bytes());
        // End the village, the starts, and the structures.
        payload.extend_from_slice(&[0, 0, 0]);
    }
    // End the root compound.
    payload.push(0);

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&payload).unwrap();
    let compressed = encoder.finish().unwrap();

    // Two header sectors, then the chunk at sector 2, one sector long.
    let mut file = vec![0u8; 8192];
    for index in occupied {
        let at = index * 4;
        file[at] = 0;
        file[at + 1] = 0;
        file[at + 2] = 2;
        file[at + 3] = 1;
    }
    let mut record = Vec::new();
    record.extend_from_slice(&((compressed.len() + 1) as u32).to_be_bytes());
    record.push(2);
    record.extend_from_slice(&compressed);
    assert!(record.len() <= 4096, "the chunk must fit in one sector");
    file.extend_from_slice(&record);
    file
}

/// A region file with a stone chunk and the village it recorded.
fn region_file(occupied: &[usize]) -> Vec<u8> {
    region_bytes(occupied, true)
}

fn write_region(paths: &LauncherPaths, world: &str, folder: &str, name: &str, bytes: &[u8]) {
    let dir = paths.saves_dir("p1").unwrap().join(world).join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), bytes).unwrap();
}

fn write_advancements(directory: &Path, name: &str, document: &str) {
    let folder = directory.join("advancements");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(name), document).unwrap();
}

/// `Data.Version.Name`, the edition that last saved the world.
fn version_field(name: &str) -> Vec<u8> {
    let mut inner = string_field("Name", name);
    inner.push(0);
    named(10, "Version", &inner)
}

fn hardcore_field(on: bool) -> Vec<u8> {
    named(1, "hardcore", &[u8::from(on)])
}

/// The rich fixture: every fact a world can record, a coloured window with a
/// marker, statistics with both breakdowns, and advancements.
fn legacy_world(paths: &LauncherPaths) -> PathBuf {
    let dir = write_world(
        paths,
        "Harbour",
        "level.dat",
        &level_dat(&[
            string_field("LevelName", "Harbour Bay"),
            version_field("1.21.4"),
            int_field("GameType", 0),
            hardcore_field(true),
            int_field("SpawnX", 12),
            int_field("SpawnY", 70),
            int_field("SpawnZ", -34),
            icon_field(),
        ]),
    );
    write_region(paths, "Harbour", "region", "r.0.0.mca", &region_file(&[0, 1, 32]));
    write_stats(
        &dir,
        "069a.json",
        r#"{"stats":{"minecraft:custom":{"minecraft:play_time":72000,"minecraft:deaths":4,"minecraft:walk_one_cm":1500,"minecraft:jump":42,"minecraft:mob_kills":7},"minecraft:mined":{"minecraft:stone":64,"minecraft:dirt":36},"minecraft:killed":{"minecraft:zombie":7}}}"#,
    );
    write_advancements(
        &dir,
        "069a.json",
        r#"{"minecraft:story/root":{"done":true},"minecraft:story/mine_stone":{"done":true},"minecraft:story/smelt_iron":{"done":false}}"#,
    );
    dir
}

// ---------------------------------------------------------------------------
// The matrix: one test per fixture
// ---------------------------------------------------------------------------

#[test]
fn a_legacy_world_shows_every_row_it_records() {
    let (_temp, paths) = world_root();
    legacy_world(&paths);

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(
        rows(&facts, "Harbour", Some("1.20.1")),
        vec![
            "Minecraft version: 1.21.4",
            "Read from: level.dat, stats/069a.json, advancements/069a.json",
            "Level name: Harbour Bay",
            "Game mode: Survival · Hardcore",
            "Spawn point: 12, 70, -34",
        ]
    );
    // Totals sit in their own groups, each breakdown folded away until asked for.
    assert_eq!(
        groups(&facts),
        vec![
            "Activity",
            "Play time: 1h",
            "Deaths: 4",
            "Jumps: 42",
            "Travel",
            "Distance walked: 15 m",
            "Mining",
            "Blocks mined: 100",
            "Most mined blocks",
            "stone 64",
            "dirt 36",
            "Combat",
            "Mobs killed: 7",
            "Most killed mobs",
            "zombie 7",
        ]
    );
    // The grid draws what was finished, named, and names the file it came from.
    assert_eq!(
        advancements(&facts),
        vec![
            "Advancements",
            "2 of 3 recorded",
            "Story · Mine Stone",
            "Story · Root",
            "advancements/069a.json",
        ]
    );
    // The map names its dimensions, says how much of the world it coloured, and
    // draws only the points the world records: no structure is classified.
    assert_eq!(
        body(&facts),
        vec![
            "World map",
            "Overworld",
            "3 of 3 chunks coloured in 1 region. Colours are Twilight's own palette, read from this world's blocks.",
            "Spawn 12, -34",
        ]
    );
    assert!(facts.icon.is_some(), "the icon comes from level.dat");
}

#[test]
fn the_edition_is_not_repeated_when_it_already_matches() {
    let (_temp, paths) = world_root();
    legacy_world(&paths);

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    // The museum already says Minecraft Java 1.21.4 for the instance, so the
    // level data must not add a second row.
    let without = rows(&facts, "Harbour", Some("1.21.4"));
    assert!(!without.iter().any(|row| row.starts_with("Minecraft version")), "{without:?}");
    // A backup has no edition of its own, so there the row is the only one.
    assert!(rows(&facts, "Harbour", None).iter().any(|row| row == "Minecraft version: 1.21.4"));
}

#[test]
fn a_modern_world_names_its_dimensions() {
    let (_temp, paths) = world_root();
    write_world(
        &paths,
        "Harbour",
        "level.dat",
        &level_dat(&[string_field("LevelName", "Harbour"), int_field("GameType", 3)]),
    );
    write_region(
        &paths,
        "Harbour",
        "dimensions/minecraft/overworld/region",
        "r.0.0.mca",
        &region_file(&[0, 1, 32]),
    );
    write_region(
        &paths,
        "Harbour",
        "dimensions/minecraft/the_nether/region",
        "r.0.0.mca",
        &region_file(&[0]),
    );
    write_region(
        &paths,
        "Harbour",
        "dimensions/twilight/hollow/region",
        "r.0.0.mca",
        &region_bytes(&[0], false),
    );

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(
        rows(&facts, "Harbour", Some("1.21.4")),
        vec!["Read from: level.dat", "Game mode: Spectator"]
    );
    assert_eq!(
        body(&facts),
        vec![
            "World map",
            "Overworld",
            "Nether",
            "hollow",
            "3 of 3 chunks coloured in 1 region. Colours are Twilight's own palette, read from this world's blocks.",
        ],
        "every dimension is a tab, and the overworld tab is the one drawn"
    );
}

#[test]
fn a_world_without_an_overworld_says_it_has_no_surface() {
    let (_temp, paths) = world_root();
    write_world(
        &paths,
        "Harbour",
        "level.dat",
        &level_dat(&[
            int_field("SpawnX", 12),
            int_field("SpawnY", 70),
            int_field("SpawnZ", -34),
        ]),
    );
    write_region(&paths, "Harbour", "DIM-1/region", "r.0.0.mca", &region_file(&[0]));

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(
        rows(&facts, "Harbour", Some("1.21.4")),
        vec!["Read from: level.dat", "Spawn point: 12, 70, -34"]
    );
    assert_eq!(
        body(&facts),
        vec![
            "World map",
            "Nether",
            "1 chunk in 1 region. No block colours could be read for this dimension.",
        ],
        "the spawn is a fact row, not a point on a dimension it does not belong to"
    );
}

#[test]
fn a_recovered_level_names_the_older_copy() {
    let (_temp, paths) = world_root();
    write_world(&paths, "Harbour", "level.dat", b"not gzip");
    write_world(
        &paths,
        "Harbour",
        "level.dat_old",
        &level_dat(&[string_field("LevelName", "Older Harbour")]),
    );

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(
        rows(&facts, "Harbour", None),
        vec![
            "Read from: level.dat_old (older copy)",
            "Level name: Older Harbour",
        ]
    );
    // A warning replaces the absence line rather than sitting beside it: the
    // reason there are no chunks is the more useful sentence.
    let lines = body(&facts);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("level.dat could not be read"),
        "{}",
        lines[0]
    );
    assert_eq!(lines[1], "No chunk map was recorded for this world.");
}

#[test]
fn a_world_with_nothing_to_show_says_so_quietly() {
    let (_temp, paths) = world_root();
    write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(rows(&facts, "Harbour", None), vec!["Read from: level.dat"]);
    assert_eq!(
        body(&facts),
        vec!["No chunks recorded.", "No chunk map was recorded for this world."]
    );
    assert!(facts.icon.is_none());
}

#[test]
fn hardcore_is_said_even_without_a_game_type() {
    let (_temp, paths) = world_root();
    write_world(&paths, "Harbour", "level.dat", &level_dat(&[hardcore_field(true)]));

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    // The game type can be missing; the recorded Hardcore flag still is not.
    assert_eq!(
        rows(&facts, "Harbour", None),
        vec!["Read from: level.dat", "Hardcore: On"]
    );
    assert_eq!(
        body(&facts),
        vec!["No chunks recorded.", "No chunk map was recorded for this world."]
    );
}

#[test]
fn two_players_are_ambiguous_rather_than_guessed() {
    let (_temp, paths) = world_root();
    let dir = write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
    for name in ["069a.json", "8c1b.json"] {
        write_stats(
            &dir,
            name,
            r#"{"stats":{"minecraft:custom":{"minecraft:deaths":1}}}"#,
        );
        write_advancements(&dir, name, r#"{"minecraft:story/root":{"done":true}}"#);
    }

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(
        rows(&facts, "Harbour", None),
        vec!["Read from: level.dat"],
        "neither player's rows may be shown"
    );
    assert!(groups(&facts).is_empty(), "no player's totals may be shown");
    assert!(advancements(&facts).is_empty(), "no player's grid may be shown");
    assert_eq!(
        body(&facts),
        vec![
            "This world records statistics for more than one player, so no single set is shown.",
            "This world records advancements for more than one player, so no set is shown.",
            "No chunk map was recorded for this world.",
        ]
    );
}

#[test]
fn a_surface_wider_than_a_screen_is_still_drawn() {
    let (_temp, paths) = world_root();
    write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
    write_region(
        &paths,
        "Harbour",
        "region",
        "r.0.0.mca",
        &region_bytes(&[0], false),
    );
    write_region(
        &paths,
        "Harbour",
        "region",
        "r.20.20.mca",
        &region_bytes(&[0], false),
    );

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    // The map pans and zooms, so a window wider than the viewport is drawn
    // rather than refused: no size cap may leave a world unreadable.
    assert_eq!(
        body(&facts),
        vec![
            "World map",
            "Overworld",
            "2 of 2 chunks coloured in 2 regions. Colours are Twilight's own palette, read from this world's blocks.",
        ],
        "two regions 640 chunks apart are both sampled"
    );
}

#[test]
fn a_marker_the_user_placed_is_drawn_on_its_own_dimension() {
    let (_temp, paths) = world_root();
    legacy_world(&paths);
    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert!(facts.manual_markers.is_empty(), "nothing is invented up front");

    crate::world_museum::markers::add(&paths, &facts.markers_key, "Harbour Gate", "region", 40.0, -8.0)
        .unwrap();
    crate::world_museum::markers::add(
        &paths,
        &facts.markers_key,
        "Nether Hub",
        "DIM-1/region",
        8.0,
        8.0,
    )
    .unwrap();

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    assert_eq!(facts.manual_markers.len(), 2, "both are kept for the entry");
    let lines = body(&facts);
    // The overworld tab draws the overworld marker and says whose it is; the
    // nether marker belongs to a dimension this tab does not show.
    assert!(
        lines.contains(&"Your markers: Harbour Gate 40, -8".to_string()),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|line| line.contains("Nether Hub")), "{lines:?}");
    // The world itself is never written to: only the launcher's cache changed.
    assert!(facts.markers.iter().all(|marker| marker.kind != "manual"));
}

#[test]
fn colours_belong_to_the_folder_that_was_sampled() {
    let (_temp, paths) = world_root();
    write_world(&paths, "Harbour", "level.dat", &level_dat(&[]));
    // Both overworld layouts, each with its own chunk. The sampler picks one,
    // and only that tab may draw the colours it read.
    write_region(&paths, "Harbour", "region", "r.0.0.mca", &region_file(&[0]));
    write_region(
        &paths,
        "Harbour",
        "dimensions/minecraft/overworld/region",
        "r.0.0.mca",
        &region_bytes(&[0], false),
    );

    let facts = world_facts(&paths, "p1", "Harbour").unwrap();
    let map = facts.chunks.as_ref().unwrap();
    let sources: Vec<&str> = map.dimensions.iter().map(|dimension| dimension.source.as_str()).collect();
    assert!(sources.contains(&"region"), "{sources:?}");
    assert!(sources.contains(&"dimensions/minecraft/overworld/region"), "{sources:?}");
    let sampled = map.surface_source.as_deref().expect("one overworld folder was sampled");
    assert!(sources.contains(&sampled), "{sampled} is a real dimension");
    // The other overworld tab reports no colours instead of borrowing them.
    let lines = body(&facts);
    let first = map.dimensions[0].source.as_str();
    if first == sampled {
        assert!(lines.iter().any(|line| line.contains("coloured in")), "{lines:?}");
    } else {
        assert!(
            lines.iter().any(|line| line.contains("No block colours could be read")),
            "{lines:?}"
        );
    }
}

#[test]
fn a_backup_shows_the_same_museum_as_the_world_it_came_from() {
    let (_temp, paths) = world_root();
    legacy_world(&paths);
    let world = world_facts(&paths, "p1", "Harbour").unwrap();
    let save = crate::snapshots::save(&paths, "p1", "Played", "Harbour").unwrap();

    let backup = backup_facts(&paths, save.id).unwrap();
    // A backup stores the same files, so every row and every line must match.
    assert_eq!(rows(&backup, "Harbour", None), rows(&world, "Harbour", None));
    assert_eq!(groups(&backup), groups(&world));
    assert_eq!(advancements(&backup), advancements(&world));
    assert_eq!(body(&backup), body(&world));
    assert_eq!(backup.icon, world.icon);
}
