use std::io::Read;
use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use base64::Engine;

use crate::models::{FileNode, ScreenshotItem};
use crate::paths::LauncherPaths;

const EDITABLE_EXTENSIONS: &[&str] = &[
    "toml", "json", "json5", "properties", "txt", "cfg", "conf", "yml", "yaml", "ini", "mcmeta",
];

fn is_report_path(relative: &Path) -> bool {
    relative.iter().next()
        .and_then(|part| part.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("crash-reports"))
}

pub fn list_profile_directory(
    paths: &LauncherPaths,
    profile_id: &str,
    relative_dir: &str,
) -> Result<Vec<FileNode>> {
    // A listing does not create the layout it is listing: a profile that has never
    // been used has nothing to show, and eight new directories are not an answer.
    // Only a missing folder is an empty listing; anything else is a real error.
    let profile_dir = paths.profile_dir(profile_id)?;
    match std::fs::symlink_metadata(&profile_dir) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    }
    let profile_root = profile_dir.canonicalize()?;
    let target_dir = paths.resolve_inside_profile(profile_id, relative_dir)?;
    if !target_dir.exists() {
        return Ok(Vec::new());
    }

    let mut nodes = Vec::new();
    for entry in std::fs::read_dir(&target_dir)?.flatten() {
        let meta = entry.metadata()?;
        let full = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = full
            .strip_prefix(&profile_root)
            .unwrap_or(&full)
            .to_string_lossy()
            .replace('\\', "/");

        let ext = full
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        let modified_at = meta
            .modified()
            .ok()
            .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
            .unwrap_or_default();

        let rel_is_report_folder = is_report_path(Path::new(&rel));
        let report = rel_is_report_folder && ext == "txt";
        nodes.push(FileNode {
            name,
            relative_path: rel,
            is_dir: meta.is_dir(),
            size_bytes: if meta.is_dir() { 0 } else { meta.len() },
            modified_at,
            editable_config: !rel_is_report_folder && !meta.is_dir() && EDITABLE_EXTENSIONS.contains(&ext.as_str()),
            readable_log: !meta.is_dir() && (report || ext == "log"),
            is_archive: !meta.is_dir() && ext == "zip",
        });
    }

    nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(nodes)
}

pub fn create_profile_subfolder(
    paths: &LauncherPaths,
    profile_id: &str,
    relative_dir: &str,
) -> Result<()> {
    let target = paths.resolve_inside_profile(profile_id, relative_dir)?;
    std::fs::create_dir_all(target)?;
    Ok(())
}

pub fn write_uploaded_bytes_into_profile(
    paths: &LauncherPaths,
    profile_id: &str,
    target_relative_dir: &str,
    file_name: &str,
    bytes: &[u8],
) -> Result<()> {
    let safe_name = Path::new(file_name)
        .file_name()
        .context("Invalid file name")?;
    let dest_dir = paths.resolve_inside_profile(profile_id, target_relative_dir)?;
    std::fs::create_dir_all(&dest_dir)?;
    std::fs::write(dest_dir.join(safe_name), bytes)?;
    Ok(())
}

