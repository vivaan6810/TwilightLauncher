use crate::models::{ModLoaderKind, Profile};
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::path::{Path, PathBuf};

pub(crate) const PROFILE_DIRS: [&str; 8] = [
    "mods",
    "config",
    "resourcepacks",
    "shaderpacks",
    "saves",
    "screenshots",
    "datapacks_global",
    "logs",
];

/// Presence in a profile folder marks it as launching in the shared game
/// folder instead of its own — the same marker trick OneClient uses for its
/// dedicated-directory clusters, mirrored here so the stateless path
/// helpers (saves resolution) can tell without loading profile state.
pub(crate) const SHARED_GAME_MARKER: &str = ".shared_game_dir";

#[derive(Debug, Default)]
pub(crate) struct FolderIndex {
    pub names: std::collections::HashMap<String, String>,
    pub blocked: std::collections::HashSet<String>,
}

/// Enforces TwilightLauncher's strict storage isolation architecture:
///
/// 1. `shared/` — ONLY 100% engine-common read-only files identical across ALL mod loaders:
///    - `shared/assets/`   (Mojang sounds, textures, lang objects & indexes)
///    - `shared/java/`     (Portable OpenJDK 8 / 17 / 21+ runtimes)
///    - `shared/vanilla/`  (Unmodified Mojang `versions/<mc>/client.jar` & pure Vanilla `libraries/`)
///
/// 2. `loaders/` — Strictly isolated mod-loader binaries & Forge/NeoForge patched JARs:
///    - `loaders/<loader>/<mc_version>-<loader_version>/`
///    Never touches or overwrites `shared/vanilla/` or other mod loaders.
///
/// 3. `instances/<profile name>/` — 100% standalone per-profile files (no hardlink sharing):
///    - `mods/`, `config/`, `resourcepacks/`, `shaderpacks/`, `saves/`, `screenshots/`, `datapacks_global/`
///
/// 4. `wardrobe/` — Persistent history of user-provided `.png` skins & capes indexed by SHA-256.
#[derive(Debug, Clone)]
pub struct LauncherPaths {
    pub root: PathBuf,
    pub(crate) folders: std::sync::Arc<std::sync::RwLock<FolderIndex>>,
}

impl LauncherPaths {
    pub fn resolve_default() -> Result<Self> {
        let proj = ProjectDirs::from("io", "vivo6810", "TwilightLauncher")
            .context("Could not determine OS application data directory")?;
        Self::from_root(proj.data_dir().to_path_buf())
    }

    /// Replaces the old `LauncherPaths { root }` literal. Load state once before
    /// resolving profile paths, then clone this handle to share folder mappings.
    pub fn from_root(root: PathBuf) -> Result<Self> {
        let paths = Self { root, folders: Default::default() };
        paths.ensure_base_dirs()?;
        Ok(paths)
    }

