use crate::models::{ModLoaderKind, Profile};
use crate::paths::LauncherPaths;
use anyhow::{ensure, Context, Result};
use std::{fs, io, path::Path};
use std::io::{Read, Seek, SeekFrom, Write};
use walkdir::WalkDir;
use zip::{write::SimpleFileOptions, ZipWriter};

pub const MAX_LOCAL_PACK_BYTES: u64 = 512 << 20;
pub const MAX_PACK_ENTRIES: usize = 100_000;
pub const MAX_EXPANDED_BYTES: u64 = 8 << 30;

struct ArchiveOutput<'a>(&'a mut fs::File);

impl Write for ArchiveOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let remaining = MAX_LOCAL_PACK_BYTES.saturating_sub(self.0.stream_position()?);
        if bytes.len() as u64 > remaining {
            return Err(io::Error::other("Archive exceeds 512 MiB. Select fewer folders."));
        }
        self.0.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> { self.0.flush() }
}
impl Seek for ArchiveOutput<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> { self.0.seek(position) }
}
pub const PACK_FOLDERS: &[&str] = &["mods", "config", "resourcepacks", "shaderpacks", "datapacks_global", "saves"];
fn checked_root(paths: &LauncherPaths, id: &str) -> Result<std::path::PathBuf> {
    let root = paths.instances_dir().canonicalize()?.join(id);
    ensure!(paths.profile_dir(id)?.canonicalize()? == root, "Linked instance directory");
    Ok(root)
}

pub fn duplicate(paths: &LauncherPaths, source: &Profile) -> Result<Profile> {
    let root = checked_root(paths, &source.id)?;
    let mut copy = source.clone();
    copy.id = uuid::Uuid::new_v4().to_string();
    copy.name = format!("{} (copy)", source.name);
    copy.last_played = None;
    copy.total_playtime_secs = 0;
    copy.created_at = chrono::Utc::now().to_rfc3339();
    let stage = tempfile::tempdir_in(paths.instances_dir())?;
    for item in WalkDir::new(&root).min_depth(1) {
        let item = item?;
        let dest = stage.path().join(item.path().strip_prefix(&root)?);
        if item.file_type().is_dir() { fs::create_dir(&dest)?; }
        else {
            ensure!(item.file_type().is_file(), "Cannot copy linked or special file {}", item.path().display());
            fs::copy(item.path(), dest)?;
        }
    }
    fs::rename(stage.path(), paths.profile_dir(&copy.id)?)?;
    Ok(copy)
}

