use super::{archive_world, level_file};
use crate::{
    folders::{folder_name, move_dir},
    library::{MAX_EXPANDED_BYTES, MAX_PACK_ENTRIES},
    models::Profile,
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
pub fn import_world(
    paths: &LauncherPaths,
    profile: Option<&Profile>,
    source: &Path,
) -> Result<String> {
    let meta = source.symlink_metadata()?;
    ensure!(
        is_plain_dir(&meta) || meta.is_file(),
        "Choose a world folder or ZIP file"
    );
    let source = source.canonicalize()?;
    let home = match profile {
        Some(profile) => paths.checked_profile_dir(&profile.id)?,
        None => paths.root.clone(),
    };
    ensure!(
        !home.canonicalize()?.starts_with(&source),
        "Choose the individual world folder"
    );
    let temp = tempfile::tempdir_in(&home)?;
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
    let level = stage.join("level.dat");
    if !level.is_file() || level.metadata()?.len() == 0 {
        let old = stage.join("level.dat_old");
        ensure!(
            old.is_file() && old.metadata()?.len() > 0,
            "Missing or empty world metadata"
        );
        // Recover only the staged copy, leaving the player's files untouched.
        fs::rename(old, level)?;
    }
    let base = folder_name(&name);
    let Some(profile) = profile else {
        archive_world(paths, &stage, "Imported", &base)?;
        return Ok(base);
    };
    // A fresh Horizon profile also has an empty Java saves folder. A
    // shared profile's worlds live in the shared game folder instead.
    let shared = !profile.horizon && paths.uses_shared_game_dir(&profile.id);
    let mut destination = if shared {
        let layout = paths.ensure_shared_layout()?;
        ensure!(!layout.canonicalize()?.starts_with(&source), "Choose the individual world folder");
        layout
    } else {
        home
    };
    let components: &[&str] = if profile.horizon {
        &["instances", "horizon", "saves"]
    } else {
        &["saves"]
    };
    for component in components {
        destination.push(component);
        match fs::create_dir(&destination) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                ensure!(plain_directory(&destination)?, "Missing saves directory")
            }
            Err(e) => return Err(e.into()),
        }
    }
    let mut name = base.clone();
    let mut n = 2;
    loop {
        let target = destination.join(&name);
        match move_dir(&stage, &target) {
            Ok(()) => return Ok(name),
            Err(_) if target.symlink_metadata().is_ok() => {
                name = format!("{base} ({n})");
                n += 1;
            }
            Err(e) => return Err(e),
        }
    }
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
        let meta = item.path().symlink_metadata()?;
        if rel == Path::new("session.lock") {
            ensure!(meta.is_file(), "Invalid session.lock entry");
            continue;
        }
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
    use crate::snapshots::{directory, list, restore, worlds};
    use std::io::Write;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn java() -> Profile {
        Profile {
            id: "play".into(),
            horizon: false,
            ..Profile::default()
        }
    }

    fn horizon() -> Profile {
        Profile {
            id: "rust".into(),
            horizon: true,
            ..Profile::default()
        }
    }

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
        assert_eq!(import_world(&paths, Some(&java()), &zip)?, "My Island");
        fs::write(source.join("level.dat"), b"another")?;
        assert_eq!(
            import_world(&paths, Some(&java()), &source)?,
            "My Island (2)"
        );
        assert_eq!(fs::read(home.join("My Island/level.dat"))?, b"world");
        assert_eq!(fs::read(home.join("My Island (2)/level.dat"))?, b"another");
        assert_eq!(list(&paths)?.len(), 1);
        Ok(())
    }

    #[test]
    fn recover_empty_metadata_only_in_the_imported_copy() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let saves = paths.ensure_profile_layout("play")?.join("saves");
        let source = tmp.path().join("Island");
        fs::create_dir(&source)?;
        fs::write(source.join("level.dat"), b"")?;
        fs::write(source.join("level.dat_old"), b"")?;
        assert!(import_world(&paths, Some(&java()), &source).is_err());
        fs::write(source.join("level.dat_old"), b"recover")?;
        import_world(&paths, Some(&java()), &source)?;
        assert_eq!(fs::read(saves.join("Island/level.dat"))?, b"recover");
        assert_eq!(fs::read(source.join("level.dat"))?, b"");
        assert_eq!(fs::read(source.join("level.dat_old"))?, b"recover");
        Ok(())
    }

    #[test]
    fn simultaneous_first_horizon_imports_get_distinct_names() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let home = paths.ensure_profile_layout("rust")?;
        let input = tmp.path().join("Island.zip");
        archive(&input, &["level.dat"])?;
        let start = std::sync::Barrier::new(2);
        let mut names = std::thread::scope(|scope| -> Result<_> {
            let run = || {
                start.wait();
                import_world(&paths, Some(&horizon()), &input)
            };
            let first = scope.spawn(run);
            let second = run()?;
            Ok([first.join().unwrap()?, second])
        })?;
        names.sort();
        assert_eq!(names, ["Island", "Island (2)"]);
        for name in names {
            assert_eq!(
                fs::read(
                    home.join("instances/horizon/saves")
                        .join(name)
                        .join("level.dat")
                )?,
                b"data"
            );
        }
        assert_eq!(fs::read_dir(home.join("saves"))?.count(), 0);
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
        assert_eq!(import_world(&paths, Some(&horizon()), &input)?, "湖");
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
            assert!(import_world(&paths, Some(&java()), &input).is_err());
            assert!(import_world(&paths, None, &input).is_err());
        }
        let mut zip = ZipWriter::new(File::create(&input)?);
        zip.add_symlink("level.dat", "outside", SimpleFileOptions::default())?;
        drop(zip.finish()?);
        assert!(import_world(&paths, Some(&java()), &input).is_err());
        assert_eq!(fs::read_dir(saves)?.count(), 0);
        assert!(list(&paths)?.is_empty());
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn refuses_linked_world_entries_and_horizon_parents() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().join("launcher"))?;
        let other = tempfile::tempdir()?;
        for name in ["session.lock", "region"] {
            let folder = tmp.path().join(name);
            fs::create_dir(&folder)?;
            fs::write(folder.join("level.dat"), b"data")?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(other.path(), folder.join(name))?;
            #[cfg(windows)]
            junction::create(other.path(), folder.join(name))?;
            assert!(import_world(&paths, None, &folder).is_err());
        }
        let home = paths.ensure_profile_layout("rust")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(other.path(), home.join("instances"))?;
        #[cfg(windows)]
        junction::create(other.path(), home.join("instances"))?;
        let input = tmp.path().join("world.zip");
        archive(&input, &["level.dat"])?;
        assert!(import_world(&paths, Some(&horizon()), &input).is_err());
        assert!(!other.path().join("horizon").exists());
        assert!(list(&paths)?.is_empty());
        Ok(())
    }
}
