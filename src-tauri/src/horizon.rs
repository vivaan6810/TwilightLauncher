use crate::{reserve_profile, snapshot_profile, AppContext};
use tauri::{ipc::Channel, State};
use twilight_core::horizon;

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action { Versions, Prepare, Search, CheckUpdate, Update, Install, Installed, Worlds, DataPacks, Setup }

#[tauri::command]
pub async fn open_horizon_sign_in_page(url: String) -> Result<(), String> {
    if !matches!(url.as_str(), "https://www.microsoft.com/link" | "https://www.microsoft.com/devicelogin" | "https://microsoft.com/devicelogin" | "https://aka.ms/devicelogin") {
        return Err("Unsupported Microsoft sign-in page.".into());
    }
    let mut browser = crate::microsoft::open_browser(&url)?;
    tokio::spawn(async move { let _ = browser.wait().await; });
    Ok(())
}

#[tauri::command]
pub async fn sign_in_for_twilight(ctx: State<'_, AppContext>, output: Channel<String>) -> Result<twilight_core::models::LauncherStateSnapshot, String> {
    let _lifecycle = ctx.activity_guard()?;
    use twilight_core::models::{Account, AccountType, SkinVariant};
    let _guard = ctx.renewal.try_lock().map_err(|_| "Another Microsoft account request is in progress")?;
    let log = |line| { let _ = output.send(line); };
    horizon::ensure_helper(&ctx.http, &ctx.paths, &log).await.map_err(|error| format!("{error:#}"))?;
    let (uuid, username) = horizon::sign_in(&ctx.paths, &log).await.map_err(|error| format!("{error:#}"))?;
    let id = format!("{}{uuid}", horizon::LINKED_ACCOUNT_PREFIX);
    crate::microsoft::forget_java_session(&ctx, Some(&id));
    let mut state = ctx.state.lock().map_err(|error| error.to_string())?;
    let mut next = state.clone();
    for item in &mut next.accounts { item.active = item.id == id; }
    if let Some(account) = next.accounts.iter_mut().find(|account| account.id == id) {
        account.username = username;
    } else {
        next.accounts.push(Account {
            id, username, uuid, account_type: AccountType::Microsoft, active: true,
            access_token: None, refresh_token: None, microsoft_token_client_id: None,
            sisu_redirect_uri: None, access_expires_at: None, skin_sha256: None,
            pending_skin_upload: false, skin_variant: SkinVariant::Classic, custom_cape_sha256: None,
            official_cape_id: None, official_capes: Vec::new(), external_yggdrasil_url: None, skin_texture_url: None, secrets_in_keychain: false,
        });
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|error| error.to_string())?;
    *state = next.clone();
    Ok(crate::public_snapshot(next))
}

