use super::{archive_world, directory, level_file};
use crate::{
    folders::{folder_name, move_dir},
    library::{MAX_EXPANDED_BYTES, MAX_PACK_ENTRIES},
    modrinth::safe_pack_path,
    paths::{is_plain_dir, plain_directory, LauncherPaths},
};
use anyhow::{ensure, Context, Result};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};
use zip::ZipArchive;

/// None stores a new backup in Saves. A profile receives a separate playable copy.
pub fn import_world(paths: &LauncherPaths, profile: Option<&str>, source: &Path) -> Result<String> {
    let meta = source.symlink_metadata()?;
    ensure!(
        is_plain_dir(&meta) || meta.is_file(),
        "Choose a world folder or ZIP file"
    );
    let source = source.canonicalize()?;
    let destination = match profile {
        Some(id) => match paths.existing_saves_dir(id)? {
            Some(saves) => saves,
            None => paths.checked_profile_dir(id)?.join("saves"),
        },
        None => directory(paths)?,
    };
    let parent = destination.parent().context("Missing saves parent")?;
    ensure!(
        !parent.canonicalize()?.starts_with(&source),
        "Choose the individual world folder"
    );
    let temp = tempfile::tempdir_in(parent)?;
    let stage = temp.path().join("world");
    fs::create_dir(&stage)?;
    let name = if meta.is_dir() {
        copy_folder(&source, &stage)?;
        source
            .file_name()
            .context("Missing world name")?
            .to_string_lossy()
            .into_owned()
    } else {
        extract_zip(&source, &stage)?
    };
    let level = level_file(&stage).context("No level.dat found in this world")?;
    ensure!(level.metadata()?.len() > 0, "The world metadata is empty");
    let base = folder_name(&name);
    if profile.is_none() {
        archive_world(paths, &stage, "Imported", &base)?;
        return Ok(base);
    }
    if !plain_directory(&destination)? {
        fs::create_dir(&destination)?;
    }
    let mut name = base.clone();
    let mut n = 2;
    while destination.join(&name).symlink_metadata().is_ok() {
        name = format!("{base} ({n})");
        n += 1;
    }
    move_dir(&stage, &destination.join(&name))?;
    Ok(name)
}

fn copy_file(input: impl Read, out: &Path, remaining: &mut u64) -> Result<()> {
    fs::create_dir_all(out.parent().context("Invalid world path")?)?;
    let copied = io::copy(&mut input.take(*remaining + 1), &mut File::create_new(out)?)?;
    ensure!(copied <= *remaining, "World exceeds the 8 GiB import limit");
    *remaining -= copied;
    Ok(())
}

fn copy_folder(source: &Path, stage: &Path) -> Result<()> {
    ensure!(
        level_file(source).is_some(),
        "Choose the world folder containing level.dat"
    );
    let mut remaining = MAX_EXPANDED_BYTES;
    for (index, item) in walkdir::WalkDir::new(source)
        .min_depth(1)
        .into_iter()
        .enumerate()
    {
        ensure!(index < MAX_PACK_ENTRIES, "Too many entries in this world");
        let item = item?;
        let rel = item.path().strip_prefix(source)?;
        if rel == Path::new("session.lock") {
            continue;
        }
        let meta = item.path().symlink_metadata()?;
        let out = stage.join(rel);
        if is_plain_dir(&meta) {
            fs::create_dir(&out)?;
        } else {
            ensure!(meta.is_file(), "World contains a link or unsupported file");
            copy_file(File::open(item.path())?, &out, &mut remaining)?;
        }
    }
    Ok(())
}

