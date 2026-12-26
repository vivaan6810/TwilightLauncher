//! Read launcher metadata, then copy game data into a fresh Twilight instance.
use crate::{models::{ModLoaderKind, Profile}, paths::{is_plain_dir, LauncherPaths, PROFILE_DIRS}};
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{fs, io::Read, path::{Path, PathBuf}};

#[derive(serde::Serialize)]
pub struct Source {
    pub launcher: &'static str,
    pub path: PathBuf,
    pub profile: Profile,
}

fn text(path: &Path) -> Result<String> {
    ensure!(path.symlink_metadata()?.is_file(), "Expected a metadata file");
    let mut raw = String::new();
    fs::File::open(path)?.take(4_194_305).read_to_string(&mut raw)?;
    ensure!(raw.len() <= 4_194_304, "Launcher metadata too large");
    Ok(raw.trim_start_matches('\u{feff}').to_owned())
}

fn json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_str(&text(path)?)?)
}

fn setting(path: &Path, key: &str) -> Option<String> {
    text(path).ok()?.lines().filter_map(|line| line.split_once('='))
        .find(|(k, v)| k.trim() == key && !v.trim().is_empty()).map(|(_,v)| v.trim().to_owned())
}

fn version(raw: &str) -> Result<String> {
    ensure!(!raw.is_empty() && raw.len() <= 128 && !raw.starts_with('.')
        && raw.bytes().all(|c| c.is_ascii_alphanumeric() || b".-_+".contains(&c)), "Invalid version");
    Ok(raw.to_owned())
}

fn detect(dir: &Path) -> Result<Source> {
    ensure!(is_plain_dir(&dir.symlink_metadata()?), "Linked instance");
    let mut path = dir.to_path_buf();
    let mut profile = Profile { auto_update_loader: false, ..Profile::default() };
    let (launcher, name) = if dir.join("mmc-pack.json").is_file() {
        let pack = json(&dir.join("mmc-pack.json"))?;
        let parts = pack["components"].as_array().context("Missing components")?;
        let component = |uid: &str| parts.iter().find(|p| p["uid"] == uid);
        profile.mc_version = version(component("net.minecraft").and_then(|v| v["version"].as_str()).context("Missing Minecraft")?)?;
        for (uid, loader) in [
            ("net.minecraftforge", ModLoaderKind::Forge), ("net.neoforged", ModLoaderKind::Neoforge),
            ("net.neoforged.neoforge", ModLoaderKind::Neoforge),
            ("net.fabricmc.fabric-loader", ModLoaderKind::Fabric), ("org.quiltmc.quilt-loader", ModLoaderKind::Quilt),
        ] {
            if let Some(part) = component(uid) {
                ensure!(profile.loader == ModLoaderKind::None, "Conflicting loaders");
                profile.loader = loader;
                profile.loader_version = version(part["version"].as_str().context("Missing loader version")?)?;
            }
        }
        path = ["minecraft", ".minecraft"].iter().map(|sub| dir.join(sub))
            .find(|p| p.symlink_metadata().is_ok_and(|m| is_plain_dir(&m))).context("Missing game folder")?;
        ("Prism Launcher", setting(&dir.join("instance.cfg"), "name"))
    } else if dir.join("minecraftinstance.json").is_file() {
        let meta = json(&dir.join("minecraftinstance.json"))?;
        profile.mc_version = version(meta["gameVersion"].as_str().context("Missing game version")?)?;
        if !meta["baseModLoader"].is_null() {
            let (kind, raw) = meta["baseModLoader"]["name"].as_str().and_then(|s| s.split_once('-')).context("Invalid loader")?;
            profile.loader = serde_json::from_value(Value::String(kind.to_lowercase()))?;
            let raw = raw.strip_prefix(&format!("{}-", profile.mc_version)).unwrap_or(raw);
            profile.loader_version = version(raw.strip_suffix(&format!("-{}", profile.mc_version)).unwrap_or(raw))?;
        }
        ("CurseForge", meta["name"].as_str().map(str::to_owned))
    } else {
        let meta = json(&dir.join("config.json"))?;
        let loader = &meta["loader"];
        profile.mc_version = version(loader["mcVersion"].as_str().context("Missing game version")?)?;
        let kind = loader["loaderType"].as_str().context("Missing loader type")?.to_lowercase();
        if kind != "vanilla" {
            profile.loader = serde_json::from_value(Value::String(kind))?;
            profile.loader_version = version(loader["loaderVersion"].as_str().context("Missing loader version")?)?;
        }
        ("GDLauncher", loader["sourceName"].as_str().map(str::to_owned))
    };
    profile.name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into_owned());
    Ok(Source { launcher, path: path.canonicalize()?, profile })
}

