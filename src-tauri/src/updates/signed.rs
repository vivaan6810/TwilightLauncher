// Only a signed NSIS install is eligible for unattended Windows updates.
use super::*;
use tauri::Manager;

const KEY: Option<&str> = option_env!("TWILIGHT_UPDATE_PUBLIC_KEY");

pub(super) fn configured() -> bool {
    KEY.and_then(|s| hex::decode(s.trim()).ok()).is_some_and(|bytes| bytes.len() == 32)
}

#[cfg(windows)]
pub(super) fn unmetered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    NetworkInformation::GetInternetConnectionProfile().and_then(|profile| profile.GetConnectionCost())
        .is_ok_and(|cost| cost.NetworkCostType().ok() == Some(NetworkCostType::Unrestricted)
            && cost.Roaming().ok() == Some(false) && cost.OverDataLimit().ok() == Some(false))
}

#[cfg(not(windows))]
pub(super) fn unmetered() -> bool { false }

fn verify(key: &[u8], version: &str, name: &str, hash: &str, signature: &[u8]) -> Result<(), String> {
    use ring::signature::{UnparsedPublicKey, ED25519};
    let message = format!("TwilightLauncher\n{version}\n{name}\n{hash}\n");
    UnparsedPublicKey::new(&ED25519, key).verify(message.as_bytes(), signature)
        .map_err(|_| "Invalid installer signature. Nothing was installed.".into())
}

struct Installer {
    path: tempfile::TempPath,
    version: String,
    hash: String,
    size: u64,
}

#[derive(Default)]
pub(crate) struct Pending(std::sync::Mutex<Option<Installer>>);

pub(super) async fn stage(
    ctx: &AppContext, found: &Found, progress: &tauri::ipc::Channel<Progress>, pending: &Pending,
) -> Result<&'static str, String> {
    let key = hex::decode(KEY.unwrap_or_default().trim()).map_err(err)?;
    let asset = &found.asset;
    let version = found.version.to_string();
    let name = &asset.name;
    let url = format!("{RELEASE_DOWNLOADS}v{version}/{name}");
    let hash = digest(asset).ok_or("Missing checksum.")?;
    if !configured() || !found.signed || url != asset.browser_download_url ||
        !name.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c)) {
        return Err("Signed updates unavailable. Download the installer from GitHub.".into());
    }
    let _ = progress.send(Progress::stage("signature", 0, asset.size));
    let mut response = release_response(&ctx.http, &format!("{url}.sig"), Duration::from_secs(15)).await?;
    let mut signature = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(err)? {
        if signature.len() + chunk.len() > 64 { return Err("Invalid signature length.".into()); }
        signature.extend_from_slice(&chunk);
    }
    verify(&key, &version, name, hash, &signature)?;
    let mut file = tempfile::Builder::new().prefix("twilight-update-").suffix(".exe").tempfile().map_err(err)?;
    download(&ctx.http, &url, asset.size, hash, &mut file, |event| { let _ = progress.send(event); }).await?;
    file.as_file().sync_all().map_err(err)?;
    *pending.0.lock().map_err(err)? = Some(Installer {
        path: file.into_temp_path(), hash: hash.to_string(), size: asset.size, version,
    });
    Ok("ready")
}

/// How long a freshly written copy is left alone. `xdg-open` returns while the
/// package manager is still waiting for the player to confirm the install, so a
/// copy deleted at the next start could vanish under an open installer.
const RETAIN: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Remember a copy that cannot be deleted yet.
pub(super) fn record_cleanup(root: &Path, path: &Path) -> std::io::Result<()> {
    let record = root.join("updates").join("cleanup");
    if let Some(dir) = record.parent() { std::fs::create_dir_all(dir)?; }
    let line = format!("{}\n", path.display());
    std::fs::OpenOptions::new().create(true).append(true).open(&record)
        .and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()))
}

/// Delete what a previous run had to keep, once it let go. Earlier releases named
/// this record `signed-cleanup`; it is drained too, so an installer they left
/// behind is not stranded.
pub(crate) fn sweep_kept(root: &Path) {
    let dir = root.join("updates");
    for record in [dir.join("cleanup"), dir.join("signed-cleanup")] {
        let Ok(text) = std::fs::read_to_string(&record) else { continue };
        let mut remaining = String::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if !discard(root, Path::new(line)) {
                remaining.push_str(line);
                remaining.push('\n');
            }
        }
        let _ = if remaining.is_empty() { std::fs::remove_file(&record) }
            else { std::fs::write(&record, remaining) };
    }
}

/// True once the path is gone.
///
/// A regular file written in the last hour is kept: the package manager may still
/// be showing its confirmation dialog. Symlinks are unlinked rather than followed,
/// so a record can never delete the contents of a directory it merely points at.
fn discard(root: &Path, path: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else { return true };
    let installing = !metadata.is_dir()
        && !metadata.file_type().is_symlink()
        && metadata.modified().ok().and_then(|written| written.elapsed().ok())
            .is_some_and(|age| age < RETAIN);
    if installing { return false; }
    let gone = if metadata.is_dir() {
        // Recursive deletion is reserved for the installer's own recorded
        // wrappers (`updates/<version>/installer-*`): a record naming any
        // other directory must never be able to delete its contents, so the
        // canonical path must sit directly under this launcher's updates dir.
        let verified = path.file_name().and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("installer-"))
            && match (std::fs::canonicalize(path), std::fs::canonicalize(root.join("updates"))) {
                (Ok(canonical), Ok(updates)) => canonical.parent()
                    .and_then(|version| version.parent())
                    .is_some_and(|dir| dir == updates.as_path()),
                _ => false,
            };
        verified && std::fs::remove_dir_all(path).is_ok()
    } else { std::fs::remove_file(path).is_ok() };
    // A kept installer lived in a directory of its own; take the empty wrapper too.
    if gone {
        if let Some(parent) = path.parent() {
            if parent.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with("installer-")) {
                let _ = std::fs::remove_dir(parent);
            }
        }
    }
    gone
}

