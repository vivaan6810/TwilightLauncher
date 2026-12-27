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

pub async fn play(app: AppHandle, id: String) {
    let result = launch_profile_cmd(
        app.clone(),
        app.state(),
        id,
        tauri::ipc::Channel::new(|_| Ok(())),
        tauri::ipc::Channel::new(|_| Ok(())),
        LaunchOptions {
            world: None,
            server: None,
            trial: None,
        },
    )
    .await;
    let message = match result {
        Ok(Some(0)) => {
            app.exit(0);
            return;
        }
        Ok(_) => {
            "Minecraft stopped unexpectedly. Open TwilightLauncher to review the logs.".to_string()
        }
        Err(error) => error,
    };
    rfd::MessageDialog::new()
        .set_title("TwilightLauncher")
        .set_description(message)
        .show();
    app.exit(1);
}