/// Extracts a `.zip` archive directly inside the profile's File Explorer,
/// guarding against Zip-Slip path traversal.
pub fn extract_archive_inside_profile(
    paths: &LauncherPaths,
    profile_id: &str,
    archive_relative_path: &str,
    destination_relative_dir: Option<&str>,
) -> Result<usize> {
    let archive_path = paths.resolve_inside_profile(profile_id, archive_relative_path)?;
    let default_dest = archive_path
        .file_stem()
        .map(|s| {
            let parent = Path::new(archive_relative_path)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            if parent.is_empty() {
                s.to_string_lossy().to_string()
            } else {
                format!("{parent}/{}", s.to_string_lossy())
            }
        })
        .unwrap_or_else(|| "extracted".to_string());

    // `resolve_inside_profile` accepts a destination that starts with a separator
    // and strips it; the per-entry join below has to strip the same one, or the
    // destination resolves and every entry under it is refused.
    let dest_rel = destination_relative_dir
        .unwrap_or(&default_dest)
        .trim_start_matches(['/', '\\']);
    let dest_root = paths.resolve_inside_profile(profile_id, dest_rel)?;
    std::fs::create_dir_all(&dest_root)?;

    let file = std::fs::File::open(&archive_path)?;
    let mut zip = zip::ZipArchive::new(file)?;
    anyhow::ensure!(zip.len() <= crate::library::MAX_PACK_ENTRIES, "Too many archive entries");
    // Files and folders this extraction created, so a refusal halfway through can
    // put the destination back the way it found it instead of leaving a partial
    // install that the next attempt trips over.
    let mut written: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();

    let outcome = (|| -> Result<usize> {
        let mut extracted_count = 0usize;
        // Without a budget a zip bomb extracts until the disk fills up.
        let mut expanded: u64 = 0;

        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let Some(enclosed) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
                continue;
            };
            // Joining the destination is not enough: an entry that runs through a link
            // already sitting in the destination would be written wherever that link
            // points. Resolving each entry re-checks containment after the join.
            let out_path = match paths.resolve_inside_profile_path(profile_id, &Path::new(dest_rel).join(&enclosed)) {
                Ok(path) => path,
                Err(error) => anyhow::bail!(
                    "Archive entry {} would leave the profile: {error}",
                    enclosed.display()
                ),
            };
            if entry.is_dir() {
                if !out_path.exists() {
                    created_dirs.push(out_path.clone());
                }
                std::fs::create_dir_all(&out_path)?;
            } else {
                if let Some(p) = out_path.parent() {
                    if !p.exists() {
                        created_dirs.push(p.to_path_buf());
                    }
                    std::fs::create_dir_all(p)?;
                }
                let size = entry.size();
                expanded = expanded.saturating_add(size);
                anyhow::ensure!(expanded <= crate::library::MAX_EXPANDED_BYTES, "Archive expands beyond 8 GiB");
                // `File::create` truncates whatever is already there, and what is
                // there can be a link: a symlink writes to its target, and a hard
                // link truncates a file whose other name is outside the profile.
                // Dropping the entry first and then refusing to reuse an existing
                // path keeps both from being written through.
                match std::fs::symlink_metadata(&out_path) {
                    Ok(metadata) if metadata.is_dir() => anyhow::bail!(
                        "Archive entry {} would replace a folder",
                        enclosed.display()
                    ),
                    Ok(_) => std::fs::remove_file(&out_path)?,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                let mut out = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&out_path)?;
                written.push(out_path.clone());
                anyhow::ensure!(
                    std::io::copy(&mut entry.take(size + 1), &mut out)? == size,
                    "Invalid archive entry size"
                );
                extracted_count += 1;
            }
        }
        Ok(extracted_count)
    })();

    match outcome {
        Ok(count) => Ok(count),
        Err(error) => {
            for file in written.iter().rev() {
                let _ = std::fs::remove_file(file);
            }
            for dir in created_dirs.iter().rev() {
                let _ = std::fs::remove_dir(dir);
            }
            Err(error)
        }
    }
}

pub fn rename_or_move_profile_entry(
    paths: &LauncherPaths,
    profile_id: &str,
    from_rel: &str,
    to_rel: &str,
) -> Result<()> {
    // Renaming moves the entry, not whatever a link inside the profile points at.
    let src = paths.resolve_entry_inside_profile(profile_id, from_rel)?;
    let dst = paths.resolve_entry_inside_profile(profile_id, to_rel)?;
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::rename(src, dst)?;
    Ok(())
}

