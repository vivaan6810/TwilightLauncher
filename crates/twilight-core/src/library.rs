use crate::models::{ModLoaderKind, Profile};
use crate::paths::LauncherPaths;
use anyhow::{ensure, Context, Result};
use std::{fs, io, path::Path};
use walkdir::WalkDir;
use zip::{write::SimpleFileOptions, ZipWriter};

pub const MAX_LOCAL_PACK_BYTES: u64 = 512 << 20;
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
    let dir = paths.root.join("exports");
    fs::create_dir_all(&dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    let mut archive = ZipWriter::new(tmp.as_file_mut());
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
            archive.start_file(format!("overrides/{relative}"), SimpleFileOptions::default().large_file(item.metadata()?.len() >= u32::MAX as u64))?;
            io::copy(&mut fs::File::open(item.path())?, &mut archive)?;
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
        assert!(copy_dir.join("saves/World/level.dat").is_file());
        let pack = export(&paths, &profile, vec!["config".into()]).unwrap();
        let bytes = fs::read(pack).unwrap();
        let imported = crate::modrinth::import_archive(&reqwest::Client::new(), &paths, bytes, None, None, 4096).await.unwrap();
        let imported_dir = paths.profile_dir(&imported.id).unwrap();
        assert_eq!(fs::read(imported_dir.join("config/options.txt")).unwrap(), b"example");
        assert!(!imported_dir.join("saves/World").exists());
        assert_eq!(imported.mc_version, profile.mc_version);
    }
}
