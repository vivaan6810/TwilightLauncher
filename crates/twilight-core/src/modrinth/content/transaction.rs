//! A flushed journal is the rollback marker. Originals stay in the staging
//! directory until the whole batch commits by removing that marker.
use super::{content_sha1, plain, vacant};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const PREFIX: &str = ".twilight-content-";
const MARKER: &str = "pending.json";

pub(super) fn stage(dir: &Path) -> Result<TempDir> {
    Ok(tempfile::Builder::new().prefix(PREFIX).tempdir_in(dir)?)
}

fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

// Only leaf names are serialized. Never trust absolute paths from a profile.
#[derive(Serialize, Deserialize)]
struct Change {
    from: String,
    to: String,
    hash: String,
    kind: Kind,
}

#[derive(Serialize, Deserialize)]
enum Kind {
    Backup,
    Install,
    Toggle,
}

/// Must stay in step with `super::Folder::archive`: this is the predicate that
/// decides whether a staged move can be rolled back. It hardcodes the two
/// extensions every folder uses today; if a folder ever takes another one, pass
/// the folder's extension in here rather than adding a third list.
fn archive(name: &str) -> bool {
    let base = name
        .strip_suffix(".disabled")
        .unwrap_or(name)
        .to_ascii_lowercase();
    plain(name) && (base.ends_with(".jar") || base.ends_with(".zip"))
}

fn slot(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|s| s.parse::<usize>().is_ok())
}

impl Change {
    fn paths(&self, stage: &Path) -> Result<(PathBuf, PathBuf)> {
        let dir = stage.parent().context("Missing content folder")?;
        let (from, to) = (&self.from, &self.to);
        match self.kind {
            Kind::Backup => {
                ensure!(archive(from) && slot(to, "old-"), "Invalid backup");
                Ok((dir.join(from), stage.join(to)))
            }
            Kind::Install => {
                ensure!(slot(from, "new-") && archive(to), "Invalid install");
                Ok((stage.join(from), dir.join(to)))
            }
            Kind::Toggle => {
                ensure!(
                    archive(from)
                        && archive(to)
                        && (from == &format!("{to}.disabled") || to == &format!("{from}.disabled")),
                    "Invalid toggle"
                );
                Ok((dir.join(from), dir.join(to)))
            }
        }
    }

    fn undo(&self, stage: &Path) -> Result<()> {
        let (from, to) = self.paths(stage)?;
        if from.try_exists()? {
            // An uninstalled candidate can coexist with the original archive,
            // but never discard an unrelated file occupying its staging slot.
            ensure!(
                !to.try_exists()?
                    || (matches!(self.kind, Kind::Install)
                        && from.symlink_metadata()?.is_file()
                        && content_sha1(&from)? == self.hash),
                "Cannot restore {} because {} is occupied",
                to.display(),
                from.display()
            );
            return Ok(());
        }
        ensure!(
            to.symlink_metadata()?.is_file() && content_sha1(&to)? == self.hash,
            "Changed file {}",
            to.display()
        );
        vacant(&from)?;
        fs::rename(to, from)?;
        Ok(())
    }
}

fn rollback(stage: &Path, changes: &[Change]) -> Result<()> {
    let mut errors = Vec::new();
    for change in changes.iter().rev() {
        if let Err(e) = change.undo(stage) {
            errors.push(format!("{} -> {}: {e}", change.to, change.from));
        }
    }
    ensure!(
        errors.is_empty(),
        "Recovery pending in {} for {}: {}",
        stage.display(),
        stage
            .parent()
            .map_or_else(|| stage.display().to_string(), |parent| parent.display().to_string()),
        errors.join(", ")
    );
    finish(stage)
}

fn finish(stage: &Path) -> Result<()> {
    sync_dir(stage)?;
    sync_dir(stage.parent().context("Missing content folder")?)?;
    fs::remove_file(stage.join(MARKER))?;
    // No fallible operation may trigger rollback after unlinking the journal.
    let _ = sync_dir(stage);
    Ok(())
}

