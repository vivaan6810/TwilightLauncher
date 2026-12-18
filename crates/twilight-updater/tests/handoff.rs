// A Windows GUI executable must still report handoff failures over the pipe.
#[test]
fn invalid_target_returns_an_error_without_a_dialog() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_twilight-updater"))
        .args(["--handoff", "invalid"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output
        .stdout
        .starts_with(b"error Unsupported launcher path"));
}
