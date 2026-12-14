//! Read-only display data from Horizon's Installed manifest and mod-package index.
//! Only the helper decides compatibility, revocations, updates and installs.
use super::{LauncherPaths, Profile};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, io::Read, path::Path};

fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a regular file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "Oversized Horizon metadata");
    Ok(bytes)
}

#[derive(Deserialize)]
struct Project {
    id: String,
    icon: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    stars: u64,
}

fn index(home: &Path) -> Result<HashMap<String, Project>> {
    #[derive(Deserialize)]
    struct Index {
        projects: Vec<Project>,
    }
    let dir = home.join("mod-browser/v2");
    let record: Value = serde_json::from_slice(&read(&dir.join("record.json"), 4096)?)?;
    let pin = &record["index"];
    let hash = pin["sha256"].as_str().context("Missing index digest")?;
    ensure!(
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "Bad digest"
    );
    let size = pin["size"].as_u64().context("Missing index size")?;
    ensure!(size <= 16 << 20, "Oversized index");
    let bytes = read(&dir.join(format!("index-{hash}.json")), size)?;
    ensure!(
        bytes.len() as u64 == size && hex::encode(Sha256::digest(&bytes)) == hash,
        "Index mismatch"
    );
    let index: Index = serde_json::from_slice(&bytes)?;
    Ok(index
        .projects
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect())
}

const ICONS: &str = "https://horizon-rust.github.io/horizon-mods/icons/";

fn decorate(home: &Path, mut rows: Value) -> Value {
    // Never let missing artwork or a concurrent registry refresh hide the list.
    let projects = index(home).ok();
    // Older helpers predate the v2 record. Horizon publishes icons/<id>.png
    // for listed projects. Never construct URLs from arbitrary manifest paths.
    let legacy = projects.is_none()
        && matches!(
            home.join("mod-browser/v2/record.json").try_exists(),
            Ok(false)
        );
    for row in rows.as_array_mut().into_iter().flatten() {
        let id = if row["source"] == "horizon" {
            row["project"].as_str()
        } else if row.get("source").is_none() {
            row["id"].as_str()
        } else {
            None
        };
        let Some(id) = id else { continue };
        if legacy
            && !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            let icon = format!("{ICONS}{id}.png");
            row["icon"] = json!(icon);
            continue;
        }
        let Some(p) = projects.as_ref().and_then(|map| map.get(id)) else {
            continue;
        };
        row["categories"] = json!(p.categories);
        row["stars"] = json!(p.stars);
        // The local record is not an authority for arbitrary remote URLs.
        if let Some(url) = p.icon.as_deref().and_then(|s| reqwest::Url::parse(s).ok()) {
            if url.as_str().starts_with(ICONS) {
                row["icon"] = json!(url.as_str());
            }
        }
    }
    rows
}

pub async fn catalogue_rows(
    paths: &LauncherPaths,
    profile: &Profile,
    rows: Value,
) -> Result<Value> {
    let home = paths.profile_dir(&profile.id)?;
    Ok(tokio::task::spawn_blocking(move || decorate(&home, rows)).await?)
}

fn preview(home: &Path) -> Result<Value> {
    #[derive(Deserialize)]
    struct Manifest {
        entries: Vec<Value>,
    }
    let manifest: Manifest =
        serde_json::from_slice(&read(&home.join("mod-browser.json"), 16 << 20)?)?;
    let mut rows = Vec::new();
    for entry in manifest.entries.iter().filter(|e| e["kind"] == "mod") {
        // Never follow file paths or accept a supplied icon or enabled flag from a manifest.
        let Some(file) = entry["file"].as_str() else {
            continue;
        };
        let Some(title) = entry["title"].as_str() else {
            continue;
        };
        rows.push(json!({"file": file, "title": title, "kind": "mod",
            "source": entry["source"].as_str(), "project": entry["project"].as_str(),
            "number": entry["number"].as_str()}));
    }
    Ok(decorate(home, Value::Array(rows)))
}

pub async fn installed_preview(paths: &LauncherPaths, profile: &Profile) -> Result<Value> {
    let home = paths.profile_dir(&profile.id)?;
    tokio::task::spawn_blocking(move || preview(&home)).await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_follow_pinned_project_ids_and_never_manifest_urls() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let dir = home.join("mod-browser/v2");
        let legacy = decorate(home, json!([{"id":"zoom"},{"id":"../bad"}]));
        assert_eq!(legacy[0]["icon"], format!("{ICONS}zoom.png"));
        assert!(legacy[1]["icon"].is_null());
        fs::create_dir_all(&dir)?;
        let icon = "https://horizon-rust.github.io/horizon-mods/icons/zoom.png?v=123";
        let bytes = json!({"projects":[{"id":"zoom","icon":icon,"stars":74},
            {"id":"other","icon":"https://example.org/icon.png"}]})
        .to_string();
        let hash = hex::encode(Sha256::digest(bytes.as_bytes()));
        let path = dir.join(format!("index-{hash}.json"));
        fs::write(&path, &bytes)?;
        fs::write(
            dir.join("record.json"),
            json!({"index":{"sha256":hash,"size":bytes.len()}}).to_string(),
        )?;
        fs::write(home.join("mod-browser.json"), json!({"entries":[{"kind":"mod","source":"horizon",
            "project":"zoom","title":"Zoom","file":"horizon-mods/zoom.hmod","enabled":true,"icon":"bad"}]}).to_string())?;
        let installed = preview(home)?;
        assert_eq!(installed[0]["icon"], icon);
        assert!(installed[0]["enabled"].is_null());
        let hits = decorate(
            home,
            json!([{"id":"zoom"},{"id":"other"},{"source":"modrinth","project":"zoom"}]),
        );
        assert_eq!(hits[0]["icon"], icon);
        assert!(hits[1]["icon"].is_null() && hits[2]["icon"].is_null());
        fs::write(path, bytes.replace("zoom", "boom"))?;
        assert!(preview(home)?[0]["icon"].is_null());
        Ok(())
    }
}
