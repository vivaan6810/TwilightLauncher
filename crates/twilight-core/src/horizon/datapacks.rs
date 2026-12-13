use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Receipts {
    installed: BTreeMap<String, String>,
    pending: Option<(String, BTreeSet<String>)>,
}

impl Receipts {
    fn save(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("Missing receipt directory")?;
        std::fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(())
    }

    fn reconcile(&mut self, files: &BTreeSet<String>) -> Result<()> {
        self.installed.retain(|_, file| files.contains(file));
        // Horizon chooses a free filename and does not expose project IDs in world lists.
        if let Some((id, before)) = self.pending.take() {
            let mut added = files.difference(&before);
            if let Some(file) = added.next() {
                ensure!(added.next().is_none(), "Multiple data packs appeared during installation. Check the world's data packs before installing again.");
                self.installed.insert(id, file.clone());
            }
        }
        Ok(())
    }
}

pub async fn world_packs(
    paths: &LauncherPaths,
    profile: &Profile,
    world: &str,
    install: Option<&str>,
) -> Result<serde_json::Value> {
    use sha2::{Digest, Sha256};
    let path = paths
        .profile_dir(&profile.id)?
        .join(".twilight-datapacks")
        .join(format!("{:x}.json", Sha256::digest(world.as_bytes())));
    let mut receipts: Receipts = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Receipts::default(),
        Err(e) => return Err(e.into()),
    };
    let mut list = json(
        paths,
        profile,
        &[
            "worlds",
            "datapack-list",
            "--instance",
            "horizon",
            "--",
            world,
        ],
    )
    .await?;
    let rows = list
        .as_array_mut()
        .context("Invalid world data pack list")?;
    let files = rows
        .iter()
        .map(|p| {
            p["file"]
                .as_str()
                .map(str::to_owned)
                .context("Missing data pack filename")
        })
        .collect::<Result<BTreeSet<_>>>()?;
    let dirty = receipts.pending.is_some()
        || receipts
            .installed
            .values()
            .any(|file| !files.contains(file));
    receipts.reconcile(&files)?;
    if let Some(id) = install {
        if !receipts.installed.contains_key(id) {
            receipts.pending = Some((id.to_owned(), files));
            receipts.save(&path)?;
            let result = json(
                paths,
                profile,
                &[
                    "mods",
                    "install",
                    "--source",
                    "modrinth",
                    "--instance",
                    "horizon",
                    &format!("--world={world}"),
                    "--",
                    id,
                ],
            )
            .await?;
            let file = result["file"].as_str().context("Missing installed file")?;
            receipts.installed.insert(id.to_owned(), file.to_owned());
            receipts.pending = None;
            // If this write fails, the durable pending record is recovered on refresh.
            return Ok(serde_json::json!({"receipt_saved": receipts.save(&path).is_ok()}));
        }
    }
    // A failed repair leaves the durable pending record available for the next refresh.
    if dirty {
        let _ = receipts.save(&path);
    }
    for row in rows {
        if let Some((id, _)) = receipts
            .installed
            .iter()
            .find(|(_, file)| row["file"] == file.as_str())
        {
            row["project"] = serde_json::json!(id);
        }
    }
    Ok(list)
}

#[test]
fn interrupted_install_recovers_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.json");
    let before = BTreeSet::from(["old.zip".to_string()]);
    Receipts {
        pending: Some(("project".into(), before.clone())),
        ..Default::default()
    }
    .save(&path)?;
    let mut recovered: Receipts = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut after = before.clone();
    after.insert("new.zip".into());
    recovered.reconcile(&after)?;
    assert_eq!(recovered.installed["project"], "new.zip");
    recovered.reconcile(&before)?;
    assert!(recovered.installed.is_empty());
    Ok(())
}
