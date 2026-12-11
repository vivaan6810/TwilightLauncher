use std::time::Duration;

use reqwest::Client;
use base64::Engine;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use serde_json::{json, Value};
use tauri::State;
use tokio::time::timeout;

use crate::AppContext;
use twilight_core::models::{Account, AccountType, LauncherStateSnapshot, SkinVariant};

const TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

pub(crate) fn field<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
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

pub(crate) async fn exchange(http: &Client, url: &str, body: Value, label: &str) -> Result<Value, String> {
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

pub(crate) fn open_browser(url: &str) -> Result<tokio::process::Child, String> {
    let opener = if cfg!(windows) { "rundll32.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut command = tokio::process::Command::new(opener);
    if cfg!(windows) { command.arg("url.dll,FileProtocolHandler"); }
    command.arg(url).spawn().map_err(|_| "Could not open your web browser.".into())
}

async fn microsoft_tokens(http: &Client, id: &str, title: u32, device: &crate::sisu::Device) -> Result<(Value, String, String), String> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await
        .map_err(|_| "Unable to open the local sign-in callback.")?;
    let port = listener.local_addr().map_err(|_| "Callback unavailable.")?.port();
    let ipv6 = tokio::net::TcpListener::bind(("::1", port)).await.ok();
    let redirect = format!("http://localhost:{port}/");
    let state = uuid::Uuid::new_v4().simple().to_string();
    let verifier = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let (url, session) = device.begin(http, id, title, &redirect, &state, &challenge).await?;
    let mut child = open_browser(url.as_str())?;
    let callback = timeout(Duration::from_secs(300), async {
        loop {
            let (mut stream, _) = match &ipv6 {
                Some(v6) => tokio::select! { v4 = listener.accept() => v4, v6 = v6.accept() => v6 },
                None => listener.accept().await,
            }.map_err(|_| "Callback unavailable.")?;
            let mut line = String::new();
            let mut reader = BufReader::new((&mut stream).take(8192));
            if !matches!(timeout(Duration::from_secs(2), reader.read_line(&mut line)).await, Ok(Ok(1..))) { continue; }
            let mut parts = line.split_whitespace();
            if parts.next() != Some("GET") { continue; }
            let Some(target) = parts.next().and_then(|p| p.strip_prefix("/?")) else { continue };
            let mut callback = reqwest::Url::parse(&redirect).unwrap();
            callback.set_query(Some(target));
            let params: std::collections::HashMap<_,_> = callback.query_pairs().into_owned().collect();
            if params.get("state") != Some(&state) { continue; }
            let _ = timeout(Duration::from_secs(2), stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nReturn to Twilight Launcher.")).await;
            return params.get("code").filter(|v| !v.is_empty()).cloned().ok_or("Microsoft sign-in was cancelled or declined.");
        }
    });
    tokio::pin!(callback);
    let response = tokio::select! {
        result = &mut callback => result,
        outcome = child.wait() => {
            if !outcome.is_ok_and(|status| status.success()) {
                return Err("Could not open the sign-in page. Set a default browser and try again.".into());
            }
            callback.await
        }
    };
    let code = response.map_err(|_| "Sign-in expired. Try again.")??;
    let tokens = http.post(crate::sisu::TOKEN).timeout(Duration::from_secs(30)).form(&[
        ("grant_type", "authorization_code"), ("client_id", id), ("code", &code),
        ("redirect_uri", &redirect), ("code_verifier", &verifier), ("scope", crate::sisu::SCOPE),
    ]).send().await.map_err(|_| "Could not reach Microsoft.")?.error_for_status()
      .map_err(|_| "Microsoft rejected the sign-in. Check the desktop client registration.")?
      .json().await.map_err(|_| "Invalid Microsoft token response.")?;
    Ok((tokens, session, redirect.clone()))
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
    session_lifetime(&mc)
}

pub(crate) fn session_lifetime(mc: &Value) -> Result<(String,i64),String> {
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
) -> Result<LauncherStateSnapshot, String> {
    let id = client_id(ctx.state.lock().map_err(|_| "Settings unavailable.")?.settings.microsoft_client_id.clone())?;
    let (sender, cancelled) = tokio::sync::oneshot::channel();
    *ctx.microsoft.lock().map_err(|_| "Sign-in unavailable.")? = Some((attempt.clone(), sender));
    let fetch = async {
        let title = std::env::var("TWILIGHT_XBOX_TITLE_ID").ok()
            .or_else(|| option_env!("TWILIGHT_XBOX_TITLE_ID").map(str::to_owned))
            .and_then(|id| id.trim().parse::<u32>().ok()).filter(|id| *id != 0)
            .ok_or("Configure Twilight's decimal Xbox title ID to use Minecraft sign-in.")?;
        let device = crate::sisu::Device::new(&ctx.http).await?;
        let (ms, session, redirect) = microsoft_tokens(&ctx.http, &id, title, &device).await?;
        let refresh = field(&ms, "refresh_token")?.to_owned();
        let (token, expires) = device.minecraft(&ctx.http, &id, field(&ms, "access_token")?, Some(&session)).await?;
        let (uuid, username, capes, _) = twilight_core::auth::fetch_mojang_premium_profile(&ctx.http, &token).await
            .map_err(|_| "Could not load a Minecraft Java profile. Check Java Edition access on this Microsoft account.")?;
        if uuid.is_empty() {
            return Err("Missing Java profile ID.".to_string());
        }
        Ok((token, refresh, expires, uuid, username, capes, redirect))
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
    let (token, refresh, expires, uuid, username, capes, redirect) = result?;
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
        .find(|a| a.account_type == AccountType::Microsoft && a.uuid == uuid
            && !a.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX))
    {
        a.username = username;
        a.access_token = Some(token);
        a.refresh_token = Some(refresh);
        a.microsoft_token_client_id = Some(id.clone());
        a.sisu_redirect_uri = Some(redirect);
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
            sisu_redirect_uri: Some(redirect),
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
    if account.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX) {
        twilight_core::horizon::ensure_helper(&ctx.http, &ctx.paths, &|_| {}).await.map_err(|error| error.to_string())?;
        account.access_token = Some(twilight_core::horizon::java_access_token(&ctx.paths, &account.uuid)
            .await.map_err(|error| error.to_string())?);
        return Ok(account);
    }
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
        None => {
            let configured = ctx.state.lock().map_err(|_| "Settings unavailable.")?.settings.microsoft_client_id.clone();
            client_id(configured).map_err(|_| reconnect)?
        }
    };
    let mut form = vec![("grant_type","refresh_token"), ("client_id",registration.as_str()), ("refresh_token",refresh)];
    let endpoint = if let Some(redirect) = account.sisu_redirect_uri.as_deref() {
        form.extend([("scope",crate::sisu::SCOPE), ("redirect_uri",redirect)]);
        crate::sisu::TOKEN
    } else { TOKEN };
    let response = ctx.http.post(endpoint).timeout(Duration::from_secs(30)).form(&form)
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
            a.microsoft_token_client_id = Some(registration.clone());
            if let Some(value) = rotated { a.refresh_token = Some(value.to_owned()); }
        })?;
    }
    let ms = field(&body,"access_token")?;
    let (token, expiry) = if account.sisu_redirect_uri.is_some() {
        crate::sisu::Device::new(&ctx.http).await?.minecraft(&ctx.http,&registration,ms,None).await?
    } else { minecraft_session(&ctx.http, ms).await? };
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
    let linked = account.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
    let linked_account = if linked { Some(current_account(&ctx, &account_id).await?) } else { None };
    let session = linked_account.as_ref().unwrap_or(&account);
    if session.access_expires_at.is_some_and(|expires| expires <= chrono::Utc::now().timestamp()) {
        return Err("Reconnect your Microsoft account to refresh its wardrobe.".into());
    }
    let token = session.access_token.as_deref().ok_or("Reconnect your Microsoft account.")?;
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