pub fn export(paths: &LauncherPaths, profile: &Profile, folders: Vec<String>) -> Result<String> {
    let root = checked_root(paths, &profile.id)?;
    ensure!(!profile.horizon, "Rust Edition profiles cannot be exported as Java modpacks");
    let dir = paths.root.join("exports");
    fs::create_dir_all(&dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    let mut archive = ZipWriter::new(ArchiveOutput(tmp.as_file_mut()));
    let mut deps = serde_json::json!({"minecraft":profile.mc_version});
    let loader = match profile.loader {
        ModLoaderKind::None => None, ModLoaderKind::Fabric => Some("fabric-loader"),
        ModLoaderKind::Quilt => Some("quilt-loader"), ModLoaderKind::Neoforge => Some("neoforge"),
        ModLoaderKind::Forge => Some("forge"),
    };
    if let Some(key) = loader {
        ensure!(!profile.loader_version.is_empty() && profile.loader_version != "latest", "Launch this profile once to resolve its loader version before exporting.");
        deps[key] = serde_json::json!(profile.loader_version);
    }
    archive.start_file("modrinth.index.json", SimpleFileOptions::default())?;
    serde_json::to_writer(&mut archive, &serde_json::json!({"formatVersion":1,"game":"minecraft","versionId":"1.0.0","name":profile.name,"files":[],"dependencies":deps}))?;
    let mut entries = 1;
    let mut remaining = MAX_EXPANDED_BYTES;
    for folder in folders.into_iter().collect::<std::collections::BTreeSet<_>>() {
        ensure!(PACK_FOLDERS.contains(&folder.as_str()), "Unknown export folder");
        let path = root.join(folder);
        if !path.exists() { continue; }
        ensure!(path.canonicalize()? == path, "Linked export folder");
        for item in WalkDir::new(&path) {
            let item = item?;
            if item.file_type().is_dir() { continue; }
            ensure!(item.file_type().is_file(), "Cannot export linked or special files");
            let relative = item.path().strip_prefix(&root)?.to_str().context("Unsupported filename")?.replace(std::path::MAIN_SEPARATOR, "/");
            entries += 1;
            ensure!(entries <= MAX_PACK_ENTRIES, "Too many archive entries");
            let size = item.metadata()?.len();
            ensure!(size <= remaining, "Selected files exceed the unpacked size limit");
            archive.start_file(format!("overrides/{relative}"), SimpleFileOptions::default().large_file(item.metadata()?.len() >= u32::MAX as u64))?;
            let copied = io::copy(&mut fs::File::open(item.path())?.take(size + 1), &mut archive)?;
            ensure!(copied == size, "File size changed during export");
            remaining -= copied;
        }
    }
    archive.finish()?;
    ensure!(tmp.as_file().metadata()?.len() <= MAX_LOCAL_PACK_BYTES, "Archive exceeds 512 MiB. Select fewer folders and export again.");
    tmp.as_file().sync_all()?;
    let name: String = profile.name.chars().filter(|c| c.is_ascii_alphanumeric() || " -_".contains(*c)).take(48).collect();
    let dest = dir.join(format!("{}-{}.mrpack", name.trim(), uuid::Uuid::new_v4().simple()));
    tmp.persist_noclobber(&dest)?;
    Ok(dest.display().to_string())
}

pub fn world_timestamp(saves: &Path, name: &str) -> Option<u64> {
    if !matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(), [std::path::Component::Normal(_)]) { return None; }
    let saves = saves.canonicalize().ok()?;
    let file = saves.join(name).join("level.dat");
    if file.canonicalize().ok()? != file || !file.is_file() { return None; }
    file.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn duplicate_and_local_pack_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_owned()).unwrap();
        let profile = Profile::default();
        let dir = paths.ensure_profile_layout(&profile.id).unwrap();
        fs::write(dir.join("config/options.txt"), b"example").unwrap();
        fs::create_dir(dir.join("saves/World")).unwrap();
        fs::write(dir.join("saves/World/level.dat"), b"world").unwrap();
        let copy = duplicate(&paths, &profile).unwrap();
        let copy_dir = paths.profile_dir(&copy.id).unwrap();
        fs::write(copy_dir.join("config/options.txt"), b"changed").unwrap();
        assert_eq!(fs::read(dir.join("config/options.txt")).unwrap(), b"example");
        assert_eq!(fs::read(copy_dir.join("saves/World/level.dat")).unwrap(), b"world");
        let pack = export(&paths, &profile, vec!["config".into()]).unwrap();
        let bytes = fs::read(pack).unwrap();
        let imported = crate::modrinth::import_archive(&reqwest::Client::new(), &paths, bytes, None, None, 4096).await.unwrap();
        let imported_dir = paths.profile_dir(&imported.id).unwrap();
        assert_eq!(fs::read(imported_dir.join("config/options.txt")).unwrap(), b"example");
        assert!(!imported_dir.join("saves/World").exists());
        assert_eq!(imported.mc_version, profile.mc_version);
        assert_eq!(imported.icon, "crafting-table");
    }
}

pub fn validate_settings_source(profile: &Profile, profiles: &[Profile]) -> Result<()> {
    let mut seen = std::collections::HashSet::from([profile.id.as_str()]);
    let mut source = profile.settings_source.as_deref();
    while let Some(id) = source {
        ensure!(seen.insert(id), "Settings sources cannot form a cycle");
        source = profiles.iter().find(|p| p.id == id)
            .context("Settings source no longer exists")?.settings_source.as_deref();
    }
    Ok(())
}

// Minecraft uses the version field to migrate settings. Keep that marker and
// installation-specific values local to the receiving instance.
fn shared_option(key: &str) -> bool {
    !matches!(key, "" | "version" | "lastServer" | "fullscreenResolution")
}