fn minecraft_profile(id: &str) -> Option<Profile> {
    let numeric = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    let release = |s: &str| (2..=3).contains(&s.split('.').count()) && s.split('.').all(numeric);
    let mut profile = Profile::default();
    let game = if let Some((game, forge)) = id.split_once("-forge-") {
        if !release(game) || !release(forge) { return None; }
        profile.loader = ModLoaderKind::Forge;
        profile.loader_version = version(forge).ok()?;
        profile.auto_update_loader = false;
        game
    } else {
        let snapshot = matches!(id.as_bytes(), [b'0'..=b'9', b'0'..=b'9', b'w', b'0'..=b'9', b'0'..=b'9', b'a'..=b'z']);
        let preview = ["-pre", "-rc", "-snapshot-", "-pre-", "-rc-"].iter().any(|sep|
            id.split_once(sep).is_some_and(|(base, n)| release(base) && numeric(n)));
        if !matches!(id, "latest-release" | "latest-snapshot") && !release(id) && !snapshot && !preview {
            return None;
        }
        id
    };
    profile.mc_version = version(game).ok()?;
    Some(profile)
}

fn scan(root: &Path, out: &mut Vec<Source>) {
    if !root.symlink_metadata().is_ok_and(|m| is_plain_dir(&m)) { return; }
    if let Ok(source) = detect(root) {
        out.push(source);
        return;
    }
    if let Ok(data) = json(&root.join("launcher_profiles.json"))
        .or_else(|_| json(&root.join("launcher_profiles_microsoft_store.json"))) {
        if let Some(profiles) = data["profiles"].as_object() {
            for entry in profiles.values() {
                let Some(id) = entry["lastVersionId"].as_str().or_else(|| entry["type"].as_str()) else { continue };
                let Some(profile) = minecraft_profile(id) else { continue };
                let game = entry["gameDir"].as_str().filter(|v| !v.is_empty()).map(Path::new).unwrap_or(root);
                if !game.is_absolute() || !game.symlink_metadata().is_ok_and(|m| is_plain_dir(&m)) { continue; }
                let Ok(path) = game.canonicalize() else { continue };
                let name = entry["name"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id).to_owned();
                out.push(Source { launcher: "Minecraft", path, profile: Profile { name, ..profile } });
            }
        }
        return;
    }
    let mut containers = vec![root.join("instances"), root.join("Instances")];
    if let Some(location) = setting(&root.join("prismlauncher.cfg"), "InstanceDir") {
        containers.push(root.join(location));
    }
    if root.file_name().is_some_and(|s| s.eq_ignore_ascii_case("instances")) {
        containers.push(root.to_path_buf());
    }
    for parent in containers {
        if !parent.symlink_metadata().is_ok_and(|m| is_plain_dir(&m)) { continue; }
        let Ok(entries) = fs::read_dir(parent) else { continue };
        for entry in entries.flatten() {
            if let Ok(source) = detect(&entry.path()) { out.push(source); }
        }
    }
}

pub fn discover(chosen: Option<PathBuf>) -> Vec<Source> {
    let mut sources = Vec::new();
    if let Some(path) = chosen {
        scan(&path, &mut sources);
    } else if let Some(base) = directories::BaseDirs::new() {
        let home = base.home_dir();
        let data = base.data_dir();
        for path in [
            data.join("PrismLauncher"), home.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher"),
            data.join("gdlauncher_next"), home.join("curseforge/minecraft"), home.join("Documents/curseforge/minecraft"),
            home.join(".minecraft"), data.join(".minecraft"),
        ] { scan(&path, &mut sources); }
    }
    sources.sort_by(|a,b| (&a.path, &a.profile.name, &a.profile.mc_version).cmp(&(&b.path, &b.profile.name, &b.profile.mc_version)));
    sources.dedup_by(|a,b| a.path == b.path && a.profile.name == b.profile.name && a.profile.mc_version == b.profile.mc_version);
    sources
}

