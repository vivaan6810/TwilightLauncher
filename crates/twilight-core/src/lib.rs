pub use anyhow;
pub mod activity;
pub mod announcements;
pub mod auth;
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

/// Compatibility entry point for callers that expect a recovery backup path.
/// Unreadable indexes now return an error without replacing the file, so a
/// successful load never creates a recovery backup.
pub fn load_or_init_state_reporting(
    paths: &LauncherPaths,
) -> Result<(LauncherStateSnapshot, Option<std::path::PathBuf>)> {
    load_or_init_state(paths).map(|state| (state, None))
}

pub fn load_or_init_state(paths: &LauncherPaths) -> Result<LauncherStateSnapshot> {
    // Old launchers overwrite state.json on a schema mismatch. Move it once under
    // the launcher lock, without leaving a duplicate of file-backed credentials.
    let current = paths.state_file();
    let legacy = paths.root.join("state.json");
    for source in [&current, &legacy] {
        match source.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).context("Cannot inspect the launcher index"),
            Ok(meta) => anyhow::ensure!(meta.is_file(), "Expected a regular launcher index file"),
        }
        let bytes = std::fs::read(source).context("Cannot open the launcher index")?;
        let mut state: LauncherStateSnapshot = serde_json::from_slice(&bytes).map_err(|e| {
            anyhow::anyhow!(
                "Cannot read {} at line {}, column {}.",
                source.display(),
                e.line(),
                e.column()
            )
        })?;
        if source == &legacy {
            std::fs::rename(source, &current).context("Cannot migrate the launcher index")?;
        }
        paths.initialize_folders(&mut state)?;
        return Ok(state);
    }
    anyhow::ensure!(
        std::fs::read_dir(paths.instances_dir())?.next().is_none(),
        "Existing instances found without a launcher index. Restore state-v2.json or the original state.json before restarting."
    );
    let initial = LauncherStateSnapshot {
        settings: LauncherSettings::default(),
        profiles: Vec::new(),
        accounts: Vec::new(),
        wardrobe: Vec::new(),
    };
    save_state(paths, &initial)?;
    Ok(initial)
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

