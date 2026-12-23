use twilight_core::{load_or_init_state_reporting, paths::LauncherPaths};

#[test]
fn reporting_api_preserves_unreadable_state() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let paths = LauncherPaths::from_root(root.path().to_owned())?;
    let (state, backup) = load_or_init_state_reporting(&paths)?;
    assert!(state.profiles.is_empty());
    assert!(backup.is_none());

    std::fs::write(paths.state_file(), b"truncated")?;
    assert!(load_or_init_state_reporting(&paths).is_err());
    assert_eq!(std::fs::read(paths.state_file())?, b"truncated");
    Ok(())
}
