//! Profile IDs remain stable. Only the launcher assigns directory names.
use crate::{
    models::{LauncherStateSnapshot, Profile},
    paths::LauncherPaths,
    save_state,
};
use anyhow::{ensure, Context, Result};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn folder_name(name: &str) -> String {
    let mut clean = String::new();
    for ch in name.trim().chars() {
        let ch = if ch.is_control() || r#"<>:"/\|?*"#.contains(ch) {
            '_'
        } else {
            ch
        };
        if clean.len() + ch.len_utf8() > 100 {
            break;
        }
        clean.push(ch);
    }
    let clean = clean.trim_end_matches([' ', '.']);
    let stem = clean
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if clean.is_empty() {
        "Profile".into()
    } else if device || clean.starts_with('.') {
        format!("_{clean}")
    } else {
        clean.into()
    }
}

fn valid_folder(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with('.')
        && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', ':', '\0'])
        && Path::new(name).file_name().is_some_and(|n| n == name)
}

pub(crate) fn move_dir(from: &Path, to: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(from)?.is_dir(),
        "Linked instance directory"
    );
    // Case-insensitive filesystems resolve both spellings to the same entry
    // on a case-only rename; the canonical check keeps this exclusive to that.
    if from != to
        && from.file_name().is_some_and(|a| {
            to.file_name().is_some_and(|b| a.eq_ignore_ascii_case(b))
        })
        && to
            .canonicalize()
            .is_ok_and(|path| Some(path) == from.canonicalize().ok())
    {
        return Ok(fs::rename(from, to)?);
    }
    ensure!(
        matches!(to.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
        "Profile destination is already in use"
    );
    #[cfg(target_os = "linux")]
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )?;
    #[cfg(not(target_os = "linux"))]
    fs::rename(from, to)?;
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Move {
    id: String,
    from: String,
    to: String,
}

impl LauncherPaths {
    pub fn checked_profile_dir(&self, id: &str) -> Result<PathBuf> {
        let path = self.profile_dir(id)?;
        let expected = self
            .instances_dir()
            .canonicalize()?
            .join(path.file_name().context("Invalid profile folder")?);
        ensure!(
            path.canonicalize()? == expected && path.symlink_metadata()?.is_dir(),
            "Linked instance directory"
        );
        Ok(expected)
    }

