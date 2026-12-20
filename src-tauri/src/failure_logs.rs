use crate::AppContext;
use std::{fs, io::Write, path::PathBuf};
use tauri::State;

fn sanitize_log_privacy(raw_log: &str, private: &[&str]) -> String {
    let mut saved = String::with_capacity(raw_log.len());
    for (i, line) in raw_log.lines().enumerate() {
        if i != 0 {
            saved.push('\n');
        }
        // Split first: a short username could otherwise alter the token flag.
        let (mut text, token) = line
            .split_once("--accessToken")
            .map_or((line, false), |(prefix, _)| (prefix, true));
        while let Some(ch) = text.chars().next() {
            // Prefer a complete home path and never reprocess redaction markers.
            let matched = private
                .iter()
                .copied()
                .filter(|value| !value.is_empty() && text.starts_with(value))
                .map(str::len)
                .max();
            if let Some(len) = matched {
                saved.push_str("<REDACTED_USER>");
                text = &text[len..];
            } else {
                saved.push(ch);
                text = &text[ch.len_utf8()..];
            }
        }
        if token {
            saved.push_str("--accessToken <REDACTED>");
        }
    }
    saved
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
    let private = ["USER", "USERNAME", "HOME", "USERPROFILE"]
        .map(|key| std::env::var(key).unwrap_or_default());
    let text = sanitize_log_privacy(&content, &private.each_ref().map(String::as_str));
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
    let saved = sanitize_log_privacy(
        "start --accessToken secret-session-token\nexit code 7",
        &["ac"],
    );
    assert_eq!(saved, "start --accessToken <REDACTED>\nexit code 7");
}

#[test]
fn failure_log_masks_short_values_and_ignores_empty_ones() {
    let saved = sanitize_log_privacy("A xy /a /A/save 湖", &["A", "xy", "/a", "/A", ""]);
    assert_eq!(
        saved,
        "<REDACTED_USER> <REDACTED_USER> <REDACTED_USER> <REDACTED_USER>/save 湖"
    );
}
