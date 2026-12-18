use std::{ffi::OsStr, process::Command};

/// Keep console-based tools off the desktop without changing their I/O or GUI windows.
pub fn background_command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(not(windows))]
    return Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(program);
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        command
    }
}

#[cfg(windows)]
pub fn physical_memory_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: status is writable, correctly sized, and lives through the call.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    (ok != 0 && status.ullTotalPhys > 0).then_some(status.ullTotalPhys / 1_048_576)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn reads_physical_memory() {
        assert!(physical_memory_mb().is_some_and(|mb| mb > 0));
    }

    #[tokio::test]
    async fn console_free_child_keeps_both_log_streams() {
        const PROBE: &str = "TWILIGHT_TEST_CONSOLE_CHILD";
        if std::env::var_os(PROBE).is_some() {
            // SAFETY: GetConsoleWindow takes no arguments and returns a borrowed handle.
            assert!(unsafe { windows_sys::Win32::System::Console::GetConsoleWindow() }.is_null());
            println!("probe stdout");
            eprintln!("probe stderr");
            return;
        }
        let mut child =
            tokio::process::Command::from(background_command(std::env::current_exe().unwrap()));
        let output = child
            .args([
                "--exact",
                "platform::tests::console_free_child_keeps_both_log_streams",
                "--nocapture",
            ])
            .env(PROBE, "1")
            .output()
            .await
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("probe stdout"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("probe stderr"));
    }
}