pub fn copy(paths: &LauncherPaths, source: Source) -> Result<Profile> {
    let root = source.path;
    ensure!(root.canonicalize()? == root && is_plain_dir(&root.symlink_metadata()?), "Source folder changed");
    ensure!(is_plain_dir(&paths.instances_dir().symlink_metadata()?), "Linked instances directory");
    let instances = paths.instances_dir().canonicalize()?;
    ensure!(!root.starts_with(paths.root.canonicalize()?) && !instances.starts_with(&root), "Source overlaps Twilight data");
    let stage = tempfile::tempdir_in(&instances)?;
    for folder in PROFILE_DIRS { fs::create_dir(stage.path().join(folder))?; }
    for item in fs::read_dir(&root)? {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        if !matches!(name, "mods" | "config" | "saves" | "resourcepacks" | "shaderpacks" | "screenshots" |
            "datapacks_global" | "defaultconfigs" | "kubejs" | "scripts" | "options.txt" | "servers.dat") { continue; }
        let metadata = item.path().symlink_metadata()?;
        if matches!(name, "options.txt" | "servers.dat") {
            ensure!(metadata.is_file(), "Expected a regular file for {name}");
        } else {
            ensure!(is_plain_dir(&metadata), "Invalid source directory: {name}");
        }
        for entry in walkdir::WalkDir::new(item.path()).follow_root_links(false) {
            let entry = entry?;
            let path = entry.path();
            if entry.file_name() == "session.lock" { continue; }
            let dest = stage.path().join(path.strip_prefix(&root)?);
            let meta = path.symlink_metadata()?;
            ensure!(path.canonicalize()? == path, "Linked source: {}", path.display());
            if is_plain_dir(&meta) {
                fs::create_dir_all(dest)?;
            } else {
                ensure!(meta.is_file(), "Special file: {}", path.display());
                let mut target = fs::File::create_new(dest)?;
                let copied = std::io::copy(&mut fs::File::open(path)?.take(meta.len() + 1), &mut target)?;
                ensure!(copied == meta.len(), "File changed during import: {}", path.display());
            }
        }
    }
    fs::rename(stage.path(), paths.profile_dir(&source.profile.id)?)?;
    Ok(source.profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_four_layouts_and_copies_only_game_data() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().join("Twilight"))?;
        let home = temp.path().join("external");
        let prism = home.join("custom/Example");
        fs::create_dir_all(prism.join(".minecraft/saves/World"))?;
        fs::write(home.join("prismlauncher.cfg"), "[General]\nInstanceDir=custom")?;
        fs::write(prism.join("instance.cfg"), "name=Example")?;
        fs::write(prism.join("mmc-pack.json"), r#"{"components":[{"uid":"net.minecraft","version":"1.21.1"},{"uid":"net.fabricmc.fabric-loader","version":"0.16.9"}]}"#)?;
        let original = prism.join(".minecraft/saves/World/level.dat");
        fs::write(&original, b"world")?;
        fs::write(prism.join(".minecraft/launcher_accounts.json"), b"private")?;
        let mut found = discover(Some(home.clone()));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].profile.loader, ModLoaderKind::Fabric);
        let imported = copy(&paths, found.remove(0))?;
        let dest = paths.profile_dir(&imported.id)?;
        assert!(!dest.join("launcher_accounts.json").exists());
        let world = dest.join("saves/World/level.dat");
        assert_eq!(fs::read(&world)?, b"world");
        fs::write(world, b"changed")?;
        assert_eq!(fs::read(original)?, b"world");

        let curse = home.join("Instances/Pack");
        fs::create_dir_all(&curse)?;
        fs::write(curse.join("minecraftinstance.json"), r#"{"gameVersion":"1.20.1","baseModLoader":{"name":"forge-47.3.0-1.20.1"}}"#)?;
        assert_eq!(detect(&curse)?.profile.loader_version, "47.3.0");
        let gd = home.join("instances/GD");
        fs::create_dir_all(&gd)?;
        fs::write(gd.join("config.json"), r#"{"loader":{"mcVersion":"1.21","loaderType":"quilt","loaderVersion":"0.26.0"}}"#)?;
        assert_eq!(detect(&gd)?.profile.loader, ModLoaderKind::Quilt);
        assert_eq!(discover(Some(home.clone())).len(), 3);
        fs::write(gd.join("config.json"), r#"{"loader":{"mcVersion":"../bad","loaderType":"vanilla"}}"#)?;
        assert!(detect(&gd).is_err());
        let vanilla = home.join(".minecraft");
        fs::create_dir_all(&vanilla)?;
        fs::write(vanilla.join("launcher_profiles.json"), r#"{"profiles":{"a":{"lastVersionId":"latest-release"},"b":{"lastVersionId":"../bad"}}}"#)?;
        let found = discover(Some(vanilla));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].profile.mc_version, "latest-release");
        let linked = paths.root.join("other");
        fs::create_dir(&linked)?;
        fs::write(linked.join("minecraftinstance.json"), r#"{"gameVersion":"1.21"}"#)?;
        assert!(copy(&paths, detect(&linked)?).is_err());
        Ok(())
    }

    #[test]
    fn minecraft_versions_keep_forge_separate_and_skip_custom_ids() {
        let forge = minecraft_profile("1.20.1-forge-47.3.0").unwrap();
        assert_eq!(forge.mc_version, "1.20.1");
        assert_eq!(forge.loader, ModLoaderKind::Forge);
        assert_eq!(forge.loader_version, "47.3.0");
        assert!(!forge.auto_update_loader);
        for id in ["1.21.4", "24w14a", "1.21-pre1", "latest-snapshot"] {
            assert_eq!(minecraft_profile(id).unwrap().mc_version, id);
        }
        for id in ["1.21.4-OptiFine", "1.20.1-forge-", "1.20.1-forge-47.3.0-custom"] {
            assert!(minecraft_profile(id).is_none());
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_links_without_publishing_partial_profiles() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().join("Twilight"))?;
        let src = temp.path().join("game");
        fs::create_dir_all(src.join("mods"))?;
        fs::write(src.join("minecraftinstance.json"), r#"{"gameVersion":"1.21"}"#)?;
        std::os::unix::fs::symlink(temp.path(), src.join("mods/link"))?;
        assert!(copy(&paths, detect(&src)?).is_err());
        assert_eq!(fs::read_dir(paths.instances_dir())?.count(), 0);
        Ok(())
    }
}