    pub fn ensure_base_dirs(&self) -> Result<()> {
        for dir in [
            self.shared_assets_dir(),
            self.shared_java_dir(),
            self.shared_vanilla_libraries_dir(),
            self.shared_vanilla_versions_dir(),
            self.loaders_root_dir(),
            self.instances_dir(),
            self.wardrobe_skins_dir(),
            self.wardrobe_capes_dir(),
            self.tools_dir(),
        ] {
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("Failed creating directory {}", dir.display()))?;
        }
        Ok(())
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state-v2.json")
    }

    // --- 1. Strictly Common Shared Engine Directories ---
    pub fn shared_dir(&self) -> PathBuf {
        self.root.join("shared")
    }

    pub fn shared_assets_dir(&self) -> PathBuf {
        self.shared_dir().join("assets")
    }

    pub fn shared_java_dir(&self) -> PathBuf {
        self.shared_dir().join("java")
    }

    pub fn shared_vanilla_dir(&self) -> PathBuf {
        self.shared_dir().join("vanilla")
    }

    pub fn shared_vanilla_libraries_dir(&self) -> PathBuf {
        self.shared_vanilla_dir().join("libraries")
    }

    pub fn shared_vanilla_versions_dir(&self) -> PathBuf {
        self.shared_vanilla_dir().join("versions")
    }

    pub fn vanilla_client_jar(&self, mc_version: &str) -> PathBuf {
        self.shared_vanilla_versions_dir()
            .join(mc_version)
            .join(format!("{mc_version}.jar"))
    }

    pub fn vanilla_version_json(&self, mc_version: &str) -> PathBuf {
        self.shared_vanilla_versions_dir()
            .join(mc_version)
            .join(format!("{mc_version}.json"))
    }

    // --- 2. Isolated Mod-Loader Directories ---
    pub fn loaders_root_dir(&self) -> PathBuf {
        self.root.join("loaders")
    }

    pub fn isolated_loader_dir(
        &self,
        loader: ModLoaderKind,
        mc_version: &str,
        loader_version: &str,
    ) -> PathBuf {
        self.loaders_root_dir()
            .join(loader.as_str())
            .join(format!("{mc_version}-{loader_version}"))
    }

    // --- 3. Standalone Per-Profile Directories ---
    pub fn instances_dir(&self) -> PathBuf {
        self.root.join("instances")
    }

    pub fn profile_dir(&self, profile_id: &str) -> Result<PathBuf> {
        anyhow::ensure!(
            !profile_id.is_empty()
                && profile_id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "Invalid profile ID"
        );
        let folders = self.folders.read().map_err(|_| anyhow::anyhow!("Profile folders unavailable"))?;
        anyhow::ensure!(!folders.blocked.contains(&profile_id.to_lowercase()), "Profile folder recovery pending. Restart Twilight to retry.");
        if let Some(folder) = folders.names.get(profile_id) {
            return Ok(self.instances_dir().join(folder));
        }
        // An ID supplied to a file command must never alias another profile by name.
        anyhow::ensure!(!folders.names.values().any(|s| s.eq_ignore_ascii_case(profile_id)), "Invalid profile ID");
        Ok(self.instances_dir().join(profile_id))
    }

    /// Where a profile's worlds live.
    ///
    /// Java Edition writes `<profile>/saves/<world>`. A Rust Edition profile is
    /// not the game's own folder: Twilight hands Horizon a `HORIZON_HOME` and
    /// Horizon keeps the instance (and its `saves`) somewhere below it, so
    /// every world reader used to look in an empty `<profile>/saves` and find
    /// nothing — no worlds in the profile, none in "Jump back in", no backups.
    /// Ask here instead of assuming the layout, and prefer a `saves` folder
    /// that actually holds a world.
    pub fn saves_dir(&self, profile_id: &str) -> Result<PathBuf> {
        if self.uses_shared_game_dir(profile_id) {
            return Ok(self.shared_game_dir().join("saves"));
        }
        let home = self.profile_dir(profile_id)?;
        let plain = home.join("saves");
        let named = [
            home.join("instances").join("horizon").join("saves"),
            home.join("horizon").join("saves"),
        ];
        // A populated folder always wins, so an empty instance folder left over
        // from an earlier run cannot hide the worlds the player actually has.
        if has_world(&plain) {
            return Ok(plain);
        }
        if let Some(dir) = named.iter().find(|dir| has_world(dir.as_path())) {
            return Ok(dir.clone());
        }
        // Nothing played yet: keep using the folder that already exists instead
        // of creating a second one — the profile's own folder first, and never
        // another profile's worlds (`horizon-runtime/shared/`).
        if plain.is_dir() {
            return Ok(plain);
        }
        if let Some(dir) = named.into_iter().find(|dir| dir.is_dir()) {
            return Ok(dir);
        }
        if let Some(dir) = find_worlds(&home, 3) {
            return Ok(dir);
        }
        Ok(plain)
    }

    /// Resolve the selected Java or Horizon saves directory against a verified
    /// profile. Both sides must use the same Windows verbatim path prefix.
    pub(crate) fn checked_saves_dir(&self, profile_id: &str) -> Result<PathBuf> {
        self.existing_saves_dir(profile_id)?.context("Profile has no saves folder")
    }

    /// Only a missing directory counts as empty. Inspect the entry itself so a
    /// dangling link cannot be mistaken for a missing directory.
    pub fn existing_saves_dir(&self, profile_id: &str) -> Result<Option<PathBuf>> {
        let home = self.profile_dir(profile_id)?;
        if !plain_directory(&home)? { return Ok(None); }
        if self.uses_shared_game_dir(profile_id) {
            let base = self.shared_game_dir();
            if !plain_directory(&base)? { return Ok(None); }
            let expected = base.canonicalize()?.join("saves");
            if !plain_directory(&expected)? { return Ok(None); }
            let resolved = self.saves_dir(profile_id)?.canonicalize()?;
            anyhow::ensure!(same_path(&resolved, &expected), "Linked saves folders are unsupported");
            return Ok(Some(resolved));
        }
        let mut expected = self.checked_profile_dir(profile_id)?;
        let saves = self.saves_dir(profile_id)?;
        for component in saves.strip_prefix(&home)?.components() {
            expected.push(component);
            if !plain_directory(&expected)? { return Ok(None); }
        }
        let resolved = saves.canonicalize()?;
        anyhow::ensure!(same_path(&resolved, &expected), "Linked saves folders are unsupported");
        Ok(Some(resolved))
    }

    pub fn ensure_profile_layout(&self, profile_id: &str) -> Result<PathBuf> {
        let base = self.profile_dir(profile_id)?;
        for sub in PROFILE_DIRS {
            std::fs::create_dir_all(base.join(sub))?;
        }
        Ok(base)
    }

    /// The one game folder shared by every non-isolated profile: saves and
    /// screenshots live here for all of them, while mods/config are
    /// mirrored in from the launching profile at launch time.
    pub fn shared_game_dir(&self) -> PathBuf {
        self.root.join("shared-game")
    }

    pub fn ensure_shared_layout(&self) -> Result<PathBuf> {
        let base = self.shared_game_dir();
        for sub in PROFILE_DIRS {
            std::fs::create_dir_all(base.join(sub))?;
        }
        Ok(base)
    }

    pub fn uses_shared_game_dir(&self, profile_id: &str) -> bool {
        self.profile_dir(profile_id).is_ok_and(|dir| {
            dir.join(SHARED_GAME_MARKER)
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_file())
        })
    }

    /// Keep the shared marker in step with the profile flag. The flag in
    /// state is canonical; the marker only lets the stateless path helpers
    /// above resolve the shared saves folder. Horizon profiles keep their
    /// own home layout and never carry the marker.
    pub fn sync_shared_marker(&self, profile: &Profile) -> Result<()> {
        let dir = self.profile_dir(&profile.id)?;
        let marker = dir.join(SHARED_GAME_MARKER);
        if profile.horizon || profile.isolated_game_dir {
            match marker.symlink_metadata() {
                // Remove the link itself, never its target.
                Ok(meta) if meta.file_type().is_symlink() || meta.is_file() => std::fs::remove_file(&marker)?,
                // An empty placeholder directory can go; a non-empty one is
                // not acting as a marker (uses_shared_game_dir is false), so
                // leave unrelated data alone.
                Ok(meta) if meta.is_dir() => { let _ = std::fs::remove_dir(&marker); }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        } else {
            std::fs::create_dir_all(&dir)?;
            match marker.symlink_metadata() {
                Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {}
                Ok(meta) if meta.file_type().is_symlink() => {
                    std::fs::remove_file(&marker)?;
                    std::fs::write(&marker, b"")?;
                }
                Ok(meta) if meta.is_dir() => {
                    std::fs::remove_dir(&marker).context("Shared game marker is a non-empty directory")?;
                    std::fs::write(&marker, b"")?;
                }
                Ok(_) => {
                    std::fs::remove_file(&marker)?;
                    std::fs::write(&marker, b"")?;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => std::fs::write(&marker, b"")?,
                Err(err) => return Err(err.into()),
            }
        }
        Ok(())
    }

    /// The profile's real path, without creating anything.
    ///
    /// `ensure_profile_layout` is for the code that is about to write a profile;
    /// anything that only looks something up asks here instead, so a read does not
    /// leave eight new directories behind.
    pub fn real_profile_dir(&self, profile_id: &str) -> Result<PathBuf> {
        let root = self.profile_dir(profile_id)?;
        root.canonicalize()
            .with_context(|| format!("Could not resolve {}", root.display()))
    }

    /// Safely resolves a user-supplied relative path inside a profile directory.
    ///
    /// Two things were wrong with the version that just compared strings. It
    /// answered a read-only question by calling `ensure_profile_layout`, so every
    /// lookup created the whole profile layout first; and it decided containment
    /// lexically, so `mods/link/file` passed the check when `link` pointed outside
    /// the profile, and the caller then read, wrote or deleted through the link.
    ///
    /// Containment is now decided on real paths. The `..` check comes first and is
    /// still lexical, because a path that climbs must be refused whatever the
    /// filesystem would do with it; then the deepest part of the path that exists
    /// is canonicalized, must still sit inside the canonical profile, and the part
    /// that does not exist yet is appended to it. Nothing is created here — the
    /// writers already create what they need — and a link that cannot be resolved
    /// is refused rather than guessed at.
    pub fn resolve_inside_profile(&self, profile_id: &str, rel: &str) -> Result<PathBuf> {
        self.resolve_inside_profile_path(profile_id, Path::new(rel.trim_start_matches(['/', '\\'])))
    }

    /// The same containment, for a relative path that is already a `Path`.
    ///
    /// Archive entries arrive as paths, not as strings, and rebuilding a string to
    /// re-parse it is where non-UTF-8 names get mangled. Callers that have a `Path`
    /// pass it here and get the identical checks.
    pub fn resolve_inside_profile_path(&self, profile_id: &str, rel: &Path) -> Result<PathBuf> {
        Self::resolve_inside_dir(&self.profile_dir(profile_id)?, rel)
    }

    pub(crate) fn resolve_inside_dir(root: &Path, rel: &Path) -> Result<PathBuf> {
        let joined = join_without_climbing(root, rel)?;

        // A profile that does not exist holds no links, and the caller is about to
        // create it; a profile that does exist must keep the path inside it.
        if !root.exists() {
            return Ok(joined);
        }
        let real_root = root.canonicalize()
            .with_context(|| format!("Could not resolve {}", root.display()))?;
        let (existing, tail) = deepest_existing(&joined)?;
        let real_existing = existing
            .canonicalize()
            .with_context(|| format!("Could not resolve {}", existing.display()))?;
        anyhow::ensure!(
            real_existing.starts_with(&real_root),
            "Access outside profile directory is forbidden"
        );
        // `join("")` appends a separator instead of changing nothing, and a path
        // ending in one is not the file it names: every stat on `<file>/` answers
        // ENOTDIR, which turned reading any existing config file into an error.
        Ok(if tail.as_os_str().is_empty() { real_existing } else { real_existing.join(tail) })
    }

    /// Resolve the parent while leaving the final entry intact for rename and unlink.
    pub fn resolve_entry_inside_profile(&self, profile_id: &str, rel: &str) -> Result<PathBuf> {
        let root = self.checked_profile_dir(profile_id)?;
        let entry = join_without_climbing(&root, Path::new(rel.trim_start_matches(['/', '\\'])))?;
        let entry = entry.strip_prefix(&root)?;
        let parent = entry.parent().context("Cannot delete or rename the profile root")?;
        Ok(Self::resolve_inside_dir(&root, parent)?.join(entry.file_name().context("Invalid entry")?))
    }

    /// Where the game actually runs for this profile: the shared game
    /// folder for shared profiles, the profile folder otherwise. Anything
    /// the game itself reads or writes at runtime (join tickets, logs)
    /// belongs here, not in the profile folder.
    pub fn game_dir(&self, profile_id: &str) -> Result<PathBuf> {
        if self.uses_shared_game_dir(profile_id) {
            Ok(self.shared_game_dir())
        } else {
            self.profile_dir(profile_id)
        }
    }

    // --- 4. Wardrobe & Auxiliary Tools (authlib-injector) ---
    pub fn wardrobe_skins_dir(&self) -> PathBuf {
        self.root.join("wardrobe").join("skins")
    }

    pub fn wardrobe_capes_dir(&self) -> PathBuf {
        self.root.join("wardrobe").join("capes")
    }

    pub fn tools_dir(&self) -> PathBuf {
        self.root.join("tools")
    }

    pub fn authlib_injector_jar(&self) -> PathBuf {
        self.tools_dir().join("authlib-injector.jar")
    }

    pub fn root_path(&self) -> &Path {
        &self.root
    }
}

/// Joins a user-supplied relative path under `root`, refusing to climb out of it.
///
/// This is the lexical half of both resolvers: `..` may not go above `root`,
/// whatever the filesystem would do with it, and an absolute path is not a relative
/// path. Nothing here touches the filesystem.
fn join_without_climbing(root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut joined = root.to_path_buf();
    for comp in rel.components() {
        match comp {
            std::path::Component::Normal(name) => joined.push(name),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                anyhow::ensure!(
                    joined.pop() && joined.starts_with(root),
                    "Access outside profile directory is forbidden"
                );
            }
            std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                anyhow::bail!("Access outside profile directory is forbidden")
            }
        }
    }
    Ok(joined)
}

