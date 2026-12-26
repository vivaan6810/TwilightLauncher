use std::time::Duration;

use reqwest::Client;
use base64::Engine;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use serde_json::{json, Value};
use tauri::State;
use tokio::time::timeout;

use crate::AppContext;
use crate::errors::CommandError;
use twilight_core::models::{
    Account, AccountType, LauncherStateSnapshot, OfficialMojangCape, SkinVariant,
    WardrobeAssetKind, WardrobeItem,
};

const TOKEN: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

struct CapeDownloads {
    assets: Vec<(String, Vec<u8>)>,
    failures: usize,
}

fn validated_cape_texture_url(raw: &str) -> Option<reqwest::Url> {
    let mut url = reqwest::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str() != Some("textures.minecraft.net")
        || !url.path().starts_with("/texture/")
        || url.set_scheme("https").is_err()
    {
        return None;
    }
    Some(url)
}

async fn download_mojang_capes(capes: &[OfficialMojangCape], http: &Client) -> CapeDownloads {
    let mut downloads = tokio::task::JoinSet::new();
    let mut failures = capes.len().saturating_sub(32);
    for cape in capes.iter().take(32) {
        let Some(url) = validated_cape_texture_url(&cape.url) else {
            failures += 1;
            continue;
        };
        let client = http.clone();
        let name = cape.alias.trim().chars().take(64).collect::<String>();
        downloads.spawn(async move {
            let mut response = client.get(url).timeout(Duration::from_secs(12)).send().await
                .map_err(|_| ())?.error_for_status().map_err(|_| ())?;
            if response.url().scheme() != "https"
                || response.url().host_str() != Some("textures.minecraft.net")
            {
                return Err(());
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
                if bytes.len().saturating_add(chunk.len()) > 2 * 1024 * 1024 {
                    return Err(());
                }
                bytes.extend_from_slice(&chunk);
            }
            if bytes.is_empty() { return Err(()); }
            Ok((name, bytes))
        });
    }
    let mut assets = Vec::new();
    while let Some(result) = downloads.join_next().await {
        match result {
            Ok(Ok(asset)) => assets.push(asset),
            _ => failures += 1,
        }
    }
    CapeDownloads { assets, failures }
}

fn merge_cached_capes(wardrobe: &mut Vec<WardrobeItem>, cached: Vec<WardrobeItem>) {
    for item in cached {
        if !wardrobe.iter().any(|existing| {
            existing.kind == WardrobeAssetKind::Cape && existing.sha256 == item.sha256
        }) {
            wardrobe.insert(0, item);
        }
    }
}

async fn save_cached_capes(ctx: &AppContext, downloads: CapeDownloads) -> Result<(usize, usize), String> {
    let _fs = ctx.wardrobe_fs_lock.lock().await;
    let mut failures = downloads.failures;
    let mut cached = Vec::new();
    for (name, bytes) in downloads.assets {
        let name = if name.is_empty() { "Mojang Cape" } else { &name };
        match twilight_core::auth::import_png_to_wardrobe(
            &ctx.paths, &bytes, name, WardrobeAssetKind::Cape, SkinVariant::Classic,
        ) {
            Ok(item) => cached.push(item),
            Err(_) => failures += 1,
        }
    }
    if cached.is_empty() { return Ok((0, failures)); }
    let mut state = ctx.state.lock().map_err(|_| "Wardrobe unavailable.")?;
    let mut next = state.clone();
    let old_len = next.wardrobe.len();
    let cached_count = cached.len();
    merge_cached_capes(&mut next.wardrobe, cached);
    if next.wardrobe.len() != old_len {
        twilight_core::save_state(&ctx.paths, &next).map_err(|error| error.to_string())?;
        *state = next;
    }
    Ok((cached_count, failures))
}

