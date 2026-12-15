use crate::models::ModLoaderKind;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::path::{Path, PathBuf};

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
/// 3. `instances/<profile_id>/` — 100% standalone per-profile files (no hardlink sharing):
///    - `mods/`, `config/`, `resourcepacks/`, `shaderpacks/`, `saves/`, `screenshots/`, `datapacks_global/`
///
/// 4. `wardrobe/` — Persistent history of user-provided `.png` skins & capes indexed by SHA-256.
#[derive(Debug, Clone)]
pub struct LauncherPaths {
    pub root: PathBuf,
}

impl LauncherPaths {
    pub fn resolve_default() -> Result<Self> {
        let proj = ProjectDirs::from("io", "vivo6810", "TwilightLauncher")
            .context("Could not determine OS application data directory")?;
        Self::from_root(proj.data_dir().to_path_buf())
    }

    pub fn from_root(root: PathBuf) -> Result<Self> {
        let paths = Self { root };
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
        self.root.join("state.json")
    }

    /// Launcher-owned scratch space for derived data that can always be rebuilt.
    /// Nothing in the world or the backup folder is ever written through here.
    pub fn cache_dir(&self) -> PathBuf {
        self.root.join("cache")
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

    pub fn ensure_profile_layout(&self, profile_id: &str) -> Result<PathBuf> {
        let base = self.profile_dir(profile_id)?;
        for sub in [
            "mods",
            "config",
            "resourcepacks",
            "shaderpacks",
            "saves",
            "screenshots",
            "datapacks_global",
            "logs",
        ] {
            std::fs::create_dir_all(base.join(sub))?;
        }
        Ok(base)
    }

    /// Safely resolves a user-supplied relative path inside a profile directory,
    /// blocking any `..` traversal outside the profile directory.
    pub fn resolve_inside_profile(&self, profile_id: &str, rel: &str) -> Result<PathBuf> {
        let profile_root = self.ensure_profile_layout(profile_id)?.canonicalize()?;
        let cleaned = rel.trim_start_matches(['/', '\\']);
        let candidate = profile_root.join(cleaned);

        // Normalize parent components before existence check
        let mut normalized = PathBuf::new();
        for comp in candidate.components() {
            match comp {
                std::path::Component::ParentDir => {
                    normalized.pop();
                }
                std::path::Component::CurDir => {}
                other => normalized.push(other.as_os_str()),
            }
        }

        anyhow::ensure!(
            normalized.starts_with(&profile_root),
            "Access outside profile directory is forbidden"
        );
        Ok(normalized)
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

/// Any world folder under `dir`? A world is a folder with a `level.dat`.
fn has_world(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|entry| {
        entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.path().join("level.dat").is_file()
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
        let Ok(kind) = entry.file_type() else { continue };
        if !kind.is_dir() {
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
