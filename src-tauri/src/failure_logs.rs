use crate::AppContext;
use std::{fs, io::Write, path::PathBuf};
use tauri::State;

fn directory(ctx: &AppContext) -> Result<PathBuf, String> {
    let root = ctx.paths.root.canonicalize().map_err(|e| e.to_string())?;
    let path = root.join("launch-failures");
    fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    if path.canonicalize().map_err(|e| e.to_string())? != path { return Err("Linked log directory".into()); }
    Ok(path)
}

#[tauri::command]
pub fn save_failure_log(ctx: State<'_, AppContext>, content: String) -> Result<String, String> {
    if content.len() > 4 << 20 { return Err("Launch log exceeds 4 MiB".into()); }
    let dir = directory(&ctx)?;
    let id = uuid::Uuid::new_v4();
    let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    let text = twilight_core::crash_doctor::sanitize_log_privacy(&content);
    temp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    temp.persist_noclobber(dir.join(format!("{id}.txt"))).map_err(|e| e.to_string())?;
    Ok(id.to_string())
}

#[tauri::command]
pub async fn open_failure_log(ctx: State<'_, AppContext>, id: String) -> Result<(), String> {
    let id = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let path = directory(&ctx)?.join(format!("{id}.txt"));
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())? != path { return Err("Launch log unavailable".into()); }
    let opener = if cfg!(windows) { "notepad.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let status = tokio::process::Command::new(opener).arg(path).status().await.map_err(|e| format!("Could not open log: {e}"))?;
    if !status.success() { return Err(format!("Log viewer exited with {status}")); }
    Ok(())
}