fn report_cape_cache_failures(ctx: &AppContext, failures: usize) {
    if failures > 0 {
        crate::notify(ctx, format!("Could not save {failures} Minecraft cape(s) to the local Wardrobe."));
    }
}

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
    let redirect_url = reqwest::Url::parse(&redirect).map_err(|_| "Callback unavailable.")?;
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
            let mut callback = redirect_url.clone();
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
                // Some openers exit non-zero after handing the URL to the browser
                // anyway, so give the page a moment to finish before reporting
                // the opener itself as the problem.
                match timeout(Duration::from_secs(45), &mut callback).await {
                    Ok(result) => result,
                    Err(_) => return Err("Could not open the sign-in page. Set a default browser and try again.".into()),
                }
            } else {
                callback.await
            }
        }
    };
    // The opener is only a launcher: reaping it in the background never delays
    // the sign-in and leaves no zombie behind.
    tokio::spawn(async move { let _ = child.wait().await; });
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
    let _lifecycle = ctx.activity_guard()?;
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
    // The locks are held only for this block: the keychain write below awaits.
    let capes_to_cache;
    let signed_in = {
    let mut active = ctx.microsoft.lock().map_err(|_| "Sign-in unavailable.")?;
    if !active.as_ref().is_some_and(|(id, _)| id == &attempt) {
        return Err("Sign-in cancelled.".into());
    }
    active.take();
    let (token, refresh, expires, uuid, username, capes, redirect) = result?;
    capes_to_cache = capes.clone();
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
            skin_texture_url: None,
            secrets_in_keychain: false, secrets_in_file: None,
        });
    }
    let signed_in = next.accounts.iter().find(|a| a.active).map(|a| a.id.clone());
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
    *state = next;
    signed_in
    };
    if let Some(account_id) = signed_in {
        match crate::secrets::secure(&ctx, &account_id).await {
            // Neither the keychain nor the settings file kept the new sign-in.
            Err(problem) if !problem.committed => return Err(problem.message),
            result => crate::notify_on_error(&ctx, result),
        }
    }
    let downloaded_capes = download_mojang_capes(&capes_to_cache, &ctx.http).await;
    match save_cached_capes(&ctx, downloaded_capes).await {
        Ok((_, failures)) => report_cape_cache_failures(&ctx, failures),
        Err(error) => crate::notify(&ctx, format!("Could not save Minecraft capes to the local Wardrobe: {error}")),
    }
    let state = ctx.state.lock().map_err(|_| "Accounts unavailable.")?.clone();
    Ok(crate::public_snapshot(state))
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

/// A Java token Horizon handed over for a linked account. Memory only: never saved to disk.
pub struct CachedJavaSession {
    uuid: String,
    token: String,
    reuse_until: i64,
}

/// Records how long one wardrobe stage took. Names and outcomes are fixed categories or HTTP
/// statuses only: never tokens, session files, device codes, or response bodies.
pub(crate) fn stage(name: &str, started: std::time::Instant, outcome: &str) {
    eprintln!("[wardrobe] {name}: {outcome} in {} ms", started.elapsed().as_millis());
}

/// Forget the reusable Java session of one linked account (or all of them with `None`).
pub fn forget_java_session(ctx: &AppContext, account_id: Option<&str>) {
    if let Ok(mut sessions) = ctx.java_sessions.lock() {
        match account_id {
            Some(id) => { sessions.remove(id); }
            None => sessions.clear(),
        }
    }
}

/// Forget a reused Java session only if it still holds `token`. A late 401 for an older token
/// must not evict a newer session that another request cached meanwhile.
fn forget_rejected_session(ctx: &AppContext, account_id: &str, token: &str) {
    if let Ok(mut sessions) = ctx.java_sessions.lock() {
        if sessions.get(account_id).is_some_and(|session| session.token == token) {
            sessions.remove(account_id);
        }
    }
}

/// Horizon renews the whole Microsoft, Xbox and Minecraft chain every time it hands over a
/// session (about six seconds), so the token is reused until Horizon itself would renew it.
/// Returns the token and whether it was reused. The caller holds `ctx.renewal`, so a sign-in,
/// sign-out or removal cannot interleave.
async fn linked_java_token(ctx: &AppContext, account: &Account) -> Result<(String, bool), CommandError> {
    let started = std::time::Instant::now();
    let now = chrono::Utc::now().timestamp();
    let cached = ctx.java_sessions.lock().map_err(|_| "Accounts unavailable.")?.get(&account.id)
        .filter(|session| session.uuid == account.uuid && session.reuse_until > now)
        .map(|session| session.token.clone());
    if let Some(token) = cached {
        stage("horizon_session", started, "reused");
        return Ok((token, true));
    }
    if let Err(error) = twilight_core::horizon::ensure_helper(&ctx.http, &ctx.paths, &|_| {}).await {
        stage("horizon_session", started, "helper_unavailable");
        return Err(CommandError::new("helper_error", format!("The Horizon helper is unavailable: {error}")));
    }
    let session = match twilight_core::horizon::java_session(&ctx.paths, &account.uuid).await {
        Ok(session) => session,
        Err(error) => {
            stage("horizon_session", started, error.category());
            return Err(error.into());
        }
    };
    let mut sessions = ctx.java_sessions.lock().map_err(|_| "Accounts unavailable.")?;
    match session.reuse_until.filter(|until| *until > now) {
        Some(reuse_until) => {
            stage("horizon_session", started, "ok");
            sessions.insert(account.id.clone(), CachedJavaSession {
                uuid: account.uuid.clone(), token: session.access_token.clone(), reuse_until,
            });
        }
        None => {
            stage("horizon_session", started, "ok_not_reusable_no_expiry");
            sessions.remove(&account.id);
        }
    }
    Ok((session.access_token, false))
}

