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
    /// OneClient clusters only: false when the cluster launches in a shared
    /// game folder (the OneClient default) instead of its own folder. The
    /// imported Twilight profile is always a snapshot copy either way.
    pub isolated: bool,
    pub shared_game_dir: Option<PathBuf>,
    pub shared_group: Option<String>,
}

/// OneClient's layout rule: a cluster is dedicated (its folder is the game
/// dir) when its kind is isolated (Vanilla/Modded) or it carries a
/// `.dedicated_directory` marker. Otherwise it launches in the shared game
/// dir — `<data>/.minecraft`, or `<data>/shared/<group>` for the group named
/// by its `.shared_group` marker.
fn oneclient_layout(data_root: &Path, cluster_dir: &Path, kind: i64) -> (bool, Option<PathBuf>, Option<String>) {
    let dedicated = cluster_dir.join(".dedicated_directory").exists();
    if kind != 0 || dedicated {
        return (true, None, None);
    }
    let group = fs::read_to_string(cluster_dir.join(".shared_group")).ok()
        .map(|raw| raw.trim().to_owned())
        .filter(|name| !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\']));
    let game_dir = match &group {
        Some(group) => data_root.join("shared").join(group),
        None => data_root.join(".minecraft"),
    };
    (false, Some(game_dir), group)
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

fn external_profile(
    name: String,
    game: &str,
    loader: &str,
    build: Option<String>,
) -> Result<Profile> {
    let loader = match loader.to_lowercase().as_str() {
        "0" | "vanilla" | "minecraft" | "none" => ModLoaderKind::None,
        "1" | "forge" => ModLoaderKind::Forge,
        "2" | "neoforge" => ModLoaderKind::Neoforge,
        "3" | "quilt" => ModLoaderKind::Quilt,
        "4" | "fabric" => ModLoaderKind::Fabric,
        _ => anyhow::bail!("Unsupported mod loader"),
    };
    let build = build.filter(|v| !v.is_empty());
    let mut profile = Profile {
        name,
        mc_version: version(game)?,
        loader,
        auto_update_loader: build.is_none(),
        loader_version: version(build.as_deref().unwrap_or("latest"))?,
        ..Profile::default()
    };
    profile.isolated_game_dir = true;
    Ok(profile)
}

fn database(root: &Path, chosen: &Path, one: bool, out: &mut Vec<Source>) -> Result<()> {
    use rusqlite::{limits::Limit, Connection, OpenFlags};
    let (file, folder, launcher) = if one {
        ("user_data.db", "clusters", "OneClient")
    } else {
        ("app.db", "profiles", "Modrinth")
    };
    let file = root.join(file);
    ensure!(
        file.symlink_metadata()?.is_file(),
        "Expected a launcher database"
    );
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(std::time::Duration::from_millis(300))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 4_194_304)?;
    let custom = if one {
        None
    } else {
        db.query_row("SELECT custom_dir FROM settings LIMIT 1", [], |row| {
            row.get::<_, String>(0)
        })
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    };
    let parent = custom.as_deref().unwrap_or(root).join(folder);
    ensure!(
        is_plain_dir(&parent.symlink_metadata()?),
        "Missing instances directory"
    );
    let sql = if one {
        "SELECT folder_name,name,mc_version,CAST(mc_loader AS TEXT),mc_loader_version,overall_played,last_played,kind FROM clusters LIMIT 4096"
    } else if db.table_exists(None, "instances")? {
        "SELECT i.path,i.name,c.game_version,c.loader,c.loader_version,
         max(0,coalesce(i.submitted_time_played,0))+max(0,coalesce(i.recent_time_played,0)),datetime(i.last_played,'unixepoch'),NULL
         FROM instances i JOIN instance_content_sets c ON c.id=i.applied_content_set_id LIMIT 4096"
    } else {
        "SELECT path,name,game_version,mod_loader,mod_loader_version,
         max(0,coalesce(submitted_time_played,0))+max(0,coalesce(recent_time_played,0)),datetime(last_played,'unixepoch'),NULL FROM profiles LIMIT 4096"
    };
    // Older OneClient databases have no `kind` column; those clusters are
    // all shared-era OneClient clusters, so kind 0 (shared) is the default.
    let mut statement = match db.prepare(sql) {
        Ok(statement) => statement,
        Err(_) if one => db.prepare(
            "SELECT folder_name,name,mc_version,CAST(mc_loader AS TEXT),mc_loader_version,overall_played,last_played FROM clusters LIMIT 4096")?,
        Err(err) => return Err(err.into()),
    };
    let rows = statement.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<i64>>(7).unwrap_or_default(),
        ))
    })?;
    for (dir, name, game, kind, build, seconds, last, cluster_kind) in rows.flatten() {
        if Path::new(&dir).file_name() != Some(dir.as_ref()) || dir.contains(['/', '\\']) {
            continue;
        }
        let path = parent.join(&dir);
        if chosen != root && chosen != parent && chosen != path {
            continue;
        }
        if !path.symlink_metadata().is_ok_and(|m| is_plain_dir(&m)) {
            continue;
        }
        let Ok(mut profile) = external_profile(name, &game, &kind, build) else {
            continue;
        };
        profile.imported_seconds = seconds.unwrap_or_default().max(0) as u64;
        profile.last_played = last.and_then(|s| {
            chrono::DateTime::parse_from_rfc3339(&s)
                .map(|d| d.to_rfc3339())
                .ok()
                .or_else(|| {
                    chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S")
                        .ok()
                        .map(|d| d.and_utc().to_rfc3339())
                })
        });
        if let Ok(path) = path.canonicalize() {
            let (isolated, shared_game_dir, shared_group) = if one {
                let (isolated, game, group) = oneclient_layout(root, &path, cluster_kind.unwrap_or(0));
                (isolated, game, group)
            } else {
                (true, None, None)
            };
            out.push(Source {
                launcher,
                path,
                profile,
                isolated,
                shared_game_dir,
                shared_group,
            });
        }
    }
    Ok(())
}

