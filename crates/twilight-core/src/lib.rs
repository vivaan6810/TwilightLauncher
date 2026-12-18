pub use anyhow;
pub mod activity;
pub mod auth;
pub mod crash_doctor;
pub mod files;
mod folders;
pub mod java_manager;
pub mod launch;
pub mod linux_gaming;
pub mod loaders;
pub mod models;
pub mod modrinth;
pub mod mojang;
pub mod paths;
pub mod platform;
pub mod recent;
pub mod snapshots;
pub mod update_download;
pub mod worldmap;
pub mod yggdrasil_local;

use anyhow::{Context, Result};
use std::io::Write;
use models::{LauncherSettings, LauncherStateSnapshot};
use paths::LauncherPaths;

/// A state file that could not be read, written down so a notice about it survives
/// the process that found it.
#[derive(serde::Serialize, serde::Deserialize)]
struct StateRecoveryNote {
    backup: String,
    at: String,
}

fn state_recovery_note_path(paths: &LauncherPaths) -> std::path::PathBuf {
    paths.root_path().join("state-recovery.json")
}

/// Takes the note left by an earlier recovery, if there is one, and removes it.
///
/// Called on every start, so an install that recovered and then closed before the
/// window could ask still says what happened, once.
pub fn take_state_recovery_note(paths: &LauncherPaths) -> Option<std::path::PathBuf> {
    let path = state_recovery_note_path(paths);
    let raw = std::fs::read(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let note: StateRecoveryNote = serde_json::from_slice(&raw).ok()?;
    let backup = std::path::PathBuf::from(&note.backup);
    (!backup.as_os_str().is_empty()).then_some(backup)
}

pub fn load_or_init_state(paths: &LauncherPaths) -> Result<LauncherStateSnapshot> {
    Ok(load_or_init_state_reporting(paths)?.0)
}

/// Loads the state, and names the file it had to replace when the saved one could
/// not be read.
///
/// The replacement is not a repair: an unreadable state file means every profile,
/// account and setting is about to look gone, and the caller is the only thing
/// that can say so. The unreadable file is copied to `launcher-state-<uuid>.json`
/// beside it before the defaults are written, so nothing the user had is lost
/// even when the launch continues on defaults.
pub fn load_or_init_state_reporting(
    paths: &LauncherPaths,
) -> Result<(LauncherStateSnapshot, Option<std::path::PathBuf>)> {
    let state_path = paths.state_file();
    let mut recovered_from = None;
    if state_path.exists() {
        // A file that is not readable text is as unusable as one that is not JSON,
        // and it used to be fatal: `read_to_string` failed, `run` panicked on the
        // `expect`, and the launcher did not start at all. Both failures recover.
        let readable = std::fs::read(&state_path)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|raw| serde_json::from_str::<LauncherStateSnapshot>(&raw).ok());
        match readable {
            Some(mut parsed) => {
                paths.initialize_folders(&mut parsed)?;
                return Ok((parsed, None));
            }
            None => {
                let backup = paths
                    .root_path()
                    .join(format!("launcher-state-{}.json", uuid::Uuid::new_v4()));
                std::fs::copy(&state_path, &backup).with_context(|| {
                    format!("Backing up unreadable launcher state to {}", backup.display())
                })?;
                // The note outlives this launch: the window may never get to ask,
                // and a notice that dies with the process is not a notice.
                let note = StateRecoveryNote {
                    backup: backup.display().to_string(),
                    at: chrono::Utc::now().to_rfc3339(),
                };
                let _ = std::fs::write(
                    state_recovery_note_path(paths),
                    serde_json::to_vec_pretty(&note)?,
                );
                recovered_from = Some(backup);
            }
        }
    }

    let initial = LauncherStateSnapshot {
        settings: LauncherSettings::default(),
        profiles: Vec::new(),
        accounts: Vec::new(),
        wardrobe: Vec::new(),
    };
    save_state(paths, &initial)?;
    Ok((initial, recovered_from))
}

