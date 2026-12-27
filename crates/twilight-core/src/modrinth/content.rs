//! Java profile content. The UI supplies filenames and version IDs, never URLs.
mod transaction;
pub mod diagnostics;
use super::{
    content_sha1, pack_client, supported_pack_url, DependencyType,
    ModrinthProjectVersion as Version, ModrinthVersionFile, PackReleaseMetadata as Release,
    MODRINTH_API_V2,
};
use crate::{
    models::{ModLoaderKind, Profile},
    mojang::{download_batch, DownloadTask},
};
use anyhow::{bail, ensure, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Folder {
    version_files_url: String,
    dir: PathBuf,
    loader: String,
    game: String,
    extension: &'static str,
}

fn world_folder(folder: &str) -> bool {
    matches!(folder.split('/').collect::<Vec<_>>().as_slice(), ["saves", world, "datapacks"]
        if !matches!(*world, "" | "." | "..") && !world.contains(['\\', ':']))
}

fn plain(name: &str) -> bool {
    !name.starts_with('.') && !name.contains(['/', '\\', ':', '\0'])
}

fn checked_root(root: &Path) -> Result<PathBuf> {
    let instances = root
        .parent()
        .context("Missing instances directory")?
        .canonicalize()?;
    let actual = root.canonicalize()?;
    ensure!(
        root.symlink_metadata()?.is_dir() && actual.parent() == Some(instances.as_path()),
        "Profile must be a directory directly inside instances"
    );
    Ok(actual)
}

pub fn recover_listing(root: &Path, folder: &str) -> Result<()> {
    if !matches!(
        folder,
        "mods" | "resourcepacks" | "shaderpacks" | "datapacks_global"
    ) && !world_folder(folder)
    {
        return Ok(());
    }
    if !root.try_exists()? {
        return Ok(());
    }
    let dir = checked_root(root)?.join(folder);
    if dir.try_exists()? {
        ensure!(
            dir.canonicalize()? == dir && dir.is_dir(),
            "Invalid content directory"
        );
        transaction::recover(&dir)?;
    }
    Ok(())
}

// Caller holds the profile reservation. Run before launch and fresh installs too.
pub fn recover_profile(root: &Path) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    let root = checked_root(root)?;
    let recover = |dir: PathBuf| -> Result<()> {
        if dir.is_dir() && dir.canonicalize()? == dir {
            transaction::recover(&dir)?;
        }
        Ok(())
    };
    for folder in ["mods", "resourcepacks", "shaderpacks", "datapacks_global"] {
        recover(root.join(folder))?;
    }
    let saves = root.join("saves");
    if saves.is_dir() && !saves.is_symlink() {
        for world in fs::read_dir(saves)? {
            let world = world?;
            if world.file_type()?.is_dir() {
                recover(world.path().join("datapacks"))?;
            }
        }
    }
    Ok(())
}

impl Folder {
    pub fn open(root: &Path, profile: &Profile, folder: &str) -> Result<Self> {
        ensure!(!profile.horizon, "Java profiles only");
        let (loader, extension) = match folder {
            "mods" => (
                if profile.loader == ModLoaderKind::None {
                    ""
                } else {
                    profile.loader.as_str()
                },
                ".jar",
            ),
            "resourcepacks" => ("minecraft", ".zip"),
            "shaderpacks" => ("iris", ".zip"),
            "datapacks_global" => ("datapack", ".zip"),
            _ if world_folder(folder) => ("datapack", ".zip"),
            _ => bail!("Unsupported content location"),
        };
        let dir = checked_root(root)?.join(folder);
        ensure!(
            dir.canonicalize()? == dir && dir.is_dir(),
            "Invalid content directory"
        );
        transaction::recover(&dir)?;
        Ok(Self {
            version_files_url: format!("{MODRINTH_API_V2}/version_files"),
            dir,
            loader: loader.into(),
            game: profile.mc_version.clone(),
            extension,
        })
    }

    fn archive(&self, name: &str) -> bool {
        plain(name) && name.to_ascii_lowercase().ends_with(self.extension)
    }

    fn path(&self, name: &str) -> Result<PathBuf> {
        ensure!(
            self.archive(name.strip_suffix(".disabled").unwrap_or(name)),
            "Invalid content filename"
        );
        let path = self.dir.join(name);
        ensure!(
            path.symlink_metadata()?.is_file(),
            "Content file unavailable"
        );
        Ok(path)
    }

    pub fn edit(&self, names: Vec<String>, action: Edit) -> Result<()> {
        let stage = transaction::stage(&self.dir)?;
        let mut moves = Vec::new();
        let mut seen = HashSet::new();
        for name in names {
            ensure!(seen.insert(name.clone()), "Duplicate selection");
            let path = self.path(&name)?;
            let target = match action {
                Edit::Enable => self
                    .dir
                    .join(name.strip_suffix(".disabled").context("Already enabled")?),
                Edit::Disable => {
                    ensure!(!name.ends_with(".disabled"), "Already disabled");
                    self.dir.join(format!("{name}.disabled"))
                }
                Edit::Remove => stage.path().join(format!("old-{}", moves.len())),
            };
            vacant(&target)?;
            moves.push((path, target));
        }
        transaction::commit(stage, moves)
    }