fn prepare(stage: &TempDir, moves: &[(PathBuf, PathBuf)]) -> Result<Vec<Change>> {
    let leaf = |p: &Path| {
        p.file_name()
            .and_then(|s| s.to_str())
            .map(str::to_owned)
            .context("Invalid filename")
    };
    let mut changes = Vec::new();
    for (from, to) in moves {
        ensure!(
            from.symlink_metadata()?.is_file(),
            "Missing archive {}",
            from.display()
        );
        let kind = if from.starts_with(stage.path()) {
            fs::OpenOptions::new().write(true).open(from)?.sync_all()?;
            Kind::Install
        } else if to.starts_with(stage.path()) {
            Kind::Backup
        } else {
            Kind::Toggle
        };
        let change = Change {
            from: leaf(from)?,
            to: leaf(to)?,
            hash: content_sha1(from)?,
            kind,
        };
        ensure!(
            change.paths(stage.path())? == (from.clone(), to.clone()),
            "Invalid archive move"
        );
        changes.push(change);
    }
    let mut journal = tempfile::NamedTempFile::new_in(stage.path())?;
    serde_json::to_writer(&mut journal, &changes)?;
    ensure!(
        journal.as_file().metadata()?.len() <= 16 * 1024 * 1024,
        "Batch too large for recovery"
    );
    journal.as_file().sync_all()?;
    journal.persist_noclobber(stage.path().join(MARKER))?;
    sync_dir(stage.path())?;
    sync_dir(stage.path().parent().context("Missing content folder")?)?;
    Ok(changes)
}

pub(super) fn commit(stage: TempDir, moves: Vec<(PathBuf, PathBuf)>) -> Result<()> {
    apply(stage, moves, false)
}

// Leave the journal live for the duration of a diagnostic launch.
pub(super) fn temporary(stage: TempDir, moves: Vec<(PathBuf, PathBuf)>) -> Result<()> {
    apply(stage, moves, true)
}

fn apply(stage: TempDir, moves: Vec<(PathBuf, PathBuf)>, temporary: bool) -> Result<()> {
    let changes = prepare(&stage, &moves)?;
    // A panic or failed rollback must not drop the only remaining originals.
    let path = stage.keep();
    let result = (|| -> Result<()> {
        for (src, dst) in &moves {
            vacant(dst)?;
            fs::rename(src, dst)?;
            sync_dir(&path)?;
            sync_dir(path.parent().context("Missing content folder")?)?;
        }
        if temporary { Ok(()) } else { finish(&path) }
    })();
    if temporary && result.is_ok() {
        return Ok(());
    }
    if let Err(error) = &result {
        rollback(&path, &changes)
            .with_context(|| format!("{error}. Failed to recover batch in {}", path.display()))
            .map_err(|e| anyhow::anyhow!("{e:#}"))?;
    }
    // Cleanup is separate from the transaction. All selected files have
    // either been restored or committed before any backup is discarded.
    let _ = fs::remove_dir_all(path);
    result
}

