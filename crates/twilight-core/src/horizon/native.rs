//! Preflight only. Horizon still validates and builds the actual packages.
use anyhow::{ensure, Context, Result};
use std::{fs, io::Read, path::Path};

#[derive(serde::Deserialize)]
struct Manifest {
    id: String,
    native: Option<serde::de::IgnoredAny>,
    wasm: Option<serde::de::IgnoredAny>,
}

// Allow Horizon's 512 MiB content and 64 MiB source budgets plus ZIP overhead.
const MAX_ARCHIVE_BYTES: u64 = 640 << 20;
const MAX_ENTRIES: usize = 65_536;

fn package_manifest(path: &Path) -> Result<Option<Manifest>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "Expected a regular Horizon mod file"
    );
    let mut file = fs::File::open(path)?;
    ensure!(
        file.metadata()?.len() <= MAX_ARCHIVE_BYTES,
        "Horizon archive exceeds 640 MiB"
    );
    // Read the directory count before allocating or scanning individual entries.
    // Stream metadata so even long filenames do not accumulate in memory.
    let mut zip = zip::unstable::read::ZipIterable::try_new(&mut file, Default::default())?;
    ensure!(zip.len() <= MAX_ENTRIES, "Too many Horizon archive entries");
    let mut manifest = None;
    for entry in zip.files()? {
        let entry = entry?;
        let name = entry.name()?;
        // Horizon ignores packages from before the flat SDK format.
        if matches!(
            name.split('/').next(),
            Some("horizon-native.json" | "horizon-mixin.toml" | "native" | "rust")
        ) {
            return Ok(None);
        }
        if name == "horizon-mod.toml" {
            ensure!(manifest.is_none(), "Duplicate Horizon mod manifest");
            manifest = Some(entry);
        }
    }
    const LIMIT: u64 = 32 << 20;
    let mut text = String::new();
    manifest
        .context("Missing Horizon mod manifest")?
        .with_reader(&mut file, Default::default())?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 <= LIMIT,
        "Horizon mod manifest exceeds 32 MiB"
    );
    let manifest: Manifest = toml::from_str(&text)?;
    let id = &manifest.id;
    ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        "Invalid Horizon mod ID"
    );
    Ok(Some(manifest))
}

type Switches = std::collections::HashMap<String, bool>;

fn switches(home: &Path) -> Result<Switches> {
    let settings = match fs::read_to_string(home.join("horizon-mods.txt")) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Switches::new()),
        Err(e) => return Err(e.into()),
    };
    let mut result = Switches::new();
    for (key, value) in settings.lines().filter_map(|line| line.split_once(':')) {
        if let Some(id) = key.trim().strip_prefix("mod.") {
            // Horizon considers any true entry enabled, even with duplicates.
            *result.entry(id.to_owned()).or_default() |= value.trim() == "true";
        }
    }
    Ok(result)
}

// Horizon stages by manifest ID, even when the file has been renamed.
// For unreadable packages only, a known disabled filename can be skipped.
fn native_enabled(path: &Path, settings: &Switches) -> Result<bool> {
    if !settings.values().any(|on| *on) {
        return Ok(false);
    }
    let disabled = path
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|id| settings.get(id) == Some(&false));
    match package_manifest(path) {
        Ok(Some(manifest)) => Ok(settings.get(&manifest.id) == Some(&true)),
        Ok(None) => Ok(false),
        Err(_) if disabled => Ok(false),
        Err(error) => Err(error).with_context(|| {
            format!(
                "Cannot read {}. Reinstall or remove this native mod.",
                path.display()
            )
        }),
    }
}

fn describe_mod(home: &Path, row: &mut serde_json::Value, settings: &Switches) {
    use serde_json::json;
    row["enabled"] = json!(null);
    row["mod_status"] = json!("Unavailable");
    let Some((folder, name)) = row["file"].as_str().and_then(|f| f.split_once('/')) else {
        return;
    };
    if !matches!(folder, "horizon-native-mods" | "horizon-mods")
        || name.contains(['/', '\\', ':'])
        || !name.ends_with(".hmod")
    {
        return;
    }
    let dir = home.join(folder);
    if dir.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
        return;
    }
    let path = dir.join(name);
    let manifest = match package_manifest(&path) {
        Ok(Some(m)) => m,
        _ => {
            row["mod_status"] = json!(if !path.exists() {
                "File missing"
            } else {
                "Failed"
            });
            return;
        }
    };
    let native = folder == "horizon-native-mods" || manifest.native.is_some();
    let enabled = settings.get(&manifest.id) == Some(&true);
    // Horizon's CLI switches by file stem. Never toggle another ID for a renamed archive.
    let switchable = name.strip_suffix(".hmod") == Some(manifest.id.as_str());
    row["mod_type"] = json!(if native {
        "Native"
    } else if manifest.wasm.is_some() {
        "WebAssembly"
    } else {
        "Content"
    });
    row["enabled"] = json!(enabled);
    row["switchable"] = json!(switchable);
    row["mod_status"] = json!(if !switchable {
        "Renamed"
    } else if !enabled {
        "Off"
    } else if native {
        "Build on launch"
    } else {
        "Ready"
    });
}