    fn file<'a>(&self, v: &'a Version) -> Option<&'a ModrinthVersionFile> {
        v.files
            .iter()
            .filter(|f| self.archive(&f.filename))
            .max_by_key(|f| f.primary)
    }

    fn compatible(&self, v: &Version) -> bool {
        v.game_versions.contains(&self.game)
            && (v.loaders.contains(&self.loader) || (self.loader == "iris" && v.loaders.iter().any(|l| l == "optifine")))
            && self.file(v).is_some()
    }

    async fn releases(&self, client: &Client, project: &str) -> Result<Vec<Release>> {
        valid_id(project)?;
        let mut versions: Vec<Release> = client
            .get(format!("{MODRINTH_API_V2}/project/{project}/version"))
            .query(&[
                ("game_versions", serde_json::json!([self.game]).to_string()),
                ("loaders", if self.loader == "iris" { r#"["iris","optifine"]"#.into() } else { serde_json::json!([self.loader]).to_string() }),
            ])
            .timeout(TIMEOUT)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        versions.retain(|v| v.version.project_id == project && self.compatible(&v.version));
        versions.sort_by_key(|v| std::cmp::Reverse(published(v)));
        Ok(versions)
    }

    pub async fn choices(&self, client: &Client, name: &str) -> Result<Vec<Choice>> {
        let path = self.path(name)?;
        let hash = tokio::task::spawn_blocking(move || content_sha1(&path)).await??;
        let installed = lookup(client, &self.version_files_url, &[&hash])
            .await?
            .remove(&hash)
            .context("File not recognized by Modrinth")?;
        let versions = self.releases(client, &installed.version.project_id).await?;
        Ok(versions
            .iter()
            .filter(|v| v.version.id != installed.version.id)
            .map(|v| Choice::new(v, &hash))
            .collect())
    }

    async fn fingerprints(&self) -> Result<Vec<(String, String)>> {
        let dir = self.dir.clone();
        let ext = self.extension;
        tokio::task::spawn_blocking(move || -> Result<Vec<_>> {
            let mut files = Vec::new();
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if plain(&name)
                    && name
                        .strip_suffix(".disabled")
                        .unwrap_or(&name)
                        .to_ascii_lowercase()
                        .ends_with(ext)
                    && entry.file_type()?.is_file()
                {
                    files.push((name, content_sha1(&entry.path())?));
                }
            }
            Ok(files)
        })
        .await?
    }

    async fn identify(
        &self,
        client: &Client,
        files: &[(String, String)],
    ) -> Result<Vec<Installed>> {
        let mut found = Vec::new();
        for batch in files.chunks(100) {
            let hashes = batch.iter().map(|(_, h)| h.as_str()).collect::<Vec<_>>();
            let known = lookup(client, &self.version_files_url, &hashes).await?;
            for (name, hash) in batch {
                if let Some(release) = known.get(hash) {
                    found.push(Installed {
                        name: name.clone(),
                        hash: hash.clone(),
                        release: release.clone(),
                    });
                }
            }
        }
        Ok(found)
    }

    async fn scan(&self, client: &Client) -> Result<Vec<Installed>> {
        ensure!(!self.loader.is_empty(), "Choose a mod loader first");
        self.identify(client, &self.fingerprints().await?).await
    }

    async fn updates(
        &self,
        client: &Client,
        batch: &[Installed],
    ) -> Result<HashMap<String, Release>> {
        if self.loader.is_empty() {
            return Ok(HashMap::new());
        }
        let hashes = batch.iter().map(|i| &i.hash).collect::<Vec<_>>();
        Ok(client
            .post(format!("{}/update", self.version_files_url))
            .timeout(TIMEOUT)
            .json(&serde_json::json!({"hashes":hashes,"algorithm":"sha1",
                "loaders":[self.loader],"game_versions":[self.game],"version_types":["release"]}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }

    pub async fn browser_inventory(self) -> Result<BrowserInventory> {
        let files = self.fingerprints().await?;
        Ok(BrowserInventory {
            folder: self,
            files,
        })
    }

    async fn rows(&self, client: &Client, files: &[(String, String)]) -> Result<HashMap<String, Row>> {
        ensure!(!self.loader.is_empty(), "Choose a mod loader first");
        let installed = self.identify(client, files).await?;
        let mut result = HashMap::new();
        for batch in installed.chunks(100) {
            let updates = self.updates(client, batch).await?;
            let ids = batch
                .iter()
                .map(|i| &i.release.version.project_id)
                .collect::<Vec<_>>();
            // Project names and icons are cosmetic. Don't lose usable updates if this request fails.
            let projects = async {
                client
                    .get(format!("{MODRINTH_API_V2}/projects"))
                    .query(&[("ids", serde_json::json!(ids).to_string())])
                    .timeout(TIMEOUT)
                    .send()
                    .await?
                    .error_for_status()?
                    .json::<Vec<Project>>()
                    .await
            }
            .await
            .unwrap_or_default();
            for item in batch {
                let current = &item.release.version;
                let project = projects.iter().find(|p| p.id == current.project_id);
                let update = updates
                    .get(&item.hash)
                    .filter(|v| self.newer(item, v))
                    .map(|v| Choice::new(v, &item.hash));
                result.insert(
                    item.name.clone(),
                    Row {
                        title: project.map_or_else(|| current.name.clone(), |p| p.title.clone()),
                        icon: project
                            .and_then(|p| p.icon_url.clone())
                            .filter(|url| url.starts_with("https://cdn.modrinth.com/")),
                        version: current.version_number.clone(),
                        update,
                    },
                );
            }
        }
        Ok(result)
    }

    fn newer(&self, current: &Installed, next: &Release) -> bool {
        next.version.project_id == current.release.version.project_id
            && next.version_type == "release"
            && next.version.id != current.release.version.id
            && self.compatible(&next.version)
            && published(&current.release).is_some()
            && published(next) > published(&current.release)
            && !next
                .version
                .files
                .iter()
                .any(|f| f.hashes.sha1.as_ref() == Some(&current.hash))
    }
}

// Snapshot under the profile reservation, then release it before doing network I/O.
pub struct BrowserInventory {
    folder: Folder,
    files: Vec<(String, String)>,
}

#[derive(Serialize)]
pub struct BrowserEntry {
    name: String,
    version: String,
    update: Option<Choice>,
}

#[derive(Serialize)]
pub struct CheckResult {
    pub rows: HashMap<String, Row>,
    pub fingerprint: String,
}

impl BrowserInventory {
    pub async fn check(&self, client: &Client) -> Result<HashMap<String, Row>> {
        let rows = self.folder.rows(client, &self.files).await?;
        // The profile reservation is released during the network lookup, so the
        // files may have changed. Only return rows for the inventory still on disk.
        let mut current = self.folder.fingerprints().await?;
        let mut captured = self.files.clone();
        current.sort();
        captured.sort();
        ensure!(
            current == captured,
            "Content changed during the check. Try again."
        );
        Ok(rows)
    }

    /// Fingerprint of the captured inventory. Changes when any file's content
    /// changes, even if its name, size and modification time are preserved.
    pub fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut files = self.files.clone();
        files.sort();
        let mut hasher = Sha256::new();
        for (name, hash) in &files {
            hasher.update(name.as_bytes());
            hasher.update(b"\0");
            hasher.update(hash.as_bytes());
            hasher.update(b"\0");
        }
        hex::encode(hasher.finalize())
    }

    pub async fn projects(
        &self,
        client: &Client,
        project_id: Option<&str>,
    ) -> Result<HashMap<String, BrowserEntry>> {
        let mut installed = self.folder.identify(client, &self.files).await?;
        if let Some(id) = project_id {
            installed.retain(|item| item.release.version.project_id == id);
        }
        let mut result = HashMap::new();
        for batch in installed.chunks(100) {
            let updates = self.folder.updates(client, batch).await?;
            self.add_batch(&mut result, batch, &updates);
        }
        Ok(result)
    }

    fn add_batch(
        &self,
        result: &mut HashMap<String, BrowserEntry>,
        batch: &[Installed],
        updates: &HashMap<String, Release>,
    ) {
        for item in batch {
            let current = &item.release.version;
            let update = updates
                .get(&item.hash)
                .filter(|v| self.folder.newer(item, v))
                .map(|v| Choice::new(v, &item.hash));
            result
                .entry(current.project_id.clone())
                .and_modify(|entry: &mut BrowserEntry| entry.update = None)
                .or_insert_with(|| BrowserEntry {
                    name: item.name.clone(),
                    version: current.version_number.clone(),
                    update,
                });
        }
    }
}

const TIMEOUT: Duration = Duration::from_secs(25);
fn published(v: &Release) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    chrono::DateTime::parse_from_rfc3339(&v.date_published).ok()
}

pub(crate) async fn export_versions(client: &Client, hashes: &[&str]) -> Result<HashMap<String, Release>> {
    lookup(client, &format!("{MODRINTH_API_V2}/version_files"), hashes).await
}

async fn lookup(client: &Client, url: &str, hashes: &[&str]) -> Result<HashMap<String, Release>> {
    Ok(client
        .post(url)
        .timeout(TIMEOUT)
        .json(&serde_json::json!({"hashes":hashes,"algorithm":"sha1"}))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

pub(super) fn valid_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        "Invalid Modrinth ID"
    );
    Ok(())
}

fn vacant(path: &Path) -> Result<()> {
    ensure!(
        matches!(path.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
        "Destination already exists or is inaccessible: {}",
        path.display()
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edit {
    Enable,
    Disable,
    Remove,
}
#[derive(Deserialize)]
struct Project {
    id: String,
    title: String,
    icon_url: Option<String>,
}
struct Installed {
    name: String,
    hash: String,
    release: Release,
}
#[derive(Serialize)]
pub struct Row {
    title: String,
    icon: Option<String>,
    version: String,
    update: Option<Choice>,
}
#[derive(Serialize)]
pub struct Choice {
    id: String,
    label: String,
    channel: String,
    hash: String,
}
impl Choice {
    fn new(v: &Release, hash: &str) -> Self {
        Self {
            id: v.version.id.clone(),
            label: v.version.version_number.clone(),
            channel: v.version_type.clone(),
            hash: hash.into(),
        }
    }
}

#[derive(Deserialize)]
pub struct Selection {
    name: String,
    hash: String,
    id: String,
}

async fn version(client: &Client, id: &str) -> Result<Version> {
    valid_id(id)?;
    let v: Version = client
        .get(format!("{MODRINTH_API_V2}/version/{id}"))
        .timeout(TIMEOUT)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    ensure!(v.id == id, "Unexpected version returned");
    Ok(v)
}

type Plan = BTreeMap<String, Version>;
type Inventory = HashMap<String, Installed>;

fn schedule(plan: &mut Plan, v: Version) -> Result<bool> {
    if let Some(other) = plan.get(&v.project_id) {
        ensure!(
            other.id == v.id,
            "Conflicting versions requested for {}",
            v.name
        );
        return Ok(false);
    }
    plan.insert(v.project_id.clone(), v);
    Ok(true)
}

fn check_conflicts(plan: &Plan, installed: &Inventory) -> Result<()> {
    let mut active: HashMap<_, _> = installed
        .iter()
        .filter(|(_, i)| !i.name.ends_with(".disabled"))
        .map(|(id, i)| (id, &i.release.version))
        .collect();
    for (id, v) in plan {
        if !installed
            .get(id)
            .is_some_and(|i| i.name.ends_with(".disabled"))
        {
            active.insert(id, v);
        }
    }
    for (id, v) in &active {
        for dep in &v.dependencies {
            let target = dep
                .project_id
                .as_ref()
                .and_then(|k| active.get(k).copied())
                .or_else(|| {
                    active
                        .values()
                        .copied()
                        .find(|t| dep.version_id.as_ref() == Some(&t.id))
                });
            if let Some(t) = target {
                if !plan.contains_key(*id) && !plan.contains_key(&t.project_id) {
                    continue;
                }
                let matches = dep.version_id.as_ref().is_none_or(|pin| pin == &t.id);
                ensure!(
                    dep.dependency_type != DependencyType::Incompatible || !matches,
                    "{} conflicts with {}",
                    v.name,
                    t.name
                );
                ensure!(
                    dep.dependency_type != DependencyType::Required || matches,
                    "{} requires another version of {}",
                    v.name,
                    t.name
                );
            }
        }
    }
    Ok(())
}

// Releases are already ordered by publication date within each channel.
fn preferred(versions: &[Release]) -> Option<&Version> {
    versions.iter().min_by_key(|r| match r.version_type.as_str() {
        "release" => 0, "beta" => 1, _ => 2,
    }).map(|r| &r.version)
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Replacement {
    name: String,
    hash: String,
    version: String,
    id: String,
}

fn replacements(plan: &Plan, installed: &Inventory) -> Vec<Replacement> {
    plan.iter().filter_map(|(project, target)| {
        let current = installed.get(project)?;
        (current.release.version.id != target.id).then(|| Replacement {
            name: current.name.clone(), hash: current.hash.clone(),
            version: target.version_number.clone(), id: target.id.clone(),
        })
    }).collect()
}

impl Folder {
    async fn resolve(
        &self,
        client: &Client,
        installed: &Inventory,
        roots: Plan,
    ) -> Result<Plan> {
        self.resolve_cached(client, installed, roots, HashMap::new()).await
    }

    async fn resolve_cached(
        &self,
        client: &Client,
        installed: &Inventory,
        roots: Plan,
        mut versions: HashMap<String, Version>,
    ) -> Result<Plan> {
        // Only roots and explicit pins are binding. Rebuild from the roots if a
        // later pin changes a tentative choice, dropping its obsolete children.
        let mut hints = Plan::new();
        let mut defaults = Plan::new();
        let mut seen = HashSet::new();
        'resolve: loop {
            let key: Vec<_> = hints.values().map(|v| v.id.clone()).collect();
            ensure!(seen.insert(key), "Conflicting versions requested by dependencies");
            let mut plan = roots.clone();
            let mut pins = roots.clone();
            let mut queue: std::collections::VecDeque<_> = roots.keys().cloned().collect();
            while let Some(id) = queue.pop_front() {
                let mut dependencies = plan[&id].dependencies.clone();
                dependencies.sort_by_key(|d| d.version_id.is_none());
                for dep in dependencies.into_iter().filter(|d| d.dependency_type == DependencyType::Required) {
                    let next = if let Some(pin) = &dep.version_id {
                        if let Some(v) = versions.get(pin)
                            .or_else(|| plan.values().find(|v| &v.id == pin))
                            .or_else(|| installed.values().map(|i| &i.release.version).find(|v| &v.id == pin))
                        {
                            v.clone()
                        } else {
                            let v = version(client, pin).await?;
                            versions.insert(pin.clone(), v.clone());
                            v
                        }
                    } else {
                        let project = dep.project_id.as_ref().context("Required dependency has no Modrinth ID")?;
                        if let Some(v) = plan.get(project).or_else(|| hints.get(project)).or_else(|| defaults.get(project)) {
                            v.clone()
                        } else if let Some(i) = installed.get(project).filter(|i| self.compatible(&i.release.version)) {
                            i.release.version.clone()
                        } else {
                            let releases = self.releases(client, project).await?;
                            let v = preferred(&releases).with_context(|| format!(
                                "Missing required dependency {project} for {} on {}", self.loader, self.game
                            ))?.clone();
                            defaults.insert(project.clone(), v.clone());
                            v
                        }
                    };
                    ensure!(
                        dep.project_id.as_ref().is_none_or(|p| p == &next.project_id) && self.compatible(&next),
                        "Incompatible required dependency: {}", next.name
                    );
                    if let Some(i) = installed.get(&next.project_id) {
                        ensure!(!i.name.ends_with(".disabled"), "Enable {} before updating", i.name);
                    }
                    if dep.version_id.is_some() {
                        schedule(&mut pins, next.clone())?;
                        if plan.get(&next.project_id).is_some_and(|selected| selected.id != next.id) {
                            hints.insert(next.project_id.clone(), next);
                            continue 'resolve;
                        }
                    }
                    if !plan.contains_key(&next.project_id) {
                        queue.push_back(next.project_id.clone());
                        plan.insert(next.project_id.clone(), next);
                    }
                }
            }
            // A previous pin may itself have come from a now discarded version.
            if hints.keys().all(|project| pins.contains_key(project) || !plan.contains_key(project))
            {
                check_conflicts(&plan, installed)?;
                return Ok(plan);
            }
            hints.retain(|project, _| pins.contains_key(project));
        }
    }

    async fn inventory(&self, client: &Client) -> Result<Inventory> {
        let mut installed = Inventory::new();
        for item in self.scan(client).await? {
            let id = item.release.version.project_id.clone();
            ensure!(
                installed.insert(id, item).is_none(),
                "Duplicate copies of one project. Remove duplicates first."
            );
        }
        Ok(installed)
    }

    /// Recompute the entire plan after confirmation, including current file hashes.
    pub async fn install(
        &self, client: &Client, project: &str, requested: Option<&str>,
        approved: &[Replacement], progress: impl FnMut(usize, usize, String) + Send,
    ) -> Result<Vec<Replacement>> {
        valid_id(project)?;
        let installed = self.inventory(client).await?;
        ensure!(!installed.get(project).is_some_and(|item| item.name.ends_with(".disabled")),
            "This project is disabled. Enable it in Content before installing another version.");
        let root = match requested {
            Some(id) => version(client, id).await?,
            None => preferred(&self.releases(client, project).await?)
                .context("No compatible version for this profile")?.clone(),
        };
        ensure!(root.project_id == project && self.compatible(&root),
            "Selected version does not match this project, Minecraft version or loader");
        let roots = Plan::from([(project.to_owned(), root)]);
        let plan = if self.extension == ".jar" {
            self.resolve(client, &installed, roots).await?
        } else { roots };
        let changes = replacements(&plan, &installed);
        if !changes.is_empty() && changes != approved {
            return Ok(changes);
        }
        self.commit_plan(plan, installed, progress).await?;
        Ok(Vec::new())
    }

    pub async fn apply(&self, client: &Client, selections: Vec<Selection>) -> Result<usize> {
        ensure!(!selections.is_empty(), "Select a version");
        let installed = self.inventory(client).await?;
        let mut roots = Plan::new();
        for batch in selections.chunks(100) {
            let mut ids = Vec::new();
            for selection in batch {
                valid_id(&selection.id)?;
                ids.push(&selection.id);
            }
            let versions: Vec<Version> = client
                .get(format!("{MODRINTH_API_V2}/versions"))
                .query(&[("ids", serde_json::to_string(&ids)?)])
                .timeout(TIMEOUT)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let mut targets: HashMap<_, _> =
                versions.into_iter().map(|v| (v.id.clone(), v)).collect();
            for selection in batch {
                let target = targets
                    .remove(&selection.id)
                    .context("Selected version is unavailable")?;
                let current = installed
                    .get(&target.project_id)
                    .filter(|i| i.name == selection.name && i.hash == selection.hash)
                    .context("Installed content changed. Check again.")?;
                ensure!(
                    self.compatible(&target),
                    "Selected version is incompatible with {}",
                    current.name
                );
                schedule(&mut roots, target)?;
            }
        }
        let plan = self.resolve(client, &installed, roots).await?;
        self.commit_plan(plan, installed, |_, _, _| {}).await
    }

    async fn commit_plan(
        &self, plan: Plan, installed: Inventory, progress: impl FnMut(usize, usize, String) + Send,
    ) -> Result<usize> {
        ensure!(
            self.dir.canonicalize()? == self.dir,
            "Content directory moved"
        );
        let stage = transaction::stage(&self.dir)?;
        let mut tasks = Vec::new();
        let mut moves = Vec::new();
        let mut originals = Vec::new();
        for (id, v) in plan {
            let file = self.file(&v).context("No matching archive")?;
            let hash = file
                .hashes
                .sha1
                .as_ref()
                .filter(|h| h.len() == 40 && h.bytes().all(|c| c.is_ascii_hexdigit()))
                .context("Missing archive checksum")?;
            let index = tasks.len();
            let destination = if let Some(i) = installed.get(&id) {
                originals.push((self.dir.join(&i.name), i.hash.clone()));
                if i.release.version.id == v.id {
                    continue;
                }
                // Preserve filenames referenced by options.txt and world data, including .disabled.
                let path = self.path(&i.name)?;
                moves.push((path.clone(), stage.path().join(format!("old-{index}"))));
                path
            } else {
                let path = self.dir.join(&file.filename);
                vacant(&path)?;
                vacant(&self.dir.join(format!("{}.disabled", file.filename)))?;
                path
            };
            let url = reqwest::Url::parse(&file.url)?;
            ensure!(supported_pack_url(&url), "Unsupported archive URL");
            let candidate = stage.path().join(format!("new-{index}"));
            moves.push((candidate.clone(), destination));
            tasks.push(DownloadTask {
                url: url.into(),
                destination: candidate,
                expected_sha1: Some(hash.clone()),
                label: file.filename.clone(),
            });
        }
        let count = tasks.len();
        let budget = std::sync::atomic::AtomicU64::new(crate::library::MAX_LOCAL_PACK_BYTES);
        download_batch(&pack_client()?, tasks, 4, Some(&budget), None, progress).await?;
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || -> Result<usize> {
            ensure!(dir.canonicalize()? == dir, "Content directory moved");
            for (path, hash) in originals {
                ensure!(
                    path.symlink_metadata()?.is_file() && content_sha1(&path)? == hash,
                    "Installed file changed. Check again."
                );
            }
            transaction::commit(stage, moves)?;
            Ok(count)
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Result<(tempfile::TempDir, Folder)> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("mods"))?;
        let profile = Profile {
            loader: ModLoaderKind::Fabric,
            linked_modpack_id: Some("pack".into()),
            ..Default::default()
        };
        let folder = Folder::open(root.path(), &profile, "mods")?;
        Ok((root, folder))
    }

    #[test]
    fn linked_profile_edits_preserve_bytes_and_refuse_collisions() -> Result<()> {
        let (_root, f) = fixture()?;
        for n in ["one.jar", "two.jar", "two.jar.disabled"] {
            fs::write(f.dir.join(n), n)?
        }
        assert!(f
            .edit(vec!["one.jar".into(), "two.jar".into()], Edit::Disable)
            .is_err());
        assert!(f.dir.join("one.jar").exists());
        f.edit(vec!["one.jar".into()], Edit::Disable)?;
        f.edit(vec!["one.jar.disabled".into()], Edit::Enable)?;
        assert_eq!(fs::read_to_string(f.dir.join("one.jar"))?, "one.jar");
        assert!(f.edit(vec!["../one.jar".into()], Edit::Remove).is_err());
        f.edit(vec!["one.jar".into()], Edit::Remove)?;
        assert!(!f.dir.join("one.jar").exists());
        Ok(())
    }

    #[test]
    fn world_disable_survives_global_sync_and_is_isolated() -> Result<()> {
        let (root, _) = fixture()?;
        for d in [
            "saves/First/datapacks",
            "saves/Other/datapacks",
            "datapacks_global",
        ] {
            fs::create_dir_all(root.path().join(d))?;
        }
        let profile = Profile::default();
        let f = Folder::open(root.path(), &profile, "saves/First/datapacks")?;
        fs::write(root.path().join("datapacks_global/pack.zip"), "global")?;
        fs::write(f.dir.join("pack.zip"), "local")?;
        f.edit(vec!["pack.zip".into()], Edit::Disable)?;
        crate::modrinth::sync_global_datapacks_to_worlds(
            root.path(),
            &root.path().join("saves"),
        )?;
        assert!(!f.dir.join("pack.zip").exists());
        assert_eq!(
            fs::read_to_string(f.dir.join("pack.zip.disabled"))?,
            "local"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("saves/Other/datapacks/pack.zip"))?,
            "global"
        );
        for bad in [
            "saves/../datapacks",
            "saves//datapacks",
            "saves/First/other/datapacks",
            "saves/First/datapacks/..",
        ] {
            assert!(Folder::open(root.path(), &profile, bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn global_datapacks_follow_the_resolved_saves_folder() -> Result<()> {
        let (root, _) = fixture()?;
        // Rust Edition keeps its worlds in Horizon's instance folder, so the sync
        // must write into the folder it is handed — never into `<profile>/saves`.
        let saves = root.path().join("instances/horizon/saves");
        fs::create_dir_all(saves.join("Twilight Survival"))?;
        fs::create_dir_all(root.path().join("datapacks_global"))?;
        fs::write(root.path().join("datapacks_global/pack.zip"), "global")?;
        crate::modrinth::sync_global_datapacks_to_worlds(root.path(), &saves)?;
        assert_eq!(
            fs::read_to_string(saves.join("Twilight Survival/datapacks/pack.zip"))?,
            "global"
        );
        assert!(
            !root.path().join("saves").exists(),
            "the profile's own saves folder must stay untouched"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_edits() -> Result<()> {
        let (root, f) = fixture()?;
        std::os::unix::fs::symlink(root.path(), f.dir.join("bad.jar"))?;
        assert!(f.edit(vec!["bad.jar".into()], Edit::Remove).is_err());
        Ok(())
    }

    fn release(id: &str, project: &str, day: u8) -> Release {
        serde_json::from_value(serde_json::json!({
            "id":id,"project_id":project,"name":project,"version_number":id,"version_type":"release",
            "date_published":format!("2026-01-{day:02}T00:00:00Z"),"game_versions":["26.3"],"loaders":["fabric"],
            "files":[{"primary":true,"filename":"test.jar","url":"","size":1,"hashes":{"sha1":id}}],
            "dependencies":[]
        })).unwrap()
    }

    #[tokio::test]
    async fn browser_scopes_disabled_mods_and_update_targets_to_one_profile() -> Result<()> {
        let (_a, mut a) = fixture()?;
        let (_b, b) = fixture()?;
        let path = a.dir.join("renamed.jar.disabled");
        fs::write(&path, "installed")?;
        fs::write(a.dir.join("ignore.txt"), "other")?;
        let hash = content_sha1(&path)?;
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        a.version_files_url = format!("http://{}/v2/version_files", server.local_addr()?);
        let inventory = a.browser_inventory().await?;
        assert_eq!(
            inventory.files,
            vec![("renamed.jar.disabled".into(), hash.clone())]
        );
        assert!(b.browser_inventory().await?.files.is_empty());
        let expected = hash.clone();
        let mock = async move {
            use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
            for (suffix, id, day) in [("", "1", 1), ("/update", "2", 2)] {
                let (socket, _) = server.accept().await?;
                let mut reader = BufReader::new(socket);
                let mut line = String::new();
                reader.read_line(&mut line).await?;
                assert_eq!(line, format!("POST /v2/version_files{suffix} HTTP/1.1\r\n"));
                let mut length = None;
                loop {
                    line.clear();
                    ensure!(
                        reader.read_line(&mut line).await? > 0,
                        "Unexpected end of headers"
                    );
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = Some(value.trim().parse::<usize>()?);
                    }
                }
                let mut body = vec![0; length.context("Missing content length")?];
                reader.read_exact(&mut body).await?;
                let request: serde_json::Value = serde_json::from_slice(&body)?;
                assert_eq!(request["hashes"], serde_json::json!([expected]));
                assert_eq!(request["algorithm"], "sha1");
                if !suffix.is_empty() {
                    assert_eq!(request["loaders"], serde_json::json!(["fabric"]));
                    assert_eq!(request["game_versions"], serde_json::json!(["26.3"]));
                    assert_eq!(request["version_types"], serde_json::json!(["release"]));
                }
                let mut data = serde_json::to_value(release(id, "project", day).version)?;
                data["date_published"] = format!("2026-01-{day:02}T00:00:00Z").into();
                data["version_type"] = "release".into();
                if suffix.is_empty() {
                    data["files"][0]["hashes"]["sha1"] = expected.clone().into();
                }
                let response = serde_json::json!({(expected.clone()):data}).to_string();
                let message=format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len());
                reader.get_mut().write_all(message.as_bytes()).await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        let client = Client::builder().no_proxy().build()?;
        let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::try_join!(inventory.projects(&client, Some("project")), mock)
        })
        .await??;
        let row = &result["project"];
        assert_eq!(row.name, "renamed.jar.disabled");
        assert_eq!(row.version, "1");
        let update = row.update.as_ref().unwrap();
        assert_eq!(update.id, "2");
        assert_eq!(update.hash, hash);
        fs::remove_file(path)?;
        assert!(inventory.folder.browser_inventory().await?.files.is_empty());
        Ok(())
    }

    #[test]
    fn duplicate_projects_never_offer_ambiguous_updates() -> Result<()> {
        let (_root, folder) = fixture()?;
        let inventory = BrowserInventory {
            folder,
            files: vec![],
        };
        let installed = Installed {
            name: "mod.jar".into(),
            hash: "hash".into(),
            release: release("1", "project", 1),
        };
        let newer = HashMap::from([("hash".into(), release("2", "project", 2))]);
        let mut result = HashMap::new();
        inventory.add_batch(&mut result, std::slice::from_ref(&installed), &newer);
        assert!(result["project"].update.is_some());
        inventory.add_batch(&mut result, &[installed], &newer);
        assert!(result["project"].update.is_none());
        Ok(())
    }

    #[test]
    fn update_rejects_downgrades_wrong_project_and_loader() -> Result<()> {
        let (_root, f) = fixture()?;
        let item = Installed {
            name: "a.jar.disabled".into(),
            hash: "a".into(),
            release: release("a", "p", 2),
        };
        assert!(f.newer(&item, &release("b", "p", 3)));
        assert!(!f.newer(&item, &release("b", "p", 1)));
        assert!(!f.newer(&item, &release("b", "q", 3)));
        let mut wrong = release("b", "p", 3);
        wrong.version.loaders = vec!["forge".into()];
        assert!(!f.newer(&item, &wrong));
        Ok(())
    }

    #[test]
    fn install_prefers_stable_and_requests_approval_only_for_changes() {
        let mut beta = release("beta", "lib", 3);
        beta.version_type = "beta".into();
        let versions = [beta, release("stable", "lib", 2), release("old", "lib", 1)];
        let selected = preferred(&versions).unwrap().clone();
        assert_eq!(selected.id, "stable");
        let mut inventory = Inventory::from([("lib".into(), Installed {
            name: "lib.jar".into(), hash: "original".into(), release: versions[2].clone(),
        })]);
        let plan = Plan::from([("lib".into(), selected)]);
        let approval = replacements(&plan, &inventory);
        assert_eq!(approval[0].id, "stable");
        inventory.get_mut("lib").unwrap().hash = "edited".into();
        assert_ne!(approval, replacements(&plan, &inventory));
        inventory.get_mut("lib").unwrap().release = versions[1].clone();
        assert!(replacements(&plan, &inventory).is_empty());
    }

    #[tokio::test]
    async fn version_only_dependency_reuses_pin_and_ignores_non_required_files() -> Result<()> {
        let (_root, folder) = fixture()?;
        let mut root = release("main", "root", 2).version;
        for (kind, id) in [(DependencyType::Required, "pin"), (DependencyType::Optional, "extra"),
            (DependencyType::Embedded, "inside")] {
            root.dependencies.push(crate::modrinth::ModrinthDependency {
                project_id: None, version_id: Some(id.into()), dependency_type: kind,
            });
        }
        let mut installed = Inventory::from([("lib".into(), Installed {
            name: "lib.jar".into(), hash: "old".into(), release: release("pin", "lib", 1),
        })]);
        let roots = Plan::from([("root".into(), root)]);
        let client = Client::new();
        let plan = folder.resolve(&client, &installed, roots.clone()).await?;
        assert_eq!(plan.len(), 2);
        assert_eq!(plan["lib"].id, "pin");
        installed.get_mut("lib").unwrap().release.version.loaders = vec!["forge".into()];
        assert!(folder.resolve(&client, &installed, roots).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn late_pin_replaces_tentative_library_and_prunes_its_children() -> Result<()> {
        let (_root, folder) = fixture()?;
        let required = |project: &str, version: Option<&str>| crate::modrinth::ModrinthDependency {
            dependency_type: DependencyType::Required,
            project_id: Some(project.into()),
            version_id: version.map(str::to_owned),
        };
        let mut root = release("root", "root", 1).version;
        root.dependencies = vec![required("lib", None), required("branch", None)];
        let mut branch = release("branch", "branch", 1);
        branch.version.dependencies.push(required("lib", Some("v1")));
        let mut newer = release("v2", "lib", 2);
        newer.version.dependencies.push(required("obsolete", None));
        let installed = [branch, newer, release("obsolete", "obsolete", 1)].into_iter().map(|release| {
            let id = release.version.project_id.clone();
            (id.clone(), Installed {name: format!("{id}.jar"), hash: id, release})
        }).collect();
        let cache = HashMap::from([("v1".into(), release("v1", "lib", 1).version)]);
        for _ in 0..2 {
            let roots = Plan::from([("root".into(), root.clone())]);
            let result = folder.resolve_cached(&Client::new(), &installed, roots, cache.clone()).await?;
            assert_eq!(result["lib"].id, "v1");
            assert!(!result.contains_key("obsolete"));
            root.dependencies.reverse();
        }
        root.dependencies[0].version_id = Some("v2".into());
        let roots = Plan::from([("root".into(), root)]);
        assert!(folder.resolve_cached(&Client::new(), &installed, roots, cache).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn dependency_walk_reuses_installed_versions_and_terminates_cycles() -> Result<()> {
        let (_root, f) = fixture()?;
        let mut plan = Plan::new();
        let mut inventory = Inventory::new();
        for (project, dependency) in [("a", "b"), ("b", "c"), ("c", "a")] {
            let mut r = release(project, project, 1);
            r.version
                .dependencies
                .push(crate::modrinth::ModrinthDependency {
                    dependency_type: DependencyType::Required,
                    project_id: Some(dependency.into()),
                    version_id: None,
                });
            if project == "a" {
                schedule(&mut plan, r.version)?;
            } else {
                inventory.insert(
                    project.into(),
                    Installed {
                        name: format!("{project}.jar"),
                        hash: project.into(),
                        release: r,
                    },
                );
            }
        }
        plan.get_mut("a").unwrap().dependencies[0].version_id = Some("b".into());
        let mut resolved = f.resolve(&Client::new(), &inventory, plan).await?;
        assert_eq!(resolved.len(), 3);
        assert!(schedule(&mut resolved, release("other", "c", 2).version).is_err());
        resolved.get_mut("a").unwrap().dependencies[0].dependency_type =
            DependencyType::Incompatible;
        assert!(check_conflicts(&resolved, &inventory).is_err());
        Ok(())
    }

    #[test]
    fn rejects_unknown_dependency_types() {
        assert!(serde_json::from_str::<crate::modrinth::ModrinthDependency>(
            r#"{"dependency_type":"unexpected"}"#
        )
        .is_err());
        for kind in ["embedded", "required", "optional", "incompatible"] {
            assert!(serde_json::from_value::<DependencyType>(serde_json::json!(kind)).is_ok());
        }
    }

    #[cfg(unix)]
    #[test]
    fn profile_and_world_symlinks_are_excluded() -> Result<()> {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir()?;
        let paths = crate::paths::LauncherPaths::from_root(dir.path().to_path_buf())?;
        let real = paths.ensure_profile_layout("real")?;
        let alias = paths.profile_dir("alias")?;
        symlink(&real, &alias)?;
        assert!(Folder::open(&alias, &Profile::default(), "mods").is_err());
        fs::create_dir(real.join("saves/World"))?;
        symlink(real.join("saves/World"), real.join("saves/Link"))?;
        assert_eq!(
            crate::files::list_profile_worlds(&paths, "real")?,
            vec!["World"]
        );
        Ok(())
    }

    #[tokio::test]
    async fn disabled_roots_resolve_dependencies_but_disabled_requirements_fail() -> Result<()> {
        let (_root, folder) = fixture()?;
        let mut root = release("new", "a", 2).version;
        root.dependencies.push(crate::modrinth::ModrinthDependency {
            project_id: Some("api".into()),
            version_id: None,
            dependency_type: DependencyType::Required,
        });
        let mut plan = Plan::from([("a".into(), root)]);
        let mut installed = Inventory::from([
            (
                "a".into(),
                Installed {
                    name: "a.jar.disabled".into(),
                    hash: String::new(),
                    release: release("old", "a", 1),
                },
            ),
            (
                "api".into(),
                Installed {
                    name: "api.jar".into(),
                    hash: String::new(),
                    release: release("dep", "api", 1),
                },
            ),
        ]);
        let client = Client::new();
        assert!(folder
            .resolve(&client, &installed, plan.clone())
            .await?
            .contains_key("api"));
        installed.get_mut("a").unwrap().name = "a.jar".into();
        installed.get_mut("api").unwrap().name = "api.jar.disabled".into();
        plan.insert("api".into(), release("newdep", "api", 2).version);
        assert!(folder
            .resolve(&client, &installed, plan)
            .await
            .unwrap_err()
            .to_string()
            .contains("Enable api.jar.disabled"));
        Ok(())
    }

    #[tokio::test]
    async fn quilt_does_not_silently_skip_fabric_api() -> Result<()> {
        let (_root, mut folder) = fixture()?;
        folder.loader = "quilt".into();
        let mut root = release("new", "a", 2).version;
        root.loaders = vec!["quilt".into()];
        root.dependencies.push(crate::modrinth::ModrinthDependency {
            project_id: Some("P7dR8mSH".into()),
            version_id: Some("api".into()),
            dependency_type: DependencyType::Required,
        });
        let plan = Plan::from([("a".into(), root)]);
        let mut inventory = Inventory::from([(
            "P7dR8mSH".into(),
            Installed {
                name: "api.jar".into(),
                hash: String::new(),
                release: release("api", "P7dR8mSH", 1),
            },
        )]);
        let client = Client::new();
        assert!(folder
            .resolve(&client, &inventory, plan.clone())
            .await
            .is_err());
        inventory
            .get_mut("P7dR8mSH")
            .unwrap()
            .release
            .version
            .loaders
            .push("quilt".into());
        assert!(folder
            .resolve(&client, &inventory, plan)
            .await?
            .contains_key("P7dR8mSH"));
        Ok(())
    }

    #[tokio::test]
    async fn mods_folder_without_loader_refuses_automatic_lookup() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("mods"))?;
        fs::write(root.path().join("mods/one.jar"), "one")?;
        let profile = Profile {
            loader: ModLoaderKind::None,
            ..Default::default()
        };
        let inventory = Folder::open(root.path(), &profile, "mods")?
            .browser_inventory()
            .await?;
        // The guard runs before any network request, so this works offline.
        let error = inventory
            .check(&Client::new())
            .await
            .err()
            .expect("a loaderless folder must not query Modrinth");
        assert_eq!(error.to_string(), "Choose a mod loader first");
        Ok(())
    }

    #[tokio::test]
    async fn fingerprint_tracks_file_content() -> Result<()> {
        let mut fingerprints = Vec::new();
        for content in ["aaaa", "bbbb", "bbbb"] {
            let root = tempfile::tempdir()?;
            fs::create_dir(root.path().join("mods"))?;
            fs::write(root.path().join("mods/one.jar"), content)?;
            let profile = Profile {
                loader: ModLoaderKind::Fabric,
                ..Default::default()
            };
            fingerprints.push(
                Folder::open(root.path(), &profile, "mods")?
                    .browser_inventory()
                    .await?
                    .fingerprint(),
            );
        }
        // Same names and sizes, so only the bytes differ.
        assert_eq!(fingerprints[1], fingerprints[2]);
        assert_ne!(fingerprints[0], fingerprints[1]);
        Ok(())
    }
}