fn detect(dir: &Path) -> Result<Source> {
    ensure!(is_plain_dir(&dir.symlink_metadata()?), "Linked instance");
    if dir.join(".instance.json").is_file() {
        let m = json(&dir.join(".instance.json"))?;
        let profile = external_profile(m["name"].as_str().context("Missing name")?.into(),
            m["mc_version"].as_str().context("Missing version")?, m["mc_loader"].as_str().context("Missing loader")?,
            m["mc_loader_version"].as_str().map(str::to_owned))?;
        let kind = match m["kind"].as_str() {
            Some("vanilla") => 1,
            Some("modded") => 2,
            _ => 0,
        };
        let data_root = dir.parent().and_then(|p| p.parent()).unwrap_or(dir);
        let (isolated, shared_game_dir, shared_group) = oneclient_layout(data_root, dir, kind);
        return Ok(Source { launcher: "OneClient", path: dir.canonicalize()?, profile, isolated, shared_game_dir, shared_group });
    }
    let mut path = dir.to_path_buf();
    let mut profile = Profile { auto_update_loader: false, isolated_game_dir: true, ..Profile::default() };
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
    Ok(Source { launcher, path: path.canonicalize()?, profile, isolated: true, shared_game_dir: None, shared_group: None })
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
    profile.isolated_game_dir = true;
    Some(profile)
}

fn scan(root: &Path, out: &mut Vec<Source>) {
    if !root.symlink_metadata().is_ok_and(|m| is_plain_dir(&m)) { return; }
    let before = out.len();
    for parent in root.ancestors().take(3) {
        for one in [false, true] { let _ = database(parent, root, one, out); }
    }
    if out.len() != before { return; }
    if let Some(parent) = root.parent().filter(|p| p.join("mmc-pack.json").is_file()) {
        if let Ok(source) = detect(parent) {
            if root.canonicalize().ok().as_ref() == Some(&source.path) { out.push(source); return; }
        }
    }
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
                out.push(Source { launcher: "Minecraft", path, profile: Profile { name, ..profile }, isolated: true, shared_game_dir: None, shared_group: None });
            }
        }
        return;
    }
    let mut containers = vec![root.join("clusters"), root.join("instances"), root.join("Instances")];
    if let Some(location) = setting(&root.join("prismlauncher.cfg"), "InstanceDir") {
        containers.push(root.join(location));
    }
    if root.file_name().is_some_and(|s| s.eq_ignore_ascii_case("instances") || s == "clusters") {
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
        if let Some(old) = directories::ProjectDirs::from("org", "Polyfrost", "OneClient") {
            scan(old.data_local_dir(), &mut sources);
        }
        for path in [
            data.join("Polyfrost/OneClient"), data.join("OneClient"), data.join("oneclient"), data.join("ModrinthApp"),
            data.join("com.modrinth.theseus"), home.join(".var/app/com.modrinth.ModrinthApp/data/ModrinthApp"),
            data.join("PrismLauncher"), home.join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher"),
            data.join("gdlauncher_next"), home.join("curseforge/minecraft"), home.join("Documents/curseforge/minecraft"),
            home.join(".minecraft"), data.join(".minecraft"),
        ] { scan(&path, &mut sources); }
    }
    sources.sort_by(|a,b| (&a.path, &a.profile.name, &a.profile.mc_version).cmp(&(&b.path, &b.profile.name, &b.profile.mc_version)));
    sources.dedup_by(|a,b| a.path == b.path && a.profile.name == b.profile.name && a.profile.mc_version == b.profile.mc_version);
    sources
}

