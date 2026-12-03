use std::time::Duration;

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{ipc::Channel, State};
use tokio::time::{sleep, timeout};

use crate::AppContext;
use twilight_core::models::{Account, AccountType, LauncherStateSnapshot, SkinVariant};

const DEVICE: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

#[derive(Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    #[serde(default = "default_interval")]
    interval: u64,
}

fn default_interval() -> u64 {
    5
}

#[derive(Serialize)]
pub struct Prompt {
    code: String,
    url: String,
}

fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Sign-in response is missing {key}."))
}

fn client_id(configured: Option<String>) -> Result<String, String> {
    [configured, std::env::var("TWILIGHT_MICROSOFT_CLIENT_ID").ok(),
        option_env!("TWILIGHT_MICROSOFT_CLIENT_ID").map(String::from)]
        .into_iter().flatten().find_map(|s| {
            let id = s.trim();
            (!id.is_empty()).then(|| id.to_owned())
        }).ok_or_else(|| "Add a Microsoft application ID in Settings → Accounts, then sign in again.".into())
}

async fn exchange(http: &Client, url: &str, body: Value, label: &str) -> Result<Value, String> {
    let response = http
        .post(url)
        .timeout(Duration::from_secs(30))
        .json(&body)
        .send()
        .await
        .map_err(|_| format!("Could not reach {label}."))?;
    if !response.status().is_success() {
        return Err(format!(
            "{label} rejected sign-in (HTTP {}).",
            response.status().as_u16()
        ));
    }
    response
        .json()
        .await
        .map_err(|_| format!("Invalid {label} response."))
}

async fn microsoft_tokens(
    http: &Client,
    id: &str,
    prompt: Channel<Prompt>,
) -> Result<Value, String> {
    let device: Device = http
        .post(DEVICE)
        .form(&[
            ("client_id", id),
            ("scope", "XboxLive.signin offline_access"),
        ])
        .send()
        .await
        .map_err(|_| "Could not reach Microsoft.")?
        .error_for_status()
        .map_err(|_| "Microsoft rejected Twilight’s public client registration.")?
        .json()
        .await
        .map_err(|_| "Invalid Microsoft device-code response.")?;
    let url = reqwest::Url::parse(&device.verification_uri)
        .map_err(|_| "Invalid verification address.")?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some("microsoft.com" | "www.microsoft.com" | "login.microsoftonline.com")
        )
    {
        return Err("Unrecognized Microsoft verification address.".into());
    }
    prompt
        .send(Prompt {
            code: device.user_code,
            url: url.to_string(),
        })
        .map_err(|_| "Sign-in window closed.")?;
    let opener = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    // The verification address remains visible if the desktop cannot open a browser.
    if let Ok(mut child) = std::process::Command::new(opener).arg(url.as_str()).spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    let poll = async {
        let mut seconds = device.interval.max(1);
        loop {
            sleep(Duration::from_secs(seconds)).await;
            let response = http
                .post(TOKEN)
                .form(&[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", id),
                    ("device_code", device.device_code.as_str()),
                ])
                .send()
                .await
                .map_err(|_| "Microsoft sign-in was interrupted.")?;
            let ok = response.status().is_success();
            let body: Value = response
                .json()
                .await
                .map_err(|_| "Invalid Microsoft token response.")?;
            if ok {
                return Ok(body);
            }
            match body["error"].as_str() {
                Some("authorization_pending") => (),
                Some("slow_down") => seconds = seconds.saturating_add(5),
                Some("authorization_declined" | "access_denied") => {
                    return Err("Microsoft sign-in was declined.".to_string())
                }
                Some("expired_token") => return Err("Code expired. Start sign-in again.".into()),
                _ => return Err("Microsoft could not complete sign-in. Try again.".into()),
            }
        }
    };
    timeout(Duration::from_secs(device.expires_in), poll)
        .await
        .map_err(|_| "Code expired. Start sign-in again.")?
}

async fn minecraft_session(http: &Client, ms: &str) -> Result<(String, i64), String> {
    let xbox = exchange(http, "https://user.auth.xboxlive.com/user/authenticate",
        json!({"Properties":{"AuthMethod":"RPS","SiteName":"user.auth.xboxlive.com","RpsTicket":format!("d={ms}")},"RelyingParty":"http://auth.xboxlive.com","TokenType":"JWT"}), "Xbox Live").await?;
    let xsts = exchange(http, "https://xsts.auth.xboxlive.com/xsts/authorize",
        json!({"Properties":{"SandboxId":"RETAIL","UserTokens":[field(&xbox,"Token")?]},"RelyingParty":"rp://api.minecraftservices.com/","TokenType":"JWT"}), "Xbox authorization").await?;
    let hash = field(&xsts["DisplayClaims"]["xui"][0], "uhs")?;
    let mc = exchange(
        http,
        "https://api.minecraftservices.com/authentication/login_with_xbox",
        json!({"identityToken": format!("XBL3.0 x={hash};{}", field(&xsts,"Token")?)}),
        "Minecraft Services",
    )
    .await?;
    let lifetime = mc["expires_in"]
        .as_i64()
        .filter(|v| *v > 0)
        .ok_or("Missing Minecraft session lifetime.")?;
    Ok((
        field(&mc, "access_token")?.to_owned(),
        chrono::Utc::now().timestamp().saturating_add(lifetime),
    ))
}

