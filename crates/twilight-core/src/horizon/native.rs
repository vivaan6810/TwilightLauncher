//! Preflight only. Horizon still validates and builds the actual packages.
use anyhow::{ensure, Context, Result};
use std::{fs, io::Read, path::Path};

#[derive(serde::Deserialize)]
struct Manifest {
    id: String,
}

fn package_id(path: &Path) -> Result<Option<String>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path)?)?;
    // Horizon ignores packages from before the flat SDK format.
    for name in zip.file_names() {
        if matches!(
            name?.split('/').next(),
            Some("horizon-native.json" | "horizon-mixin.toml" | "native" | "rust")
        ) {
            return Ok(None);
        }
    }
    const LIMIT: u64 = 32 << 20;
    let mut text = String::new();
    zip.by_name("horizon-mod.toml")?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    ensure!(
        text.len() as u64 <= LIMIT,
        "Horizon mod manifest exceeds 32 MiB"
    );
    let Manifest { id } = toml::from_str(&text)?;
    ensure!(
        !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        "Invalid Horizon mod ID"
    );
    Ok(Some(id))
}

pub(super) fn needs_build(home: &Path) -> Result<bool> {
    let files = match fs::read_dir(home.join("horizon-native-mods")) {
        Ok(files) => files,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let settings = match fs::read_to_string(home.join("horizon-mods.txt")) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let enabled: std::collections::HashSet<_> = settings
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(_, value)| value.trim() == "true")
        .filter_map(|(key, _)| key.trim().strip_prefix("mod."))
        .collect();
    for entry in files {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "hmod") {
            continue;
        }
        ensure!(
            entry.file_type()?.is_file(),
            "Expected a regular Horizon mod file: {}",
            path.display()
        );
        let id = package_id(&path).with_context(|| {
            format!(
                "Cannot read {}. Reinstall or remove this native mod.",
                path.display()
            )
        })?;
        if id.is_some_and(|id| enabled.contains(id.as_str())) {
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
    Ok(())
}
