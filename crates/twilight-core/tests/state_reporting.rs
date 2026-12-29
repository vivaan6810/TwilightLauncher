use twilight_core::{load_or_init_state, paths::LauncherPaths};

#[test]
fn load_or_init_preserves_unreadable_state() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    let paths = LauncherPaths::from_root(root.path().to_owned())?;
    let state = load_or_init_state(&paths)?;
    assert!(state.profiles.is_empty());

    std::fs::write(paths.state_file(), b"truncated")?;
    assert!(load_or_init_state(&paths).is_err());
    assert_eq!(std::fs::read(paths.state_file())?, b"truncated");
    Ok(())
}
