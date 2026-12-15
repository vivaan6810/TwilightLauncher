//! One player's JSON file inside a world, picked the same way everywhere.
//!
//! Statistics and advancements both live as `<folder>/<player>.json`. Both must
//! follow the same rules: a linked folder or file is not this world's own
//! record, more than one file is ambiguous rather than something to guess at,
//! and a folder that cannot be listed says so instead of looking empty.

use std::path::{Path, PathBuf};

/// What the folder offered.
pub(super) enum Picked {
    /// No folder and no file, which is normal for a world that never recorded
    /// this kind of data.
    Absent,
    One { path: PathBuf, name: String },
    /// More than one player is recorded, so no single file is this world's.
    Many,
    /// The folder could not be read; the message says why.
    Unreadable(String),
}

/// Pick the single `<player>.json` in `folder`, if the folder offers exactly one.
pub(super) fn pick(folder: &Path) -> Picked {
    match folder.symlink_metadata() {
        Ok(meta) if meta.is_symlink() => return Picked::Unreadable(linked(folder)),
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Picked::Unreadable(format!(
                "{} is not a folder, so nothing is read from it.",
                folder.display()
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Picked::Absent,
        Err(error) => return Picked::Unreadable(unreadable(folder, &error.to_string())),
    }
    // The world folder itself is canonical, so a folder that resolves elsewhere
    // is a link even when the entry above does not look like one.
    match folder.canonicalize() {
        Ok(resolved) if resolved == folder => {}
        Ok(_) => return Picked::Unreadable(linked(folder)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Picked::Absent,
        Err(error) => return Picked::Unreadable(unreadable(folder, &error.to_string())),
    }
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => return Picked::Unreadable(unreadable(folder, &error.to_string())),
    };
    // Only zero, one, or more than one matters, so stop at the second file
    // instead of holding every path a folder could contain.
    let mut single: Option<PathBuf> = None;
    let mut found = 0usize;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            // An entry that cannot be read could have been another player's
            // file, so nothing is offered rather than a maybe-single one.
            Err(error) => return Picked::Unreadable(unreadable(folder, &error.to_string())),
        };
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if !is_player_file(file_name) {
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
            return Picked::Many;
        }
    }
    match single {
        Some(path) => {
            let name = name_of(&path);
            Picked::One { path, name }
        }
        None => Picked::Absent,
    }
}

fn linked(folder: &Path) -> String {
    format!("{} is a link, so nothing is read from it.", folder.display())
}

fn unreadable(folder: &Path, reason: &str) -> String {
    format!("{} could not be read ({reason}).", folder.display())
}

/// Only `<player>.json` at the top of the folder is a player file.
pub(super) fn is_player_file(name: &str) -> bool {
    name.ends_with(".json") && !name.contains(['/', '\\']) && name.len() > ".json".len()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_string()
}