fn extract_zip(source: &Path, stage: &Path) -> Result<String> {
    let mut zip = ZipArchive::new(File::open(source)?).context("Choose a valid world ZIP")?;
    ensure!(
        zip.len() <= MAX_PACK_ENTRIES,
        "Too many entries in this ZIP"
    );
    let mut root = None;
    for name in zip.file_names() {
        let name = name?;
        let name = name.trim_start_matches("./");
        if name.is_empty() {
            continue;
        }
        let name = name.strip_suffix('/').unwrap_or(name);
        ensure!(
            safe_pack_path(name)
                && !name.contains('\0')
                && name.split('/').all(|part| !part.ends_with([' ', '.'])),
            "Unsafe path in world ZIP"
        );
        let (parent, file) = name.rsplit_once('/').unwrap_or(("", name));
        if matches!(file, "level.dat" | "level.dat_old") {
            ensure!(
                root.as_deref().is_none_or(|r| r == parent),
                "Choose a ZIP containing only one world"
            );
            root = Some(parent.to_owned());
        }
    }
    let root = root.context("No level.dat found in this ZIP")?;
    let mut remaining = MAX_EXPANDED_BYTES;
    for index in 0..zip.len() {
        let mut item = zip.by_index(index)?;
        ensure!(!item.is_symlink(), "World ZIP contains a link");
        let path = item.enclosed_name().context("Unsafe path in world ZIP")?;
        let path = path.strip_prefix(".").unwrap_or(&path);
        let Ok(rel) = path.strip_prefix(&root) else {
            continue;
        };
        if rel.as_os_str().is_empty() || rel == Path::new("session.lock") {
            continue;
        }
        let out = stage.join(rel);
        if item.is_dir() {
            fs::create_dir_all(out)?;
        } else {
            ensure!(
                item.size() <= remaining,
                "World exceeds the 8 GiB import limit"
            );
            copy_file(&mut item, &out, &mut remaining)?;
        }
    }
    if !root.is_empty() {
        return Ok(root.rsplit('/').next().unwrap().to_owned());
    }
    if let Ok(info) = serde_json::from_slice::<super::WorldSave>(zip.comment()) {
        return Ok(info.world);
    }
    Ok(source
        .file_stem()
        .context("Missing ZIP name")?
        .to_string_lossy()
        .into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshots::{list, restore, worlds};
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn archive(path: &Path, files: &[&str]) -> Result<()> {
        let mut zip = ZipWriter::new(File::create(path)?);
        for name in files {
            zip.start_file(*name, SimpleFileOptions::default())?;
            zip.write_all(b"data")?;
        }
        zip.finish()?;
        Ok(())
    }

    #[test]
    fn folder_to_saves_round_trips_and_preserves_original() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let source = tmp.path().join("My Island");
        fs::create_dir_all(source.join("region"))?;
        fs::write(source.join("level.dat"), b"world")?;
        fs::write(source.join("session.lock"), b"lock")?;
        fs::write(source.join("region/r.0.0.mca"), b"region")?;
        import_world(&paths, None, &source)?;
        let saves = list(&paths)?;
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].world, "My Island");
        assert_eq!(fs::read(source.join("session.lock"))?, b"lock");
        let home = paths.ensure_profile_layout("play")?.join("saves");
        let copy = restore(&paths, "play", saves[0].id)?;
        assert_eq!(
            fs::read(home.join(&copy).join("region/r.0.0.mca"))?,
            b"region"
        );
        assert!(!home.join(copy).join("session.lock").exists());
        let zip = directory(&paths)?.join(format!("{}.zip", saves[0].id));
        assert_eq!(import_world(&paths, Some("play"), &zip)?, "My Island");
        fs::write(source.join("level.dat"), b"another")?;
        assert_eq!(
            import_world(&paths, Some("play"), &source)?,
            "My Island (2)"
        );
        assert_eq!(fs::read(home.join("My Island/level.dat"))?, b"world");
        assert_eq!(fs::read(home.join("My Island (2)/level.dat"))?, b"another");
        assert_eq!(list(&paths)?.len(), 1);
        Ok(())
    }

    #[test]
    fn nested_zip_imports_only_the_world_into_horizon() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let saves = paths
            .ensure_profile_layout("rust")?
            .join("instances/horizon/saves");
        fs::create_dir_all(saves.join("Existing"))?;
        fs::write(saves.join("Existing/level.dat"), b"original")?;
        let input = tmp.path().join("download.zip");
        archive(
            &input,
            &[
                "export/湖/level.dat",
                "export/湖/level.dat_old",
                "export/湖/session.lock",
                "export/湖/region/a.mca",
                "notes.txt",
            ],
        )?;
        assert_eq!(import_world(&paths, Some("rust"), &input)?, "湖");
        assert_eq!(worlds(&paths, "rust")?.len(), 2);
        assert_eq!(fs::read(saves.join("湖/region/a.mca"))?, b"data");
        assert!(!saves.join("湖/session.lock").exists());
        assert!(!saves.join("湖/notes.txt").exists());
        archive(&input, &["./level.dat", "./region/a.mca"])?;
        assert_eq!(import_world(&paths, None, &input)?, "download");
        assert_eq!(list(&paths)?.len(), 1);
        Ok(())
    }

    #[test]
    fn invalid_or_ambiguous_imports_leave_no_world_or_backup() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let saves = paths.ensure_profile_layout("play")?.join("saves");
        let input = tmp.path().join("bad.zip");
        for files in [
            ["level.dat", "../escaped"],
            ["level.dat", "C:/outside"],
            ["first/level.dat", "second/level.dat"],
            ["readme", "other"],
            ["level.dat", ".. /outside"],
            ["level.dat", "level.dat/child"],
        ] {
            archive(&input, &files)?;
            assert!(import_world(&paths, Some("play"), &input).is_err());
            assert!(import_world(&paths, None, &input).is_err());
        }
        let mut zip = ZipWriter::new(File::create(&input)?);
        zip.add_symlink("level.dat", "outside", SimpleFileOptions::default())?;
        drop(zip.finish()?);
        assert!(import_world(&paths, Some("play"), &input).is_err());
        assert_eq!(fs::read_dir(saves)?.count(), 0);
        assert!(list(&paths)?.is_empty());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn refuses_links_in_source_folders() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let source = tmp.path().join("world");
        fs::create_dir(&source)?;
        fs::write(source.join("level.dat"), b"data")?;
        let other = tempfile::tempdir()?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(other.path(), source.join("region"))?;
        #[cfg(windows)]
        junction::create(other.path(), source.join("region"))?;
        assert!(import_world(&paths, None, &source).is_err());
        assert!(list(&paths)?.is_empty());
        Ok(())
    }
}