/// The deepest ancestor of `path` that exists, and the part that does not exist yet.
///
/// `symlink_metadata` is deliberate: a broken link exists as a link, and treating it
/// as absent would hand back a path that a write then follows to wherever the link
/// points. A broken link therefore fails this walk's caller rather than being skipped.
fn deepest_existing(path: &Path) -> Result<(PathBuf, PathBuf)> {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        if current.symlink_metadata().is_ok() {
            let mut rest = PathBuf::new();
            for part in tail.iter().rev() {
                rest.push(part);
            }
            return Ok((current, rest));
        }
        let Some(name) = current.file_name().map(|name| name.to_os_string()) else {
            anyhow::bail!("Path has no existing ancestor: {}", path.display());
        };
        anyhow::ensure!(current.pop(), "Path has no existing ancestor: {}", path.display());
        tail.push(name);
    }
}

pub(crate) fn is_plain_dir(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return false; }
    }
    metadata.is_dir()
}

pub(crate) fn plain_directory(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(meta) => {
            anyhow::ensure!(is_plain_dir(&meta), "Linked saves folders are unsupported");
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

pub(crate) fn same_path(actual: &Path, expected: &Path) -> bool {
    if actual == expected { return true; }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
        let a: Vec<_> = actual.as_os_str().encode_wide().collect();
        let b: Vec<_> = expected.as_os_str().encode_wide().collect();
        // SAFETY: both buffers live through the call and lengths count UTF-16 units.
        return unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) } == CSTR_EQUAL;
    }
    #[cfg(not(windows))]
    false
}

