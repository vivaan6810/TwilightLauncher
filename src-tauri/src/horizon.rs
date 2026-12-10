use crate::{reserve_profile, snapshot_profile, AppContext};
use tauri::{ipc::Channel, State};
use twilight_core::horizon;

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action { Helper, SignIn, Versions, Prepare, Search, Install }

#[tauri::command]
pub async fn horizon_action(ctx: State<'_, AppContext>, profile_id: String, action: Action,
    value: String, kind: String, output: Channel<String>) -> Result<serde_json::Value, String> {
    let _lock = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    if !profile.horizon { return Err("Select a Rust Edition profile".into()); }
    let log = |s| { let _ = output.send(s); };
    let run = async {
        match action {
            Action::Helper => horizon::install_helper(&ctx.http, &ctx.paths).await?,
            Action::SignIn => horizon::task(&ctx.paths, &profile, &["account", "sign-in"], &log).await?,
            Action::Versions => return horizon::json(&ctx.paths, &profile, &["versions"]).await,
            Action::Prepare => horizon::prepare(&ctx.paths, &profile, &value, &log).await?,
            Action::Search => {
                if !["mod","resource","shader"].contains(&kind.as_str()) || value.len() > 200 {
                    return Err(anyhow_error("Unsupported search").into());
                }
                return horizon::json(&ctx.paths, &profile, &["mods","search","--source","horizon","--kind",&kind,"--instance","horizon","--",&value]).await;
            }
            Action::Install => {
                if value.is_empty() || value.len() > 64 || !value.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_') {
                    return Err(anyhow_error("Invalid Horizon project ID").into());
                }
                horizon::task(&ctx.paths, &profile, &["mods","install",&value,"--source","horizon","--instance","horizon"], &log).await?;
            }
        }
        Ok(serde_json::Value::Null)
    }.await;
    run.map_err(|e| format!("{e:#}"))
}

fn anyhow_error(text: &str) -> std::io::Error {
    std::io::Error::other(text.to_owned())
}