pub(super) fn recover(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) || !entry.file_type()?.is_dir()
        {
            continue;
        }
        let stage = entry.path();
        let marker = stage.join(MARKER);
        if !marker.try_exists()? {
            continue;
        }
        let meta = marker.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 16 * 1024 * 1024,
            "Invalid recovery journal {}",
            marker.display()
        );
        let changes: Vec<Change> = serde_json::from_reader(fs::File::open(&marker)?)?;
        for change in &changes {
            change.paths(&stage)?;
        }
        rollback(&stage, &changes)?;
        // Only remove known, verified staged candidates after recovery.
        for change in changes {
            if matches!(change.kind, Kind::Install) {
                let file = stage.join(change.from);
                if file.symlink_metadata().is_ok_and(|m| m.is_file())
                    && content_sha1(&file).ok() == Some(change.hash)
                {
                    let _ = fs::remove_file(file);
                }
            }
        }
        let _ = fs::remove_dir(stage);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_batch_rolls_back_prior_moves() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = stage(dir.path())?;
        let original = dir.path().join("one.jar");
        let occupied = dir.path().join("other.jar");
        let candidate = stage.path().join("new-1");
        fs::write(&original, "original")?;
        fs::write(&occupied, "unrelated")?;
        fs::write(&candidate, "download")?;
        let backup = stage.path().join("old-0");
        assert!(commit(
            stage,
            vec![(original.clone(), backup), (candidate, occupied.clone())]
        )
        .is_err());
        assert_eq!(fs::read_to_string(original)?, "original");
        assert_eq!(fs::read_to_string(occupied)?, "unrelated");
        Ok(())
    }

    #[test]
    fn interrupted_removal_restores_all_originals_on_reopening() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = stage(dir.path())?;
        let mut moves = Vec::new();
        for i in 0..3 {
            let file = dir.path().join(format!("{i}.jar"));
            fs::write(&file, format!("{i}"))?;
            moves.push((file, stage.path().join(format!("old-{i}"))));
        }
        prepare(&stage, &moves)?;
        let _ = stage.keep();
        for (src, dst) in &moves[..2] {
            fs::rename(src, dst)?
        }
        recover(dir.path())?;
        for (i, (file, _)) in moves.iter().enumerate() {
            assert_eq!(fs::read_to_string(file)?, i.to_string());
        }
        Ok(())
    }

    #[test]
    fn interrupted_replacement_restores_old_and_removes_new_dependency() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = stage(dir.path())?;
        let original = dir.path().join("one.jar.disabled");
        let dependency = dir.path().join("api.jar");
        let moves = vec![
            (original.clone(), stage.path().join("old-0")),
            (stage.path().join("new-0"), original.clone()),
            (stage.path().join("new-1"), dependency.clone()),
        ];
        for (i, (src, _)) in moves.iter().enumerate() {
            fs::write(src, format!("{i}"))?;
        }
        prepare(&stage, &moves)?;
        let _ = stage.keep();
        for (src, dst) in moves {
            fs::rename(src, dst)?
        }
        recover(dir.path())?;
        recover(dir.path())?;
        assert_eq!(fs::read_to_string(original)?, "0");
        assert!(!dependency.exists());
        Ok(())
    }

    #[test]
    fn occupied_staging_slot_never_hides_a_failed_reverse_move() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = stage(dir.path())?;
        let candidate = stage.path().join("new-0");
        let installed = dir.path().join("api.jar");
        fs::write(&candidate, "dependency")?;
        prepare(&stage, &[(candidate.clone(), installed.clone())])?;
        let pending = stage.keep();
        fs::rename(&candidate, &installed)?;
        fs::write(&candidate, "unrelated")?;
        assert!(recover(dir.path())
            .unwrap_err()
            .to_string()
            .contains("api.jar"));
        assert!(pending.join(MARKER).exists());
        assert_eq!(fs::read_to_string(&candidate)?, "unrelated");
        fs::remove_file(candidate)?;
        recover(dir.path())?;
        assert!(!installed.exists());
        Ok(())
    }

    #[test]
    fn blocked_dependency_rollback_preserves_journal_and_continues() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let stage = stage(dir.path())?;
        let moves = vec![
            (stage.path().join("new-0"), dir.path().join("one.jar")),
            (stage.path().join("new-1"), dir.path().join("two.jar")),
        ];
        for (src, _) in &moves {
            fs::write(src, "candidate")?;
        }
        prepare(&stage, &moves)?;
        let pending = stage.keep();
        for (src, dst) in &moves {
            fs::rename(src, dst)?
        }
        fs::write(&moves[1].1, "changed")?;
        let error = recover(dir.path()).unwrap_err().to_string();
        assert!(error.contains("two.jar") && error.contains("new-1"));
        assert!(pending.join(MARKER).is_file());
        assert!(!moves[0].1.exists());
        assert_eq!(fs::read_to_string(&moves[1].1)?, "changed");
        fs::write(&moves[1].1, "candidate")?;
        recover(dir.path())?;
        assert!(!moves[1].1.exists());
        assert!(!pending.exists());
        Ok(())
    }
}