#[tauri::command]
pub fn cancel_microsoft(ctx: State<'_, AppContext>, attempt: String) {
    if let Ok(mut active) = ctx.microsoft.lock() {
        if active.as_ref().is_some_and(|(id, _)| *id == attempt) {
            active.take(); // Dropping the sender interrupts pending network requests and sleeps.
        }
    }
}

#[tauri::command]
pub async fn sign_in_microsoft(
    ctx: State<'_, AppContext>,
    attempt: String,
    prompt: Channel<Prompt>,
) -> Result<LauncherStateSnapshot, String> {
    let id = client_id(ctx.state.lock().map_err(|_| "Settings unavailable.")?.settings.microsoft_client_id.clone())?;
    let (sender, cancelled) = tokio::sync::oneshot::channel();
    *ctx.microsoft.lock().map_err(|_| "Sign-in unavailable.")? = Some((attempt.clone(), sender));
    let fetch = async {
        let ms = microsoft_tokens(&ctx.http, &id, prompt).await?;
        let refresh = field(&ms, "refresh_token")?.to_owned();
        let (token, expires) = minecraft_session(&ctx.http, field(&ms, "access_token")?).await?;
        let (uuid, username, capes, _) = twilight_core::auth::fetch_mojang_premium_profile(&ctx.http, &token).await
            .map_err(|_| "Could not load a Minecraft Java profile. Check Java Edition access on this Microsoft account.")?;
        if uuid.is_empty() {
            return Err("Missing Java profile ID.".to_string());
        }
        Ok((token, refresh, expires, uuid, username, capes))
    };
    let result = tokio::select! {
        _ = cancelled => return Err("Sign-in cancelled.".into()),
        result = fetch => result,
    };
    let mut active = ctx.microsoft.lock().map_err(|_| "Sign-in unavailable.")?;
    if !active.as_ref().is_some_and(|(id, _)| id == &attempt) {
        return Err("Sign-in cancelled.".into());
    }
    active.take();
    let (token, refresh, expires, uuid, username, capes) = result?;
    let mut state = ctx.state.lock().map_err(|_| "Accounts unavailable.")?;
    let mut next = state.clone();
    for a in &mut next.accounts {
        a.active = false;
    }
    let cape = capes
        .iter()
        .find(|c| c.state.eq_ignore_ascii_case("ACTIVE"))
        .map(|c| c.id.clone());
    if let Some(a) = next
        .accounts
        .iter_mut()
        .find(|a| a.account_type == AccountType::Microsoft && a.uuid == uuid)
    {
        a.username = username;
        a.access_token = Some(token);
        a.refresh_token = Some(refresh);
        a.microsoft_token_client_id = Some(id.clone());
        a.access_expires_at = Some(expires);
        a.active = true;
        a.official_capes = capes;
        a.official_cape_id = cape;
    } else {
        next.accounts.push(Account {
            id: uuid.clone(),
            username,
            uuid,
            account_type: AccountType::Microsoft,
            active: true,
            access_token: Some(token),
            refresh_token: Some(refresh),
            microsoft_token_client_id: Some(id),
            access_expires_at: Some(expires),
            skin_sha256: None,
            pending_skin_upload: false,
            skin_variant: SkinVariant::Classic,
            custom_cape_sha256: None,
            official_cape_id: cape,
            official_capes: capes,
            external_yggdrasil_url: None,
        });
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *state = next.clone();
    Ok(crate::public_snapshot(next))
}

fn update_session(
    ctx: &AppContext,
    previous: &Account,
    change: impl FnOnce(&mut Account),
) -> Result<Account, String> {
    let mut state = ctx.state.lock().map_err(|_| "Accounts unavailable.")?;
    let mut next = state.clone();
    let account = next
        .accounts
        .iter_mut()
        .find(|a| a.id == previous.id)
        .ok_or("Account removed.")?;
    if account.refresh_token != previous.refresh_token
        || account.access_token != previous.access_token
    {
        return Err("Account changed during renewal. Try again.".into());
    }
    change(account);
    let updated = account.clone();
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *state = next;
    Ok(updated)
}

pub async fn current_account(ctx: &AppContext, id: &str) -> Result<Account, String> {
    let _guard = ctx.renewal.lock().await;
    let mut account = ctx
        .state
        .lock()
        .map_err(|_| "Accounts unavailable.")?
        .accounts
        .iter()
        .find(|a| a.id == id)
        .cloned()
        .ok_or("Account unavailable.")?;
    if account.account_type == AccountType::Offline
        || (account.access_token.is_some()
            && account
                .access_expires_at
                .is_none_or(|expiry| expiry > chrono::Utc::now().timestamp() + 120))
    {
        return Ok(account);
    }
    let reconnect = "Microsoft session expired. Sign in again in Settings.";
    let refresh = account.refresh_token.as_deref().ok_or(reconnect)?;
    let registration = match &account.microsoft_token_client_id {
        Some(id) => id.clone(),
        None => client_id(None).map_err(|_| reconnect)?,
    };
    let response = ctx
        .http
        .post(TOKEN)
        .timeout(Duration::from_secs(30))
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", registration.as_str()),
            ("refresh_token", refresh),
        ])
        .send()
        .await
        .map_err(|_| "Could not reach Microsoft to renew the session.")?;
    let ok = response.status().is_success();
    let body: Value = response
        .json()
        .await
        .map_err(|_| "Invalid Microsoft renewal response.")?;
    if !ok {
        if body["error"] == "invalid_grant" && account.microsoft_token_client_id.is_some() {
            update_session(ctx, &account, |a| {
                a.refresh_token = None;
                a.access_token = None;
            })?;
            return Err(reconnect.into());
        }
        return Err("Microsoft could not renew the session. Try again.".into());
    }
    let rotated = body["refresh_token"].as_str().filter(|v| !v.is_empty() && *v != refresh);
    if rotated.is_some() || account.microsoft_token_client_id.is_none() {
        account = update_session(ctx, &account, |a| {
            a.microsoft_token_client_id = Some(registration);
            if let Some(value) = rotated { a.refresh_token = Some(value.to_owned()); }
        })?;
    }
    let (token, expiry) = minecraft_session(&ctx.http, field(&body, "access_token")?).await?;
    update_session(ctx, &account, |a| {
        a.access_token = Some(token);
        a.access_expires_at = Some(expiry);
    })
}

