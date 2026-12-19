use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

use crate::paths::LauncherPaths;

mod import;
pub use import::import_world;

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
    crate::paths::plain_directory(&dir)?;
    Ok(dir)
}

pub(crate) fn world_path(paths: &LauncherPaths, profile_id: &str, world: &str) -> Result<PathBuf> {
    ensure!(
        !world.contains(['/', '\\'])
            && !(cfg!(windows) && world.contains(':'))
            && Path::new(world).components().count() == 1
            && matches!(
                Path::new(world).components().next(),
                Some(Component::Normal(_))
            ),
        "Invalid world name"
    );
    let source = paths.checked_saves_dir(profile_id)?.join(world);
    ensure!(
        crate::paths::plain_directory(&source)? && crate::paths::same_path(&source.canonicalize()?, &source),
        "World folder unavailable"
    );
    Ok(source)
}

#[derive(Serialize)]
pub struct ProfileWorld {
    name: String,
    modified_at: Option<String>,
    icon: Option<String>,
}

fn level_file(dir: &Path) -> Option<PathBuf> {
    ["level.dat", "level.dat_old"]
        .into_iter()
        .map(|name| dir.join(name))
        .find(|path| path.symlink_metadata().is_ok_and(|meta| meta.is_file()))
}

fn world_icon(dir: &Path) -> Option<String> {
    use base64::Engine;
    use std::io::Read;
    let path = dir.join("icon.png");
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(131073)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 131072 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

pub fn worlds(paths: &LauncherPaths, profile_id: &str) -> Result<Vec<ProfileWorld>> {
    let Some(saves) = paths.existing_saves_dir(profile_id)? else {
        return Ok(vec![]);
    };
    let mut worlds = Vec::new();
    for entry in fs::read_dir(saves)? {
        let entry = entry?;
        if !crate::paths::is_plain_dir(&entry.metadata()?) {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(level) = level_file(&entry.path()) else {
            continue;
        };
        let modified_at = level
            .metadata()?
            .modified()
            .ok()
            .map(|time| chrono::DateTime::<chrono::Utc>::from(time).to_rfc3339());
        worlds.push(ProfileWorld {
            name,
            modified_at,
            icon: world_icon(&entry.path()),
        });
    }
    worlds.sort_by(|a, b| b.modified_at.cmp(&a.modified_at).then(a.name.cmp(&b.name)));
    Ok(worlds)
}

// Hash relative paths, entry kinds and file contents in a stable order.
// Size and timestamps alone miss same-length rewrites of region files.
fn fingerprint(root: &Path) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    ensure!(
        root.symlink_metadata()?.is_dir(),
        "World folder unavailable"
    );
    let mut digest = Sha256::new();
    for item in walkdir::WalkDir::new(root).min_depth(1).sort_by_file_name() {
        let item = item?;
        let rel = item
            .path()
            .strip_prefix(root)?
            .as_os_str()
            .as_encoded_bytes();
        digest.update((rel.len() as u64).to_le_bytes());
        digest.update(rel);
        digest.update([u8::from(item.file_type().is_dir())]);
        if !item.file_type().is_dir() {
            ensure!(
                item.file_type().is_file(),
                "Unsupported world entry: {}",
                item.path().display()
            );
            let mut file_hash = Sha256::new();
            io::copy(&mut File::open(item.path())?, &mut file_hash)?;
            digest.update(file_hash.finalize());
        }
    }
    Ok(digest.finalize().into())
}

// Never recursively remove the live path. A failed cleanup may leave debris in
// quarantine, but cannot expose a partially deleted world to Minecraft.
fn quarantine(source: &Path, expected: [u8; 32]) -> Result<PathBuf> {
    let saves = source.parent().context("Missing saves folder")?;
    let stage = tempfile::Builder::new()
        .prefix(".twilight-delete-")
        .tempdir_in(saves)?
        .keep();
    let moved = stage.join("world");
    if let Err(error) = fs::rename(source, &moved) {
        let _ = fs::remove_dir(&stage);
        return Err(error.into());
    }
    if !fingerprint(&moved).is_ok_and(|actual| actual == expected) {
        if !matches!(source.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
            || fs::rename(&moved, source).is_err()
        {
            anyhow::bail!(
                "World changed. Deletion stopped. Recover your world from {}",
                moved.display()
            );
        }
        let _ = fs::remove_dir(stage);
        anyhow::bail!("World changed. Deletion stopped. Refresh and try again.");
    }
    Ok(stage)
}

pub fn delete_world(
    paths: &LauncherPaths,
    profile_id: &str,
    profile_name: &str,
    world: &str,
    backup: bool,
) -> Result<()> {
    let source = world_path(paths, profile_id, world)?;
    ensure!(
        level_file(&source).is_some(),
        "This folder is not a Minecraft world."
    );
    let expected = fingerprint(&source)?;
    if backup {
        ensure!(
            !directory(paths)?.canonicalize()?.starts_with(&source),
            "The backup folder is inside this world. World kept."
        );
        save(paths, profile_id, profile_name, world)
            .map_err(|err| anyhow::anyhow!("Backup failed. World kept. {err}"))?;
    }
    ensure!(
        world_path(paths, profile_id, world)? == source && level_file(&source).is_some(),
        "World changed. Refresh and try again."
    );
    let stage = quarantine(&source, expected)?;
    // The rename committed the deletion. Cleanup failure must not make the UI
    // offer a retry against a new world at the original path.
    if let Err(error) = fs::remove_dir_all(&stage) {
        eprintln!("World cleanup pending at {}: {error}", stage.display());
    }
    Ok(())
}

pub fn save(
    paths: &LauncherPaths,
    profile_id: &str,
    profile_name: &str,
    world: &str,
) -> Result<WorldSave> {
    let source = world_path(paths, profile_id, world)?;
    archive_world(paths, &source, profile_name, world)
}

fn archive_world(paths: &LauncherPaths, source: &Path, profile_name: &str, world: &str) -> Result<WorldSave> {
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
        for item in walkdir::WalkDir::new(source).min_depth(1) {
            let item = item?;
            let rel = item.path().strip_prefix(source)?;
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

pub fn delete_backup(paths: &LauncherPaths, id: Uuid) -> Result<()> {
    let dir = directory(paths)?;
    ensure!(fs::symlink_metadata(&dir)?.is_dir(), "Invalid backup directory");
    let path = dir.join(format!("{id}.zip"));
    ensure!(fs::symlink_metadata(&path)?.is_file(), "Invalid backup file");
    {
        let archive = ZipArchive::new(File::open(&path)?)?;
        let save: WorldSave = serde_json::from_slice(archive.comment())?;
        ensure!(save.id == id, "Snapshot ID mismatch");
    }
    fs::remove_file(path)?;
    Ok(())
}

pub fn restore(paths: &LauncherPaths, profile: &str, id: Uuid) -> Result<String> {
    let mut zip = ZipArchive::new(File::open(directory(paths)?.join(format!("{id}.zip")))?)?;
    let info: WorldSave = serde_json::from_slice(zip.comment())?;
    ensure!(info.id == id, "Snapshot ID mismatch");
    let worlds = paths.checked_saves_dir(profile)?;
    // Stage beside the saves folder, never inside it: a half-extracted copy
    // sitting in `saves/` with a `level.dat` would otherwise be listed as a
    // world by anything scanning the folder mid-restore.
    let staging = worlds.parent().context("Saves folder has no parent")?;
    let temp = tempfile::tempdir_in(staging)?;
    let safe_name: String = info
        .world
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
        .take(48)
        .collect();
    // Restored copies used to carry a UUID in the folder name, which reached the
    // world list verbatim. Name them plainly instead and number any repeat:
    // "Survival (restored)", "Survival (restored 2)", ...
    // A world named only with characters the filter drops would otherwise restore
    // to a folder called " (restored)".
    let fallback = safe_name.trim();
    let base = if fallback.is_empty() { "World" } else { fallback };
    let mut name = format!("{base} (restored)");
    let mut nth = 2;
    while worlds.join(&name).exists() {
        name = format!("{base} (restored {nth})");
        nth += 1;
    }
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

/// True for the folders `restore` creates: `"<world> (restored)"`,
/// `"<world> (restored 2)"`, and the legacy `"<world> (restored <uuid>)"` form.
/// Only those shapes match, so a player world that happens to end in
/// "(restored)" something keeps its place in recent lists.
/// They are library copies rather than places the player has been, so recent
/// activity lists skip them while the library still shows them.
pub fn is_restored(folder_name: &str) -> bool {
    let Some((_, tail)) = folder_name.rsplit_once(" (restored") else {
        return false;
    };
    if tail == ")" {
        return true; // "<world> (restored)"
    }
    // Only a plain number ("(restored 2)") or the legacy 32-digit UUID
    // ("(restored 7d66…)") were ever generated. Anything else — a world the
    // player named "Base (restored) (final)" — is not a copy and stays.
    let Some(id) = tail.strip_prefix(' ').and_then(|rest| rest.strip_suffix(')')) else {
        return false;
    };
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        || (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_folders_are_recognised() {
        for name in [
            "Survival (restored)",
            "Survival (restored 2)",
            "Survival (restored 12)",
            "Survival (restored 7d66fadd86fa4f3c992d58850f80fabd)",
        ] {
            assert!(is_restored(name), "{name} should read as restored");
        }
        for name in [
            "Survival",
            "Survival 2",
            "restored",
            "My (restored) Castle",
            "Survival (restored) (copy)",
            "Survival (restored by hand)",
            "Survival (restored 7d66fadd)",
        ] {
            assert!(!is_restored(name), "{name} should not read as restored");
        }
    }

    #[test]
    fn ordinary_world_accepts_a_noncanonical_launcher_root() -> Result<()> {
        // Exercise the raw vs canonical mismatch on every OS, including Linux.
        let tmp = tempfile::tempdir_in(".")?;
        let paths = LauncherPaths::from_root(PathBuf::from(tmp.path().file_name().unwrap()))?;
        let world = paths.ensure_profile_layout("demo")?.join("saves/Survival 湖");
        fs::create_dir(&world)?;
        fs::write(world.join("level.dat"), b"original")?;
        assert_ne!(world, world.canonicalize()?);
        assert_eq!(worlds(&paths, "demo")?[0].name, "Survival 湖");
        let backup = save(&paths, "demo", "Demo", "Survival 湖")?;
        let restored = restore(&paths, "demo", backup.id)?;
        assert_eq!(fs::read(paths.saves_dir("demo")?.join(restored).join("level.dat"))?, b"original");
        Ok(())
    }

    #[test]
    fn profile_worlds_delete_and_restore_are_isolated() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().to_owned())?;
        let saves = paths.ensure_profile_layout("demo")?.join("saves");
        for name in ["Survival", "Survival 2", "Other folder"] {
            fs::create_dir(saves.join(name))?;
        }
        fs::write(saves.join("Survival/level.dat"), b"world bytes")?;
        fs::write(saves.join("Survival 2/level.dat_old"), b"old")?;
        let entries = worlds(&paths, "demo")?;
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|w| w.modified_at.is_some()));
        for invalid in ["..", ".", "Other folder", "../saves/Survival", "Survival/"] {
            assert!(delete_world(&paths, "demo", "Demo", invalid, false).is_err());
        }
        delete_world(&paths, "demo", "Demo", "Survival", true)?;
        assert!(!saves.join("Survival").exists());
        assert!(saves.join("Survival 2").exists());
        let backups = list(&paths)?;
        assert_eq!(backups.len(), 1);
        let restored = restore(&paths, "demo", backups[0].id)?;
        assert_eq!(restored, "Survival (restored)");
        assert_eq!(
            fs::read(saves.join(&restored).join("level.dat"))?,
            b"world bytes"
        );
        // A second restore of the same world is numbered, not overwritten, and
        // its contents land too.
        let second = restore(&paths, "demo", backups[0].id)?;
        assert_eq!(second, "Survival (restored 2)");
        assert_eq!(fs::read(saves.join(&second).join("level.dat"))?, b"world bytes");
        delete_world(&paths, "demo", "Demo", "Survival 2", false)?;
        assert_eq!(list(&paths)?.len(), 1);
        Ok(())
    }

    #[test]
    fn changed_world_at_same_path_survives_deletion() -> Result<()> {
        let saves = tempfile::tempdir()?;
        let world = saves.path().join("Island");
        fs::create_dir(&world)?;
        fs::write(world.join("level.dat"), b"level")?;
        fs::write(world.join("region.mca"), b"old")?;
        let before = fingerprint(&world)?;
        fs::write(world.join("region.mca"), b"new")?;
        assert!(quarantine(&world, before).is_err());
        assert_eq!(fs::read(world.join("region.mca"))?, b"new");
        assert_eq!(fs::read_dir(saves.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn interrupted_cleanup_never_touches_recreated_world() -> Result<()> {
        let saves = tempfile::tempdir()?;
        let world = saves.path().join("Island");
        fs::create_dir(&world)?;
        fs::write(world.join("level.dat"), b"old")?;
        fs::write(world.join("region.mca"), b"region")?;
        let stage = quarantine(&world, fingerprint(&world)?)?;
        assert!(!world.exists());
        fs::create_dir(&world)?;
        fs::write(world.join("level.dat"), b"new")?;
        fs::remove_file(stage.join("world/region.mca"))?;
        assert_eq!(fs::read(stage.join("world/level.dat"))?, b"old");
        assert_eq!(fs::read(world.join("level.dat"))?, b"new");
        Ok(())
    }

    #[test]
    fn failed_backup_keeps_original_world() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().to_owned())?;
        let source = paths.ensure_profile_layout("demo")?.join("saves/Test");
        fs::create_dir(&source)?;
        fs::write(source.join("level.dat"), b"original")?;
        fs::write(paths.root.join("world-saves"), b"blocked")?;
        assert!(delete_world(&paths, "demo", "Demo", "Test", true).is_err());
        assert_eq!(fs::read(source.join("level.dat"))?, b"original");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    fn link_directory(target: &Path, link: &Path) -> io::Result<()> {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, link);
        #[cfg(windows)]
        junction::create(target, link)
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn linked_saves_and_nested_horizon_parents_are_refused() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().to_owned())?;
        let external = tempfile::tempdir()?;
        let world = external.path().join("saves/Outside");
        fs::create_dir_all(&world)?;
        fs::write(world.join("level.dat"), b"original")?;

        let java = paths.ensure_profile_layout("java")?;
        fs::remove_dir(java.join("saves"))?;
        link_directory(&external.path().join("saves"), &java.join("saves"))?;
        let rust = paths.ensure_profile_layout("rust")?;
        fs::create_dir(rust.join("instances"))?;
        link_directory(external.path(), &rust.join("instances/horizon"))?;

        let local = paths.ensure_profile_layout("local")?.join("saves/Local");
        fs::create_dir(&local)?;
        fs::write(local.join("level.dat"), b"local")?;
        let backup = save(&paths, "local", "Demo", "Local")?;
        for id in ["java", "rust"] {
            assert!(restore(&paths, id, backup.id).is_err());
            assert!(worlds(&paths, id).is_err());
            assert!(crate::files::list_profile_worlds(&paths, id).is_err());
            assert!(save(&paths, id, "Demo", "Outside").is_err());
            assert!(delete_world(&paths, id, "Demo", "Outside", false).is_err());
        }
        assert_eq!(fs::read(world.join("level.dat"))?, b"original");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn missing_saves_are_empty_but_dangling_links_are_rejected() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().into())?;
        let saves = paths.ensure_profile_layout("demo")?.join("saves");
        fs::remove_dir(&saves)?;
        assert!(worlds(&paths, "demo")?.is_empty());
        assert!(crate::files::list_profile_worlds(&paths, "demo")?.is_empty());
        let target = tempfile::tempdir()?;
        link_directory(target.path(), &saves)?;
        target.close()?;
        assert!(worlds(&paths, "demo").is_err());
        assert!(crate::files::list_profile_worlds(&paths, "demo").is_err());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn mixed_case_horizon_folders_support_listing_and_backup() -> Result<()> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().into())?;
        let home = paths.ensure_profile_layout("demo")?;
        let world = home.join("Instances/Horizon/SAVES/Island");
        fs::create_dir_all(&world)?;
        fs::write(world.join("level.dat"), b"world")?;
        assert_eq!(worlds(&paths, "demo")?[0].name, "Island");
        assert_eq!(crate::files::list_profile_worlds(&paths, "demo")?, ["Island"]);
        save(&paths, "demo", "Demo", "Island")?;
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn linked_world_is_never_a_delete_target() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().to_owned())?;
        let saves = paths.ensure_profile_layout("demo")?.join("saves");
        let external = tempfile::tempdir()?;
        fs::write(external.path().join("level.dat"), b"other")?;
        link_directory(external.path(), &saves.join("linked"))?;
        assert!(worlds(&paths, "demo")?.is_empty());
        assert!(crate::files::list_profile_worlds(&paths, "demo")?.is_empty());
        let home = paths.profile_dir("demo")?;
        fs::write(home.join("datapacks_global/test.zip"), b"pack")?;
        crate::modrinth::sync_global_datapacks_to_worlds(&home, &saves)?;
        assert!(!external.path().join("datapacks").exists());
        assert!(delete_world(&paths, "demo", "Demo", "linked", false).is_err());
        assert!(external.path().join("level.dat").exists());
        Ok(())
    }

    #[test]
    fn deleting_one_backup_keeps_the_world_and_other_copies() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().to_owned())?;
        let world = paths.ensure_profile_layout("demo")?.join("saves/Survival");
        fs::create_dir_all(&world)?;
        fs::write(world.join("level.dat"), b"original")?;
        let first = save(&paths, "demo", "Demo", "Survival")?;
        let second = save(&paths, "demo", "Demo", "Survival")?;
        delete_backup(&paths, first.id)?;
        assert!(delete_backup(&paths, first.id).is_err());
        assert_eq!(fs::read(world.join("level.dat"))?, b"original");
        let remaining = list(&paths)?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, second.id);
        restore(&paths, "demo", second.id)?;
        Ok(())
    }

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
