use crate::AppContext;
use std::{fs, io::Write, path::PathBuf};
use tauri::State;

fn sanitize_log_privacy(raw_log: &str) -> String {
    let mut cleaned = raw_log.to_string();

    for env_key in ["USER", "USERNAME", "HOME", "USERPROFILE"] {
        if let Ok(val) = std::env::var(env_key) {
            if val.len() >= 3 {
                cleaned = cleaned.replace(&val, "<REDACTED_USER>");
            }
        }
    }

    // Mask accidental bearer/session tokens on CLI lines
    let mut redacted_lines = Vec::new();
    for line in cleaned.lines() {
        if let Some((prefix, _)) = line.split_once("--accessToken") {
            redacted_lines.push(format!("{prefix}--accessToken <REDACTED>"));
        } else {
            redacted_lines.push(line.to_string());
        }
    }
    redacted_lines.join("\n")
}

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
    let text = sanitize_log_privacy(&content);
    temp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    temp.persist_noclobber(dir.join(format!("{id}.txt"))).map_err(|e| e.to_string())?;
    Ok(id.to_string())
}

#[tauri::command]
pub fn read_failure_log(ctx: State<'_, AppContext>, id: String) -> Result<String, String> {
    let id = uuid::Uuid::parse_str(&id).map_err(|e| e.to_string())?;
    let path = directory(&ctx)?.join(format!("{id}.txt"));
    if !path.is_file() || path.canonicalize().map_err(|e| e.to_string())? != path {
        return Err("Launch log unavailable".into());
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}

#[test]
fn failure_log_redacts_access_tokens_and_retains_errors() {
    let saved = sanitize_log_privacy("start --accessToken secret-session-token\nexit code 7");
    assert_eq!(saved, "start --accessToken <REDACTED>\nexit code 7");
}
