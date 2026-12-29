use super::{transaction, BrowserInventory};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Read, path::Path};

#[derive(Default, Serialize)]
pub struct ModInfo {
    file: String,
    ids: Vec<String>,
    versions: Vec<String>,
    provides: Vec<String>,
    requires: Vec<String>,
}

#[derive(Serialize)]
pub struct Report {
    mods: Vec<ModInfo>,
    fingerprint: String,
}

#[derive(Deserialize)]
pub struct Trial {
    fingerprint: String,
    exclude: Vec<String>,
}

fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn ids(value: &Value) -> Vec<String> {
    items(value)
        .filter_map(|v| v.as_str().or_else(|| v["id"].as_str()))
        .map(str::to_ascii_lowercase)
        .collect()
}

impl ModInfo {
    fn add(&mut self, id: &Value, version: &Value) {
        if let Some(id) = id.as_str().filter(|s| !s.is_empty()) {
            self.ids.push(id.to_ascii_lowercase());
            self.versions
                .push(version.as_str().unwrap_or_default().to_owned());
        }
    }

    // Nested Fabric libraries travel with their outer JAR. Treat them as
    // providers, never as independently installed duplicate candidates.
    fn bundled<R: Read + std::io::Seek>(
        &mut self,
        archive: &mut zip::ZipArchive<R>,
        doc: &Value,
        depth: usize,
        budget: &mut u64,
    ) {
        if depth == 0 {
            return;
        }
        for jar in items(&doc["jars"]).take(256) {
            let Some(path) = jar["file"].as_str() else {
                continue;
            };
            let Ok(entry) = archive.by_name(path) else {
                continue;
            };
            if entry.size() > *budget {
                continue;
            }
            let mut bytes = Vec::new();
            let read = entry.take(*budget + 1).read_to_end(&mut bytes);
            *budget = budget.saturating_sub(bytes.len() as u64);
            if *budget == 0 {
                return;
            }
            if read.is_err() {
                continue;
            }
            let Ok(mut nested) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
                continue;
            };
            let Ok(meta) = nested.by_name("fabric.mod.json") else {
                continue;
            };
            let Ok(child) = serde_json::from_reader::<_, Value>(meta.take(1024 * 1024)) else {
                continue;
            };
            if let Some(id) = child["id"].as_str() {
                self.provides.push(id.to_ascii_lowercase());
                self.fabric_dependencies(&child);
                self.bundled(&mut nested, &child, depth - 1, budget);
            }
        }
    }

    fn fabric_dependencies(&mut self, doc: &Value) {
        self.provides.extend(ids(&doc["provides"]));
        if let Some(map) = doc["depends"].as_object() {
            self.requires
                .extend(map.keys().map(|s| s.to_ascii_lowercase()));
        }
    }

    fn parse(&mut self, path: &Path, loader: &str) -> Result<()> {
        let mut archive = zip::ZipArchive::new(fs::File::open(path)?)?;
        let mut files = [
            "fabric.mod.json",
            "quilt.mod.json",
            "META-INF/neoforge.mods.toml",
            "META-INF/mods.toml",
            "mcmod.info",
        ];
        match loader {
            "quilt" => files.swap(0, 1),
            "forge" => files.rotate_left(3),
            "neoforge" => files.rotate_left(2),
            _ => {}
        }
        for name in files {
            let Ok(entry) = archive.by_name(name) else {
                continue;
            };
            let mut text = String::new();
            const LIMIT: u64 = 1024 * 1024;
            entry.take(LIMIT + 1).read_to_string(&mut text)?;
            ensure!(text.len() as u64 <= LIMIT, "Mod metadata too large");
            if name.ends_with(".toml") {
                let doc: Value = toml::from_str(&text)?;
                for item in items(&doc["mods"]) {
                    self.add(&item["modId"], &item["version"]);
                }
                for deps in doc["dependencies"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                {
                    for dep in items(deps) {
                        if dep["mandatory"] != false
                            && (dep["type"].is_null() || dep["type"] == "required")
                            && dep["side"] != "SERVER"
                        {
                            if let Some(id) = dep["modId"].as_str() {
                                self.requires.push(id.to_ascii_lowercase());
                            }
                        }
                    }
                }
            } else {
                let doc: Value = serde_json::from_str(&text)?;
                match name {
                    "mcmod.info" => {
                        for item in items(&doc).chain(items(&doc["modList"])) {
                            self.add(&item["modid"], &item["version"]);
                        }
                    }
                    "quilt.mod.json" => {
                        let q = &doc["quilt_loader"];
                        self.add(&q["id"], &q["version"]);
                        self.requires = ids(&q["depends"]);
                        self.provides = ids(&q["provides"]);
                    }
                    _ => {
                        self.add(&doc["id"], &doc["version"]);
                        self.fabric_dependencies(&doc);
                        self.bundled(&mut archive, &doc, 4, &mut (32 * 1024 * 1024));
                    }
                }
            }
            if !self.ids.is_empty() {
                break;
            }
        }
        Ok(())
    }
}