pub fn save_state(paths: &LauncherPaths, snapshot: &LauncherStateSnapshot) -> Result<()> {
    let state_path = paths.state_file();
    let mut pending = tempfile::NamedTempFile::new_in(paths.root_path())?;
    if snapshot.accounts.iter().any(|account| account.secrets_in_keychain) {
        // Tokens kept in the keychain stay in memory only.
        let mut stored = snapshot.clone();
        for account in stored.accounts.iter_mut().filter(|account| account.secrets_in_keychain) {
            account.access_token = None;
            account.refresh_token = None;
        }
        serde_json::to_writer_pretty(&mut pending, &stored)?;
    } else {
        serde_json::to_writer_pretty(&mut pending, snapshot)?;
    }
    pending.flush()?;
    pending.as_file().sync_all()?;
    pending.persist(state_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ModLoaderKind, SkinVariant, WardrobeAssetKind, WindowLaunchAction};

    #[test]
    fn saved_profiles_with_retired_settings_still_load() {
        let settings: LauncherSettings = serde_json::from_value(serde_json::json!({
            "shield": { "os_sandbox": true, "jar_scanner": false }
        })).unwrap();
        let profile: models::Profile = serde_json::from_value(serde_json::json!({
            "id": "existing-profile", "sandbox_override": true
        })).unwrap();

        assert_eq!(profile.id, "existing-profile");
        let saved_settings = serde_json::to_value(settings).unwrap();
        let saved_profile = serde_json::to_value(profile).unwrap();
        assert!(saved_settings.get("shield").is_none());
        assert!(saved_profile.get("sandbox_override").is_none());
    }

    #[test]
    fn unreadable_state_is_preserved_before_recovery() {
        let root = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(root.path().to_path_buf()).unwrap();
        std::fs::write(paths.state_file(), b"{truncated").unwrap();

        let mut fresh = load_or_init_state(&paths).unwrap();
        assert!(fresh.profiles.is_empty());
        let backups: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("launcher-state-"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(backups[0].path()).unwrap(), b"{truncated");

        fresh.settings.default_memory_mb = 8192;
        save_state(&paths, &fresh).unwrap();
        assert_eq!(load_or_init_state(&paths).unwrap().settings.default_memory_mb, 8192);
    }

    #[test]
    fn a_recovered_state_names_the_file_it_replaced() {
        let root = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(root.path().to_path_buf()).unwrap();
        std::fs::write(paths.state_file(), b"{truncated").unwrap();

        let (fresh, recovered) = load_or_init_state_reporting(&paths).unwrap();
        assert!(fresh.profiles.is_empty() && fresh.accounts.is_empty());
        let backup = recovered.expect("the backup file is named");
        assert!(backup.exists(), "the unreadable file is kept");
        assert_eq!(std::fs::read(&backup).unwrap(), b"{truncated");

        // An unreadable state is reported once: the file it wrote is readable now.
        let (again, recovered_again) = load_or_init_state_reporting(&paths).unwrap();
        assert!(again.profiles.is_empty());
        assert!(recovered_again.is_none());
    }

    #[test]
    fn a_recovery_note_outlives_the_process_that_wrote_it() {
        let root = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(root.path().to_path_buf()).unwrap();
        std::fs::write(paths.state_file(), b"{truncated").unwrap();

        let (_, recovered) = load_or_init_state_reporting(&paths).unwrap();
        let backup = recovered.expect("the recovery is reported");

        // A fresh process reads the state that was written and finds the note.
        let (_, second) = load_or_init_state_reporting(&paths).unwrap();
        assert!(second.is_none(), "the file it wrote is readable");
        assert_eq!(take_state_recovery_note(&paths).as_deref(), Some(backup.as_path()));
        assert!(take_state_recovery_note(&paths).is_none(), "taken once");
    }

    #[test]
    fn a_state_file_that_is_not_text_still_recovers() {
        let root = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(root.path().to_path_buf()).unwrap();
        std::fs::write(paths.state_file(), [0xff, 0xfe, 0xfd]).unwrap();

        let (state, recovered) = load_or_init_state_reporting(&paths).unwrap();
        assert!(state.profiles.is_empty());
        let backup = recovered.expect("a file that is not text is a file that could not be read");
        assert_eq!(std::fs::read(&backup).unwrap(), vec![0xff, 0xfe, 0xfd]);
    }

    #[test]
    fn keychain_tokens_never_reach_the_state_file() {
        let root = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(root.path().to_path_buf()).unwrap();
        let mut state = load_or_init_state(&paths).unwrap();
        let mut kept = auth::create_offline_account("Kept");
        kept.access_token = Some("file-token".into());
        let mut secured = auth::create_offline_account("Secured");
        secured.access_token = Some("keychain-access".into());
        secured.refresh_token = Some("keychain-refresh".into());
        secured.secrets_in_keychain = true;
        state.accounts = vec![kept, secured];
        save_state(&paths, &state).unwrap();
        let text = std::fs::read_to_string(paths.state_file()).unwrap();
        assert!(text.contains("file-token"));
        assert!(!text.contains("keychain-access") && !text.contains("keychain-refresh"));
        assert_eq!(state.accounts[1].access_token.as_deref(), Some("keychain-access"), "memory keeps them");
        let loaded = load_or_init_state(&paths).unwrap();
        assert!(loaded.accounts[1].secrets_in_keychain && loaded.accounts[1].access_token.is_none());
    }

    #[test]
    fn default_settings_match_user_spec() {
        let settings = LauncherSettings::default();
        assert_eq!(settings.window_launch_action, WindowLaunchAction::Minimize);
        assert!(!settings.auto_fullscreen);
    }

    #[test]
    fn default_profile_uses_none_loader_and_latest_loader_version() {
        let profile = models::Profile::default();
        assert_eq!(profile.loader, ModLoaderKind::None);
        assert_eq!(profile.loader_version, "latest");
        assert!(profile.auto_update_loader);
    }

    #[test]
    fn fresh_state_has_no_default_profiles_or_accounts() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let state = load_or_init_state(&paths).unwrap();
        assert!(state.profiles.is_empty());
        assert!(state.accounts.is_empty());
    }

    #[test]
    fn offline_uuid_matches_minecraft_standard() {
        // Known UUID.nameUUIDFromBytes("OfflinePlayer:Notch") == b50ad385-829d-3141-a216-7e7d7539ba7f
        let uuid = auth::compute_offline_uuid("Notch");
        assert_eq!(uuid, "b50ad385-829d-3141-a216-7e7d7539ba7f");
    }

    #[test]
    fn storage_paths_enforce_strict_vanilla_loader_and_profile_isolation() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();

        let vanilla = paths.shared_vanilla_libraries_dir();
        let fabric = paths.isolated_loader_dir(ModLoaderKind::Fabric, "1.21.4", "0.16.10");
        let forge = paths.isolated_loader_dir(ModLoaderKind::Forge, "1.20.1", "47.3.0");
        let prof = paths.ensure_profile_layout("prof-1").unwrap();

        assert!(!fabric.starts_with(&vanilla));
        assert!(!forge.starts_with(&vanilla));
        assert!(!prof.starts_with(&vanilla));

        // Verify path traversal outside profile is blocked
        assert!(paths.resolve_inside_profile("prof-1", "../../etc/passwd").is_err());
        assert!(paths.resolve_inside_profile("prof-1", "mods/sodium.jar").is_ok());
    }

    #[test]
    fn resolving_a_path_inside_a_profile_creates_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.profile_dir("prof-1").unwrap();
        std::fs::create_dir_all(&root).unwrap();

        // Every lookup used to call ensure_profile_layout first: eight mkdir calls
        // to answer a read-only question.
        let target = paths.resolve_inside_profile("prof-1", "mods/new/mod.jar").unwrap();
        assert_eq!(target, root.canonicalize().unwrap().join("mods/new/mod.jar"));
        for never_created in ["mods", "config", "resourcepacks", "shaderpacks", "saves", "screenshots", "datapacks_global", "logs"] {
            assert!(!root.join(never_created).exists(), "{never_created} was created by a lookup");
        }

        // A profile that does not exist yet is where a writer is about to work.
        let fresh = paths.resolve_inside_profile("prof-2", "mods/mod.jar").unwrap();
        assert!(fresh.ends_with("prof-2/mods/mod.jar"));
        assert!(!paths.profile_dir("prof-2").unwrap().exists());
    }

    #[cfg(unix)]
    #[test]
    fn extraction_does_not_write_through_a_link_in_the_destination() {
        use std::io::Write as _;
        use std::os::unix::fs::symlink;
        use zip::write::SimpleFileOptions;

        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.ensure_profile_layout("prof-1").unwrap();

        let archive = root.join("mods/pack.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("inner/evil.txt", SimpleFileOptions::default()).unwrap();
            zip.write_all(b"escaped").unwrap();
            zip.finish().unwrap();
        }

        // The same archive into a clean destination is a normal extraction, and a
        // destination written with a leading separator means the same folder.
        let count = files::extract_archive_inside_profile(
            &paths,
            "prof-1",
            "mods/pack.zip",
            Some("/mods/ok"),
        )
        .expect("a destination the resolver accepts extracts");
        assert_eq!(count, 1);
        assert_eq!(std::fs::read(root.join("mods/ok/inner/evil.txt")).unwrap(), b"escaped");

        // The archive itself is fine; the destination holds a link that points out.
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(root.join("mods/pack")).unwrap();
        symlink(&outside, root.join("mods/pack/inner")).unwrap();

        let extracted =
            files::extract_archive_inside_profile(&paths, "prof-1", "mods/pack.zip", Some("mods/pack"));
        let error = format!("{}", extracted.expect_err("the entry is refused, not written through the link"));
        assert!(
            error.contains("would leave the profile"),
            "the refusal names containment rather than failing for another reason: {error}"
        );
        assert!(!outside.join("evil.txt").exists(), "nothing was written outside the profile");
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_entry_takes_back_the_entries_extracted_before_it() {
        use std::io::Write as _;
        use std::os::unix::fs::symlink;
        use zip::write::SimpleFileOptions;

        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.ensure_profile_layout("prof-1").unwrap();

        let archive = root.join("mods/pack.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            // Written before the entry that is refused, so it is on disk when the
            // refusal happens.
            zip.start_file("good/first.txt", SimpleFileOptions::default()).unwrap();
            zip.write_all(b"first").unwrap();
            zip.start_file("inner/evil.txt", SimpleFileOptions::default()).unwrap();
            zip.write_all(b"escaped").unwrap();
            zip.finish().unwrap();
        }

        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(root.join("mods/pack")).unwrap();
        symlink(&outside, root.join("mods/pack/inner")).unwrap();

        assert!(files::extract_archive_inside_profile(&paths, "prof-1", "mods/pack.zip", Some("mods/pack"))
            .is_err());
        assert!(
            !root.join("mods/pack/good/first.txt").exists(),
            "a failed extraction leaves nothing behind to trip over on the retry"
        );
        assert!(!root.join("mods/pack/good").exists(), "nor the folder it made");
    }

    #[cfg(unix)]
    #[test]
    fn extraction_does_not_truncate_a_hard_link_out_of_the_profile() {
        use std::io::Write as _;
        use zip::write::SimpleFileOptions;

        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.ensure_profile_layout("prof-1").unwrap();

        let archive = root.join("mods/pack.zip");
        {
            let file = std::fs::File::create(&archive).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("notes.txt", SimpleFileOptions::default()).unwrap();
            zip.write_all(b"from the archive").unwrap();
            zip.finish().unwrap();
        }

        // A hard link has no target to canonicalize away: the same file is simply
        // reachable under a second name. Truncating it through the inside name
        // would rewrite the file outside.
        let outside = temp.path().join("outside.txt");
        std::fs::write(&outside, b"outside").unwrap();
        std::fs::create_dir_all(root.join("mods/pack")).unwrap();
        std::fs::hard_link(&outside, root.join("mods/pack/notes.txt")).unwrap();

        files::extract_archive_inside_profile(&paths, "prof-1", "mods/pack.zip", Some("mods/pack"))
            .unwrap();
        assert_eq!(std::fs::read(&outside).unwrap(), b"outside", "the outside file is untouched");
        assert_eq!(
            std::fs::read(root.join("mods/pack/notes.txt")).unwrap(),
            b"from the archive"
        );
    }

    #[cfg(unix)]
    #[test]
    fn deleting_a_link_removes_the_link_and_keeps_its_target() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.ensure_profile_layout("prof-1").unwrap();
        std::fs::write(root.join("datapacks_global/keep.txt"), b"keep").unwrap();
        symlink(root.join("datapacks_global/keep.txt"), root.join("config/link.txt")).unwrap();
        symlink(root.join("datapacks_global"), root.join("config/dirlink")).unwrap();

        // A file link: the link goes, the file it names stays.
        files::delete_profile_entry(&paths, "prof-1", "config/link.txt").unwrap();
        assert!(root.join("config/link.txt").symlink_metadata().is_err(), "the link is gone");
        assert!(root.join("datapacks_global/keep.txt").exists(), "the target stays");

        // A folder link: `is_dir` follows the link, so the old code asked to remove a
        // directory and got an error; the entry itself is what has to go.
        files::delete_profile_entry(&paths, "prof-1", "config/dirlink").unwrap();
        assert!(root.join("config/dirlink").symlink_metadata().is_err(), "the link is gone");
        assert!(root.join("datapacks_global").is_dir(), "the target folder stays");
    }

    #[cfg(unix)]
    #[test]
    fn renaming_a_link_moves_the_link_and_keeps_its_target() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.ensure_profile_layout("prof-1").unwrap();
        std::fs::write(root.join("datapacks_global/keep.txt"), b"keep").unwrap();
        symlink(root.join("datapacks_global/keep.txt"), root.join("config/link.txt")).unwrap();

        files::rename_or_move_profile_entry(&paths, "prof-1", "config/link.txt", "config/moved.txt").unwrap();
        assert!(root.join("config/link.txt").symlink_metadata().is_err());
        assert!(root.join("config/moved.txt").symlink_metadata().is_ok(), "the link moved");
        assert!(root.join("datapacks_global/keep.txt").exists(), "the target stays where it was");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_profile_cannot_lead_out_of_it() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let root = paths.ensure_profile_layout("prof-1").unwrap();
        let outside = temp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), b"secret").unwrap();
        symlink(&outside, root.join("mods").join("escape")).unwrap();

        // Lexical containment said yes to both of these, and the caller then acted
        // on a file outside the profile.
        assert!(paths.resolve_inside_profile("prof-1", "mods/escape/secret.txt").is_err());
        assert!(paths.resolve_inside_profile("prof-1", "mods/escape").is_err());

        // An existing file resolves to itself, with no trailing separator: joining an
        // empty tail used to produce `<file>/`, and every stat on that answers ENOTDIR.
        std::fs::write(root.join("options.txt"), b"fov:0.0\n").unwrap();
        let file = paths.resolve_inside_profile("prof-1", "options.txt").unwrap();
        assert_eq!(file, root.canonicalize().unwrap().join("options.txt"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "fov:0.0\n");

        // A link that stays inside the profile is still usable.
        symlink(root.join("mods"), root.join("config").join("inside")).unwrap();
        let inside = paths.resolve_inside_profile("prof-1", "config/inside/mod.jar").unwrap();
        assert_eq!(inside, root.canonicalize().unwrap().join("mods/mod.jar"));
    }

    #[test]
    fn wardrobe_deduplicates_skins_by_sha256() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();

        let fake_png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDRfake_skin_payload";
        let first = auth::import_png_to_wardrobe(
            &paths,
            fake_png,
            "Knight",
            WardrobeAssetKind::Skin,
            SkinVariant::Slim,
        )
        .unwrap();
        let second = auth::import_png_to_wardrobe(
            &paths,
            fake_png,
            "Knight Copy",
            WardrobeAssetKind::Skin,
            SkinVariant::Slim,
        )
        .unwrap();
        assert_eq!(first.sha256, second.sha256);
    }

    #[test]
    fn crash_doctor_identifies_oom_and_missing_fabric_api() {
        let oom_log = "java.lang.OutOfMemoryError: Java heap space\n--accessToken secret-session-token";
        let (oom, oom_details) = crash_doctor::analyze_crash_log_with_details(oom_log);
        assert_eq!(oom.title, "Out of Allocated RAM");
        assert_eq!(oom_details.root_cause, "java.lang.OutOfMemoryError: Java heap space");
        assert_eq!(oom_details.fix_action_code.as_deref(), Some("bump_ram_2048"));
        assert!(oom.suggested_fix.contains("allocated RAM"));
        assert!(oom_details.sanitized_log_excerpt.contains("OutOfMemoryError"));
        assert!(!oom_details.sanitized_log_excerpt.contains("secret-session-token"));
        let serialized = serde_json::to_value(&oom).unwrap();
        assert_eq!(serialized.as_object().unwrap().len(), 3);
        assert!(serialized.get("root_cause").is_none());
        assert!(serialized.get("sanitized_log_excerpt").is_none());

        // Existing downstream struct literals and legacy JSON retain the original three-field shape.
        let compatible_literal = models::CrashDiagnosis {
            title: "Legacy diagnosis".to_string(),
            summary: "Legacy summary".to_string(),
            suggested_fix: "Legacy fix".to_string(),
        };
        let legacy: models::CrashDiagnosis = serde_json::from_value(
            serde_json::to_value(compatible_literal).unwrap(),
        )
        .unwrap();
        assert_eq!(legacy.title, "Legacy diagnosis");

        let (fab, fab_details) = crash_doctor::analyze_crash_log_with_details(
            "Mod sodium requires fabric-api 0.100.0 or later (missing)",
        );
        assert_eq!(fab.title, "Missing Required Dependency: Fabric API");
        assert_eq!(fab_details.root_cause, "Unmet mod dependency: fabric-api / fabric");
        assert_eq!(fab_details.fix_action_code.as_deref(), Some("install_fabric_api"));
        assert!(fab_details.sanitized_log_excerpt.contains("fabric-api"));
        assert!(fab.suggested_fix.contains("Fabric API"));
    }

    #[test]
    fn crash_doctor_fallback_is_edition_neutral_and_keeps_diagnostics() {
        let (diagnosis, details) = crash_doctor::analyze_crash_log_with_details(
            "Rust Edition failed while initializing",
        );
        assert_eq!(diagnosis.title, "Unexpected Exit");
        assert_eq!(details.root_cause, "Unhandled exception during client execution");
        assert_eq!(details.fix_action_code, None);
        assert_eq!(details.sanitized_log_excerpt, "Rust Edition failed while initializing");
        assert!(!diagnosis.summary.to_ascii_lowercase().contains("minecraft"));
        assert!(!diagnosis.suggested_fix.to_ascii_lowercase().contains("mods"));
        assert!(!diagnosis.suggested_fix.to_ascii_lowercase().contains("minecraft"));
    }

    #[test]
    fn java_and_loader_version_mappings_support_mc_26_and_java_25() {
        assert_eq!(java_manager::required_java_major_for_mc("1.16.5"), 8);
        assert_eq!(java_manager::required_java_major_for_mc("1.20.4"), 17);
        assert_eq!(java_manager::required_java_major_for_mc("1.21.11"), 21);
        assert_eq!(java_manager::required_java_major_for_mc("26.1"), 25);
        assert_eq!(java_manager::required_java_major_for_mc("26.3"), 25);
        assert_eq!(java_manager::required_java_major_for_mc("26.4-pre-1"), 25);

        assert_eq!(loaders::neoforge_version_prefix_for_mc("1.21"), "21.0.");
        assert_eq!(loaders::neoforge_version_prefix_for_mc("1.21.4"), "21.4.");
        assert_eq!(loaders::neoforge_version_prefix_for_mc("26.3"), "26.3.0.");
        assert_eq!(loaders::neoforge_version_prefix_for_mc("26.1.2"), "26.1.2.");
        assert!(loaders::neoforge_matches_mc_version(
            "26.1.0.0-alpha.1+snapshot-1",
            "26.1-snapshot-1"
        ));
        assert!(!loaders::neoforge_matches_mc_version(
            "26.1.0.1-beta",
            "26.1-snapshot-1"
        ));

        let mut quilt = vec![
            "0.20.0-beta.9".to_string(),
            "0.30.2".to_string(),
            "0.31.0-beta.6".to_string(),
            "0.31.0-rc.1".to_string(),
            "0.29.1".to_string(),
        ];
        quilt.sort_by(|a, b| loaders::compare_loader_versions_desc(a, b));
        assert_eq!(quilt[0], "0.31.0-rc.1");
        assert_eq!(quilt[1], "0.31.0-beta.6");
        assert_eq!(quilt[2], "0.30.2");
    }

    #[test]
    fn log_files_are_read_only_and_distinct_from_editable_configs() {
        let temp = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(temp.path().to_path_buf()).unwrap();
        let prof_dir = paths.ensure_profile_layout("prof-logs").unwrap();
        std::fs::write(prof_dir.join("logs/latest.log"), b"[main/INFO]: Ready \xff\n").unwrap();
        std::fs::write(prof_dir.join("options.txt"), b"fov:0.0\n").unwrap();

        files::write_profile_text_file(&paths, "prof-logs", "config/new/nested.cfg", "created").unwrap();
        assert_eq!(std::fs::read_to_string(prof_dir.join("config/new/nested.cfg")).unwrap(), "created");
        let log_nodes = files::list_profile_directory(&paths, "prof-logs", "logs").unwrap();
        assert_eq!(log_nodes.len(), 1);
        assert!(!log_nodes[0].editable_config);
        assert!(log_nodes[0].readable_log);

        let root_nodes = files::list_profile_directory(&paths, "prof-logs", "").unwrap();
        let opts = root_nodes.iter().find(|n| n.name == "options.txt").unwrap();
        assert!(opts.editable_config);
        assert!(!opts.readable_log);

        let read_log = files::read_profile_text_file(&paths, "prof-logs", "logs/latest.log").unwrap();
        assert!(read_log.contains("[main/INFO]: Ready"));
        assert!(files::write_profile_text_file(&paths, "prof-logs", "logs/latest.log", "overwrite").is_err());

        std::fs::write(prof_dir.join("corrupt.cfg"), b"x=\xe9\n").unwrap();
        assert!(files::read_profile_text_file(&paths, "prof-logs", "corrupt.cfg").is_err());
    }
}

pub mod library;
pub mod horizon;