/// Turns a Mojang request failure into a safe message for `action` ("changing your cape").
pub(crate) fn mojang_error(action: &str, error: &twilight_core::anyhow::Error) -> CommandError {
    let request = error.chain().find_map(|cause| cause.downcast_ref::<reqwest::Error>());
    match request.and_then(reqwest::Error::status).map(|status| status.as_u16()) {
        Some(401) => CommandError::new("session_rejected", format!("Minecraft rejected the Java session while {action}. Try again; if it keeps failing, sign in again in Twilight Accounts.")),
        Some(403) => CommandError::new("forbidden", format!("Minecraft did not allow {action} for this account (HTTP 403).")),
        Some(429) => CommandError::new("rate_limited", format!("Minecraft is limiting requests while {action}. Wait a minute and try again.")),
        Some(400) if action.contains("skin") => CommandError::new("bad_request", format!("Minecraft refused the image while {action} (HTTP 400). Use a 64×64 or 64×32 PNG skin.")),
        Some(400) => CommandError::new("bad_request", format!("Minecraft refused the request while {action} (HTTP 400).")),
        Some(code) => CommandError::new("service_error", format!("Minecraft could not finish {action} (HTTP {code}). Try again.")),
        None if request.is_some_and(reqwest::Error::is_timeout) => CommandError::new("timeout", format!("Minecraft took too long to respond while {action}. Try again.")),
        None => CommandError::new("offline", format!("Could not reach Minecraft services while {action}.")),
    }
}

fn outcome(error: &twilight_core::anyhow::Error) -> String {
    let request = error.chain().find_map(|cause| cause.downcast_ref::<reqwest::Error>());
    match request.and_then(reqwest::Error::status) {
        Some(status) => format!("http_{}", status.as_u16()),
        None if request.is_some_and(reqwest::Error::is_timeout) => "timeout".into(),
        None => "network_error".into(),
    }
}

fn unauthorized(error: &twilight_core::anyhow::Error) -> bool {
    error.chain().find_map(|cause| cause.downcast_ref::<reqwest::Error>())
        .and_then(reqwest::Error::status).is_some_and(|status| status.as_u16() == 401)
}

/// Runs one Minecraft Services request with the account's Java session. A linked account whose
/// reused token is rejected (401) asks Horizon for a fresh session once, then reports the error.
pub(crate) async fn with_java_session<T, F, Fut>(ctx: &AppContext, account_id: &str, name: &str, action: &str, request: F)
    -> Result<(Account, T), CommandError>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = twilight_core::anyhow::Result<T>>,
{
    let mut retried = false;
    loop {
        let (account, reused) = account_session(ctx, account_id).await?;
        let token = account.access_token.clone()
            .ok_or_else(|| CommandError::new("sign_in_required", "Microsoft session unavailable. Sign in again in Twilight Accounts."))?;
        let started = std::time::Instant::now();
        match request(token.clone()).await {
            Ok(value) => {
                stage(name, started, "ok");
                return Ok((account, value));
            }
            Err(error) => {
                stage(name, started, &outcome(&error));
                if unauthorized(&error) {
                    // A rejected token is never reused, even after the retry below fails too.
                    forget_rejected_session(ctx, account_id, &token);
                    // Only a reused token can have gone stale; a fresh one is reported as is.
                    if reused && !retried {
                        retried = true;
                        continue;
                    }
                }
                return Err(mojang_error(action, &error));
            }
        }
    }
}

pub async fn current_account(ctx: &AppContext, id: &str) -> Result<Account, CommandError> {
    account_session(ctx, id).await.map(|(account, _)| account)
}

/// The account with a usable session, and whether a linked account's Java token was reused.
async fn account_session(ctx: &AppContext, id: &str) -> Result<(Account, bool), CommandError> {
    let _guard = ctx.renewal.lock().await;
    load_keychain_tokens(ctx, id).await?;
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
        let (token, reused) = linked_java_token(ctx, &account).await?;
        account.access_token = Some(token);
        return Ok((account, reused));
    }
    if account.account_type == AccountType::Offline
        || (account.access_token.is_some()
            && account
                .access_expires_at
                .is_none_or(|expiry| expiry > chrono::Utc::now().timestamp() + 120))
    {
        return Ok((account, false));
    }
    let reconnect = || CommandError::new("sign_in_required", "Microsoft session expired. Sign in again in Settings.");
    let refresh = account.refresh_token.as_deref().ok_or_else(reconnect)?;
    let registration = match &account.microsoft_token_client_id {
        Some(id) => id.clone(),
        None => {
            let configured = ctx.state.lock().map_err(|_| "Settings unavailable.")?.settings.microsoft_client_id.clone();
            client_id(configured).map_err(|_| reconnect())?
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
                // Cleared first, so a concurrent load cannot bring the rejected tokens back.
                a.secrets_in_keychain = false;
                a.refresh_token = None;
                a.access_token = None;
            })?;
            crate::notify_on_error(ctx, crate::secrets::secure(ctx, &account.id).await);
            return Err(reconnect());
        }
        return Err("Microsoft could not renew the session. Try again.".into());
    }
    let rotated = body["refresh_token"].as_str().filter(|v| !v.is_empty() && *v != refresh);
    if rotated.is_some() || account.microsoft_token_client_id.is_none() {
        account = update_session(ctx, &account, |a| {
            a.microsoft_token_client_id = Some(registration.clone());
            if let Some(value) = rotated { a.refresh_token = Some(value.to_owned()); }
        })?;
        // The rotated refresh token must be durable before the Minecraft exchange, which can fail.
        if rotated.is_some() { crate::notify_on_error(ctx, crate::secrets::secure(ctx, &account.id).await); }
    }
    let ms = field(&body,"access_token")?;
    let (token, expiry) = if account.sisu_redirect_uri.is_some() {
        crate::sisu::Device::new(&ctx.http).await?.minecraft(&ctx.http,&registration,ms,None).await?
    } else { minecraft_session(&ctx.http, ms).await? };
    let account = update_session(ctx, &account, |a| {
        a.access_token = Some(token);
        a.access_expires_at = Some(expiry);
    })?;
    crate::notify_on_error(ctx, crate::secrets::secure(ctx, &account.id).await);
    Ok((account, false))
}