impl BrowserInventory {
    pub fn diagnostics(&self) -> Report {
        let mut mods = Vec::new();
        for (file, _) in &self.files {
            if file.ends_with(".disabled") {
                continue;
            }
            let mut info = ModInfo {
                file: file.clone(),
                ..Default::default()
            };
            // Unknown JARs remain candidates even without readable metadata.
            let _ = info.parse(&self.folder.dir.join(file), &self.folder.loader);
            mods.push(info);
        }
        mods.sort_by(|a, b| a.file.cmp(&b.file));
        Report {
            mods,
            fingerprint: self.fingerprint(),
        }
    }

    pub fn begin_trial(&self, trial: Trial) -> Result<()> {
        ensure!(
            self.folder.extension == ".jar" && self.fingerprint() == trial.fingerprint,
            "Mods changed. Restart the conflict finder."
        );
        let stage = transaction::stage(&self.folder.dir)?;
        let mut moves = Vec::new();
        let mut enabled: std::collections::HashSet<_> = self
            .files
            .iter()
            .map(|(name, _)| name)
            .filter(|n| self.folder.archive(n))
            .collect();
        for name in trial.exclude {
            ensure!(enabled.remove(&name), "Invalid test selection");
            moves.push((
                self.folder.path(&name)?,
                stage.path().join(format!("old-{}", moves.len())),
            ));
        }
        ensure!(!moves.is_empty(), "No mods selected for testing");
        transaction::temporary(stage, moves)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SchematicAction {
    List,
    Import { name: String, data: String },
    Delete(String),
}

fn schematic(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "litematic" | "schematic" | "schem" | "nbt"
        )
    })
}

impl Report {
    pub fn litematica(&self) -> bool {
        self.mods
            .iter()
            .any(|m| m.ids.iter().any(|id| id == "litematica"))
    }
}

pub fn ensure_schematics(root: &Path) -> Result<std::path::PathBuf> {
    let dir = super::checked_root(root)?.join("schematics");
    if !dir.try_exists()? {
        fs::create_dir(&dir)?;
    }
    ensure!(
        dir.symlink_metadata()?.is_dir() && dir.canonicalize()? == dir,
        "Invalid schematics folder"
    );
    Ok(dir)
}

impl super::Folder {
    pub fn schematics(&self, provider: &str, action: SchematicAction) -> Result<Vec<String>> {
        ensure!(
            self.extension == ".jar" && self.archive(provider),
            "Invalid mod"
        );
        let mut info = ModInfo::default();
        info.parse(&self.path(provider)?, &self.loader)?;
        ensure!(
            info.ids.iter().any(|id| id == "litematica"),
            "Enable Litematica in this profile first"
        );
        let parent = self
            .dir
            .parent()
            .ok_or_else(|| anyhow::anyhow!("Invalid mod folder"))?;
        schematics(parent, action)
    }
}