#[tauri::command]
pub async fn horizon_action(ctx: State<'_, AppContext>, profile_id: String, action: Action,
    value: String, kind: String, world: Option<String>, output: Channel<String>) -> Result<serde_json::Value, String> {
    let _lifecycle = ctx.activity_guard()?;
    let _lock = reserve_profile(&ctx, &profile_id)?;
    let profile = snapshot_profile(&ctx, &profile_id)?;
    if !profile.horizon { return Err("Select a Rust Edition profile".into()); }
    let log = |s| { let _ = output.send(s); };
    let run = async {
        horizon::ensure_helper(&ctx.http, &ctx.paths, &log).await?;
        match action {
            Action::Setup => {
                let account = horizon::json(&ctx.paths, &profile, &["account", "list"]).await?;
                let prepared = ctx.paths.root.join("horizon-runtime").join(&profile.id)
                    .join("twilight-prepared");
                let prepared = std::fs::read_to_string(prepared).is_ok_and(|value| !value.trim().is_empty());
                let linked = ctx.state.lock().map_err(|_| anyhow_error("Accounts unavailable"))?.accounts.iter()
                    .any(|account| account.id.starts_with(horizon::LINKED_ACCOUNT_PREFIX));
                return Ok(serde_json::json!({ "signed_in": linked && account["owner"] == true, "prepared": prepared }));
            }
            Action::Versions => return horizon::json(&ctx.paths, &profile, &["versions"]).await,
            Action::Prepare => horizon::prepare(&ctx.paths, &profile, &value, &log).await?,
            Action::Installed => {
                if matches!(kind.as_str(), "resource" | "shader") {
                    return horizon::json(&ctx.paths, &profile, &["packs", "list", "--kind", &kind, "--instance", "horizon"]).await;
                }
                let mut packs = horizon::json(&ctx.paths, &profile, &["mods", "list", "--instance", "horizon"]).await?;
                let path = ctx.paths.profile_dir(&profile.id)?.join("horizon-mods.txt");
                let settings = match tokio::fs::read_to_string(path).await {
                    Ok(text) => text,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
                    Err(error) => return Err(error.into()),
                };
                if let Some(rows) = packs.as_array_mut() {
                    for row in rows.iter_mut().filter(|row| row["kind"] == "mod") {
                        let enabled = row["file"].as_str().and_then(|file| {
                            let name = file.strip_prefix("horizon-mods/")
                                .or_else(|| file.strip_prefix("horizon-native-mods/"))?;
                            let id = name.strip_suffix(".hmod").unwrap_or(name);
                            let key = format!("mod.{id}");
                            Some(settings.lines().filter_map(|line| line.split_once(':'))
                                .any(|(name, value)| name.trim() == key && value.trim() == "true"))
                        });
                        row["enabled"] = serde_json::json!(enabled);
                    }
                }
                return Ok(packs);
            }
            Action::Worlds => return horizon::json(&ctx.paths, &profile, &["worlds", "list", "--instance", "horizon"]).await,
            Action::DataPacks => return horizon::json(&ctx.paths, &profile, &["worlds", "datapack-list", "--instance", "horizon", "--", &value]).await,
            Action::Search => {
                if value.len() > 200 {
                    return Err(anyhow_error("Unsupported search").into());
                }
                let source = catalogue_source(&kind)?;
                return horizon::json(&ctx.paths, &profile, &["mods","search","--source",source,"--kind",&kind,"--instance","horizon","--",&value]).await;
            }
            Action::Install | Action::Update | Action::CheckUpdate => {
                let source = catalogue_source(&kind)?;
                if value.is_empty() || value.len() > 64 || !value.bytes().all(|c| match source {
                    "horizon" => c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_',
                    _ => c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'),
                }) {
                    return Err(anyhow_error("Invalid Horizon project ID").into());
                }
                if matches!(action, Action::CheckUpdate | Action::Update) {
                    if kind == "datapack" {
                        return Err(anyhow_error("World data packs have no catalogue update record").into());
                    }
                    if matches!(action, Action::CheckUpdate) {
                        return horizon::update_available(&ctx.paths, &profile, &value).await.map(serde_json::Value::Bool);
                    }
                    horizon::task(&ctx.paths, &profile, &["mods", "update", "--instance", "horizon", "--", &value], &log).await?;
                    return Ok(serde_json::Value::Null);
                }
                let mut args = vec!["mods", "install", "--source", source, "--instance", "horizon"];
                if kind == "datapack" {
                    let world = world.as_deref().filter(|name| !name.is_empty())
                        .ok_or_else(|| anyhow_error("Select a world for this data pack"))?;
                    let world_arg = format!("--world={world}");
                    args.extend([&world_arg, "--", &value]);
                    return horizon::json(&ctx.paths, &profile, &args).await;
                } else {
                    args.extend(["--", &value]);
                    horizon::task(&ctx.paths, &profile, &args, &log).await?;
                }
            }
        }
        Ok(serde_json::Value::Null)
    }.await;
    run.map_err(|e| format!("{e:#}"))
}

fn catalogue_source(kind: &str) -> std::io::Result<&'static str> {
    match kind {
        "mod" | "resource" | "shader" => Ok("horizon"),
        "datapack" => Ok("modrinth"),
        _ => Err(anyhow_error("Unsupported Horizon content type")),
    }
}

fn anyhow_error(text: &str) -> std::io::Error {
    std::io::Error::other(text.to_owned())
}