    /// Hold this guard from before loading state until the launcher exits.
    pub fn lock_data_dir(&self) -> Result<Option<fs::File>> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("launcher.lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(err)) => Err(err.into()),
        }
    }

    // Called only after profile_dir validates the ID. Separate journals let
    // other profiles move while one locked directory waits for a retry.
    fn journal(&self, id: &str) -> PathBuf {
        self.root.join(format!("pending-profile-move-{id}.json"))
    }

    pub(crate) fn initialize_folders(&self, state: &mut LauncherStateSnapshot) -> Result<()> {
        let mut known = std::collections::HashMap::new();
        let mut used = HashSet::new();
        for p in &state.profiles {
            let folder = p.folder.as_ref().unwrap_or(&p.id);
            ensure!(
                valid_folder(folder) && used.insert(folder.to_lowercase()),
                "Invalid or duplicate profile folder"
            );
            ensure!(
                known.insert(p.id.clone(), folder.clone()).is_none(),
                "Duplicate profile ID"
            );
        }
        // A crash between the directory rename and atomic state replacement leaves
        // the old state authoritative. A committed rename needs no rollback.
        let mut blocked = HashSet::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name != "pending-profile-move.json"
                && !(name.starts_with("pending-profile-move-") && name.ends_with(".json"))
            {
                continue;
            }
            let journal = entry.path();
            // An unreadable recovery record must isolate its profile, not
            // abort startup: block by the ID in the filename and retry next start.
            let pending: Move = match serde_json::from_slice(&fs::read(&journal).unwrap_or_default()) {
                Ok(pending) => pending,
                Err(err) => {
                    eprintln!("Could not read recovery record {}: {err}", journal.display());
                    match name.strip_prefix("pending-profile-move-").and_then(|s| s.strip_suffix(".json")) {
                        Some(id) => {
                            blocked.insert(id.to_lowercase());
                        }
                        None => {
                            // A legacy record names no profile, so the mover
                            // cannot be identified: lock every profile closed
                            // (profile_dir refuses blocked ids) rather than
                            // risk opening one mid-move at its old path.
                            // Startup still succeeds; removing the stale
                            // record frees the profiles on the next start.
                            eprintln!("Locking all profiles until the unreadable recovery record is removed.");
                            blocked.extend(known.keys().map(|id| id.to_lowercase()));
                            blocked.extend(used.iter().cloned());
                        }
                    }
                    continue;
                }
            };
            if !valid_folder(&pending.from) || !valid_folder(&pending.to) {
                eprintln!("Invalid pending profile move for {}", pending.id);
                blocked.extend([pending.id, pending.from, pending.to].map(|s| s.to_lowercase()));
                continue;
            }
            // A new import or creation has no committed row yet. Restore its
            // staging ID so the data remains recoverable after a failed save.
            let uncommitted = match known.get(&pending.id) {
                Some(folder) => folder == &pending.from,
                None => pending.from == pending.id && !used.contains(&pending.from.to_lowercase()),
            };
            if uncommitted {
                let entries = fs::read_dir(self.instances_dir())?
                    .map(|entry| Ok(entry?.file_name()))
                    .collect::<std::io::Result<HashSet<_>>>()?;
                if entries.contains(std::ffi::OsStr::new(&pending.to)) {
                    let from = self.instances_dir().join(&pending.from);
                    let to = self.instances_dir().join(&pending.to);
                    let rollback = if entries.contains(std::ffi::OsStr::new(&pending.from))
                        || (pending.from.to_lowercase() != pending.to.to_lowercase()
                            && used.contains(&pending.to.to_lowercase()))
                    {
                        Err(anyhow::anyhow!("Profile destination in use"))
                    } else {
                        move_dir(&to, &from)
                    };
                    if let Err(err) = rollback {
                        eprintln!("Could not recover profile {}: {err:#}", pending.id);
                        blocked.extend(
                            [pending.id, pending.from, pending.to].map(|s| s.to_lowercase()),
                        );
                        continue;
                    }
                }
            }
            if let Err(err) = fs::remove_file(journal) {
                eprintln!("Could not clear recovery record for {}: {err}", pending.id);
                blocked.insert(pending.id.to_lowercase());
            }
        }
        *self
            .folders
            .write()
            .map_err(|_| anyhow::anyhow!("Profile folders unavailable"))? =
            crate::paths::FolderIndex {
                names: known,
                blocked,
            };
        for i in 0..state.profiles.len() {
            if state.profiles[i].folder.is_none() {
                // A locked legacy folder remains accessible by ID. Retry on next startup.
                if let Err(err) = self.assign_folder(state, i) {
                    eprintln!(
                        "Could not migrate profile {}: {err:#}",
                        state.profiles[i].id
                    );
                }
            }
        }
        Ok(())
    }

    /// Only unclaimed, real directories with game content may be reconnected.
    pub fn recoverable_folders(&self, state: &LauncherStateSnapshot) -> Result<Vec<String>> {
        use crate::paths::{is_plain_dir, same_path};
        let root = self.instances_dir();
        ensure!(
            is_plain_dir(&root.symlink_metadata()?),
            "Linked instances directory"
        );
        let canonical = root.canonicalize()?;
        let mut taken = self
            .folders
            .read()
            .map_err(|_| anyhow::anyhow!("Profile folders unavailable"))?
            .blocked
            .clone();
        for profile in &state.profiles {
            taken.insert(profile.id.to_lowercase());
            if let Some(folder) = &profile.folder {
                taken.insert(folder.to_lowercase());
            }
        }
        let mut available = Vec::new();
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let path = entry.path();
            if !valid_folder(&name)
                || taken.contains(&name.to_lowercase())
                || !path.symlink_metadata().is_ok_and(|m| is_plain_dir(&m))
                || !path
                    .canonicalize()
                    .is_ok_and(|p| same_path(&p, &canonical.join(&name)))
            {
                continue;
            }
            if crate::paths::PROFILE_DIRS
                .into_iter()
                .chain(["instances", "versions", "libraries", "assets"])
                .any(|sub| {
                    path.join(sub)
                        .symlink_metadata()
                        .is_ok_and(|m| is_plain_dir(&m))
                })
            {
                available.push(name);
            }
        }
        available.sort();
        Ok(available)
    }

    /// Recheck the selection under the state lock. Only the index changes.
    pub fn reconnect_profile(
        &self,
        state: &mut LauncherStateSnapshot,
        mut profile: Profile,
        folder: String,
    ) -> Result<()> {
        ensure!(
            self.recoverable_folders(state)?.contains(&folder),
            "Folder unavailable or already in use"
        );
        let id = profile.id.clone();
        ensure!(
            !state
                .profiles
                .iter()
                .any(|p| p.id.eq_ignore_ascii_case(&id)),
            "Profile already exists"
        );
        ensure!(
            matches!(self.profile_dir(&id)?.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
            "Profile ID already in use"
        );
        profile.folder = Some(folder.clone());
        let mut folders = self
            .folders
            .write()
            .map_err(|_| anyhow::anyhow!("Profile folders unavailable"))?;
        let mut next = state.clone();
        next.profiles.push(profile);
        save_state(self, &next)?;
        folders.names.insert(id, folder);
        *state = next;
        Ok(())
    }

    /// Called under the state lock and the profile reservation. Never accept a
    /// directory supplied in a frontend profile or copied from another profile.
    pub fn save_profile(
        &self,
        state: &mut LauncherStateSnapshot,
        mut profile: Profile,
        imported: bool,
    ) -> Result<Profile> {
        let old = state.profiles.iter().position(|p| p.id == profile.id);
        ensure!(!imported || old.is_none(), "Profile already exists");
        let mut next = state.clone();
        let unchanged = old.is_some_and(|i| {
            state.profiles[i].name == profile.name && state.profiles[i].folder.is_some()
        });
        profile.folder = old.and_then(|i| state.profiles[i].folder.clone());
        let id = profile.id.clone();
        let i = old.unwrap_or(next.profiles.len());
        if old.is_some() {
            next.profiles[i] = profile;
        } else {
            next.profiles.push(profile);
        }
        // Create exclusively and clean up an uncommitted, newly created layout on error.
        let source = self.profile_dir(&id)?;
        let staging = if old.is_none() && !imported {
            Some(
                tempfile::Builder::new()
                    .prefix(source.file_name().context("Invalid profile ID")?)
                    .rand_bytes(0)
                    .tempdir_in(self.instances_dir())
                    .context("Cannot create profile folder")?,
            )
        } else {
            None
        };
        // Zero random bytes creates the ID directory itself, before canonicalization.
        if let Some(dir) = &staging {
            ensure!(
                dir.path().file_name() == source.file_name(),
                "Unexpected staging directory"
            );
        }
        self.checked_profile_dir(&id)?;
        if !imported {
            self.ensure_profile_layout(&id)?;
        }
        if unchanged {
            save_state(self, &next)?;
        } else {
            if let Err(err) = self.assign_folder(&mut next, i) {
                // A failed rollback may mean another entry now occupies the ID.
                // Never let TempDir delete that entry.
                if self.profile_dir(&id).is_err() {
                    if let Some(dir) = staging {
                        let _ = dir.keep();
                    }
                }
                return Err(err);
            }
        }
        if let Some(dir) = staging {
            let _ = dir.keep();
        }
        *state = next;
        // Best effort: the launch path re-syncs the marker from the flag, so
        // a failure here self-heals instead of failing the save.
        let _ = self.sync_shared_marker(&state.profiles[i]);
        Ok(state.profiles[i].clone())
    }

    fn assign_folder(&self, state: &mut LauncherStateSnapshot, i: usize) -> Result<()> {
        let profile = &state.profiles[i];
        let id = profile.id.clone();
        let from = profile.folder.clone().unwrap_or_else(|| id.clone());
        self.checked_profile_dir(&id)?;
        let base = folder_name(&profile.name);
        let mut taken = HashSet::new();
        for entry in fs::read_dir(self.instances_dir())? {
            let name = entry?.file_name();
            if name != from.as_str() {
                taken.insert(name.to_string_lossy().to_lowercase());
            }
        }
        for p in &state.profiles {
            if p.id != id {
                taken.insert(p.id.to_lowercase());
                if let Some(name) = &p.folder {
                    taken.insert(name.to_lowercase());
                }
            }
        }
        let mut folders = self
            .folders
            .write()
            .map_err(|_| anyhow::anyhow!("Profile folders unavailable"))?;
        taken.extend(folders.blocked.iter().cloned());
        let mut to = base.clone();
        let mut n = 2;
        while taken.contains(&to.to_lowercase()) {
            to = format!("{base} ({n})");
            n += 1;
        }
        let journal = self.journal(&id);
        let src = self.instances_dir().join(&from);
        let dest = self.instances_dir().join(&to);
        if from != to {
            let mut temp = tempfile::NamedTempFile::new_in(&self.root)?;
            serde_json::to_writer(
                &mut temp,
                &Move {
                    id: id.clone(),
                    from: from.clone(),
                    to: to.clone(),
                },
            )?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&journal)?;
            if let Err(error) = move_dir(&src, &dest) {
                let _ = fs::remove_file(journal);
                return Err(error).context("Could not rename the profile folder");
            }
        }
        let previous = state.profiles[i].folder.replace(to.clone());
        if let Err(err) = save_state(self, state) {
            state.profiles[i].folder = previous;
            if from != to {
                if let Err(rollback) = move_dir(&dest, &src) {
                    folders
                        .blocked
                        .extend([id, from, to].map(|s| s.to_lowercase()));
                    anyhow::bail!("Saving failed ({err}). Could not undo folder move ({rollback}). Restart Twilight.");
                }
                let _ = fs::remove_file(journal);
            }
            return Err(err);
        }
        if from != to {
            let _ = fs::remove_file(journal);
        }
        folders.names.insert(id, to);
        Ok(())
    }

    pub fn forget_folder(&self, id: &str) {
        if let Ok(mut folders) = self.folders.write() {
            folders.names.remove(id);
        }
    }

    /// Folder to remove when a profile is deleted. Unlike `profile_dir`,
    /// this ignores the recovery-block set: a profile whose folder is
    /// locked pending recovery must still be deletable, or a stuck journal
    /// would make it immortal. The name comes from the folder index, the
    /// stored profile, or the ID itself, and must pass `valid_folder`
    /// before anything is removed.
    pub fn profile_dir_for_delete(&self, profile: &Profile) -> Option<PathBuf> {
        let folder = self.folders.read().ok()
            .and_then(|index| index.names.get(&profile.id).cloned())
            .or_else(|| profile.folder.clone())
            .unwrap_or_else(|| profile.id.clone());
        valid_folder(&folder).then(|| self.instances_dir().join(folder))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files, library, load_or_init_state, worldmap};

    fn profile(id: &str, name: &str) -> Profile {
        Profile {
            id: id.into(),
            name: name.into(),
            // Fixture profiles keep the legacy private-folder layout unless
            // a test opts into sharing.
            isolated_game_dir: true,
            ..Profile::default()
        }
    }
    fn fixture() -> Result<(tempfile::TempDir, LauncherPaths, LauncherStateSnapshot)> {
        let root = tempfile::tempdir()?;
        let paths = LauncherPaths::from_root(root.path().canonicalize()?)?;
        let state = load_or_init_state(&paths)?;
        Ok((root, paths, state))
    }

    #[test]
    fn data_lock_excludes_second_launcher_until_exit() -> Result<()> {
        let (_tmp, paths, _) = fixture()?;
        let other = LauncherPaths::from_root(paths.root.clone())?;
        let guard = paths.lock_data_dir()?.unwrap();
        assert!(other.lock_data_dir()?.is_none());
        drop(guard);
        assert!(other.lock_data_dir()?.is_some());
        Ok(())
    }

    #[test]
    fn recovery_recognizes_individual_game_directories() -> Result<()> {
        let (_root, paths, state) = fixture()?;
        let root = paths.instances_dir();
        let expected = [
            "assets",
            "datapacks_global",
            "libraries",
            "resourcepacks",
            "screenshots",
            "shaderpacks",
            "versions",
        ];
        for name in expected {
            fs::create_dir_all(root.join(name).join(name))?;
        }
        fs::create_dir(root.join("file-only"))?;
        fs::write(root.join("file-only/versions"), b"not a directory")?;
        #[cfg(unix)]
        {
            fs::create_dir(root.join("linked"))?;
            std::os::unix::fs::symlink(root.join("assets"), root.join("linked/assets"))?;
        }
        assert_eq!(paths.recoverable_folders(&state)?, expected);
        Ok(())
    }

    #[test]
    fn reconnect_preserves_files_and_skips_registered_profiles() -> Result<()> {
        let (_root, paths, mut state) = fixture()?;
        paths.save_profile(&mut state, profile("existing", "Vanilla Latest"), false)?;
        let folder = paths.instances_dir().join("Minecraft 26.3");
        fs::create_dir_all(folder.join("saves"))?;
        fs::write(folder.join("saves/world"), "keep")?;
        fs::create_dir_all(paths.instances_dir().join("Fabulously Optimized/mods"))?;
        fs::create_dir(paths.instances_dir().join("unrelated"))?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&folder, paths.instances_dir().join("alias"))?;
        assert_eq!(
            paths.recoverable_folders(&state)?,
            ["Fabulously Optimized", "Minecraft 26.3"]
        );
        for bad in ["../outside", "alias", "Vanilla Latest", "unrelated"] {
            assert!(paths
                .reconnect_profile(&mut state, profile("new", "Game"), bad.into())
                .is_err());
        }
        paths.reconnect_profile(&mut state, profile("new", "Game"), "Minecraft 26.3".into())?;
        assert_eq!(paths.profile_dir("new")?, folder);
        assert!(paths
            .reconnect_profile(
                &mut state,
                profile("duplicate", "Game"),
                "Minecraft 26.3".into()
            )
            .is_err());
        paths.reconnect_profile(
            &mut state,
            profile("second", "Modpack"),
            "Fabulously Optimized".into(),
        )?;
        let reopened = LauncherPaths::from_root(paths.root.clone())?;
        let stored = load_or_init_state(&reopened)?;
        assert_eq!(stored.profiles.len(), 3);
        assert!(reopened.recoverable_folders(&stored)?.is_empty());
        assert_eq!(
            fs::read(reopened.profile_dir("new")?.join("saves/world"))?,
            b"keep"
        );
        Ok(())
    }

    #[test]
    fn reconnect_failure_keeps_the_folder_available() -> Result<()> {
        let (_root, paths, mut state) = fixture()?;
        fs::create_dir_all(paths.instances_dir().join("Old/mods"))?;
        fs::remove_file(paths.state_file())?;
        fs::create_dir(paths.state_file())?;
        assert!(paths
            .reconnect_profile(&mut state, profile("new", "Game"), "Old".into())
            .is_err());
        assert!(state.profiles.is_empty());
        assert_eq!(paths.recoverable_folders(&state)?, ["Old"]);
        assert_eq!(paths.profile_dir("new")?, paths.instances_dir().join("new"));
        Ok(())
    }

    #[test]
    fn fresh_profile_creates_only_the_named_layout() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        for (id, name) in [("one", "Survival"), ("two", "two")] {
            assert!(!paths.instances_dir().join(id).exists());
            paths.save_profile(&mut state, profile(id, name), false)?;
            assert!(paths.instances_dir().join(name).join("mods").is_dir());
            assert_eq!(
                fs::read_dir(paths.instances_dir())?.count(),
                state.profiles.len()
            );
        }
        Ok(())
    }

    #[test]
    fn uncommitted_import_restores_staging_data() -> Result<()> {
        let (_tmp, paths, _) = fixture()?;
        let dest = paths.instances_dir().join("Pack");
        fs::create_dir(&dest)?;
        fs::write(dest.join("keep"), "world")?;
        let pending = Move {
            id: "new".into(),
            from: "new".into(),
            to: "Pack".into(),
        };
        fs::write(paths.journal("new"), serde_json::to_vec(&pending)?)?;
        assert!(load_or_init_state(&paths)?.profiles.is_empty());
        assert_eq!(fs::read(paths.instances_dir().join("new/keep"))?, b"world");
        assert!(!paths.journal("new").exists());
        Ok(())
    }

    #[test]
    fn failed_recovery_is_isolated_and_retried() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        paths.save_profile(&mut state, profile("one", "Original"), false)?;
        let original = paths.profile_dir("one")?;
        let dest = paths.instances_dir().join("Moved");
        fs::write(original.join("keep"), "world")?;
        fs::rename(&original, &dest)?;
        let pending = Move {
            id: "one".into(),
            from: "Original".into(),
            to: "Moved".into(),
        };
        fs::write(paths.journal("one"), serde_json::to_vec(&pending)?)?;
        fs::write(&original, "occupied")?;
        let mut state = load_or_init_state(&paths)?;
        assert!(paths.journal("one").exists());
        assert!(paths.ensure_profile_layout("one").is_err());
        assert_eq!(fs::read(&original)?, b"occupied");
        paths.save_profile(&mut state, profile("two", "Other"), false)?;
        fs::remove_file(&original)?;
        load_or_init_state(&paths)?;
        assert_eq!(fs::read(paths.profile_dir("one")?.join("keep"))?, b"world");
        assert!(paths.profile_dir("two")?.join("logs").is_dir());
        assert!(!paths.journal("one").exists());
        Ok(())
    }

    #[test]
    fn shared_profile_resolves_saves_in_the_shared_folder() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        let mut p = profile("shared-1", "Shared One");
        p.isolated_game_dir = false;
        paths.save_profile(&mut state, p.clone(), false)?;
        assert!(paths.uses_shared_game_dir(&p.id));
        let shared = paths.ensure_shared_layout()?;
        fs::create_dir_all(shared.join("saves/Home"))?;
        fs::write(shared.join("saves/Home/level.dat"), "world")?;
        assert_eq!(
            paths.existing_saves_dir(&p.id)?,
            Some(shared.join("saves").canonicalize()?)
        );
        // Switching back to a private folder removes the marker.
        p.isolated_game_dir = true;
        paths.save_profile(&mut state, p.clone(), false)?;
        assert!(!paths.uses_shared_game_dir(&p.id));
        Ok(())
    }

    #[test]
    fn shared_marker_repairs_a_directory_placeholder() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        let mut p = profile("shared-marker-dir", "Shared Marker");
        p.isolated_game_dir = false;
        paths.save_profile(&mut state, p.clone(), false)?;
        let marker = paths.profile_dir(&p.id)?.join(".shared_game_dir");
        std::fs::remove_file(&marker)?;
        std::fs::create_dir(&marker)?;
        assert!(!paths.uses_shared_game_dir(&p.id));
        paths.sync_shared_marker(&p)?;
        assert!(paths.uses_shared_game_dir(&p.id));
        assert!(marker.is_file());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn shared_marker_replaces_a_link_without_touching_its_target() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        let mut p = profile("shared-marker-link", "Shared Marker");
        p.isolated_game_dir = false;
        paths.save_profile(&mut state, p.clone(), false)?;
        let marker = paths.profile_dir(&p.id)?.join(".shared_game_dir");
        let target = paths.root.join("marker-target.txt");
        fs::write(&target, b"keep me")?;
        std::fs::remove_file(&marker)?;
        std::os::unix::fs::symlink(&target, &marker)?;
        assert!(!paths.uses_shared_game_dir(&p.id));
        paths.sync_shared_marker(&p)?;
        assert!(paths.uses_shared_game_dir(&p.id));
        assert_eq!(fs::read(&target)?, b"keep me");
        // Back to isolated: the link goes, its target stays.
        p.isolated_game_dir = true;
        std::fs::remove_file(&marker)?;
        std::os::unix::fs::symlink(&target, &marker)?;
        paths.sync_shared_marker(&p)?;
        assert!(!marker.exists());
        assert_eq!(fs::read(&target)?, b"keep me");
        Ok(())
    }

    #[test]
    fn legacy_migration_and_rename_keep_files_and_identity() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        let mut p = profile("prof-471", "My world");
        p.last_played = Some("yesterday".into());
        let old = paths.ensure_profile_layout(&p.id)?;
        fs::create_dir_all(old.join("saves/Home"))?;
        fs::write(old.join("saves/Home/level.dat"), "world")?;
        fs::write(old.join("mods/hello.jar"), "mod")?;
        state.profiles.push(p.clone());
        save_state(&paths, &state)?;
        let mut state = load_or_init_state(&paths)?;
        assert!(!old.exists());
        assert_eq!(
            paths.profile_dir(&p.id)?,
            paths.instances_dir().join("My world")
        );
        let cloned = paths.clone();
        p.name = "Survival 湖".into();
        p.folder = Some("../other".into());
        paths.save_profile(&mut state, p.clone(), false)?;
        let home = cloned.profile_dir(&p.id)?;
        assert_eq!(home, paths.instances_dir().join("Survival 湖"));
        assert_eq!(
            worldmap::folder(&paths, &p.id, "Home").unwrap(),
            home.join("saves/Home")
        );
        assert_eq!(fs::read(home.join("mods/hello.jar"))?, b"mod");
        files::write_profile_text_file(&paths, &p.id, "config/test.txt", "ok")?;
        let reopened = LauncherPaths::from_root(paths.root.clone())?;
        let saved = load_or_init_state(&reopened)?;
        assert_eq!(saved.profiles[0].id, p.id);
        assert_eq!(saved.profiles[0].last_played, p.last_played);
        assert_eq!(reopened.profile_dir(&p.id)?, home);
        assert_eq!(fs::read(home.join("config/test.txt"))?, b"ok");
        Ok(())
    }

    #[test]
    fn collision_suffixes_stay_assigned_and_do_not_alias_ids() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        fs::create_dir(paths.instances_dir().join("Test (2)"))?;
        paths.save_profile(&mut state, profile("first", "Test"), false)?;
        paths.save_profile(&mut state, profile("second", "test"), false)?;
        let second = paths.instances_dir().join("test (3)");
        assert_eq!(paths.profile_dir("second")?, second);
        assert!(paths.profile_dir("Test").is_err());
        assert!(paths.profile_dir("TEST").is_err());
        paths.save_profile(&mut state, profile("first", "Other"), false)?;
        paths.save_profile(&mut state, profile("second", "test"), false)?;
        assert_eq!(paths.profile_dir("second")?, second);
        assert!(paths.instances_dir().join("Test (2)").is_dir());
        assert!(paths
            .save_profile(&mut state, profile("Other", "unrelated"), false)
            .is_err());
        Ok(())
    }

    #[test]
    fn registration_preserves_horizon_saves_and_copy_uses_its_own_folder() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        let mut p = profile("uuid-1", "Rust: Test");
        p.horizon = true;
        let original = paths.ensure_profile_layout(&p.id)?;
        let save = "instances/horizon/saves/Home";
        fs::create_dir_all(original.join(save))?;
        fs::write(original.join(save).join("level.dat"), "hello")?;
        paths.save_profile(&mut state, p, true)?;
        let copy = library::duplicate(&paths, &state.profiles[0])?;
        let id = copy.id.clone();
        paths.save_profile(&mut state, copy, true)?;
        assert_eq!(
            paths.profile_dir(&id)?,
            paths.instances_dir().join("Rust_ Test (copy)")
        );
        for id in ["uuid-1", id.as_str()] {
            assert_eq!(
                fs::read(paths.saves_dir(id)?.join("Home/level.dat"))?,
                b"hello"
            );
        }
        Ok(())
    }

    #[test]
    fn case_only_rename_and_failed_creation() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        paths.save_profile(&mut state, profile("one", "My World"), false)?;
        paths.save_profile(&mut state, profile("one", "MY WORLD"), false)?;
        assert!(fs::read_dir(paths.instances_dir())?.any(|e| e.unwrap().file_name() == "MY WORLD"));
        fs::remove_file(paths.state_file())?;
        fs::create_dir(paths.state_file())?;
        assert!(paths
            .save_profile(&mut state, profile("two", "Failed"), false)
            .is_err());
        assert!(!paths.instances_dir().join("two").exists());
        assert!(!paths.instances_dir().join("Failed").exists());
        assert_eq!(state.profiles.len(), 1);
        Ok(())
    }

    #[test]
    fn failed_state_write_undoes_the_move() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        paths.save_profile(&mut state, profile("one", "Original"), false)?;
        let original = paths.profile_dir("one")?;
        fs::write(original.join("keep"), "ok")?;
        fs::remove_file(paths.state_file())?;
        fs::create_dir(paths.state_file())?;
        assert!(paths
            .save_profile(&mut state, profile("one", "Changed"), false)
            .is_err());
        assert_eq!(paths.profile_dir("one")?, original);
        assert_eq!(state.profiles[0].name, "Original");
        assert_eq!(fs::read(original.join("keep"))?, b"ok");
        assert!(!paths.journal("one").exists());
        Ok(())
    }

    #[test]
    fn interrupted_rename_recovers_using_committed_state() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        paths.save_profile(&mut state, profile("one", "Original"), false)?;
        let pending = Move {
            id: "one".into(),
            from: "Original".into(),
            to: "Changed".into(),
        };
        let journal = serde_json::to_vec(&pending)?;
        fs::write(paths.journal("one"), &journal)?;
        fs::rename(
            paths.profile_dir("one")?,
            paths.instances_dir().join("Changed"),
        )?;
        let mut state = load_or_init_state(&paths)?;
        assert!(paths.profile_dir("one")?.is_dir());
        paths.save_profile(&mut state, profile("one", "Changed"), false)?;
        fs::write(paths.journal("one"), &journal)?;
        load_or_init_state(&paths)?;
        assert!(paths.instances_dir().join("Changed").is_dir());
        assert!(!paths.journal("one").exists());
        Ok(())
    }

    #[test]
    fn portable_names_do_not_escape_instances() {
        for name in [
            "",
            "..",
            "...",
            "CON",
            "com1.txt",
            "Lpt9",
            "NUL. ",
            "../other",
            r#"A\B/|:*?"<>"#,
            "雪".repeat(200).as_str(),
        ] {
            let clean = folder_name(name);
            assert!(valid_folder(&clean));
            assert_ne!(clean, name);
            assert!(!clean.contains(['<', '>', '|', '*', '?', '"']));
        }
    }

    #[cfg(unix)]
    #[test]
    fn linked_profile_is_never_migrated() -> Result<()> {
        let (_tmp, paths, mut state) = fixture()?;
        let outside = tempfile::tempdir()?;
        std::os::unix::fs::symlink(outside.path(), paths.profile_dir("one")?)?;
        state.profiles.push(profile("one", "Moved"));
        save_state(&paths, &state)?;
        let migrated = load_or_init_state(&paths)?;
        assert!(migrated.profiles[0].folder.is_none());
        assert!(paths.profile_dir("one")?.is_symlink());
        assert!(!paths.instances_dir().join("Moved").exists());
        Ok(())
    }

    #[test]
    fn delete_resolution_ignores_recovery_block_but_validates_folder() -> Result<()> {
        let (_root, paths, mut state) = fixture()?;
        let saved = profile("delete-me", "Delete Me");
        paths.save_profile(&mut state, saved.clone(), false)?;
        // A profile locked pending recovery must still resolve a deletable
        // folder, or a stuck journal would make it impossible to remove.
        paths.folders.write().unwrap().blocked.insert("delete-me".to_string());
        assert!(paths.profile_dir("delete-me").is_err());
        let dir = paths.profile_dir_for_delete(&saved).expect("blocked profile still resolves");
        assert_eq!(dir.parent(), Some(paths.instances_dir().as_path()));
        // A stored name that could escape the instances dir never resolves.
        let evil = Profile { id: "other".into(), folder: Some("../outside".to_string()), ..Profile::default() };
        assert!(paths.profile_dir_for_delete(&evil).is_none());
        Ok(())
    }
}