#[tauri::command]
pub async fn refresh_wardrobe(ctx: State<'_, AppContext>, account_id: String) -> Result<LauncherStateSnapshot, String> {
    use twilight_core::models::WardrobeAssetKind;
    let _serial = ctx.skin_sync_lock.lock().await;
    // This background read must not rotate credentials after an account switch.
    let account = ctx.state.lock().map_err(|_| "Accounts unavailable.")?.accounts.iter()
        .find(|a| a.id == account_id && a.active && a.account_type == AccountType::Microsoft)
        .cloned().ok_or("Select an active Microsoft account.")?;
    if account.access_expires_at.is_some_and(|expires| expires <= chrono::Utc::now().timestamp()) {
        return Err("Reconnect your Microsoft account to refresh its wardrobe.".into());
    }
    let token = account.access_token.as_deref().ok_or("Reconnect your Microsoft account.")?;
    let (uuid, _, capes, skin) = twilight_core::auth::fetch_mojang_premium_profile(&ctx.http, token)
        .await.map_err(|_| "Could not refresh the Minecraft wardrobe.")?;
    if uuid != account.uuid { return Err("The Minecraft profile changed. Reconnect your account.".into()); }
    let mut texture = None;
    if let Some((url, variant)) = skin.filter(|_| !account.pending_skin_upload) {
        let mut url = reqwest::Url::parse(&url).map_err(|_| "Invalid Minecraft texture URL.")?;
        if url.host_str() != Some("textures.minecraft.net") || !url.path().starts_with("/texture/") {
            return Err("Unexpected Minecraft texture address.".into());
        }
        url.set_scheme("https").map_err(|_| "Invalid texture address.")?;
        let mut response = ctx.http.get(url).timeout(Duration::from_secs(15)).send().await
            .and_then(|r| r.error_for_status()).map_err(|_| "Could not download the Minecraft skin.")?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "Incomplete Minecraft skin.")? {
            if bytes.len() + chunk.len() > 1024 * 1024 { return Err("Minecraft skin is too large.".into()); }
            bytes.extend_from_slice(&chunk);
        }
        texture = Some((bytes, variant));
    }
    let _fs = ctx.wardrobe_fs_lock.lock().await;
    let mut state = ctx.state.lock().map_err(|_| "Wardrobe unavailable.")?;
    let mut next = state.clone();
    let a = next.accounts.iter_mut().find(|a| a.id == account_id && a.active).ok_or("Account changed.")?;
    if a.skin_sha256 != account.skin_sha256 || a.skin_variant != account.skin_variant || a.official_cape_id != account.official_cape_id {
        return Ok(crate::public_snapshot(next));
    }
    a.official_cape_id = capes.iter().find(|c| c.state.eq_ignore_ascii_case("ACTIVE")).map(|c| c.id.clone());
    a.official_capes = capes;
    if !a.pending_skin_upload { a.skin_sha256 = None; }
    if let Some((bytes, variant)) = texture {
        let item = twilight_core::auth::import_png_to_wardrobe(&ctx.paths, &bytes, &account.username, WardrobeAssetKind::Skin, variant)
            .map_err(|e| e.to_string())?;
        a.skin_sha256 = Some(item.sha256.clone());
        a.skin_variant = variant;
        if let Some(existing) = next.wardrobe.iter_mut().find(|w| w.sha256 == item.sha256 && w.kind == item.kind) {
            existing.variant = variant;
        } else {
            next.wardrobe.insert(0, item);
        }
    }
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *state = next.clone();
    Ok(crate::public_snapshot(next))
}