/// Copy one whitelist entry as real files. A symlink is followed only when
/// its canonical target stays inside an allowed root (the cluster folder,
/// the shared game folder, or the OneClient data root), so an import can
/// never pull arbitrary files off the user's disk. Directory targets
/// already on the copy stack are refused, so linked content cannot loop.
fn copy_dir(src: &Path, dst: &Path, allowed: &[PathBuf], stack: &mut Vec<PathBuf>) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        if entry.file_name() == "session.lock" { continue; }
        copy_entry(&entry.path(), &dst.join(entry.file_name()), allowed, stack)?;
    }
    Ok(())
}

fn copy_entry(src: &Path, dst: &Path, allowed: &[PathBuf], stack: &mut Vec<PathBuf>) -> Result<()> {
    let meta = src.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        let target = src.canonicalize()?;
        ensure!(allowed.iter().any(|root| target.starts_with(root)),
            "Linked content outside the source launcher's folders: {}", src.display());
        return copy_entry(&target, dst, allowed, stack);
    }
    if meta.is_dir() {
        let canonical = src.canonicalize()?;
        ensure!(!stack.contains(&canonical), "Linked content loops back on itself: {}", src.display());
        stack.push(canonical);
        let result = copy_dir(src, dst, allowed, stack);
        stack.pop();
        return result;
    }
    ensure!(meta.is_file(), "Special file: {}", src.display());
    let mut target = fs::File::create_new(dst)?;
    let copied = std::io::copy(&mut fs::File::open(src)?.take(meta.len() + 1), &mut target)?;
    ensure!(copied == meta.len(), "File changed during import: {}", src.display());
    Ok(())
}