/// Load a Java-only account's tokens from the keychain into memory before they are needed.
async fn load_keychain_tokens(ctx: &AppContext, id: &str) -> Result<(), CommandError> {
    match crate::secrets::hydrate(ctx, id).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(CommandError::new("sign_in_required",
            "Your saved Microsoft sign-in is no longer in the system keychain. Sign in again in Settings.")),
        Err(reason) => Err(CommandError::new("keychain_unavailable", format!(
            "Twilight could not read your saved sign-in from the system keychain ({reason}). Unlock the keychain and try again."))),
    }
}

/// The live skin's variant when its texture URL matches the one the saved skin was imported
/// from and that file still exists, so the wardrobe can skip downloading it again.
fn reusable_skin(account: &Account, skin: Option<&(String, SkinVariant)>, skins_dir: &std::path::Path) -> Option<SkinVariant> {
    let (url, variant) = skin?;
    let sha = account.skin_sha256.as_deref()?;
    (account.skin_texture_url.as_deref() == Some(url.as_str())
        && skins_dir.join(format!("{sha}.png")).is_file()).then_some(*variant)
}

#[tauri::command]
pub async fn refresh_wardrobe(ctx: State<'_, AppContext>, account_id: String) -> Result<LauncherStateSnapshot, CommandError> {
    use twilight_core::models::WardrobeAssetKind;
    let _lifecycle = ctx.activity_guard().map_err(|error| CommandError::new("uninstall_in_progress", error))?;
    let _serial = ctx.skin_sync_lock.lock().await;
    load_keychain_tokens(&ctx, &account_id).await?;
    // This background read must not rotate credentials after an account switch.
    let mut account = ctx.state.lock().map_err(|_| "Accounts unavailable.")?.accounts.iter()
        .find(|a| a.id == account_id && a.active && a.account_type == AccountType::Microsoft)
        .cloned().ok_or("Select an active Microsoft account.")?;
    let linked = account.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
    if !linked {
        // Opening the wardrobe after the 24 h token lifetime demanded a full
        // re-sign-in even though the refresh token was still good. Renew the
        // session silently, exactly as a launch does.
        if account.access_expires_at.is_none_or(|expires| expires <= chrono::Utc::now().timestamp() + 120) {
            let (renewed, _) = account_session(&*ctx, &account_id).await?;
            if renewed.id == account_id { account = renewed; }
        }
        account.access_token.as_deref().filter(|token| !token.is_empty())
            .ok_or_else(|| CommandError::new("sign_in_required", "Reconnect your Microsoft account."))?;
    }
    let read = |token: String| { let http = ctx.http.clone(); async move {
        twilight_core::auth::fetch_mojang_premium_profile(&http, &token).await
    } };
    let (uuid, _, capes, skin) = if linked {
        with_java_session(&ctx, &account_id, "mojang_profile", "loading your Minecraft profile", read).await?.1
    } else {
        let started = std::time::Instant::now();
        let token = account.access_token.clone().unwrap_or_default();
        let result = read(token).await;
        stage("mojang_profile", started, result.as_ref().map_or_else(outcome, |_| "ok".into()).as_str());
        result.map_err(|error| mojang_error("loading your Minecraft profile", &error))?
    };
    if uuid != account.uuid {
        return Err(CommandError::new("sign_in_required", "The Minecraft profile changed. Reconnect your account."));
    }
    let downloaded_capes = download_mojang_capes(&capes, &ctx.http).await;
    let (_, failures) = save_cached_capes(&ctx, downloaded_capes).await
        .map_err(|error| CommandError::new("wardrobe_unavailable", error))?;
    report_cape_cache_failures(&ctx, failures);
    let mut texture = None;
    let mut unchanged_variant = None;
    let skin = skin.filter(|_| !account.pending_skin_upload);
    if let Some(variant) = reusable_skin(&account, skin.as_ref(), &ctx.paths.wardrobe_skins_dir()) {
        stage("mojang_texture", std::time::Instant::now(), "reused");
        unchanged_variant = Some(variant);
    } else if let Some((source, variant)) = skin.clone() {
        let mut url = reqwest::Url::parse(&source).map_err(|_| "Invalid Minecraft texture URL.")?;
        if url.host_str() != Some("textures.minecraft.net") || !url.path().starts_with("/texture/") {
            return Err("Unexpected Minecraft texture address.".into());
        }
        url.set_scheme("https").map_err(|_| "Invalid texture address.")?;
        let started = std::time::Instant::now();
        let mut response = match ctx.http.get(url).timeout(Duration::from_secs(15)).send().await.and_then(|r| r.error_for_status()) {
            Ok(response) => response,
            Err(error) => {
                stage("mojang_texture", started, &outcome(&error.into()));
                return Err("Could not download the Minecraft skin.".into());
            }
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| "Incomplete Minecraft skin.")? {
            if bytes.len() + chunk.len() > 1024 * 1024 { return Err("Minecraft skin is too large.".into()); }
            bytes.extend_from_slice(&chunk);
        }
        stage("mojang_texture", started, "ok");
        texture = Some((bytes, variant, source));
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
    if let Some(variant) = unchanged_variant {
        a.skin_variant = variant;
        if let Some(existing) = next.wardrobe.iter_mut()
            .find(|w| Some(&w.sha256) == account.skin_sha256.as_ref() && w.kind == WardrobeAssetKind::Skin) {
            existing.variant = variant;
        }
    } else if !a.pending_skin_upload {
        a.skin_sha256 = None;
        a.skin_texture_url = None;
    }
    if let Some((bytes, variant, source)) = texture {
        let item = twilight_core::auth::import_png_to_wardrobe(&ctx.paths, &bytes, &account.username, WardrobeAssetKind::Skin, variant)
            .map_err(|e| e.to_string())?;
        a.skin_sha256 = Some(item.sha256.clone());
        a.skin_texture_url = Some(source);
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn cape_texture_urls_are_normalized_to_https_and_host_checked() {
        let normalized = validated_cape_texture_url("http://textures.minecraft.net/texture/abc")
            .unwrap();
        assert_eq!(normalized.as_str(), "https://textures.minecraft.net/texture/abc");
        assert!(validated_cape_texture_url("https://example.com/texture/abc").is_none());
        assert!(validated_cape_texture_url("ftp://textures.minecraft.net/texture/abc").is_none());
    }
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;
    use twilight_core::paths::LauncherPaths;

    const UUID: &str = "00000000000000000000000000000001";
    const ID: &str = "horizon:00000000000000000000000000000001";

    /// Each `account session` call hands over a new token (`token-1`, `token-2`, ...) after a short
    /// delay, like Horizon's forced renewal. `HORIZON_HOME/mode` switches to a retry reply.
    fn context() -> (tempfile::TempDir, AppContext) {
        let root = tempfile::tempdir().unwrap();
        let paths = LauncherPaths::from_root(root.path().into()).unwrap();
        let helpers = paths.tools_dir().join("horizon");
        std::fs::create_dir_all(&helpers).unwrap();
        let helper = helpers.join("horizon-launcher");
        std::fs::write(&helper, r#"#!/bin/sh
set -eu
case "$*" in
  "--json account session "*)
    if [ "$(cat "$HORIZON_HOME/mode" 2>/dev/null)" = retry ]; then
      echo '{"authentication":{"state":"retry","expires_at":null,"message":"Could not reach Xbox Live."}}'; exit 0
    fi
    sleep 0.3
    n=$(( $(cat "$HORIZON_HOME/calls" 2>/dev/null || echo 0) + 1 )); echo $n > "$HORIZON_HOME/calls"
    mkdir -p "$HORIZON_HOME/sessions"
    printf '{"uuid":"%s","access_token":"token-%s"}' "$4" "$n" > "$HORIZON_HOME/sessions/s$n.json"
    printf '{"session_file":"%s/sessions/s%s.json"}\n' "$HORIZON_HOME" "$n" ;;
  "--json account list")
    echo '{"owner":true,"accounts":[{"uuid":"00000000000000000000000000000001","selected":true,"authentication":{"state":"ready","expires_at":4000000000,"message":"Ready"}}]}' ;;
  *) exit 12 ;;
esac
"#).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(root.path().join("horizon-account")).unwrap();
        let mut state = twilight_core::load_or_init_state(&paths).unwrap();
        state.accounts = vec![Account {
            id: ID.into(), username: "Player".into(), uuid: UUID.into(), account_type: AccountType::Microsoft,
            active: true, access_token: None, refresh_token: None, secrets_in_keychain: false, secrets_in_file: None, microsoft_token_client_id: None,
            sisu_redirect_uri: None, access_expires_at: None, skin_sha256: None, pending_skin_upload: false,
            skin_variant: SkinVariant::Classic, custom_cape_sha256: None, official_cape_id: None,
            official_capes: Vec::new(), external_yggdrasil_url: None, skin_texture_url: None,
        }];
        let ctx = AppContext {
            paths, http: reqwest::Client::new(), state: Mutex::new(state),
            updating: Default::default(), lifecycle: Default::default(), uninstalling: std::sync::atomic::AtomicBool::new(false), microsoft: Mutex::new(None), renewal: tokio::sync::Mutex::new(()),
            active_games: Mutex::new(HashMap::new()), profile_activity: Mutex::new(HashMap::new()),
            wardrobe_fs_lock: tokio::sync::Mutex::new(()), skin_sync_lock: tokio::sync::Mutex::new(()),
            java_sessions: Mutex::new(HashMap::new()),
            secrets: Box::new(std::sync::Arc::new(crate::secrets::MemoryStore::default())),
            keychain_lock: tokio::sync::Mutex::new(()), notices: Mutex::new(Vec::new()), app: std::sync::OnceLock::new(),
            state_recovery: Mutex::new(None),
        };
        (root, ctx)
    }

    fn helper_calls(root: &tempfile::TempDir) -> u32 {
        std::fs::read_to_string(root.path().join("horizon-account/calls")).map_or(0, |n| n.trim().parse().unwrap())
    }

    /// A stand-in for Minecraft Services: 401 for any token listed in `rejected`, else 200.
    async fn mojang(rejected: &'static [&'static str]) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/profile", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                let mut buffer = vec![0; 4096];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let denied = rejected.iter().any(|token| request.contains(&format!("Bearer {token}\r")));
                let status = if denied { "401 Unauthorized" } else { "200 OK" };
                let _ = stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await;
            }
        });
        address
    }

    async fn call(ctx: &AppContext, url: &str, seen: &Mutex<Vec<String>>) -> Result<(), CommandError> {
        with_java_session(ctx, ID, "test", "changing your cape", |token| {
            seen.lock().unwrap().push(token.clone());
            let request = ctx.http.get(url).bearer_auth(token).send();
            async move { request.await?.error_for_status()?; Ok(()) }
        }).await.map(|_| ())
    }

    #[tokio::test]
    async fn a_linked_session_is_reused_instead_of_renewed_for_every_change() {
        let (root, ctx) = context();
        let url = mojang(&[]).await;
        let seen = Mutex::new(Vec::new());
        let cold = std::time::Instant::now();
        call(&ctx, &url, &seen).await.unwrap();
        let cold = cold.elapsed();
        let warm = std::time::Instant::now();
        call(&ctx, &url, &seen).await.unwrap();
        call(&ctx, &url, &seen).await.unwrap();
        let warm = warm.elapsed();
        assert_eq!(helper_calls(&root), 1, "open + two changes share one Horizon renewal");
        assert_eq!(*seen.lock().unwrap(), ["token-1", "token-1", "token-1"]);
        assert!(warm < cold, "warm {warm:?} should beat cold {cold:?}");
        // Launching Java uses the same session.
        assert_eq!(current_account(&ctx, ID).await.unwrap().access_token.as_deref(), Some("token-1"));
        assert_eq!(helper_calls(&root), 1);
    }

    #[tokio::test]
    async fn a_rejected_reused_session_is_renewed_once() {
        let (root, ctx) = context();
        let url = mojang(&["token-1"]).await;
        let seen = Mutex::new(Vec::new());
        current_account(&ctx, ID).await.unwrap();
        call(&ctx, &url, &seen).await.unwrap();
        assert_eq!(*seen.lock().unwrap(), ["token-1", "token-2"]);
        assert_eq!(helper_calls(&root), 2);
    }

    #[tokio::test]
    async fn a_session_mojang_keeps_rejecting_is_reported_without_looping() {
        let (root, ctx) = context();
        let url = mojang(&["token-1", "token-2", "token-3"]).await;
        let seen = Mutex::new(Vec::new());
        current_account(&ctx, ID).await.unwrap();
        let error = call(&ctx, &url, &seen).await.unwrap_err();
        assert_eq!(error.code, "session_rejected");
        let error = error.message;
        assert!(error.starts_with("Minecraft rejected the Java session while changing your cape"), "{error}");
        assert_eq!(*seen.lock().unwrap(), ["token-1", "token-2"]);
        assert_eq!(helper_calls(&root), 2);
        assert!(!error.contains("token-"));
        assert!(ctx.java_sessions.lock().unwrap().is_empty(), "the second rejected token is not kept for a Java launch");
    }

    #[tokio::test]
    async fn a_freshly_fetched_session_is_not_renewed_again_after_a_401() {
        let (root, ctx) = context();
        let url = mojang(&["token-1"]).await;
        let seen = Mutex::new(Vec::new());
        let error = call(&ctx, &url, &seen).await.unwrap_err().message;
        assert!(error.starts_with("Minecraft rejected the Java session"), "{error}");
        assert_eq!(*seen.lock().unwrap(), ["token-1"]);
        assert_eq!(helper_calls(&root), 1);
        assert!(ctx.java_sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_late_401_for_an_older_token_keeps_the_newer_session() {
        let (_root, ctx) = context();
        current_account(&ctx, ID).await.unwrap();
        ctx.java_sessions.lock().unwrap().get_mut(ID).unwrap().token = "token-newer".into();
        forget_rejected_session(&ctx, ID, "token-1");
        assert_eq!(ctx.java_sessions.lock().unwrap().get(ID).unwrap().token, "token-newer");
        forget_rejected_session(&ctx, ID, "token-newer");
        assert!(ctx.java_sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn horizon_retry_is_not_reported_as_an_expired_sign_in() {
        let (root, ctx) = context();
        std::fs::write(root.path().join("horizon-account/mode"), "retry").unwrap();
        let error = current_account(&ctx, ID).await.unwrap_err();
        assert_eq!(error.code, "retry");
        let error = error.message;
        assert!(error.contains("Could not reach Xbox Live") && error.contains("still signed in"), "{error}");
        assert!(!error.contains("Sign in again"));
        assert!(ctx.java_sessions.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn removing_or_relinking_an_account_drops_its_session() {
        let (root, ctx) = context();
        current_account(&ctx, ID).await.unwrap();
        forget_java_session(&ctx, Some(ID));
        assert_eq!(current_account(&ctx, ID).await.unwrap().access_token.as_deref(), Some("token-2"));
        // A different Minecraft profile under the same row never receives the old token.
        ctx.java_sessions.lock().unwrap().get_mut(ID).unwrap().uuid = "00000000000000000000000000000002".into();
        assert_eq!(current_account(&ctx, ID).await.unwrap().access_token.as_deref(), Some("token-3"));
        ctx.state.lock().unwrap().accounts.clear();
        assert_eq!(current_account(&ctx, ID).await.unwrap_err().message, "Account unavailable.");
        assert_eq!(helper_calls(&root), 3);
    }

    fn java_account(ctx: &mut AppContext) -> std::sync::Arc<crate::secrets::MemoryStore> {
        let store = std::sync::Arc::new(crate::secrets::MemoryStore::default());
        ctx.secrets = Box::new(store.clone());
        let mut state = ctx.state.lock().unwrap();
        let mut account = state.accounts[0].clone();
        account.id = "java-1".into();
        account.uuid = "00000000000000000000000000000007".into();
        account.access_token = Some("secret-access".into());
        account.refresh_token = Some("secret-refresh".into());
        state.accounts.push(account);
        twilight_core::save_state(&ctx.paths, &state).unwrap();
        store
    }

    #[tokio::test]
    async fn java_tokens_move_into_the_keychain_and_return_after_a_restart() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        assert!(crate::secrets::startup(&ctx).await.is_empty());
        let file = std::fs::read_to_string(ctx.paths.state_file()).unwrap();
        assert!(!file.contains("secret-access") && !file.contains("secret-refresh"));
        assert!(store.items.lock().unwrap().get("java-1").unwrap().contains("secret-refresh"));
        assert!(ctx.state.lock().unwrap().accounts[1].secrets_in_keychain);
        *ctx.state.lock().unwrap() = twilight_core::load_or_init_state(&ctx.paths).unwrap();
        assert_eq!(ctx.state.lock().unwrap().accounts[1].access_token, None);
        let account = current_account(&ctx, "java-1").await.unwrap();
        assert_eq!(account.access_token.as_deref(), Some("secret-access"));
        assert_eq!(account.refresh_token.as_deref(), Some("secret-refresh"));
    }

    #[tokio::test]
    async fn without_a_keychain_tokens_stay_in_the_state_file() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        store.broken.store(true, std::sync::atomic::Ordering::SeqCst);
        crate::secrets::startup(&ctx).await;
        assert!(!ctx.state.lock().unwrap().accounts[1].secrets_in_keychain);
        assert!(std::fs::read_to_string(ctx.paths.state_file()).unwrap().contains("secret-refresh"));
        assert_eq!(current_account(&ctx, "java-1").await.unwrap().access_token.as_deref(), Some("secret-access"));
    }

    #[tokio::test]
    async fn a_missing_or_locked_keychain_entry_is_reported_by_code() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        crate::secrets::startup(&ctx).await;
        *ctx.state.lock().unwrap() = twilight_core::load_or_init_state(&ctx.paths).unwrap();
        store.broken.store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(current_account(&ctx, "java-1").await.unwrap_err().code, "keychain_unavailable");
        store.broken.store(false, std::sync::atomic::Ordering::SeqCst);
        store.items.lock().unwrap().clear();
        assert_eq!(current_account(&ctx, "java-1").await.unwrap_err().code, "sign_in_required");
    }

    #[tokio::test]
    async fn the_keychain_always_receives_the_newest_tokens() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        crate::secrets::startup(&ctx).await;
        ctx.state.lock().unwrap().accounts[1].refresh_token = Some("rotated-refresh".into());
        assert!(crate::secrets::secure(&ctx, "java-1").await.is_ok());
        assert!(store.items.lock().unwrap()["java-1"].contains("rotated-refresh"));
    }

    #[tokio::test]
    async fn an_invalidated_sign_in_is_not_loaded_back_from_the_keychain() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        crate::secrets::startup(&ctx).await;
        store.broken.store(true, std::sync::atomic::Ordering::SeqCst);
        {
            let mut state = ctx.state.lock().unwrap();
            let account = &mut state.accounts[1];
            account.secrets_in_keychain = false;
            account.access_token = None;
            account.refresh_token = None;
        }
        assert!(crate::secrets::secure(&ctx, "java-1").await.is_ok());
        store.broken.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(crate::secrets::hydrate(&ctx, "java-1").await.unwrap());
        assert_eq!(ctx.state.lock().unwrap().accounts[1].refresh_token, None, "the rejected tokens stay gone");
        crate::secrets::startup(&ctx).await;
        assert!(!store.items.lock().unwrap().contains_key("java-1"), "the stale entry is cleaned up at the next start");
    }

    #[tokio::test]
    async fn a_failed_keychain_deletion_is_retried_at_the_next_start() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        crate::secrets::startup(&ctx).await;
        store.broken.store(true, std::sync::atomic::Ordering::SeqCst);
        ctx.state.lock().unwrap().accounts.retain(|a| a.id != "java-1");
        crate::secrets::remove(&ctx, "java-1").await;
        assert!(store.items.lock().unwrap().contains_key("java-1"));
        assert!(ctx.paths.root.join("keychain-cleanup").exists());
        store.broken.store(false, std::sync::atomic::Ordering::SeqCst);
        crate::secrets::startup(&ctx).await;
        assert!(store.items.lock().unwrap().is_empty());
        assert!(!ctx.paths.root.join("keychain-cleanup").exists());
    }

    #[tokio::test]
    async fn a_state_file_that_cannot_be_updated_is_reported() {
        let (root, mut ctx) = context();
        let _store = java_account(&mut ctx);
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let notices = crate::secrets::startup(&ctx).await;
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].contains("system keychain") && !notices[0].contains("secret-"));
        assert!(std::fs::read_to_string(ctx.paths.state_file()).unwrap().contains("secret-refresh"),
            "the tokens are still in the file until migration succeeds");
    }

    #[tokio::test]
    async fn startup_stops_waiting_once_the_keychain_does_not_answer() {
        let (_root, mut ctx) = context();
        let store = java_account(&mut ctx);
        {
            let mut state = ctx.state.lock().unwrap();
            let mut second = state.accounts[1].clone();
            second.id = "java-2".into();
            state.accounts.push(second);
        }
        store.hang.store(true, std::sync::atomic::Ordering::SeqCst);
        let started = std::time::Instant::now();
        crate::secrets::startup(&ctx).await;
        assert_eq!(store.calls.load(std::sync::atomic::Ordering::SeqCst), 1, "the second account is not tried");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert!(!ctx.state.lock().unwrap().accounts[1].secrets_in_keychain);
    }

    #[test]
    fn an_unchanged_skin_texture_is_not_downloaded_again() {
        let (root, ctx) = context();
        let dir = root.path().join("skins");
        std::fs::create_dir_all(&dir).unwrap();
        let mut account = ctx.state.lock().unwrap().accounts[0].clone();
        let url = "https://textures.minecraft.net/texture/abc".to_owned();
        let live = (url.clone(), SkinVariant::Slim);
        account.skin_sha256 = Some("f00".into());
        account.skin_texture_url = Some(url.clone());
        assert_eq!(reusable_skin(&account, Some(&live), &dir), None, "the saved file is missing");
        std::fs::write(dir.join("f00.png"), b"png").unwrap();
        assert_eq!(reusable_skin(&account, Some(&live), &dir), Some(SkinVariant::Slim));
        let changed = ("https://textures.minecraft.net/texture/def".to_owned(), SkinVariant::Slim);
        assert_eq!(reusable_skin(&account, Some(&changed), &dir), None, "a new texture URL is downloaded");
        account.skin_texture_url = None;
        assert_eq!(reusable_skin(&account, Some(&live), &dir), None, "a locally chosen skin is not assumed current");
    }

    #[test]
    fn mojang_failures_have_distinct_safe_messages() {
        let error = twilight_core::anyhow::anyhow!("offline");
        assert_eq!(mojang_error("hiding your cape", &error),
            CommandError::new("offline", "Could not reach Minecraft services while hiding your cape."));
    }
}