async fn fetch_json<T: serde::de::DeserializeOwned>(client: &reqwest::Client, url: &str) -> Result<T> {
    Ok(client.get(url).send().await?.error_for_status()?.json().await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ModLoaderKind, SkinVariant, WardrobeAssetKind, WindowLaunchAction};

    fn test_paths() -> (tempfile::TempDir, LauncherPaths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(dir.path().to_owned()).unwrap();
        (dir, paths)
    }

    #[test]
    fn gallery_uses_the_file_type_and_skips_oversized_images() -> Result<()> {
        let (_dir, paths) = test_paths();
        let shots = paths.ensure_profile_layout("player")?.join("screenshots");
        std::fs::write(shots.join("image.WeBp"), b"abc")?;
        std::fs::File::create(shots.join("huge.png"))?.set_len(9 * 1024 * 1024)?;
        let gallery = files::list_profile_screenshots(&paths, "player")?;
        assert_eq!(gallery.len(), 1);
        assert_eq!(gallery[0].data_url, "data:image/webp;base64,YWJj");
        Ok(())
    }

    #[test]
    fn installed_java_excludes_staging_and_keeps_the_release_label() -> Result<()> {
        let (_dir, paths) = test_paths();
        for folder in ["temurin-21", ".temurin-staging"] {
            let root = paths.shared_java_dir().join(folder);
            std::fs::create_dir_all(root.join("bin"))?;
            std::fs::write(root.join("bin").join(java_manager::java_binary_name()), b"")?;
            std::fs::write(root.join(".semver"), "21.0.9+11\n")?;
        }
        let installed = java_manager::list_installed_portable_javas(&paths);
        assert_eq!(installed.len(), 1);
        assert_eq!(installed[0].version_string, "21.0.9+11");
        Ok(())
    }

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
    fn old_launcher_cannot_replace_the_migrated_library() -> Result<()> {
        let (_dir, paths) = test_paths();
        let legacy = paths.root.join("state.json");
        let saved = br#"{"settings":{},"profiles":[{"id":"one","folder":"Minecraft 26.3"},{"id":"two","folder":"Fabulously Optimized"}],"accounts":[],"wardrobe":[]}"#;
        std::fs::write(&legacy, saved)?;
        assert_eq!(load_or_init_state(&paths)?.profiles.len(), 2);
        assert!(!legacy.exists());
        assert_eq!(std::fs::read(paths.state_file())?, saved);
        std::fs::write(&legacy, br#"{"settings":{},"profiles":[{"name":"Vanilla Latest"}],"accounts":[],"wardrobe":[]}"#)?;
        assert_eq!(load_or_init_state(&paths)?.profiles.len(), 2);
        std::fs::write(paths.state_file(), b"unreadable")?;
        assert!(load_or_init_state(&paths).is_err());
        assert_eq!(std::fs::read(paths.state_file())?, b"unreadable");
        Ok(())
    }

    #[test]
    fn unreadable_legacy_index_is_not_moved_or_replaced() -> Result<()> {
        let (_dir, paths) = test_paths();
        let legacy = paths.root.join("state.json");
        for bytes in [
            b"{truncated".as_slice(),
            &[0xff, 0xfe],
            br#"{"settings":{},"profiles":"future"}"#,
        ] {
            std::fs::write(&legacy, bytes)?;
            for _ in 0..2 {
                assert!(load_or_init_state(&paths).is_err());
                assert_eq!(std::fs::read(&legacy)?, bytes);
                assert!(!paths.state_file().exists());
            }
        }
        Ok(())
    }

    #[test]
    fn missing_index_with_instances_does_not_create_blank_state() -> Result<()> {
        let (_dir, paths) = test_paths();
        std::fs::create_dir(paths.instances_dir().join("Survival"))?;
        assert!(load_or_init_state(&paths).is_err());
        assert!(!paths.state_file().exists());
        Ok(())
    }

    #[test]
    fn legacy_recovery_notice_is_still_delivered_once() -> Result<()> {
        let (_dir, paths) = test_paths();
        std::fs::write(
            state_recovery_note_path(&paths),
            br#"{"backup":"old.json","at":"then"}"#,
        )?;
        assert_eq!(take_state_recovery_note(&paths), Some("old.json".into()));
        assert!(take_state_recovery_note(&paths).is_none());
        Ok(())
    }

    #[test]
    fn keychain_tokens_never_reach_the_state_file() {
        let (_dir, paths) = test_paths();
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
        let (_dir, paths) = test_paths();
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
        let (_dir, paths) = test_paths();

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
        let (_dir, paths) = test_paths();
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
    fn pack(root: &std::path::Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(root.join("mods/pack.zip")).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        for &(name, bytes) in entries {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn interrupted_extraction_preserves_existing_files() {
        let (_dir, paths) = test_paths();
        let root = paths.ensure_profile_layout("prof-1").unwrap();
        let dest = root.join("mods/pack");
        std::fs::create_dir_all(dest.join("blocked")).unwrap();
        std::fs::write(dest.join("config.txt"), b"my settings").unwrap();
        pack(&root, &[("config.txt", b"replacement"), ("new.txt", b"new"), ("blocked", b"file")]);

        let result = files::extract_archive_inside_profile(&paths, "prof-1", "mods/pack.zip", None);
        assert!(result.unwrap_err().to_string().contains("would replace a folder"));
        assert_eq!(std::fs::read(dest.join("config.txt")).unwrap(), b"my settings");
        assert!(!dest.join("new.txt").exists());
        assert!(dest.join("blocked").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn extraction_does_not_write_through_a_link_in_the_destination() {
        use std::os::unix::fs::symlink;

        let (_dir, paths) = test_paths();
        let root = paths.ensure_profile_layout("prof-1").unwrap();

        pack(&root, &[("inner/evil.txt", b"escaped")]);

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
        let outside = paths.root_path().join("outside");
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
        use std::os::unix::fs::symlink;

        let (_dir, paths) = test_paths();
        let root = paths.ensure_profile_layout("prof-1").unwrap();

        pack(&root, &[("good/first.txt", b"first"), ("inner/evil.txt", b"escaped")]);

        let outside = paths.root_path().join("outside");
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

        let (_dir, paths) = test_paths();
        let root = paths.ensure_profile_layout("prof-1").unwrap();

        pack(&root, &[("notes.txt", b"from the archive")]);

        // A hard link has no target to canonicalize away: the same file is simply
        // reachable under a second name. Truncating it through the inside name
        // would rewrite the file outside.
        let outside = paths.root_path().join("outside.txt");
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
        let (_dir, paths) = test_paths();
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
        let (_dir, paths) = test_paths();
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
        let (_dir, paths) = test_paths();
        let root = paths.ensure_profile_layout("prof-1").unwrap();
        let outside = paths.root_path().join("outside");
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

    /// A PNG header with real dimensions, so the shape check has something to read.
    fn png_with_size(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(b"payload");
        bytes
    }

    #[test]
    fn user_uploads_must_match_a_vanilla_shape() {
        for (width, height) in [(64, 64), (64, 32), (128, 128), (256, 256)] {
            assert!(auth::ensure_png_dimensions(&png_with_size(width, height), WardrobeAssetKind::Skin).is_ok());
        }
        for (width, height) in [(22, 17), (64, 32), (128, 64), (256, 128), (512, 256)] {
            assert!(auth::ensure_png_dimensions(&png_with_size(width, height), WardrobeAssetKind::Cape).is_ok());
        }
        assert!(auth::ensure_png_dimensions(&png_with_size(100, 100), WardrobeAssetKind::Skin).is_err());
        assert!(auth::ensure_png_dimensions(&png_with_size(512, 256), WardrobeAssetKind::Skin).is_err());
        assert!(auth::ensure_png_dimensions(&png_with_size(64, 64), WardrobeAssetKind::Cape).is_err());
        assert!(auth::ensure_png_dimensions(b"not a png, just long enough to read", WardrobeAssetKind::Skin).is_err());
    }

    #[test]
    fn wardrobe_deduplicates_skins_by_sha256() {
        let (_dir, paths) = test_paths();

        let import = |name| auth::import_png_to_wardrobe(
            &paths, &png_with_size(64, 64), name, WardrobeAssetKind::Skin, SkinVariant::Slim,
        ).unwrap();
        assert_eq!(import("Knight").sha256, import("Knight Copy").sha256);
    }

    #[test]
    fn wardrobe_rejects_stale_selections_and_tracks_pending_uploads() {
        use auth::equip_wardrobe_item as equip;
        use SkinVariant::{Classic, Slim};
        use WardrobeAssetKind::{Cape, Skin};
        let (_dir, paths) = test_paths();
        let mut items = [auth::import_png_to_wardrobe(
            &paths, &png_with_size(64, 64), "Skin", Skin, Classic,
        ).unwrap()];
        let hash = items[0].sha256.clone();
        let mut a = auth::create_offline_account("Player");
        assert!(!equip(&mut a, &mut items, &hash, Skin, Slim).unwrap());
        assert_eq!(items[0].variant, Slim);
        assert!(!a.pending_skin_upload);
        a.account_type = crate::models::AccountType::Microsoft;
        assert!(equip(&mut a, &mut items, &hash, Skin, Classic).unwrap());
        assert!(equip(&mut a, &mut items, &hash, Cape, Slim).is_err());
        assert!(equip(&mut a, &mut items, "missing", Skin, Slim).is_err());
        assert_eq!(a.skin_sha256.as_ref(), Some(&hash));
        assert_eq!(a.skin_variant, Classic);
        assert!(a.pending_skin_upload);
        assert!(!equip(&mut a, &mut items, "", Skin, Classic).unwrap());
        assert!(a.skin_sha256.is_none() && !a.pending_skin_upload);
    }

    #[test]
    fn java_and_loader_version_mappings_support_mc_26_and_java_25() {
        for (mc, java) in [("20w01a", 8), ("21w12b", 17), ("24w14a", 21), ("26w04a", 25),
            ("1.20.4-pre1", 17), ("1.20.5-rc1", 21), ("1.16.5", 8)] {
            assert_eq!(java_manager::required_java_major_for_mc(mc), java, "{mc}");
        }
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

        let mut versions = ["0.20.0-beta.9", "0.30.2", "0.31.0-beta.6", "0.31.0-rc.1", "0.29.1",
            "0.31.0", "0.31.0-beta.18446744073709551616", "0.31.0-beta.10"];
        versions.sort_by(|a, b| loaders::compare_loader_versions_desc(a, b));
        assert_eq!(versions, ["0.31.0", "0.31.0-rc.1", "0.31.0-beta.18446744073709551616",
            "0.31.0-beta.10", "0.31.0-beta.6", "0.30.2", "0.29.1", "0.20.0-beta.9"]);
    }

    #[test]
    fn log_files_are_read_only_and_distinct_from_editable_configs() {
        let (_dir, paths) = test_paths();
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
pub mod launcher_import;
pub mod horizon;