/// Any world folder under `dir`? A world is a folder with a `level.dat`.
fn has_world(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|entry| {
        entry.metadata().is_ok_and(|meta| is_plain_dir(&meta)) && entry.path().join("level.dat").is_file()
    })
}

/// Find the nearest `saves` folder that holds at least one world, without
/// walking the whole profile: only directories, and never the content folders.
fn find_worlds(dir: &Path, depth: u8) -> Option<PathBuf> {
    if depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !is_plain_dir(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "saves" {
            let path = entry.path();
            if has_world(&path) {
                return Some(path);
            }
            continue;
        }
        if ["mods", "resourcepacks", "shaderpacks", "screenshots", "logs"]
            .iter()
            .any(|skip| name == *skip)
        {
            continue;
        }
        if let Some(found) = find_worlds(&entry.path(), depth - 1) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    #[test]
    fn profile_paths_reject_empty_or_ambiguous_ids() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().into())?;
        for invalid in ["", ".", "..", "a/b", "a b"] {
            assert!(paths.profile_dir(invalid).is_err());
        }
        assert_eq!(
            paths.profile_dir("a-b_9")?,
            paths.instances_dir().join("a-b_9")
        );
        Ok(())
    }

    #[test]
    fn rust_edition_worlds_are_found_below_the_profile() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(tmp.path().into())?;
        let home = paths.profile_dir("demo")?;
        // A profile layout exists before the game ever runs, so an empty
        // `<profile>/saves` must not hide the Rust Edition instance.
        std::fs::create_dir_all(home.join("saves"))?;
        assert_eq!(paths.saves_dir("demo")?, home.join("saves"));
        let nested = home.join("instances/horizon/saves");
        std::fs::create_dir_all(nested.join("Twilight Survival"))?;
        // Neither folder holds a world yet, so keep the profile's own folder: an
        // empty instance folder must not hide the worlds a later run writes.
        assert_eq!(paths.saves_dir("demo")?, home.join("saves"));
        std::fs::write(nested.join("Twilight Survival/level.dat"), b"world")?;
        assert_eq!(paths.saves_dir("demo")?, nested, "the populated folder wins");

        // A Java profile keeps its own worlds even when a game folder exists.
        let java = paths.profile_dir("java")?;
        std::fs::create_dir_all(java.join("saves/Home"))?;
        std::fs::write(java.join("saves/Home/level.dat"), b"world")?;
        std::fs::create_dir_all(java.join("instances/horizon/saves"))?;
        assert_eq!(paths.saves_dir("java")?, java.join("saves"));

        // Any deeper layout is still found by name.
        let deep = paths.profile_dir("deep")?;
        std::fs::create_dir_all(deep.join("game/worlds/saves/Home"))?;
        std::fs::write(deep.join("game/worlds/saves/Home/level.dat"), b"world")?;
        assert_eq!(paths.saves_dir("deep")?, deep.join("game/worlds/saves"));
        Ok(())
    }
}