pub fn sync_options(paths: &LauncherPaths, source: &str, target: &str) -> Result<()> {
    ensure!(source != target, "Select another settings source");
    let read = |path: &Path| -> Result<String> {
        let file = fs::File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Expected a regular options.txt");
        let mut text = String::new();
        file.take((1 << 20) + 1).read_to_string(&mut text)?;
        ensure!(text.len() <= 1 << 20, "options.txt exceeds 1 MiB");
        Ok(text)
    };
    let input = checked_root(paths, source)?.join("options.txt");
    ensure!(input.is_file() && input.canonicalize()? == input, "Launch the source instance and close Minecraft to generate options.txt");
    let input = read(&input)?;
    let root = checked_root(paths, target)?;
    let output = root.join("options.txt");
    let previous = match output.symlink_metadata() {
        Ok(meta) => { ensure!(meta.is_file(), "Expected a regular options.txt"); read(&output)? }
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let mut shared = std::collections::BTreeMap::new();
    for (key, value) in input.lines().filter_map(|s| s.split_once(':')) {
        if shared_option(key) { shared.insert(key, value); }
    }
    ensure!(!shared.is_empty(), "Source has no settings to sync");
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    for line in previous.lines() {
        if !line.split_once(':').is_some_and(|(key, _)| shared.contains_key(key)) {
            writeln!(tmp, "{line}")?;
        }
    }
    for (key, value) in shared { writeln!(tmp, "{key}:{value}")?; }
    tmp.as_file().sync_all()?;
    ensure!(tmp.as_file().metadata()?.len() <= 1 << 20, "Merged options exceed 1 MiB");
    tmp.persist(output)?;
    Ok(())
}

pub fn transfer_worlds(paths: &LauncherPaths, source: &Profile, target: &Profile) -> Result<()> {
    // The instance folders must still be real folders inside `instances/`.
    checked_root(paths, &source.id)?;
    checked_root(paths, &target.id)?;
    // Rust Edition keeps its worlds in Horizon's instance folder, so resolve the
    // saves folders instead of assuming `<profile>/saves`: a version switch used
    // to copy no worlds at all for a Rust Edition profile.
    let worlds = paths.saves_dir(&source.id)?;
    ensure!(worlds.is_dir(), "This profile has no worlds folder to transfer");
    ensure!(worlds.canonicalize()? == worlds, "Linked saves directory");
    let destination = paths.saves_dir(&target.id)?;
    if !destination.exists() {
        fs::create_dir_all(&destination)?;
    }
    ensure!(destination.canonicalize()? == destination, "Linked saves directory");
    for entry in fs::read_dir(worlds)? {
        let entry = entry?;
        ensure!(!entry.file_type()?.is_symlink(), "Linked world folder");
        if !entry.file_type()?.is_dir() { continue; }
        let name = entry.file_name().into_string().map_err(|_| anyhow::anyhow!("Unsupported world name"))?;
        crate::snapshots::save(paths, &source.id, &source.name, &name)?;
        let to = destination.join(&name);
        ensure!(!to.exists(), "Selected release already contains a world named {name}");
        fs::create_dir(&to)?;
        let from = entry.path();
        for item in WalkDir::new(&from).min_depth(1) {
            let item = item?;
            let relative = item.path().strip_prefix(&from)?;
            if relative == Path::new("session.lock") { continue; }
            let path = to.join(relative);
            if item.file_type().is_dir() { fs::create_dir(path)?; }
            else {
                ensure!(item.file_type().is_file(), "Unsupported world entry");
                fs::copy(item.path(), path)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod instance_tool_tests {
    use super::*;

    #[test]
    fn validates_settings_sources_against_the_current_library() {
        let mut first = Profile::default();
        let mut second = Profile::default();
        first.settings_source = Some(second.id.clone());
        assert!(validate_settings_source(&first, &[second.clone()]).is_ok());
        assert!(validate_settings_source(&first, &[]).is_err());
        second.settings_source = Some(first.id.clone());
        assert!(validate_settings_source(&first, &[second]).is_err());
        first.settings_source = Some(first.id.clone());
        assert!(validate_settings_source(&first, &[]).is_err());
    }

    #[test]
    fn sync_merges_bindings_and_pack_order_and_keeps_local_values() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().into())?;
        let source = paths.ensure_profile_layout("source")?;
        let target = paths.ensure_profile_layout("target")?;
        fs::write(source.join("options.txt"), "version:100\nkey_key.jump:key.keyboard.r\nresourcePacks:[\"a\",\"b\"]\n")?;
        fs::write(target.join("options.txt"), "version:200\nkey_key.jump:old\nmod:local\n")?;
        sync_options(&paths, "source", "target")?;
        let result = fs::read_to_string(target.join("options.txt"))?;
        assert_eq!(result, "version:200\nmod:local\nkey_key.jump:key.keyboard.r\nresourcePacks:[\"a\",\"b\"]\n");
        Ok(())
    }

    #[test]
    fn switching_carries_rust_edition_worlds_from_the_instance_folder() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().into())?;
        let (source, target) = (Profile::default(), Profile::default());
        let home = paths.ensure_profile_layout(&source.id)?;
        // The version switch creates the new instance first, then moves worlds.
        paths.ensure_profile_layout(&target.id)?;
        let world = home.join("instances/horizon/saves/Twilight Survival");
        fs::create_dir_all(&world)?;
        fs::write(world.join("level.dat"), b"world")?;
        transfer_worlds(&paths, &source, &target)?;
        assert_eq!(
            fs::read(paths.saves_dir(&target.id)?.join("Twilight Survival/level.dat"))?,
            b"world"
        );
        Ok(())
    }

    #[test]
    fn switching_copies_world_and_records_restorable_snapshot() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().into())?;
        let (source, target) = (Profile::default(), Profile::default());
        let old = paths.ensure_profile_layout(&source.id)?.join("saves/World");
        fs::create_dir(&old)?;
        fs::write(old.join("level.dat"), b"world")?;
        let new = paths.ensure_profile_layout(&target.id)?.join("saves/World");
        transfer_worlds(&paths, &source, &target)?;
        assert_eq!(fs::read(new.join("level.dat"))?, b"world");
        assert_eq!(fs::read(old.join("level.dat"))?, b"world");
        let saves = crate::snapshots::list(&paths)?;
        assert_eq!(saves.len(), 1);
        let restored = crate::snapshots::restore(&paths, &target.id, saves[0].id)?;
        assert!(new.parent().unwrap().join(restored).join("level.dat").is_file());
        Ok(())
    }
}