pub fn copy(paths: &LauncherPaths, source: Source) -> Result<Profile> {
    let Source { path: root, shared_game_dir, profile, .. } = source;
    ensure!(root.canonicalize()? == root && is_plain_dir(&root.symlink_metadata()?), "Source folder changed");
    ensure!(is_plain_dir(&paths.instances_dir().symlink_metadata()?), "Linked instances directory");
    let instances = paths.instances_dir().canonicalize()?;
    let twilight_root = paths.root.canonicalize()?;
    ensure!(!root.starts_with(&twilight_root) && !instances.starts_with(&root), "Source overlaps Twilight data");
    // OneClient shared clusters keep saves/config in the shared game
    // folder and only per-launch content (mods) in the cluster folder.
    // Import both roots: mods from the cluster, everything else from the
    // game folder (which is the cluster folder itself when isolated).
    // The result is always a snapshot in a fresh Twilight folder.
    // The shared game dir must resolve inside the OneClient data root
    // (two levels above the cluster folder, clusters/<folder>): a
    // source-controlled `.minecraft` symlink pointing anywhere else
    // would otherwise enter the link allowance below and let the import
    // pull unrelated files off the user's disk.
    let data_root = if shared_game_dir.is_some() {
        root.parent().and_then(|p| p.parent()).and_then(|p| p.canonicalize().ok())
    } else {
        None
    };
    // Fail closed: without a resolved data root the containment check
    // below would be skipped while the game root still enters `allowed`.
    if shared_game_dir.is_some() {
        ensure!(data_root.is_some(), "Could not resolve the launcher data folder");
    }
    let game_root = match &shared_game_dir {
        Some(game) => match game.canonicalize() {
            Ok(game) => {
                ensure!(!game.starts_with(&twilight_root) && !instances.starts_with(&game), "Source overlaps Twilight data");
                if let Some(data_root) = &data_root {
                    ensure!(game.starts_with(data_root), "Shared game folder is outside the launcher's data folder");
                }
                game
            }
            // A missing shared dir has nothing to import from; fall back
            // to the cluster folder (its own saves, if any, still import).
            Err(_) => root.clone(),
        },
        None => root.clone(),
    };
    let mut allowed = vec![root.clone()];
    if game_root != root {
        allowed.push(game_root.clone());
    }
    if let Some(data_root) = data_root {
        // Package-cache links live under the data root.
        if !allowed.contains(&data_root) {
            allowed.push(data_root);
        }
    }
    let stage = tempfile::tempdir_in(&instances)?;
    for folder in PROFILE_DIRS { fs::create_dir(stage.path().join(folder))?; }
    for name in ["mods", "config", "saves", "resourcepacks", "shaderpacks", "screenshots",
        "datapacks_global", "defaultconfigs", "kubejs", "scripts", "options.txt", "servers.dat"] {
        let origin_root = if name == "mods" { &root } else { &game_root };
        let src = origin_root.join(name);
        let metadata = match src.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err.into()),
        };
        if matches!(name, "options.txt" | "servers.dat") {
            ensure!(metadata.is_file() || metadata.file_type().is_symlink(), "Expected a regular file for {name}");
        } else {
            ensure!(metadata.is_dir() || metadata.file_type().is_symlink(), "Invalid source directory: {name}");
        }
        copy_entry(&src, &stage.path().join(name), &allowed, &mut Vec::new())?;
    }
    fs::rename(stage.path(), paths.profile_dir(&profile.id)?)?;
    Ok(profile)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn database_imports_scope_playtime_to_the_selected_folder() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for folder in ["clusters/Test", "profiles/Pack"] { fs::create_dir_all(root.join(folder))?; }
        rusqlite::Connection::open(root.join("user_data.db"))?.execute_batch(
            "CREATE TABLE clusters(folder_name,name,mc_version,mc_loader,mc_loader_version,overall_played,last_played);
             INSERT INTO clusters VALUES('Test','Test','1.21',4,'0.16',123,'2025-01-02T00:00:00Z');")?;
        let db = rusqlite::Connection::open(root.join("app.db"))?;
        db.execute_batch("CREATE TABLE profiles(path,name,game_version,mod_loader,mod_loader_version,submitted_time_played,recent_time_played,last_played);
            INSERT INTO profiles VALUES('Pack','Pack','1.21','vanilla',NULL,70,30,1700000000),
            ('../clusters/Test','Escape','1.21','forge','51',0,0,NULL);")?;
        assert_eq!(discover(Some(root.into())).len(), 2);
        let selected = discover(Some(root.join("profiles/Pack")));
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].profile.imported_seconds, 100);
        assert!(selected[0].profile.last_played.is_some());
        let one = discover(Some(root.join("clusters")));
        assert_eq!(one[0].profile.loader, ModLoaderKind::Fabric);
        assert_eq!(one[0].profile.imported_seconds, 123);
        db.execute_batch("CREATE TABLE instances AS SELECT *,1 AS applied_content_set_id FROM profiles WHERE path='Pack';
            CREATE TABLE instance_content_sets AS SELECT 1 AS id,'1.21' AS game_version,'quilt' AS loader,'1' AS loader_version;")?;
        assert_eq!(discover(Some(root.join("profiles")))[0].profile.loader, ModLoaderKind::Quilt);
        Ok(())
    }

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

    fn write_oneclient_cluster(data: &Path, kind: &str) -> Result<PathBuf> {
        let cluster = data.join("clusters/Test");
        fs::create_dir_all(&cluster)?;
        fs::write(cluster.join(".instance.json"),
            format!(r#"{{"name":"Test","mc_version":"1.21","mc_loader":"fabric","kind":"{kind}"}}"#))?;
        Ok(cluster)
    }

    #[test]
    fn shared_group_and_dedicated_markers_choose_the_game_dir() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let data = temp.path().join("OC");
        let cluster = write_oneclient_cluster(&data, "one_client")?;
        let plain = detect(&cluster)?;
        assert!(!plain.isolated);
        assert_eq!(plain.shared_group, None);
        assert_eq!(plain.shared_game_dir, Some(data.join(".minecraft")));

        fs::write(cluster.join(".shared_group"), "friends\n")?;
        let grouped = detect(&cluster)?;
        assert!(!grouped.isolated);
        assert_eq!(grouped.shared_group.as_deref(), Some("friends"));
        assert_eq!(grouped.shared_game_dir, Some(data.join("shared/friends")));

        // A traversal-shaped group is not a group: fall back to the default.
        fs::write(cluster.join(".shared_group"), "../evil")?;
        let fallback = detect(&cluster)?;
        assert_eq!(fallback.shared_group, None);
        assert_eq!(fallback.shared_game_dir, Some(data.join(".minecraft")));

        fs::remove_file(cluster.join(".shared_group"))?;
        fs::write(cluster.join(".dedicated_directory"), "")?;
        let dedicated = detect(&cluster)?;
        assert!(dedicated.isolated);
        assert_eq!(dedicated.shared_game_dir, None);

        let vanilla = write_oneclient_cluster(&temp.path().join("OC2"), "vanilla")?;
        assert!(detect(&vanilla)?.isolated);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn shared_cluster_imports_mods_from_the_cluster_and_the_rest_from_the_game_dir() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().join("Twilight"))?;
        let data = temp.path().join("OC");
        let cluster = write_oneclient_cluster(&data, "one_client")?;
        fs::create_dir_all(cluster.join("mods"))?;
        fs::write(cluster.join("mods/a.jar"), b"mod")?;
        let game = data.join(".minecraft");
        fs::create_dir_all(game.join("saves/World"))?;
        fs::write(game.join("saves/World/level.dat"), b"world")?;
        fs::create_dir_all(game.join("config"))?;
        fs::write(game.join("config/x.toml"), b"cfg")?;
        // A package-cache link inside the data root materializes as a file.
        fs::create_dir_all(data.join("metadata/packages"))?;
        fs::write(data.join("metadata/packages/y.toml"), b"cached")?;
        std::os::unix::fs::symlink(data.join("metadata/packages/y.toml"), game.join("config/linked.toml"))?;
        // The per-launch mods link in the game dir is never read: mods
        // come from the cluster folder.
        fs::create_dir_all(game.join("mods"))?;
        std::os::unix::fs::symlink(cluster.join("mods"), game.join("mods/Test"))?;

        let source = detect(&cluster)?;
        assert!(!source.isolated);
        let imported = copy(&paths, source)?;
        let dest = paths.profile_dir(&imported.id)?;
        assert_eq!(fs::read(dest.join("mods/a.jar"))?, b"mod");
        assert_eq!(fs::read(dest.join("saves/World/level.dat"))?, b"world");
        assert_eq!(fs::read(dest.join("config/x.toml"))?, b"cfg");
        let linked = dest.join("config/linked.toml");
        assert_eq!(fs::read(&linked)?, b"cached");
        assert!(!linked.symlink_metadata()?.file_type().is_symlink());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn shared_import_refuses_links_escaping_the_launcher_folders() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().join("Twilight"))?;
        let data = temp.path().join("OC");
        let cluster = write_oneclient_cluster(&data, "one_client")?;
        let game = data.join(".minecraft");
        fs::create_dir_all(game.join("saves"))?;
        fs::write(temp.path().join("outside.txt"), b"secret")?;
        std::os::unix::fs::symlink(temp.path().join("outside.txt"), game.join("saves/escape.txt"))?;
        assert!(copy(&paths, detect(&cluster)?).is_err());
        assert_eq!(fs::read_dir(paths.instances_dir())?.count(), 0);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn shared_import_refuses_a_game_dir_symlink_escaping_the_data_root() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(temp.path().join("Twilight"))?;
        let data = temp.path().join("OC");
        let cluster = write_oneclient_cluster(&data, "one_client")?;
        // <data>/.minecraft is a symlink to a folder outside the data root.
        let outside = temp.path().join("outside");
        fs::create_dir_all(outside.join("saves/World"))?;
        fs::write(outside.join("saves/World/level.dat"), b"secret")?;
        std::os::unix::fs::symlink(&outside, data.join(".minecraft"))?;
        assert!(copy(&paths, detect(&cluster)?).is_err());
        assert_eq!(fs::read_dir(paths.instances_dir())?.count(), 0);
        Ok(())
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