fn launch(app: &tauri::AppHandle, restart: bool) -> Result<(), String> {
    let ctx = app.state::<AppContext>();
    let pending = app.state::<Pending>();
    let mut slot = pending.0.lock().map_err(err)?;
    if slot.is_none() {
        return if restart { Err("No update is ready.".into()) } else { Ok(()) };
    }
    let _exclusive = ctx.lifecycle.try_write().map_err(|_| "Close Minecraft and finish other operations before updating.")?;
    if ctx.uninstalling.load(std::sync::atomic::Ordering::Acquire) {
        return Err("Uninstall is in progress.".into());
    }
    spawn_installer(&mut slot, &ctx.paths.root, restart).map(drop)
}

fn spawn_installer(slot: &mut Option<Installer>, root: &Path, restart: bool) -> Result<std::process::Child, String> {
    let installer = slot.as_ref().ok_or("No update is ready.")?;
    // Deny writes and deletion between re-verification and Windows opening the executable.
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let file = options.open(&installer.path).map_err(err)?;
    if !file_matches(file.try_clone().map_err(err)?, installer.size, &installer.hash).map_err(err)? {
        slot.take();
        return Err("The installer changed. Download the update again.".into());
    }
    let dir = root.join("updates").join(&installer.version);
    std::fs::create_dir_all(&dir).map_err(err)?;
    // If the same older launcher starts again, offer manual recovery instead of looping.
    let marker = dir.join("signed-attempt");
    if !marker.exists() { std::fs::File::create_new(marker).map_err(err)?; }
    // Record before the installer starts: a run that is interrupted between the two
    // would otherwise leave a copy nothing ever cleans up.
    record_cleanup(root, &installer.path).map_err(err)?;
    let mut command = Command::new(installer.path.as_os_str());
    command.args(["/S", "/UPDATE"]);
    if restart { command.arg("/R"); }
    let child = command.spawn().map_err(err)?;
    // Windows must be able to read the installer after the launcher exits.
    if let Some(installer) = slot.take() { let _ = installer.path.keep(); }
    Ok(child)
}

#[tauri::command]
pub(crate) fn restart_to_update(app: tauri::AppHandle) -> Result<(), String> {
    launch(&app, true)?;
    app.exit(0);
    Ok(())
}

pub(crate) fn on_exit(app: &tauri::AppHandle) {
    if let Err(error) = launch(app, false) { eprintln!("Update deferred: {error}"); }
}

#[test]
fn signature_binds_version_filename_and_digest() {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let signature = pair.sign(b"TwilightLauncher\n2.0.0\nsetup.exe\nabc\n");
    let check = |version, name, hash| verify(pair.public_key().as_ref(), version, name, hash, signature.as_ref());
    assert!(check("2.0.0", "setup.exe", "abc").is_ok());
    assert!(check("2.0.1", "setup.exe", "abc").is_err());
    assert!(check("2.0.0", "other.exe", "abc").is_err());
    assert!(check("2.0.0", "setup.exe", "def").is_err());
}

#[cfg(all(test, unix))]
#[test]
fn signed_handoff_rechecks_bytes_and_records_cleanup_before_start() {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::os::unix::fs::PermissionsExt;
    let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    for (restart, tamper) in [(true, false), (false, false), (true, true)] {
        let root = tempfile::tempdir().unwrap();
        let path = tempfile::NamedTempFile::new_in(root.path()).unwrap().into_temp_path();
        let script = br#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
test -f updates/2.0.0/signed-attempt
grep -Fxq -- "$0" updates/cleanup
printf '%s\n' "$@" > args
"#;
        let hash = hex::encode(Sha256::digest(script));
        let signature = key.sign(format!("TwilightLauncher\n2.0.0\nsetup.exe\n{hash}\n").as_bytes());
        verify(key.public_key().as_ref(), "2.0.0", "setup.exe", &hash, signature.as_ref()).unwrap();
        let mut payload = script.to_vec();
        if tamper { payload[0] ^= 1; }
        std::fs::write(&path, payload).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut slot = Some(Installer { path, hash, version: "2.0.0".into(), size: script.len() as u64 });
        let result = spawn_installer(&mut slot, root.path(), restart);
        assert!(slot.is_none());
        if tamper {
            assert!(result.unwrap_err().contains("installer changed"));
            assert!(!root.path().join("updates").exists());
        } else {
            assert!(result.unwrap().wait().unwrap().success());
            let args = std::fs::read_to_string(root.path().join("args")).unwrap();
            assert_eq!(args, if restart { "/S\n/UPDATE\n/R\n" } else { "/S\n/UPDATE\n" });
        }
    }
}