pub fn delete_profile_entry(
    paths: &LauncherPaths,
    profile_id: &str,
    relative_path: &str,
) -> Result<()> {
    // Deleting removes the entry, not the target of a link inside the profile.
    let target = paths.resolve_entry_inside_profile(profile_id, relative_path)?;
    // Both paths are lexical here, so this comparison needs no filesystem and cannot
    // be skipped when the profile has not been created yet.
    anyhow::ensure!(
        target != paths.profile_dir(profile_id)?,
        "Cannot delete profile root via file explorer"
    );

    // `remove_dir_all` on a link to a directory fails, and `is_dir` follows the link,
    // so ask the entry what it is before choosing how to remove it.
    match target.symlink_metadata() {
        Ok(meta) if meta.file_type().is_symlink() || meta.is_file() => std::fs::remove_file(target)?,
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(target)?,
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

/// Built-in Lightweight Config & Log Reader: reads text config/log files inside a profile.
pub fn read_profile_text_file(
    paths: &LauncherPaths,
    profile_id: &str,
    relative_path: &str,
) -> Result<String> {
    let target = paths.resolve_inside_profile(profile_id, relative_path)?;
    let root = paths.real_profile_dir(profile_id)?;
    anyhow::ensure!(target.canonicalize()? == target && target.starts_with(root), "Linked file unavailable");
    let meta = std::fs::metadata(&target)?;
    anyhow::ensure!(
        meta.len() <= 4 * 1024 * 1024,
        "File is larger than 4 MB viewer limit"
    );
    let is_log = target
        .extension()
        .map(|e| e.eq_ignore_ascii_case("log"))
        .unwrap_or(false);
    if is_log {
        let raw = std::fs::read(target)?;
        Ok(String::from_utf8_lossy(&raw).into_owned())
    } else {
        Ok(std::fs::read_to_string(target)?)
    }
}

pub fn write_profile_text_file(
    paths: &LauncherPaths,
    profile_id: &str,
    relative_path: &str,
    content: &str,
) -> Result<()> {
    let target = paths.resolve_inside_profile(profile_id, relative_path)?;
    let ext = target
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let root = paths.instances_dir().canonicalize()?.join(profile_id);
    let parent = target.parent().context("Missing parent")?;
    let relative = parent.strip_prefix(&root).context("Linked file unavailable")?;
    anyhow::ensure!(root.canonicalize()? == root, "Linked profile unavailable");
    anyhow::ensure!(EDITABLE_EXTENSIONS.contains(&ext.as_str()) && !is_report_path(relative), "File is read-only");
    anyhow::ensure!(content.len() <= 4 * 1024 * 1024, "File exceeds the editor size limit");
    let mut dir = root.clone();
    for part in relative.components() {
        dir.push(part);
        match std::fs::create_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            result => result?,
        }
        anyhow::ensure!(dir.canonicalize()? == dir && dir.is_dir(), "Linked directory unavailable");
    }
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    match target.symlink_metadata() {
        Ok(meta) => {
            anyhow::ensure!(meta.is_file() && target.canonicalize()? == target, "Linked file unavailable");
            tmp.as_file().set_permissions(meta.permissions())?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    tmp.write_all(content.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(target)?;
    Ok(())
}

pub fn list_profile_worlds(paths: &LauncherPaths, profile_id: &str) -> Result<Vec<String>> {
    let saves = paths.saves_dir(profile_id)?;
    if !saves.exists() || saves.is_symlink() {
        return Ok(Vec::new());
    }
    let mut worlds = Vec::new();
    for entry in std::fs::read_dir(saves)?.flatten() {
        if entry.file_type()?.is_dir() && !entry.path().join("datapacks").is_symlink() {
            worlds.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    worlds.sort();
    Ok(worlds)
}

/// Reads `<profile>/screenshots/` and returns gallery items for the Screenshot Lightbox.
pub fn list_profile_screenshots(
    paths: &LauncherPaths,
    profile_id: &str,
) -> Result<Vec<ScreenshotItem>> {
    // Screenshots travel to the webview as data URLs inside one response, so a
    // big folder must not become a big payload: keep the newest shots and skip
    // the ones a thumbnail cannot justify. A few background screenshots used to
    // be enough to freeze the gallery.
    const LIMIT: usize = 120;
    const MAX_FILE: u64 = 8 * 1024 * 1024;
    const BUDGET: u64 = 64 * 1024 * 1024;
    let shots_dir = paths.resolve_inside_profile(profile_id, "screenshots")?;
    if !shots_dir.exists() {
        return Ok(Vec::new());
    }

    let mut files = Vec::new();
    for entry in std::fs::read_dir(&shots_dir)?.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() || meta.len() > MAX_FILE {
            continue;
        }
        let captured = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        files.push((path, meta, captured));
    }
    // Newest first: the gallery shows the shots the player just took even when
    // the folder holds more than the budget allows.
    files.sort_by(|a, b| b.2.cmp(&a.2));

    let mut items = Vec::new();
    let mut embedded = 0u64;
    for (path, meta, captured) in files {
        if items.len() >= LIMIT || embedded >= BUDGET {
            break;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if bytes.len() as u64 > MAX_FILE {
            continue;
        }
        let is_png = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
        let mime = if is_png { "image/png" } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("webp"))
        {
            "image/webp"
        } else {
            "image/jpeg"
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        embedded += b64.len() as u64;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        items.push(ScreenshotItem {
            relative_path: format!("screenshots/{name}"),
            file_name: name,
            size_bytes: meta.len(),
            captured_at: chrono::DateTime::<chrono::Utc>::from(captured).to_rfc3339(),
            data_url: format!("data:{mime};base64,{b64}"),
        });
    }

    Ok(items)
}

#[test]
fn mixed_case_crash_reports_are_read_only() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let paths = LauncherPaths::from_root(temp.path().to_path_buf())?;
    let folder = "Crash-Reports/archive";
    let dir = paths.ensure_profile_layout("demo")?.join(folder);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("report.txt"), "original")?;
    let entries = list_profile_directory(&paths, "demo", folder)?;
    assert_eq!(entries.len(), 1);
    assert!(entries[0].readable_log && !entries[0].editable_config);
    assert!(write_profile_text_file(&paths, "demo", &entries[0].relative_path, "edit").is_err());
    assert_eq!(std::fs::read_to_string(dir.join("report.txt"))?, "original");
    write_profile_text_file(&paths, "demo", "config/crash-reports.txt", "allowed")
}