pub async fn installed_mods(
    paths: &super::LauncherPaths,
    profile: &super::Profile,
) -> Result<serde_json::Value> {
    let mut packs = super::json(paths, profile, &["mods", "list", "--instance", "horizon"]).await?;
    let home = paths.profile_dir(&profile.id)?;
    tokio::task::spawn_blocking(move || {
        let settings = switches(&home)?;
        if let Some(rows) = packs.as_array_mut() {
            for row in rows.iter_mut().filter(|row| row["kind"] == "mod") {
                describe_mod(&home, row, &settings);
            }
        }
        Ok(packs)
    })
    .await?
}

pub(super) fn needs_build(home: &Path) -> Result<bool> {
    let files = match fs::read_dir(home.join("horizon-native-mods")) {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let settings = switches(home)?;
    for entry in files {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "hmod") {
            continue;
        }
        if native_enabled(&path, &settings)? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
pub(super) fn fixture(home: &Path) -> Result<()> {
    use std::io::Write;
    let folder = home.join("horizon-native-mods");
    fs::create_dir_all(&folder)?;
    let mut zip = zip::ZipWriter::new(fs::File::create(folder.join("renamed.hmod"))?);
    zip.start_file("horizon-mod.toml", zip::write::SimpleFileOptions::default())?;
    zip.write_all(b"id = 'coordinates'\n[native]\ngame = '26.3'\n")?;
    zip.finish()?;
    Ok(())
}

#[test]
fn checks_manifest_id_and_switches_before_building() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    assert!(!needs_build(home)?);
    fixture(home)?;
    assert!(!needs_build(home)?);
    let list = home.join("horizon-mods.txt");
    fs::write(&list, "mod.renamed:true\nmod.coordinates:false\n")?;
    assert!(!needs_build(home)?);
    fs::write(&list, "mod.coordinates : true\n")?;
    assert!(needs_build(home)?);
    fs::write(home.join("horizon-native-mods/renamed.hmod"), b"bad")?;
    assert!(needs_build(home).is_err());
    fs::write(&list, "mod.renamed:false\nmod.other:true\n")?;
    assert!(!needs_build(home)?);
    fs::write(&list, "mod.renamed:true\n")?;
    assert!(needs_build(home).is_err());
    Ok(())
}

#[test]
fn reports_mod_type_and_switch_state() -> Result<()> {
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    fs::create_dir(home.join("horizon-mods"))?;
    let mut row = serde_json::json!({"file":"horizon-mods/zoom.hmod"});
    let mut settings = Switches::new();
    describe_mod(home, &mut row, &settings);
    assert_eq!(row["mod_status"], "File missing");
    let mut zip = zip::ZipWriter::new(fs::File::create(home.join("horizon-mods/zoom.hmod"))?);
    zip.start_file("horizon-mod.toml", zip::write::SimpleFileOptions::default())?;
    zip.write_all(b"id = 'zoom'\n[wasm]\n")?;
    zip.finish()?;
    describe_mod(home, &mut row, &settings);
    assert_eq!(row["mod_type"], "WebAssembly");
    assert_eq!(row["mod_status"], "Off");
    assert_eq!(row["enabled"], false);
    settings.insert("zoom".into(), true);
    describe_mod(home, &mut row, &settings);
    assert_eq!(row["mod_status"], "Ready");
    assert_eq!(row["enabled"], true);
    assert_eq!(row["switchable"], true);
    fixture(home)?;
    let mut native = serde_json::json!({"file":"horizon-native-mods/renamed.hmod"});
    describe_mod(home, &mut native, &settings);
    assert_eq!(native["mod_type"], "Native");
    assert_eq!(native["switchable"], false);
    Ok(())
}

#[test]
fn rejects_oversized_mod_archives_before_scanning() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("large.hmod");
    fs::File::create(&path)?.set_len(MAX_ARCHIVE_BYTES + 1)?;
    let err = package_manifest(&path)
        .err()
        .context("Accepted oversized archive")?;
    assert!(err.to_string().contains("640 MiB"));

    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(fs::File::create(&path)?));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for i in 0..=MAX_ENTRIES {
        zip.start_file(format!("assets/{i}"), options)?;
    }
    drop(zip.finish()?);
    let err = package_manifest(&path)
        .err()
        .context("Accepted excessive entries")?;
    assert!(
        err.to_string().contains("Too many Horizon archive entries"),
        "{err}"
    );
    Ok(())
}
