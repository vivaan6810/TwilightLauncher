use super::{launch_profile_cmd, snapshot_profile, AppContext, LaunchOptions};
use tauri::{AppHandle, Manager, State};

pub fn requested() -> Option<String> {
    let mut args = std::env::args_os().skip(1);
    if !cfg!(windows) || args.next()?.to_str()? != "--launch-profile" {
        return None;
    }
    let id = args.next()?.into_string().ok()?;
    args.next().is_none().then_some(id)
}

#[tauri::command]
pub async fn create_shortcut(ctx: State<'_, AppContext>, profile_id: String) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("Desktop shortcuts require Windows.".into());
    }
    let profile = snapshot_profile(&ctx, &profile_id)?;
    if profile_id.is_empty()
        || !profile_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err("Unsupported profile identifier.".into());
    }
    let name: String = profile
        .name
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
        .take(60)
        .collect();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Never interpolate profile or path data into PowerShell code.
    tokio::task::spawn_blocking(move || {
        let root = std::env::var_os("SystemRoot").ok_or("Missing Windows system directory")?;
        let mut command = std::process::Command::new(
            std::path::PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        );
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let status = command
            .env("TW_EXE", exe)
            .env("TW_NAME", name)
            .env("TW_ID", profile_id)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                r#"
$ErrorActionPreference = 'Stop'
$desktop = [Environment]::GetFolderPath('DesktopDirectory')
$file = Join-Path $desktop ('Twilight - ' + $env:TW_NAME + '.lnk')
if (Test-Path -LiteralPath $file) { exit 2 }
$link = (New-Object -ComObject WScript.Shell).CreateShortcut($file)
$link.TargetPath = $env:TW_EXE
$link.Arguments = '--launch-profile ' + $env:TW_ID
$link.IconLocation = $env:TW_EXE + ',0'
$link.Save()
"#,
            ])
            .status()
            .map_err(|e| e.to_string())?;
        match status.code() {
            Some(0) => Ok(()),
            Some(2) => Err("A desktop shortcut with this name already exists.".to_string()),
            _ => Err("Could not save the desktop shortcut.".to_string()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

// Shortcuts have no live log window. Keep only a bounded tail until exit.
type LogTail = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>;

fn capture_output(tail: LogTail) -> tauri::ipc::Channel<String> {
    tauri::ipc::Channel::new(move |body| {
        if let tauri::ipc::InvokeResponseBody::Json(json) = body {
            let line: String = serde_json::from_str(&json)?;
            let mut lines = tail.lock().unwrap_or_else(|e| e.into_inner());
            if lines.len() == 300 {
                lines.pop_front();
            }
            lines.push_back(line[..line.floor_char_boundary(8192)].to_owned());
        }
        Ok(())
    })
}

#[test]
fn shortcut_keeps_recent_game_output() {
    let tail = LogTail::default();
    let output = capture_output(tail.clone());
    for i in 0..300 {
        output.send(format!("line {i}")).unwrap();
    }
    output.send("界".repeat(3000)).unwrap();
    output.send("Invalid JVM option".into()).unwrap();
    let lines = tail.lock().unwrap();
    assert_eq!(lines.len(), 300);
    assert_eq!(lines[0], "line 2");
    assert_eq!(lines[298].len(), 8190);
    assert_eq!(lines[299], "Invalid JVM option");
}

pub async fn play(app: AppHandle, id: String) {
    let tail = LogTail::default();
    let result = launch_profile_cmd(
        app.clone(),
        app.state(),
        id,
        capture_output(tail.clone()),
        tauri::ipc::Channel::new(|_| Ok(())),
        LaunchOptions {
            world: None,
            server: None,
            trial: None,
            account_id: None,
            cloud_server_id: None,
        },
    )
    .await;
    let message = match result {
        Ok(Some(0)) => {
            app.exit(0);
            return;
        }
        Ok(Some(code)) => format!("Minecraft exited with code {code}."),
        Ok(None) => "Minecraft stopped unexpectedly.".to_string(),
        Err(error) => error,
    };
    let mut log = String::new();
    for line in tail.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        log.push_str(line);
        log.push('\n');
    }
    log.push_str(&message[..message.floor_char_boundary(8192)]);
    let detail = match crate::failure_logs::save_failure_log(app.state(), log) {
        Ok(id) => {
            let path = app.state::<AppContext>().paths.root.join("launch-failures").join(format!("{id}.txt"));
            format!("Launch log saved to {}", path.display())
        }
        Err(reason) => format!("Could not save the launch log: {reason}"),
    };
    rfd::MessageDialog::new()
        .set_title("TwilightLauncher")
        .set_description(format!("{message}\n\n{detail}"))
        .show();
    app.exit(1);
}
