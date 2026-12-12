use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

use crate::paths::LauncherPaths;

#[derive(Debug, Serialize, Deserialize)]
pub struct WorldSave {
    pub id: Uuid,
    pub world: String,
    pub profile: String,
    pub created_at: String,
}

pub fn directory(paths: &LauncherPaths) -> Result<PathBuf> {
    let dir = paths.root.join("world-saves");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn world_dir(paths: &LauncherPaths, profile: &str) -> Result<PathBuf> {
    ensure!(
        !profile.is_empty()
            && profile
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "Invalid profile"
    );
    let root = paths.instances_dir().canonicalize()?;
    let saves = root.join(profile).join("saves");
    ensure!(
        saves.canonicalize()? == saves,
        "Linked saves folders are unsupported"
    );
    Ok(saves)
}

pub fn save(
    paths: &LauncherPaths,
    profile_id: &str,
    profile_name: &str,
    world: &str,
) -> Result<WorldSave> {
    ensure!(
        Path::new(world).components().count() == 1
            && matches!(
                Path::new(world).components().next(),
                Some(Component::Normal(_))
            ),
        "Invalid world name"
    );
    let source = world_dir(paths, profile_id)?.join(world);
    ensure!(
        source.is_dir() && source.canonicalize()? == source,
        "World folder unavailable"
    );
    let info = WorldSave {
        id: Uuid::new_v4(),
        world: world.into(),
        profile: profile_name.into(),
        created_at: chrono::Utc::now().to_rfc3339(),
    };
    let dir = directory(paths)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    {
        let mut zip = ZipWriter::new(tmp.as_file_mut());
        zip.set_comment(serde_json::to_string(&info)?)?;
        for item in walkdir::WalkDir::new(&source).min_depth(1) {
            let item = item?;
            let rel = item.path().strip_prefix(&source)?;
            if rel == Path::new("session.lock") {
                continue;
            }
            let name = rel
                .to_str()
                .context("World contains a non-UTF-8 filename")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if item.file_type().is_dir() {
                zip.add_directory(name, SimpleFileOptions::default())?;
            } else {
                ensure!(
                    item.file_type().is_file(),
                    "World contains a linked or unsupported file: {name}"
                );
                let mut file = File::open(item.path())?;
                let options = SimpleFileOptions::default()
                    .large_file(file.metadata()?.len() >= u32::MAX as u64);
                zip.start_file(name, options)?;
                io::copy(&mut file, &mut zip)?;
            }
        }
        zip.finish()?;
    }
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(dir.join(format!("{}.zip", info.id)))?;
    Ok(info)
}

pub fn list(paths: &LauncherPaths) -> Result<Vec<WorldSave>> {
    let mut saves = Vec::new();
    for entry in fs::read_dir(directory(paths)?)? {
        let Ok(entry) = entry else { continue };
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("zip")
            || !entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| Uuid::parse_str(s).ok())
        else {
            continue;
        };
        let read_metadata = || -> Result<WorldSave> {
            let archive = ZipArchive::new(File::open(&path)?)?;
            let save: WorldSave = serde_json::from_slice(archive.comment())?;
            ensure!(save.id == id, "Snapshot ID mismatch");
            Ok(save)
        };
        match read_metadata() {
            Ok(save) => saves.push(save),
            Err(error) => eprintln!("Skipping snapshot {}: {error}", path.display()),
        }
    }
    saves.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(saves)
}

pub fn restore(paths: &LauncherPaths, profile: &str, id: Uuid) -> Result<String> {
    let mut zip = ZipArchive::new(File::open(directory(paths)?.join(format!("{id}.zip")))?)?;
    let info: WorldSave = serde_json::from_slice(zip.comment())?;
    ensure!(info.id == id, "Snapshot ID mismatch");
    let worlds = world_dir(paths, profile)?;
    let temp = tempfile::tempdir_in(&worlds)?;
    let safe_name: String = info
        .world
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
        .take(48)
        .collect();
    let name = format!(
        "{} (restored {})",
        safe_name.trim(),
        Uuid::new_v4().simple()
    );
    for i in 0..zip.len() {
        let mut item = zip.by_index(i)?;
        let out = temp
            .path()
            .join(item.enclosed_name().context("Invalid archived path")?);
        if item.is_dir() {
            fs::create_dir_all(out)?;
        } else {
            fs::create_dir_all(out.parent().context("Invalid entry")?)?;
            io::copy(&mut item, &mut File::create_new(out)?)?;
        }
    }
    let target = worlds.join(&name);
    ensure!(!target.exists(), "Restore destination already exists");
    fs::rename(temp.path(), target)?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_survives_source_removal_and_restores_as_separate_copies() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().to_owned())?;
        let root = paths
            .ensure_profile_layout("profile-a")?
            .join("saves")
            .join("Survival");
        fs::create_dir_all(root.join("region"))?;
        fs::write(root.join("level.dat"), [0, 128, 255])?;
        fs::write(root.join("session.lock"), b"lock")?;
        fs::write(root.join("region/r.0.0.mca"), b"region")?;
        let info = save(&paths, "profile-a", "Fabric", "Survival")?;
        let archive = ZipArchive::new(File::open(
            directory(&paths)?.join(format!("{}.zip", info.id)),
        )?)?;
        let names = archive.file_names().collect::<Result<Vec<_>, _>>()?;
        assert!(names.iter().any(|n| n == "region/r.0.0.mca"));
        assert!(!names.iter().any(|n| n == "session.lock"));
        fs::remove_dir_all(paths.profile_dir("profile-a")?)?;
        let dir = directory(&paths)?;
        fs::write(dir.join(format!("{}.zip", Uuid::new_v4())), b"broken")?;
        fs::copy(
            dir.join(format!("{}.zip", info.id)),
            dir.join(format!("{}.zip", Uuid::new_v4())),
        )?;
        let listed = list(&paths)?;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, info.id);
        paths.ensure_profile_layout("profile-b")?;
        let first = restore(&paths, "profile-b", info.id)?;
        let second = restore(&paths, "profile-b", info.id)?;
        assert_ne!(first, second);
        assert_eq!(
            fs::read(
                paths
                    .profile_dir("profile-b")?
                    .join("saves")
                    .join(first)
                    .join("level.dat")
            )?,
            [0, 128, 255]
        );
        assert!(save(&paths, "profile-b", "Test", "..").is_err());
        Ok(())
    }
}