fn schematics(root: &Path, action: SchematicAction) -> Result<Vec<String>> {
    use base64::Engine;
    use std::io::Write;
    let dir = ensure_schematics(root)?;
    match action {
        SchematicAction::List => {}
        SchematicAction::Import { name, data } => {
            ensure!(
                super::plain(&name) && schematic(&name),
                "Invalid schematic filename"
            );
            ensure!(data.len() <= 64 * 1024 * 1024, "Schematic exceeds 48 MiB");
            let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
            ensure!(!bytes.is_empty(), "Empty schematic");
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            temp.write_all(&bytes)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(dir.join(name))?;
        }
        SchematicAction::Delete(name) => {
            ensure!(
                name.split('/')
                    .all(|part| !part.is_empty() && super::plain(part))
                    && schematic(&name),
                "Invalid schematic path"
            );
            let path = dir.join(name);
            ensure!(
                path.symlink_metadata()?.is_file() && path.canonicalize()? == path,
                "Invalid schematic file"
            );
            fs::remove_file(path)?;
        }
    }
    let mut files = Vec::new();
    for entry in walkdir::WalkDir::new(&dir).max_depth(32) {
        let entry = entry?;
        if entry.file_type().is_file() {
            if let Some(name) = entry.path().strip_prefix(&dir)?.to_str() {
                let name = name.replace(std::path::MAIN_SEPARATOR, "/");
                if schematic(&name)
                    && name
                        .split('/')
                        .all(|part| !part.is_empty() && super::plain(part))
                {
                    files.push(name);
                }
            }
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        models::Profile,
        modrinth::content::{recover_profile, Folder},
    };
    use std::io::Write;

    fn jar(path: &Path, entry: &str, bytes: &str) -> Result<()> {
        let mut zip = zip::ZipWriter::new(fs::File::create(path)?);
        zip.start_file(entry, zip::write::SimpleFileOptions::default())?;
        zip.write_all(bytes.as_bytes())?;
        zip.finish()?;
        Ok(())
    }

    #[test]
    fn fabric_bundle_provides_nested_ids_and_requires_their_dependencies() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let child = tmp.path().join("lib.jar");
        jar(
            &child,
            "fabric.mod.json",
            r#"{"id":"lib","provides":["alias"],"depends":{"helper":"*"},"jars":[{"file":"missing.jar"}]}"#,
        )?;
        let path = tmp.path().join("bundle.jar");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path)?);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("fabric.mod.json", options)?;
        zip.write_all(br#"{"id":"outer","jars":[{"file":"META-INF/lib.jar"}]}"#)?;
        zip.start_file("META-INF/lib.jar", options)?;
        zip.write_all(&fs::read(child)?)?;
        zip.finish()?;
        let mut info = ModInfo::default();
        info.parse(&path, "fabric")?;
        assert_eq!(info.ids, ["outer"]);
        assert_eq!(info.provides, ["lib", "alias"]);
        assert_eq!(info.requires, ["helper"]);
        Ok(())
    }

    #[tokio::test]
    async fn real_ids_dependencies_and_interrupted_trial() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let dir = root.join("mods");
        fs::create_dir(&dir)?;
        jar(
            &dir.join("one.jar"),
            "fabric.mod.json",
            r#"{"id":"same","version":"1","depends":{"lib":"*"}}"#,
        )?;
        jar(&dir.join("two.jar"),"META-INF/mods.toml","[[mods]]\nmodId='same'\nversion='2'\n[[dependencies.same]]\nmodId='lib'\nmandatory=true")?;
        jar(
            &dir.join("off.jar.disabled"),
            "fabric.mod.json",
            r#"{"id":"litematica"}"#,
        )?;
        let inv = Folder::open(root, &Profile::default(), "mods")?
            .browser_inventory()
            .await?;
        let report = inv.diagnostics();
        assert!(!report.litematica());
        assert_eq!(report.mods.len(), 2);
        for m in report.mods {
            assert_eq!(m.ids, ["same"]);
            assert_eq!(m.requires, ["lib"]);
        }
        let attempt = |fingerprint: String, name: &str| {
            inv.begin_trial(Trial {
                fingerprint,
                exclude: vec![name.to_owned()],
            })
        };
        assert!(attempt("stale".into(), "one.jar").is_err());
        assert!(attempt(inv.fingerprint(), "off.jar.disabled").is_err());
        let original = fs::read(dir.join("one.jar"))?;
        attempt(inv.fingerprint(), "one.jar")?;
        assert!(!dir.join("one.jar").exists());
        assert!(dir.join("two.jar").exists());
        assert!(dir.join("off.jar.disabled").exists());
        fs::write(dir.join("one.jar"), b"external change")?;
        assert!(recover_profile(root).is_err());
        assert_eq!(fs::read(dir.join("one.jar"))?, b"external change");
        fs::remove_file(dir.join("one.jar"))?;
        recover_profile(root)?;
        recover_profile(root)?;
        assert_eq!(fs::read(dir.join("one.jar"))?, original);
        Ok(())
    }

    #[test]
    fn schematics_require_real_mod_and_never_replace_files() -> Result<()> {
        use SchematicAction::*;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let dir = root.join("mods");
        fs::create_dir(&dir)?;
        let folder = Folder::open(root, &Profile::default(), "mods")?;
        jar(
            &dir.join("litematica.jar"),
            "fabric.mod.json",
            r#"{"id":"unrelated"}"#,
        )?;
        assert!(folder.schematics("litematica.jar", List).is_err());
        assert!(!root.join("schematics").exists());
        jar(
            &dir.join("renamed.jar"),
            "quilt.mod.json",
            r#"{"quilt_loader":{"id":"litematica"}}"#,
        )?;
        let run = |action| folder.schematics("renamed.jar", action);
        assert!(run(List)?.is_empty());
        let schem = root.join("schematics");
        assert!(schem.is_dir());
        let import = |name: &str| {
            run(Import {
                name: name.into(),
                data: "YQ==".into(),
            })
        };
        assert_eq!(import("Base.LITEMATIC")?, ["Base.LITEMATIC"]);
        assert!(import("Base.LITEMATIC").is_err());
        assert!(import("../outside.nbt").is_err());
        fs::create_dir(schem.join("sub"))?;
        fs::write(schem.join("sub/build.schematic"), b"build")?;
        fs::write(root.join("outside.nbt"), b"other")?;
        assert!(run(Delete(
            root.join("outside.nbt").to_string_lossy().into_owned()
        ))
        .is_err());
        assert!(run(Delete("../outside.nbt".into())).is_err());
        assert_eq!(
            run(Delete("Base.LITEMATIC".into()))?,
            ["sub/build.schematic"]
        );
        Ok(())
    }
}
